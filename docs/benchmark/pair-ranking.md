# Offline pair ranking evaluation

This evaluator compares review orderings for a frozen set of `rejudge-pair`
candidates. It takes the candidate set as input and models reviewing a prefix of
each ordering at the same budgets. It runs locally with Python 3.9 or later and
the standard library. It reads the supplied exports and writes JSON to stdout.

## Freeze the input

Prepare a small UTF-8 JSON Lines export with one row per unordered pair of live
requirements. Take the score, locality, and evidence from the same pre-review
snapshot. Preserve the candidate list and both sides' evidence as they stood
before judging, merging, or editing either side. Keep the source revision and
export method with the dataset so the candidate set can be reproduced.

Use lexical neighbor scores from the [pair scorer](../compiler/reconciler.md#pairs).
Use a cohort of lexical candidates with real scores. Board priority, waiting
position, sticky status, zero scores substituted for sticky-only pairs, previous
decisions, diagnostics, merge redirects, and gate outcomes can expose review
outcomes. Keep those fields out of the candidate export. The score baseline is
the lexical part of pair ordering. Pinned work and cap scheduling are outside the
comparison.

Each candidate has a nonnegative integer `score`, a `locality` category, and two
`sides`. Use stable, pre-review locality categories defined for the entire export,
such as `same-section`, `same-entity`, or `other`. Treat `locality` as a category
for sampling and interleaving, independent of the primary-document comparison.
Supply each side's requirement `id`, primary `doc`, `section`, `statement`, and
`quote`. Use JSON `null` for unavailable document, section, or quote evidence.
Use one consistent document path spelling. The evaluator derives `same-doc`,
`cross-doc`, or `unknown` from the two `doc` values. The pair key joins the sorted
requirement IDs with `~`.

One synthetic candidate row looks like this.

```json
{"score":83,"locality":"same-entity","sides":[{"id":"req:a","doc":"docs/orders.md","section":"docs/orders.md#/orders","statement":"Hold reserved items for 15 minutes.","quote":"Hold reserved items for 15 minutes."},{"id":"req:b","doc":"docs/inventory.md","section":"docs/inventory.md#/inventory","statement":"Hold reserved items for 30 minutes.","quote":"Hold reserved items for 30 minutes."}]}
```

## Sample and label

Run from the repository root. `sample` selects up to `--per-stratum` pairs from
each populated combination of score band, locality, and document relation. For
the same pair IDs and seed, selections repeat regardless of input row order.
Repeated `--score-cut` values are inclusive lower bounds for new bands. The
defaults are `50` and `75`. Use the same cuts when evaluating the sample.

```sh
python3 scripts/benchmark/pair-ranking.py sample candidates.jsonl \
  --per-stratum 5 --seed 42 > review-sample.json
```

Give reviewers the `review_rows` with the frozen evidence. Record labels in a
separate JSON Lines file only after checking that the accepted gate evidence
refers to the same pair and frozen statements. Copy `snapshot_sha256` from the
sample. Preserve the exact candidate file bytes after labeling. The evaluator
checks the digest and pair ID and requires a `gate_ref` for traceability. The
reference is a caller-supplied pointer to a previously checked gate result or
carrier. [Pair judgment gates](../compiler/goals/rejudge-pair.md#gate) check that
a judgment has backing. Semantic correctness requires separate review.

- Record `merge` for a backed duplicate judgment with a committed merge of these
  two requirements.
- Record `contradiction` for a backed contradiction that applies to this pair.
- Record `duplicate-diagnostic` for a backed duplicate that only filed a diagnostic.
- Record `consistent` for an accepted judgment that the two frozen obligations can
  both hold. Omit cleanup-only resolutions and judgments made after evidence changed.
- Omit unresolved labels. Optionally record `review_seconds` as nonnegative whole
  seconds measured for that pair under a consistent timing protocol.

This is the shape of an illustrative label row. The gate reference and digest are
placeholders.

```json
{"pair_id":"req:a~req:b","snapshot_sha256":"<digest from sample>","outcome":"contradiction","gate_ref":"<accepted gate evidence reference>","review_seconds":29}
```

## Compare review budgets

```sh
python3 scripts/benchmark/pair-ranking.py evaluate candidates.jsonl \
  --labels reviewed.jsonl --budget 5 --budget 20 --seconds-per-pair 30 \
  > ranking-report.json
```

The report includes both input digests and the ranked pair IDs through the
largest requested cutoff.

- `score-first` orders by descending lexical score, then pair ID.
- `stratified` takes one pair from each nonempty stratum per round, highest score
  first within each stratum. Each round is ordered by score, then pair ID.
- At each requested cutoff the report gives the selected count, label coverage,
  and recall over known `merge` and `contradiction` labels, overall and by stratum.
  Each denominator includes all supplied labels of that outcome in scope, even
  below the cutoff. Recall is `null` when the denominator is zero. Unknown pairs
  use budget and remain unlabeled. Duplicate diagnostics are counted separately.
- Estimated time is the selected count times `--seconds-per-pair`. Observed time
  is the sum for selected rows with recorded durations, alongside the number of
  timed rows. It is `null` when no selected row has timing evidence. A cutoff larger
  than the candidate pool selects the whole pool.

Known-label recall describes the supplied evidence. A stratified label sample
can oversample small strata, and unreviewed candidates or pairs outside the freeze
can contain additional positives. Treat the report as a prefix comparison on
frozen data and use the per-stratum coverage to assess those limitations.

Run the deterministic synthetic checks locally.

```sh
python3 -B scripts/benchmark/pair-ranking.test.py
```

Offline pair ranking evaluation: Offline pair ranking evaluation compares review ordering and budgets on a frozen set of candidate pairs and supplied labels.
