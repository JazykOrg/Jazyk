#!/usr/bin/env python3
"""Compare review orderings on frozen rejudge-pair candidates."""

import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path


OUTCOMES = ("merge", "contradiction", "duplicate-diagnostic", "consistent")
DEFAULT_SCORE_CUTS = (50, 75)


@dataclass(frozen=True)
class Candidate:
    score: int
    locality: str
    document_relation: str
    sides: tuple


def fields(row, required, optional=()):
    if not isinstance(row, dict):
        raise ValueError("expected an object")
    missing = sorted(set(required) - row.keys())
    extra = sorted(row.keys() - set(required) - set(optional))
    if missing or extra:
        raise ValueError(f"missing fields {missing}, unexpected fields {extra}")


def nonempty_string(value, name):
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{name} must be a nonempty string")


def nonnegative_integer(value, name):
    if type(value) is not int or value < 0:
        raise ValueError(f"{name} must be a nonnegative integer")


def read_rows(path, parse):
    digest = hashlib.sha256()
    rows = {}
    with path.open("rb") as source:
        for line_number, line in enumerate(source, 1):
            digest.update(line)
            if not line.strip():
                continue
            try:
                pair_id, row = parse(json.loads(line.decode("utf-8")))
                if pair_id in rows:
                    raise ValueError(f"duplicate pair {pair_id}")
            except ValueError as error:
                raise ValueError(f"{path}:{line_number}: {error}") from error
            rows[pair_id] = row
    return digest.hexdigest(), rows


def candidate(row):
    fields(row, ("score", "locality", "sides"))
    nonnegative_integer(row["score"], "score")
    nonempty_string(row["locality"], "locality")
    sides = row["sides"]
    if not isinstance(sides, list) or len(sides) != 2:
        raise ValueError("sides must contain two requirements")
    for side in sides:
        fields(side, ("id", "doc", "section", "statement", "quote"))
        nonempty_string(side["id"], "id")
        if not side["id"].startswith("req:") or len(side["id"]) == 4 or "~" in side["id"]:
            raise ValueError("side ID must be a requirement ID without '~'")
        nonempty_string(side["statement"], "statement")
        for name in ("doc", "section", "quote"):
            if side[name] is not None:
                nonempty_string(side[name], name)
    left, right = sorted(sides, key=lambda side: side["id"])
    if left["id"] == right["id"]:
        raise ValueError("a pair must contain distinct requirements")
    if left["doc"] is None or right["doc"] is None:
        relation = "unknown"
    else:
        relation = "same-doc" if left["doc"] == right["doc"] else "cross-doc"
    pair_id = f"{left['id']}~{right['id']}"
    return pair_id, Candidate(row["score"], row["locality"], relation, (left, right))


def read_labels(path, snapshot, candidates):
    def label(row):
        fields(row, ("pair_id", "snapshot_sha256", "outcome", "gate_ref"), ("review_seconds",))
        nonempty_string(row["pair_id"], "pair_id")
        nonempty_string(row["gate_ref"], "gate_ref")
        if row["snapshot_sha256"] != snapshot:
            raise ValueError("label snapshot_sha256 does not match candidates")
        if row["pair_id"] not in candidates:
            raise ValueError(f"label pair {row['pair_id']} is outside the snapshot")
        if row["outcome"] not in OUTCOMES:
            raise ValueError(f"outcome must be one of {', '.join(OUTCOMES)}")
        if "review_seconds" in row:
            nonnegative_integer(row["review_seconds"], "review_seconds")
        return row["pair_id"], row

    return read_rows(path, label)


def strata(candidates, score_order, score_cuts):
    groups = defaultdict(list)
    for pair_id in score_order:
        row = candidates[pair_id]
        band = bisect_right(score_cuts, row.score)
        groups[band, row.locality, row.document_relation].append(pair_id)
    return dict(sorted(groups.items()))


def describe_stratum(key, score_cuts):
    band, locality, relation = key
    return {
        "score_min_inclusive": score_cuts[band - 1] if band else 0,
        "score_max_exclusive": score_cuts[band] if band < len(score_cuts) else None,
        "locality": locality,
        "document_relation": relation,
    }


def sample(candidates, groups, score_cuts, per_stratum, seed):
    def sample_key(pair_id):
        digest = hashlib.sha256(json.dumps([seed, pair_id]).encode()).digest()
        return digest, pair_id

    selected = []
    counts = []
    for key, pairs in groups.items():
        picks = sorted(pairs, key=sample_key)[:per_stratum]
        selected.extend(picks)
        counts.append({
            **describe_stratum(key, score_cuts),
            "candidate_pairs": len(pairs),
            "sampled_pairs": len(picks),
        })
    return {
        "seed": seed,
        "per_stratum": per_stratum,
        "strata": counts,
        "review_rows": [
            {"pair_id": pair_id, "sides": candidates[pair_id].sides}
            for pair_id in sorted(selected, key=sample_key)
        ],
    }


