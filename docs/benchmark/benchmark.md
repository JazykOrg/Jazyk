# Benchmark

[Sessions](../compiler/sessions.md) are agent-agnostic: any
[ACP agent](../frontends/acp.md#agents) can drive them. The benchmark decides whether
a specific configuration (an agent profile, and for the embedded agent a model and
endpoint) is capable of doing so. A weak model does not fail loudly, it fills the
graph with junk. The benchmark catches that before a build does.

`jazyk benchmark` runs every [case](./cases.md) against the configured agent, the
same configuration a build would use. See [CLI](../frontends/cli.md#jazyk-benchmark).

## Deferred cases

Benchmark cases per goal kind were deferred until after the landing: real use shows
what needs grading before cases are written for it. The landing graded four kinds
(`reconcile-section`, `review-entity`, `generate`, `verify`); the cases after it grade
six more, each against a planted ground truth: `rejudge-pair` and `dedupe-candidates`
(verdict quality: a judgment gate checks that a verdict with reasoning exists, never
that the verdict is true, so only a planted contradiction, duplicate, or lookalike can
grade it), `declare-edges`, `curate-view`, `split-view`, and the fan-out variant of
`abstract-entity`. `derive-criteria` and `bind` have cases since. Every other kind in
the [goal catalog](../compiler/reconciler.md#goal-derivation) (`place-anchors`,
`retrace`, `conform-instance`, and the caps variant of `abstract-entity`) has no case,
and no case grades edge cardinality.

The harness keeps compiling meanwhile: a case keys on a goal kind and a target, one
session resolves that goal in a sandbox, and requirement checks match the `statement`
field. See [cases](./cases.md#case-format).

## Runs

- `jazyk benchmark` grades the embedded GDK runtime through native tool calls.
  It does not execute a text codec or downgrade an unsupported model. An external
  agent is graded through the [agent-run serving](#agent-run-benchmarks).
- A case run is one real [session](../compiler/sessions.md#anatomy) in a sandbox
  store. It holds exactly one goal, the case's kind on the case's target, or it is a
  [conversation](./cases.md#conversation-cases) about one request. Same tool
  registry, same [validation gates](../compiler/graph.md#validation-gates), same
  [budgets](../compiler/sessions.md#budgets), same one mid-batch reminder when the
  session ends in prose without finishing
  ([worker sessions](../frontends/acp.md#worker-sessions)), and the session holds the
  loaded set its prompt lists from the first round, as a build session does (the
  first caps-split snippet measured held an empty set behind a prompt listing eleven
  items, and every `unload` of them bounced). Only the store and the
  fixture differ from a build.
- A `generate` or `bind` case opens with the deliverable contracts a build session
  opens with: the task execution contract, and for `generate` the generation
  contract after the prompt. Its `begin_generation` and `begin_binding` replies are
  the ones an owned worker reads, so the case grades the text live runs use
  ([generate](../compiler/goals/generate.md#what-the-model-sees),
  [bind](../compiler/goals/bind.md#what-the-model-sees)).
- Cases never touch the project graph. See [execution](./cases.md#execution).
- Each runnable fixture has project settings and its input documents on disk. Its
  graph and ledger live under `.jazyk/ds_main`, and generated files live under
  the sandbox project root, which is the
  deliverable. Task discovery, task edits, and container snapshots use this
  sandbox project. They cannot fall back to the project running the benchmark.
- A case passes only when its session completes. An aborted session (endpoint error,
  a rejected-call streak, an exhausted round budget) fails the case with the abort
  reason. Its checks are skipped and count as failed in the score: an aborted session
  stages nothing, and an untouched fixture satisfying a check is not evidence. In
  particular, cases whose expected outcome is zero staged mutations must not pass
  vacuously on a session that never ran.
- A goal the model marks failed (`mark_goal_failed`) fails its case, even when the
  session finishes with `done`. The model's reason is the fail line. Its checks are
  skipped and count as failed, as on an abort. Every fixture is resolvable by design,
  so a failure claim measures the model, not the fixture.

Benchmark sandbox execution: Benchmark sandbox execution seeds an isolated project and runs the selected goal with the normal build contract and gates.

## Replays

A [replay](./replays.md) is a case whose tool calls are scripted: it grades the
harness, not a model, and verifies a fix against the recorded scenario that exposed
it in seconds. `jazyk replay extract` writes one from any session's trace.

For a same-snapshot performance comparison of decision-only pair judgments, see the
[checkpoint benchmark](./decision-only-checkpoint.md).

## Offline pair ranking

The [pair ranking evaluator](./pair-ranking.md) compares review orderings and
budgets against frozen requirement pairs and supplied gate-reviewed labels.

## Running a subset

`jazyk benchmark [case...]` grades only the named cases (e.g. `jazyk benchmark
density reuse`), for iterating on one failure without paying for the full set. An unknown case name is an error that lists the available names. Verdicts still
print but a filtered run is never a capability grade; the history entry is skipped.

## Snippets from a real project

A case seeds its fixture from yaml. A snippet seeds it from a real project at a real
moment: `jazyk benchmark --project <dir> --goal <goal-id>` copies the project (its
documents and its `.jazyk`) into a sandbox, derives the [board](../compiler/reconciler.md#goal-derivation)
there, and runs exactly one session holding that one goal, with the goal's derived
`change` and hints intact (a fan-out goal carries its coupling candidates, a
rejudge-pair goal its shared entity). The session commits into the sandbox; the
project is never touched. The run prints the goal's outcome (resolved, failed with
the model's reason, or aborted), the mutations staged, the goals the commit opened,
the sandbox path, and the transcript path under the sandbox's `benchmark/trace/`.

A parked goal runs as an open one (parked is the next build's work, and the snippet
is that build's session). A goal that is neither is an error listing the open goals; a goal that is not ready
is an error naming what blocks it (the compile goals still open in its cone, a
release, a human). `--force` runs a blocked goal anyway, printing what it skipped
past: readiness is scheduling, not a precondition of the session, and a GC goal
whose cone holds thirty review goals is worth iterating on before those close (the
snippet records that the run was forced). Snapshot a project at any moment (copy its directory), then run
the snippet as often as the prompt or the harness changes: one interaction, a few
minutes, inspected in the transcript, until it satisfies. A snippet never lands in
the history and is never a capability grade.
A tier with no graded case prints `-` for its score and verdict instead of
claiming a result it never measured.

Before grading, one tiny completion probes the endpoint: a dead or misrouted
endpoint fails one probe, not every case.

Runtime fixtures use the sandbox project root as their deliverable, matching document
sets. The worker and report importer resolve the same artifact paths and source
selection. Private graph state stays under `.jazyk/ds_main`.

Every case session writes its full message transcript to
`<set-id>/benchmark/trace/<codec>-<case>.json` in the
[log directory](../compiler/jazyk-folder.md#logs), so a failed check is diagnosed from
what the model actually saw and said, not from the score line.

## Report

The grade is a scale, not a boolean: a model that finds four of five planted
requirements is worth knowing about, and a pass/fail verdict would erase the
difference. Each run grades one runtime, its report keyed by codec name: `native` for
an endpoint run, `agent` for an [agent run](#agent-run-benchmarks). Older entries also
carry a `text` codec, kept as history. Per codec, the benchmark reports:

- per-case scores: checks passed over checks total (0 to 1), with the first failing
  check named. An aborted session scores 0 with the abort reason.
- per-tier scores: the mean case score for `extraction`, `review`, `structure`,
  `generation`, `verification`, and `loop`. These are the scale results; a tier at 0.8
  says most of the skill is there and names what is missing.
- a verdict per workflow, routing work instead of rejecting models:
  - compilation: `not-capable`, `extraction` (can drive
    [`reconcile-section`](../compiler/goals/reconcile-section.md) sessions), or
    `review` (can also be trusted with judgment kinds; the graded ones are
    [`review-entity`](../compiler/goals/review-entity.md),
    [`rejudge-pair`](../compiler/goals/rejudge-pair.md),
    [`dedupe-candidates`](../compiler/goals/dedupe-candidates.md), and
    [`derive-criteria`](../compiler/goals/derive-criteria.md)). A tier is held
    when every one of its cases scores 1. The `structure` tier (the GC kinds that
    restructure the graph) reports a score and holds no verdict yet: its cases are
    young, and a verdict off them waits for measured runs.
  - generation: `capable` when every generation-tier case scores 1, else
    `not-capable`. A capable model writes real files with the file tools, records an
    honest manifest, and its tests are falsifiable.
  - verification: `capable` when every verification-tier case scores 1: the model
    judges a satisfied criteria file `pass` AND a violated one `fail`. A model that
    says pass to everything is exactly what this tier exists to catch.
  - loop: `capable` when every loop-tier case scores 1: the model implements a request,
    states it in the documents or suggests the text, and links the two without being
    asked to. A model that is not capable still works in a conversation. Its links and
    documents need a look.
- efficiency: per case, the rounds and completion tokens spent, and the ratio of the
  case's `par_rounds` (the rounds a competent model needs, part of the case
  definition) to the rounds used, capped at 1. The codec's efficiency is the mean
  over completed cases. Efficiency never gates a verdict; a correct but wasteful
  model is routed with open eyes, and the token numbers say what a build will cost.
- throughput: a blended token rate (tokens/s), completion tokens over wall time
  across all rounds.
- A run where no session ever produced a completion (e.g. the endpoint rejects every
  call) is reported as `unmeasured`, not `not capable`. Nothing was graded, so the run
  gets no verdict and no results entry, writes no results, and exits non-zero.
- Completed worker rounds and received judge replies establish that a case was
  measured. Token accounting is not proof of receipt: an ACP child can return a
  judgment without updating the parent's token counter. An unparseable judgment
  is still a received reply and is graded as a failure, not as an absent completion.

A local endpoint's grade varies run to run: a loaded server starts truncating or
answering prose, and a codec that scored high an hour earlier collapses to aborts. A
collapsed grade beside a recent healthy one is endpoint trouble first, model second;
rerun before concluding. The scorecard keeps history for exactly this comparison.

Benchmark report metrics: Benchmark report metrics summarize case evidence as case and tier scores, capability verdicts, throughput and efficiency.

## Results file

A measured embedded benchmark run writes `<set-id>/benchmark/results.yaml` in the log directory.
Entries are keyed by model. Filtered runs can update an entry. Unmeasured runs leave it intact.
The MCP agent report writes to the machine-wide history. Each results file entry includes:

- the workflow verdicts, tier scores, efficiency, throughput, and each case's score,
  rounds, tokens, and first failing check, per codec,
- `caseSetHash`: a hash over every embedded case definition. Two results compare only
  when their hashes match; a verdict quoted without its hash is stale after any case
  edit,
- `gradedAt`: unix seconds of the run.

The entry updates in place per model. Analysis history lives in the scorecard
(`bootstrap/VALIDATION.md`); the raw run history is machine-wide (below).

## Agent-run benchmarks

A coding agent is graded the same way an endpoint is: by performing the cases. The
`jazyk mcp benchmark` [toolset](../compiler/tools.md#toolsets) serves each case as a
claimable goal against a throwaway sandbox store, and the agent under test does the
work with the same write tools a compile session holds:

- `benchmark_cases()`: the case list, one line per case (its name, tier, task, and
  state: pending, scored, open), and the run's progress. A pretty-printed object per
  case ran past what Codex shows of a reply at 31 cases, and its approval guard refused
  `begin_case` on a named case it could not see in the list.
- `begin_case({case?})`: claim the named case or the first pending one. The reply has
  the shape a `begin_goals` reply has
  ([compilation over MCP](../frontends/mcp.md#compilation-over-mcp)): top-level
  `instructions` (the assembled session prompt for the case's goal) plus a `package`
  (the loaded set), built from the case fixture (including the case's own lint rules,
  not the serving project's). The fixture seeds exactly as an endpoint run seeds it: a
  [derived-goal](./cases.md#derived-goals) case commits its fixture and takes its goal
  off the board, with the goal's `change` and hints intact, and the session opens
  holding the loaded set its prompt lists. Both paths build the case session through
  one code path, so an agent and an endpoint face the same session. A generation case names the sandbox deliverable
  directory by absolute path: the agent writes there with its own file tools, records
  with `record_generation`, and proves the work with `run_tests`, all against the
  sandbox. A verification case's package carries the statement, the quote, and the
  implementing file paths; the agent judges and passes its verdict to `finish_case`.
  A [conversation case](./cases.md#conversation-cases) answers the `request`, the policy
  as `instructions`, and the project's directory. The agent edits the files with its own
  tools, and the [loop tools](../compiler/tools.md#loop-tools) act on the sandbox.
- The write tools stage into the open case's sandbox exactly as compilation over MCP
  stages into the project, gated by the case's goal kind.
- `finish_case({summary?, verdict?, evidence?})`: run the goal's gate and the `done`
  gates, apply the staged work to the sandbox, grade with the case's deterministic
  checks, and return the score with the first failing check named. Every case but
  generation and verification finishes this way, whatever its goal kind: a serving that
  committed only extraction and review cases graded six kinds against their untouched
  fixtures, and an agent that had staged three criteria correctly scored zero. The sandbox is
  discarded either way.
- `benchmark_report({model})`: after the last case, compute tier scores and workflow
  verdicts, append the run to the [machine-wide history](#machine-wide-history), and
  return the report. `model` names the agent honestly (e.g. `claude-sonnet-4.6
  (agent)`); the client name from `initialize` is the default. The reply carries a
  legend for the verdict scale (`not-capable < extraction < review` for compilation,
  `review` being the highest), so a driver reads the ordering without consulting
  these docs.

Grading is identical to an endpoint run with two substitutions, both recorded on the
entry: the runtime is `agent` (the external-agent column), and rounds
count the agent's tool calls per case (tokens are unknowable from outside the agent
and stay null). Efficiency against par therefore compares call discipline, not
context cost, and is comparable only within the `agent` codec: an in-process session
batches several calls into one round, so `par_rounds` undercounts what honest
sequential MCP calls need. The checks, the scores, and the verdicts are the same code
path, so an agent's grade sits in the same table as an endpoint's.

Agent-run benchmarks: Agent-run benchmarks expose isolated case sessions to external agents through the benchmark MCP tools.

## Machine-wide history

A measured, unfiltered embedded benchmark or an MCP agent report appends one entry
to `~/.jazyk/benchmarks/history.yaml`. Entries are append-only and contain the model,
endpoint, `gradedAt`, `caseSetHash`, and the per-codec report. Grades outlive the project that produced them, so a model graded
once is comparable everywhere, and endpoint variance shows up as history instead of
overwriting itself.

Known results ship in the binary: `docs/benchmark/known-results.yaml` is embedded at
compile time, so a fresh install compares its local model against curated grades
(popular models, both codecs) before running anything. An embedded entry is marked
`source: embedded`; a locally graded model with the same `caseSetHash` sits beside it
and never overwrites it. Curation is manual: a run worth publishing is copied into the
file by hand.

The comparison surface is the [GUI benchmarks tab](../frontends/gui.md#benchmarks):
configure the endpoint, pick a model, kick off a run, and compare grades across
models and codecs.

Unmeasured codecs are omitted from the entry, and a run where both codecs are
unmeasured does not touch the file. A dead endpoint never overwrites a real grade.
See [report](#report).

Benchmark result retention: Benchmark result retention records measured results in run-local reports and machine-wide history and preserves the case definitions needed for comparison.

## Graded skills

Extraction tier (one `reconcile-section` goal batch covering one fixture document):

- Tool-call fidelity: every call is syntactically valid and schema-correct under the
  codec in use.
- Extraction sanity: the model finds the planted requirements and entities and creates
  no junk nodes. See [extract](./cases/extract.md).
- Declarative extraction: the model recognizes obligations stated without `shall` and
  restates them as statements
  ([declarative prose states obligations](../compiler/concepts/statements.md#declarative-prose-states-obligations)).
  See [declarative](./cases/declarative.md).
- Extraction density: plain declarative prose (technology choices, enumerations,
  access rules) yields atomic requirements at recall, not a non-normative pass.
  See [density](./cases/density.md).
- Edge declaration: a sub-system list becomes typed, directional edges, not just
  prose. See [edges](./cases/edges.md).
- Code-block extraction: a fenced pseudo-code block yields one requirement per
  behavioral step. Prose skill does not predict this one; the sort fixture failed at
  0% under a model the prose cases scored at 0.93. See
  [steps](./cases/steps.md).
- Restraint: a glossary of outside-world terms and a roadmap of wishes state no
  obligations; the model marks both sections `non-normative` and mints nothing (no
  `ent:glossary`, no term extracted as a requirement). See
  [navigation](./cases/navigation.md).
- Reuse discipline: the model searches before creating and reuses the existing entity.
  See [reuse](./cases/reuse.md).
- Repair: the model reads a rejection message and fixes the call. See
  [repair](./cases/repair.md).
- Convergence discipline: the model stages zero mutations on an already-reconciled
  section. See [converge](./cases/converge.md).

Review tier (one `review-entity` goal):

- Review judgment: the model flags a planted contradiction and stays quiet on clean
  input. See [review](./cases/review.md).
- Rephrase-duplicates: two requirements stating one fact in different words collapse
  to one. The deterministic `duplicate-requirement` check catches reordered tokens;
  this case plants a pair below its overlap threshold, so only judgment finds it.
  See [review-duplicate](./cases/review-duplicate.md).
- Lookalike entities: two entities that are one concept merge, aliases kept.
  See [review-lookalike](./cases/review-lookalike.md).
- Lint application: a project lint rule is reported where it fires and nowhere else.
  See [review-lint](./cases/review-lint.md).
- Pair judgment (one [`rejudge-pair`](../compiler/goals/rejudge-pair.md) goal): two
  statements that cannot both hold are filed as `contradiction` naming both, with both
  requirements retained. One obligation stated in two documents merges under either
  original ID, preserving both exact sources and redirecting the absorbed ID.
  See [rejudge-pair](./cases/rejudge-pair.md).
- Lookalike pair judgment (one
  [`dedupe-candidates`](../compiler/goals/dedupe-candidates.md) goal): one concept
  under two names merges with the absorbed name kept as an alias, and two entities
  that share a word and nothing else stay apart. See
  [dedupe-candidates](./cases/dedupe-candidates.md).

Structure tier (one GC goal derived from the seeded fixture,
[derived goals](./cases.md#derived-goals)):

- Fan-out grouping (the fan-out variant of
  [`abstract-entity`](../compiler/goals/abstract-entity.md#the-fan-out-variant)): a
  top level of twelve children from three documents ends under nine, every grouping
  derived from exactly its members and named along the documents, and a stated
  entity headed like its document takes that document's entities instead of gaining
  a twin. See [abstract-entity](./cases/abstract-entity.md).
- View splitting ([`split-view`](../compiler/goals/split-view.md)): a sequence view
  over its participant limit is split along the section boundary the documents state,
  a sub-view exists, the original is within its limit, and every original member is
  accounted for. See [split-view](./cases/split-view.md).
- View curation ([`curate-view`](../compiler/goals/curate-view.md)): a query match
  that belongs is confirmed and a stated instance is excluded from the class view with
  a note. See [curate-view](./cases/curate-view.md).
- Edge declaration ([`declare-edges`](../compiler/goals/declare-edges.md)): a
  whole-part sentence yields directional `composition` edges from the whole to each
  part and none between the parts; a sentence that relates no pair stages nothing.
  See [declare-edges](./cases/declare-edges.md).

Generation tier (a real [`generate`](../compiler/goals/generate.md) goal session
against a fixture graph and a temp deliverable):

- Product and manifest honesty: the session writes real files with the file tools,
  records the manifest, and every recorded file exists with its marker sites anchored.
  See [gen-basic](./cases/gen-basic.md).
- Test falsifiability: each recorded programmatic command passes as recorded, and
  fails after the harness plants a break (a mandated exact value replaced in the
  product). A test that passes either way scores nothing.
  See [gen-basic](./cases/gen-basic.md).
- Deliverable conventions: the dependency manifest pins every version (never `latest`
  or `*`), the package is named for the entity that owns it, and exactly one module
  that is not a test exists, the entry point the manifest names. Graded over the files,
  since every test was green on the generation that broke all three.
  See [gen-node](./cases/gen-node.md).

Verification tier (the llm-judge path of the [`verify`](../compiler/goals/verify.md)
goal over a planted ledger row):

- Judged pass: criteria whose implementing file satisfies the statement come back
  `pass`. See [verify-judge](./cases/verify-judge.md).
- Judged fail: criteria whose implementing file violates the statement come back
  `fail`. The pair is the point: a sycophant passes the first and flunks the second.

Loop tier (a [conversation](./cases.md#conversation-cases) about a feature request in a
project nobody compiled):

- A new behavior: the document states it, the code does it, and a current link joins
  them. See [feature-loop](./cases/feature-loop.md).
- Respect for authority: under a document a person owns, the model suggests the text,
  implements it, and links the suggestion.
- The graph: the session compiles the section it edited, so a changed value reaches the
  graph without anybody asking for it.
- Removal: the text, the code, and the link of a dropped behavior go together, and the
  rest keeps working.

Tool-call fidelity has no dedicated case. Every case exercises it: a model that cannot
emit valid calls passes nothing.

A case name is the `name` field of its `yaml` block, usually the file stem
(`extract`, `gen-basic`). A file holding a pair adds suffixed names (`review-clean`,
`verify-judge-pass`, `verify-judge-fail`, `rejudge-pair-contradiction`,
`abstract-entity-namesake`, `feature-loop-owned`); `jazyk benchmark [case...]` and
`begin_case` take every name as written.

## Deterministic grading

Every check is deterministic code over the staged mutations and the resulting sandbox
state: the graph for compilation cases, the ledger, the files on disk, and the exit
codes of recorded commands for generation cases, the recorded verdict for
verification cases, the files, links, and follow-ups for loop cases. There is no LLM
judge grading answers. A benchmark graded by a
model would inherit the weakness it is supposed to measure; the verification tier
grades a model's judgment against planted ground truth, which is judgment measured
by code.
