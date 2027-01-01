"""CLI tests with deterministic synthetic candidates and labels."""

import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("pair-ranking.py").resolve()


def pair_id(first):
    return f"req:{first}~req:{chr(ord(first) + 1)}"


def candidate(first, score, locality="entity", second_doc="orders.md"):
    sides = []
    for suffix, doc in ((first, "orders.md"), (chr(ord(first) + 1), second_doc)):
        sides.append({
            "id": f"req:{suffix}",
            "doc": doc,
            "section": f"{doc}#/rules" if doc else None,
            "statement": f"Synthetic requirement {suffix}.",
            "quote": f"Synthetic requirement {suffix}." if doc else None,
        })
    return {"score": score, "locality": locality, "sides": sides}


def write_rows(path, rows):
    path.write_text("".join(json.dumps(row) + "\n" for row in rows), encoding="utf-8")
    return hashlib.sha256(path.read_bytes()).hexdigest()


class PairRanking(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.candidates = Path(directory.name) / "candidates.jsonl"
        self.labels = Path(directory.name) / "labels.jsonl"
        self.rows = [
            candidate("a", 10), candidate("c", 9), candidate("e", 8),
            candidate("g", 7, second_doc="inventory.md"), candidate("i", 6),
            candidate("k", 6, locality="section"), candidate("m", 3, second_doc=None),
            candidate("o", 6, second_doc="inventory.md"),
        ]
        self.snapshot = write_rows(self.candidates, self.rows)
        self.label_rows = [
            self.label("a", "consistent", 10), self.label("e", "contradiction", 44),
            self.label("g", "merge", 25), self.label("i", "contradiction"),
            self.label("k", "duplicate-diagnostic", 15), self.label("m", "merge", 0),
        ]
        write_rows(self.labels, self.label_rows)

    def label(self, first, outcome, seconds=None):
        row = {"pair_id": pair_id(first), "snapshot_sha256": self.snapshot,
               "outcome": outcome, "gate_ref": f"synthetic-gate:{first}"}
        if seconds is not None:
            row["review_seconds"] = seconds
        return row

    def cli(self, command, *options, error=None):
        result = subprocess.run(
            [sys.executable, str(SCRIPT), command, str(self.candidates), *options],
            capture_output=True, text=True, check=False,
        )
        if error:
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn(error, result.stderr)
            self.assertEqual(result.stdout, "")
            return None
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def evaluate(self, **kwargs):
        return self.cli("evaluate", "--labels", str(self.labels), "--seconds-per-pair", "30",
                        "--score-cut", "4", "--score-cut", "8",
                        "--budget", "2", "--budget", "3", "--budget", "20", **kwargs)

    def test_recall_and_time_at_matched_budgets(self):
        report = self.evaluate()
        self.assertEqual(report["snapshot_sha256"], self.snapshot)
        self.assertEqual(report["labels_sha256"], hashlib.sha256(self.labels.read_bytes()).hexdigest())
        score = report["rankings"]["score-first"]
        stratified = report["rankings"]["stratified"]
        self.assertEqual(score["ranked_prefix"], [pair_id(key) for key in "acegikom"])
        self.assertEqual(stratified["ranked_prefix"], [pair_id(key) for key in "agikmcoe"])
        score_two, score_three, score_full = score["budgets"]
        stratified_two, stratified_three, stratified_full = stratified["budgets"]
        self.assertEqual(score_two["known_recall"]["merge"], {"found": 0, "known": 2, "recall": 0})
        self.assertEqual(stratified_two["known_recall"]["merge"],
                         {"found": 1, "known": 2, "recall": 0.5})
        self.assertEqual(score_two["selected_unlabeled_pairs"], 1)
        for metrics, observed in ((score_three, 54), (stratified_three, 35)):
            self.assertEqual(metrics["known_recall"]["contradiction"],
                             {"found": 1, "known": 2, "recall": 0.5})
            self.assertEqual(metrics["estimated_review_seconds"], 90)
            self.assertEqual(metrics["observed_review_seconds"], observed)
            self.assertEqual(metrics["selected_timed_pairs"], 2)
        cross_doc = next(row for row in stratified_two["strata"]
                         if row["document_relation"] == "cross-doc")
        self.assertEqual(cross_doc["candidate_pairs"], 2)
        self.assertEqual(cross_doc["known_recall"]["merge"], {"found": 1, "known": 1, "recall": 1})
        self.assertIsNone(cross_doc["known_recall"]["contradiction"]["recall"])
        for metrics in (score_full, stratified_full):
            self.assertEqual(metrics["budget_pairs"], 20)
            self.assertEqual(metrics["selected_pairs"], 8)
            self.assertEqual(metrics["selected_outcomes"]["duplicate-diagnostic"], 1)
            self.assertEqual(metrics["selected_timed_pairs"], 5)
            self.assertEqual(metrics["known_recall"]["merge"]["recall"], 1)

    def test_stratified_sample_repeats_for_reordered_input(self):
        options = ("--per-stratum", "1", "--seed", "42", "--score-cut", "4", "--score-cut", "8")
        original = self.cli("sample", *options)
        self.assertEqual(self.cli("sample", *options), original)
        self.assertEqual(len(original["review_rows"]), 5)
        self.assertEqual([row["candidate_pairs"] for row in original["strata"]], [1, 2, 1, 1, 3])
        self.assertEqual({row["document_relation"] for row in original["strata"]},
                         {"same-doc", "cross-doc", "unknown"})
        self.assertTrue(all(set(row) == {"pair_id", "sides"} for row in original["review_rows"]))
        self.rows[0]["sides"].reverse()
        snapshot = write_rows(self.candidates, reversed(self.rows))
        reordered = self.cli("sample", *options)
        self.assertNotEqual(original["snapshot_sha256"], snapshot)
        self.assertEqual(reordered, {**original, "snapshot_sha256": snapshot})
        self.assertEqual(self.cli("sample", "--per-stratum", "1")["score_cuts"], [50, 75])

    def test_order_uses_frozen_ranking_fields_only(self):
        first = self.evaluate()
        for row in self.rows:
            row["sides"][0]["statement"] = "Contradiction filed, merged, consistent."
            row["sides"][0]["quote"] = "Amended synthetic evidence."
        write_rows(self.candidates, self.rows)
        write_rows(self.labels, [])
        second = self.evaluate()
        for name, ranking in first["rankings"].items():
            reranked = second["rankings"][name]
            self.assertEqual(reranked["ranked_prefix"], ranking["ranked_prefix"])
            metrics = reranked["budgets"][0]
            self.assertEqual(metrics["selected_unlabeled_pairs"], 2)
            self.assertIsNone(metrics["observed_review_seconds"])
            self.assertIsNone(metrics["known_recall"]["merge"]["recall"])

    def test_rejects_stale_ungated_and_mismatched_labels(self):
        row = self.label("g", "merge")
        for fields, error in (
            ({"snapshot_sha256": "stale"}, "does not match candidates"),
            ({"gate_ref": ""}, "gate_ref must be a nonempty string"),
            ({"pair_id": pair_id("x")}, "outside the snapshot"),
            ({"outcome": "resolved"}, "outcome must be one of"),
        ):
            with self.subTest(error=error):
                write_rows(self.labels, [{**row, **fields}])
                self.evaluate(error=error)
        write_rows(self.labels, [row, {**row, "outcome": "consistent"}])
        self.evaluate(error="duplicate pair")

    def test_rejects_verdict_fields_and_reversed_duplicate_pairs(self):
        row = self.rows[0]
        write_rows(self.candidates, [{**row, "pinned": True}])
        self.cli("sample", "--per-stratum", "1", error="unexpected fields ['pinned']")
        write_rows(self.candidates, [row, {**row, "sides": row["sides"][::-1]}])
        self.cli("sample", "--per-stratum", "1", error=f"duplicate pair {pair_id('a')}")


if __name__ == "__main__":
    unittest.main()