def budget_metrics(pool, selected, labels, seconds_per_pair):
    known = Counter(labels[pair_id]["outcome"] for pair_id in pool if pair_id in labels)
    reviewed = [labels[pair_id] for pair_id in selected if pair_id in labels]
    found = Counter(label["outcome"] for label in reviewed)
    durations = [label["review_seconds"] for label in reviewed if "review_seconds" in label]
    return {
        "candidate_pairs": len(pool),
        "selected_pairs": len(selected),
        "known_labeled_pairs": sum(known.values()),
        "selected_labeled_pairs": len(reviewed),
        "selected_unlabeled_pairs": len(selected) - len(reviewed),
        "known_outcomes": {outcome: known[outcome] for outcome in OUTCOMES},
        "selected_outcomes": {outcome: found[outcome] for outcome in OUTCOMES},
        "known_recall": {
            outcome: {
                "found": found[outcome],
                "known": known[outcome],
                "recall": found[outcome] / known[outcome] if known[outcome] else None,
            }
            for outcome in ("merge", "contradiction")
        },
        "estimated_review_seconds": len(selected) * seconds_per_pair,
        "observed_review_seconds": sum(durations) if durations else None,
        "selected_timed_pairs": len(durations),
    }


def evaluate(score_order, groups, score_cuts, labels, budgets, seconds_per_pair):
    rank = {pair_id: position for position, pair_id in enumerate(score_order)}
    rounds = {pair_id: step for pairs in groups.values() for step, pair_id in enumerate(pairs)}
    orderings = {
        "score-first": score_order,
        "stratified": sorted(score_order, key=lambda pair_id: (rounds[pair_id], rank[pair_id])),
    }
    reports = {}
    for name, ordering in orderings.items():
        cutoffs = []
        for budget in budgets:
            prefix = ordering[:budget]
            selected = set(prefix)
            cutoffs.append({
                "budget_pairs": budget,
                **budget_metrics(score_order, prefix, labels, seconds_per_pair),
                "strata": [
                    {
                        **describe_stratum(key, score_cuts),
                        **budget_metrics(
                            pool, [pair_id for pair_id in pool if pair_id in selected],
                            labels, seconds_per_pair,
                        ),
                    }
                    for key, pool in groups.items()
                ],
            })
        reports[name] = {"ranked_prefix": ordering[:max(budgets)], "budgets": cutoffs}
    return {"seconds_per_pair": seconds_per_pair, "rankings": reports}


def positive_integer(value):
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("must be a positive integer")
    return number


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    sampling = commands.add_parser("sample", help="prepare a stratified review sample")
    evaluation = commands.add_parser("evaluate", help="compare rankings at review cutoffs")
    for command in (sampling, evaluation):
        command.add_argument("candidates", type=Path, help="frozen candidate JSONL")
        command.add_argument("--score-cut", action="append", type=positive_integer,
                             help="inclusive lower bound of a score band, repeatable (default: 50 and 75)")
    sampling.add_argument("--per-stratum", required=True, type=positive_integer)
    sampling.add_argument("--seed", type=int, default=0)
    evaluation.add_argument("--labels", required=True, type=Path, help="gate-reviewed label JSONL")
    evaluation.add_argument("--budget", required=True, action="append", type=positive_integer,
                            help="review cutoff in pairs, repeatable")
    evaluation.add_argument("--seconds-per-pair", required=True, type=positive_integer,
                            help="assumed review time per selected pair")
    args = parser.parse_args()
    score_cuts = sorted(set(args.score_cut or DEFAULT_SCORE_CUTS))
    try:
        snapshot, candidates = read_rows(args.candidates, candidate)
        score_order = sorted(candidates, key=lambda pair_id: (-candidates[pair_id].score, pair_id))
        groups = strata(candidates, score_order, score_cuts)
        if args.command == "sample":
            report = sample(candidates, groups, score_cuts, args.per_stratum, args.seed)
        else:
            labels_sha256, labels = read_labels(args.labels, snapshot, candidates)
            report = evaluate(score_order, groups, score_cuts, labels,
                              sorted(set(args.budget)), args.seconds_per_pair)
            report["labels_sha256"] = labels_sha256
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps({"snapshot_sha256": snapshot, "score_cuts": score_cuts, **report}, indent=2))


if __name__ == "__main__":
    main()
