# Decision-only checkpoint benchmark

The [checkpoint benchmark](../../scripts/benchmark-review-checkpoint.py) compares
two prebuilt Jazyk binaries on the same prepared, quiescent project snapshot. It
replays human-reviewed `consistent` outcomes through the local compile toolset over
stdio. It uses no model, endpoint, live MCP server, or task runner.

## Prepare the inputs

- Supply a small standalone project with one configured document set and a current
  version 7 store. Include its synced docs and store state, including the generation,
  change records, and any journal and control files. Use a compact fixture or an
  existing prepared snapshot. Keep `.git`, environment files, build products, active
  worker or lease records, and pending commits out of the fixture. Use only local,
  self-contained paths.
- Set compile and generate to `manual` in the set's `local/control.yaml`. If the
  fixture needs a release, include it in that file. Before taking the snapshot,
  ensure that the supplied pairs are ready together in one real board batch.
- Provide an ordered JSON array of exactly 80 distinct pair goals and their actual
  one- or two-sentence justifications. Use ready `rejudge-pair` goals whose two live
  statements can hold independently and have no open pair finding. The tool gate
  checks the justification and evidence contract. The author of the input verifies
  the substance of each judgment. Each row has the following shape.

  ```json
  {
    "goal": "g:rejudge-pair:req:orders-6~req:payment-9",
    "justification": "The order hold governs inventory while the payment expiry governs authorization. Both can apply to the same order."
  }
  ```

Use a stable snapshot and stable binary paths throughout the run. A fixture with
ready mandatory compile work left after all 80 outcomes keeps the deterministic
completion tail out of the timed `done` call. The report indicates whether `done`
returned a tail verdict. A trial fails if a secondary write advances the generation
or adds a journal entry beyond the single expected decision commit.

## Run the comparison

Run with Python 3.11 or newer and PyYAML 6 on macOS or Linux. Use `--scratch` to
select an existing temporary parent directory if needed.

```sh
python3 scripts/benchmark-review-checkpoint.py \
  --baseline /path/to/baseline/jazyk \
  --candidate /path/to/candidate/jazyk \
  --snapshot /path/to/prepared/project \
  --outcomes /path/to/consistent-pairs.json \
  --repeat 3 --phase-trace > checkpoint.json
```

The script fingerprints the snapshot and checks every copy against it. Each trial
gets its own project and home directory. Trials run serially, delete their temporary
state, and alternate binary order each repetition. The input cap is 64 MiB and
20,000 filesystem entries. The script refuses symlinks and uses independent files
for every copy. It checks for the snapshot size plus 512 MiB of free scratch space
and caps individual child files at 128 MiB. Native transcripts are suppressed.
Each call has a default timeout of 120 seconds. The report contains measurements
and verification digests without the full tool payloads.

## What each trial measures

- **0 outcomes.** Claim the same batch, skip `settle_pairs`, and time the expected
  `empty-checkpoint` refusal from `done(checkpoint: true)`. Abandon the unchanged
  batch outside the timed calls. The control requires unchanged generation, pair
  decisions, journal files, and ready goal IDs. Its `done` duration measures a
  rejected no-op request.
- **16 and 80 outcomes.** Claim the same full batch, send one `settle_pairs` call
  with the first 16 or all 80 recorded verdicts, then call `done(checkpoint: true)`
  without `beginNext`. Every requested outcome must be accepted and resolved, with
  zero staged graph mutations and one durable session journal entry.

The timings cover the local MCP round trips for `begin_goals` (claim),
`settle_pairs` (settle), and `done`. Wire byte counts include the JSON-RPC newline
and exclude unrelated notifications. Setup, board reads, evidence checks, and
cleanup are outside these timings. Individual samples and per-binary medians are
reported for each outcome count. Journal and decision file sizes are reported
separately from wire bytes.

To measure concurrent staging, repeat the comparison with `--peer-outcome`
pointing to a one-element JSON array in the same outcome format. Its goal must
be in a ready pair batch with no endpoints in common with the primary batch.
The probe opens that peer, submits the primary `done` request, then times the
peer's `settle_pairs` call. It records whether the primary request was still
outstanding when the peer stage began. This does not prove when either lock was
held. The probe abandons the peer without committing. The zero-outcome control
does not start a peer.

After the measured process exits, a fresh serving reads the ready goal IDs from the
trial's disk state. The benchmark compares the initial and final ready IDs across
binaries, verifies that settled goals disappeared, and checks the exact durable
pair identities, `consistent` verdicts, and both statement hashes. It checks the
journal's exact goal IDs, justifications, and evidence. The report fails on any
semantic mismatch, including a mismatch between repetitions. Binary SHA-256s and
snapshot and outcome fingerprints identify the inputs to the comparison.

`--phase-trace` sets `JAZYK_TRACE_CHECKPOINT=1` for both measured binaries. It collects
stderr lines of the form `jazyk-checkpoint phase=<snake_case> elapsed_us=<integer>`
in emission order. A binary without instrumentation emits an empty phase list.
Repeated phase names are kept, including retries. Timings can nest, so a parent and
its child must never be summed. Use a separate run with tracing off for primary
round-trip timings if trace overhead matters.

Run the lightweight tests with `python3 -B scripts/benchmark-review-checkpoint.test.py`.
The tests exercise the runner against local stdio test doubles.

Decision-only checkpoint benchmark: The decision-only checkpoint benchmark compares local binaries on copied snapshots with the same audited verdicts and measures their checkpoint work without inference.
