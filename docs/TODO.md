# TODO

This scratch space is a live document to outline the work for this documentation.

## IDEAS

- Adjacent notations as style options over the same views: a C4-styled rendering of
  the containment tree, ER on the class projection
  ([diagrams](./compiler/diagrams.md#the-emitters)).
- Expose the [limits registry](./compiler/graph.md#limits) as configuration once
  dogfooding settles the values. Per-node bumps with decree provenance cover the
  need until then.
- Glossary promotion: every noun phrase in a section resolves to a known entity, an
  undefined term draws a diagnostic. Entities plus scopes already form a per-context
  glossary; the check is cheap and the leverage is high.

## LATER

- Multi-project runtime and portable workspace contracts for hosted compilation.
  Accounts, project selection, and the complete editor are owned by the private
  [Jazyk Cloud plan](https://github.com/JazykOrg/jazyk-cloud/blob/master/plans/cloud/README.md).
  The native [API](./frontends/gui.md), [browser engine](./frontends/wasm.md), and
  [capability descriptor](./frontends/gui.md#backends-and-capabilities) stay here.
- [Journal](./compiler/graph.md#journal) rotation: cap `journal/` growth, compact old
  changesets.
- Custom [format handlers](./compiler/parsing.md#format-handlers); the built-in ones
  are Markdown, plain text, and natively DOCX and PDF.
- Checks-side sweep of the project [lint rules](./compiler/project-settings.md#docs); they
  run in `review-entity` sessions only.
- Per-goal-kind executor defaults in [`[executors]`](./compiler/project-settings.md#executors):
  which kinds a cheap executor handles well and which need the strongest model.
- Ratification review granularity: aggregate
  [ratification proposals](./compiler/model/diagnostic.md#ratification-proposals) per
  target document (one reviewed draft carrying many facts) instead of one prompt per
  fact.
- A cheap dirtiness probe beside full [goal derivation](./compiler/reconciler.md#goal-derivation),
  serving `await_changes` and `jazyk watch`; and whether
  [change records](./compiler/graph.md#change-records) outgrow `status.yaml` into
  sibling files.

## NEXT

- Benchmark cases per goal kind
  ([deferred cases](./benchmark/benchmark.md#deferred-cases)): the kinds without a case
  (`place-anchors`, `retrace`, `conform-instance`, the caps variant of
  `abstract-entity`), plus transitions, attributes and cardinality. Verdict quality of the
  judgment gates is the first target: a gate checks that a verdict exists, only a
  planted ground truth grades whether it is true. Refresh `known-results.yaml` on the
  new case set hash; remote runs cost money, approve per run.
- The fixed cost of a round. A three-sentence document compiled on the local model
  billed 401k tokens across three sessions; tool results resent were about a tenth of
  it. Each round resends roughly 48k characters before any history: the active skill
  (extraction, 22.5k), the batch's tool schemas (the reconcile toolset, 24 tools,
  16.4k; the whole catalog of 52 is 37.7k), the agent contract (about 6k), and the goal
  block with the loaded set (3k to 4k). The prefix is byte-identical across a
  session's rounds, so a provider's prompt cache applies to it; the journal records
  cached input as `cachedTokens` where the endpoint reports it (Ollama reports none,
  and whether LocalRouter forwards `prompt_tokens_details` is unmeasured). Shorter tool descriptions or skills would cut
  the rest, against the explicitness the gates and benchmarks were tuned on: an owner
  decision, to be measured case by case with `jazyk status --costs` and the benchmark's
  token figures, never guessed.
- Parallel sessions. Compilation is sequential by design (one build under the build
  lease, one session at a time, [execution](./compiler/sessions.md#execution)); nothing
  depends on parallelism, so it is an optimization measured on the dogfood, not a
  correctness change.
- Embeddings: one index over docs and graph behind the same
  [`search` tool](./compiler/tools.md#read-tools) (same interface, no schema change),
  feeding `dedupe-candidates` lookalike scoring and the flow clustering behind
  [default views](./compiler/model/view.md#membership). A similarity signal inside
  deterministic machinery, never the context path.
- OpenTelemetry export, off by default: one span per build, session, and tool call,
  GenAI semantic-convention attributes on session spans, OTLP endpoint from config.
  The attribute set is pinned in one module; the journal stays the source of truth
  and OTel is an export ([trace events](./compiler/sessions.md#trace-events)).
- The journal's cost report in the GUI: the [board sidebar](./frontends/gui.md#board)
  shows this build's `costs` by kind and by class; the per document and across builds
  view is on the CLI only ([`jazyk status --costs`](./frontends/cli.md#jazyk-status)).
- The natural-key experiment: measure the locked entity key
  ([the natural key under containment](./compiler/concepts/identity.md#the-natural-key-under-containment))
  on the corpora. How often an upsert without `parent` hits several candidates, how
  often the model supplies `parent` unprompted, whether a wrong merge ever lands.
- Docs-split vs graph-split: the same size pressure is answered by splitting a
  section (`section-too-large`, `doc-too-large` in the
  [checks](./compiler/compilation.md#checks)) or by splitting an entity
  ([`abstract-entity`](./compiler/goals/abstract-entity.md)). Where the line sits is a
  declared experiment; record what the dogfood and `example-erp` teach.
- Cross-class flip detection has no measured thresholds: it starts at two flips park
  ([flip detection](./compiler/reconciler.md#flip-detection)). Measure on the corpora
  before loosening.
- Edge declaration under weak models stays sparse; measure how much
  [`declare-edges`](./compiler/goals/declare-edges.md) recovers as a GC burst and
  whether cross-document lookalikes reach
  [`dedupe-candidates`](./compiler/goals/dedupe-candidates.md) instead of staying
  duplicates.

## NOW

Validation of the landing, in order. Every run uses a capable model routed through
LocalRouter; the default local model fails judgment-heavy goals.

- [x] `cargo test` green (1046 on 2026-11-07), including the unit tests for goal
  derivation and identity across re-derivations, cone readiness, escalation,
  per-direction relationship recompute, state machine derivation and its checks,
  default views, lifting (a multi-type pair collapsing under it), the render emitters
  against the showcase, justification closure, flow placement, cross-class flip
  parking, change records, and gate rejections.
- [ ] `bootstrap/example/f2` converges and its planted traps still trip; its
  `EXPECTED.md` states free-form statements and the new kinds.
- [ ] The example corpora converge: `example-sort`, `example-erp`, `example-slides`.
- [ ] The two new fixtures: `example-org` (an organization corpus) and `example-novel`
  (a narrative corpus), beside `example-slides`, each converging with views and
  diagrams that read as an org chart and as scenes.
- [ ] The dogfood with diagrams: `jazyk compile` from the repository root reaches
  `converged` (blocked and advised counts are acceptable, silence is not);
  `.jazyk/ds_main/diagrams/`
  holds `.puml` and `.svg` per view ([output layout](./compiler/diagrams.md#output-layout));
  [docsgen](./consumers/docsgen.md) pages embed the images; `jazyk preview`,
  `jazyk explain`, and `jazyk ripple` answer ([CLI](./frontends/cli.md)); LSP hover
  shows a diagram ([capabilities](./frontends/lsp.md#capabilities)); the GUI board
  renders goals live ([GUI](./frontends/gui.md)).
- [ ] The zero-call rebuild on the dogfood: an immediately repeated `jazyk compile`
  derives zero goals and makes zero LLM calls
  ([incremental builds](./compiler/compilation.md#incremental-builds)). `f1` holds it.
- [ ] The dual-write roundtrip: an edit through the inspector rewrites the sentence and
  the graph in one changeset without re-dirtying the document; a decree queues a
  ratification proposal, and accepting it flips the fact's provenance to `quote`
  ([edit paths](./compiler/compilation.md#edit-paths)).
- [ ] The store version on the dogfood: an out directory without `version: 4`
  archives to `<out>.bak` and the next build reconciles from the empty graph. `f1`
  holds it.
- [ ] Docs tree and binary agree: no page describes machinery the binary lacks, no
  behavior lacks a page, prompts and skills are `include_str!` bytes, and the root
  `AGENTS.md` describes the landed design.
- [ ] Full docs gen and verify run to verdicts. The archive drops the old ledger, so
  binding runs fresh ([the ledger](./consumers/gen.md#the-ledger)).
- [ ] `jazyk benchmark` under the native runtime on the current case set, with the
  `known-results.yaml` entry refreshed.

## Docs versus code audit (2026-09-04)

A read-only audit compared every doc area with the code that mirrors it and found
42 discrepancies; the full ranked list is in the session's scratchpad
(`docs-audit-2026-09-04.md`). The eight ranked first are closed (2026-10-09): the
sweep runs behind every commit, verify servings carry the read-only file tools,
mandatory GC batches rank first, the delete and merge gates hold at staging, the
section kinds the Markdown handler produces are the ones the docs name, the CLI
refuses unknown options with exit `2`, the `via` lists agree, the chat serving
carries `retract_decree` and `bump_limit`, and `docsgen.md` states the entity header
and the report files as rendered.

## Pair judgment volume (2026-09-05)

On `example-saas` at 30% coverage the board held 479 goals, 358 of them
`rejudge-pair`, against 144 requirements and 36 entities; the pairwise judgments
dominate a corpus by an order of magnitude over ingest. Measured under Claude Code:
a pair session settles four pairs (org) to eight (f2) in six to twenty calls with
nothing loaded, so the batch is far under the budget. First lever, landed: a pair batch
packs its locality to the context budget (four to eight pairs on the org snapshot;
the org relaunch settles eight to twenty goals per batch). Measured after it on
example-saas at 98 percent coverage: 418 requirements, 1336 pairs over 384
requirements; each created requirement picks its best six, but a broad statement is
picked by many (one sits in 40 pairs, another in 37; 150 requirements sit in more
than six). Second lever, landed: the degree cap
([pairs](./compiler/reconciler.md#pairs)), `pairs-per-requirement` at 8, pinned
pairs first and the rest by score, the waiting pairs standing on their records
(`detail.judged` on the created and revised records, the record cleared at the
sweep when no candidate remains). Measured on the same snapshot with no LLM call
(`jazyk status`, generation 29): the board holds 880 open pairs where it held 1336,
456 wait under the cap and none is lost, the top requirement's open degree is 8
where it was 40 (`req:collaboration-2`: 8 open, 32 waiting), 74 requirements sit at
the cap and none above it, 381 requirements hold an open pair where 384 did. Third,
landed: `settle_pairs`, a batch-level verdict list so one claim settles a batch's
pairs, one entry per goal under the single calls' gates
([goal tools](./compiler/tools.md#goal-tools)); measured under Claude Code on the
saas snapshot, a six-pair batch went from one claim per pair to one `settle_pairs`
call plus `done`. Fourth, landed (2027-01-01): a pair scores by how much of the lighter
statement the two share, rare words first, where a count of shared words decided before,
and a requirement picks its best three. Measured on two finished extractions with no LLM
call. This project's own graph (3618 requirements) goes from 13272 pairs to 1488, 613 of
them mandatory, and 98 of its 124 merges still pair where 108 did. A large doc-first
project (13167 requirements) goes from 56463 to 19791, 12703 of them mandatory. One
session of this project settled a median of 46 pairs. Next: measure the optional pairs
below 50 under a model, and drop them when they keep finding nothing.

### Pair progress and exact settlement (2026-11-30)

The Compile slice saved 156 consistent verdicts in eight decision-only
checkpoints through g46 (`d54b324db`), writing exactly 156 decision shards.
Seven prose and statement corrections at g47 through g54 expired 98 verdicts,
all incident to the revised statement IDs. The next board showed 136 ready pair
reviews and 17 entity reviews. At g55 through g62, 134 outcomes landed. Three
statement revisions at g63 through g65 expired 53 incident verdicts. The 96
pairs ready at g65 shared no IDs with the immediately preceding 134 outcomes.
After all 17 entity reviews landed at g66 through g68, eight requirements gained
membership references. Those changes opened 28 pairs, all incident to the eight
requirements, with their statement text unchanged.

- Add a compact, generation-consistent progress view with ready, cap-deferred,
  unresolved, and retained verdict counts. In checkpoint deltas, identify
  first-seen pairs, cap promotions, membership-driven openings, and pairs
  reopened because a prior verdict's endpoint statement changed. Include the
  pair ID and affected endpoint for an opening or invalidation. Count expired verdicts separately because an expired pair may
  fall outside the current frontier. Reuse the existing ranked plan and
  decision validation so reporting preserves eligibility and queue order.
- Make the existing one-or-two-sentence justification limit visible when a
  reviewer drafts proposals. The `settle_pairs` input schema already states it.
  In one 20-pair submission, 14 accepted verdicts stayed staged and six
  three-sentence proposals needed revision. Keep per-ID results and recovery of
  accepted claims. A later entity checkpoint refused its final claims
  atomically on one overlong justification and kept earlier staged definitions.
  Provide cheap read-only claim validation or exact entry errors under the
  existing gate, without changing checkpoint atomicity.
- Measure exact preview reuse separately. At g55 through g57, preview took about
  8.6 seconds, admission 8.8 seconds, settlement 0.34 seconds, and commit 18
  seconds per batch. Reuse preview evidence when the snapshot still matches.
  Preserve fresh per-ID admission checks and commit replay.

### Entity dispatch and compile finalization (2026-11-30)

The final three entity openings were 121 to 143 KB each. Repeated full boards
were about 8 MB and took around 16 seconds to read. Provide a scoped entity
review view with exact membership, current blockers, and evidence by lookup.

The continuation ended at signed `e0c1e8822` on `17bc8623` after 454 pair
outcomes and 17 entity reviews. The last batch added 41 quoted criteria on 12
requirements and resolved three goals. Its `done` took 60.88 seconds, compared
with about 17 to 22 seconds for an ordinary pair checkpoint. The call committed
criteria at g76. Deterministic checks then updated four existing warning texts at
g77 before the reply. `done.generation` reported 76 and its verdict described
the g77 state. No model session or task execution ran during this finalization.

Independent status and board reads at g77 reported coverage of 829 of 829
sections, zero mandatory open, failed, or parked goals, zero waiting pairs and
zero errors. They also reported 36 warnings, 1,252 optional goals, 88 individual
human ratifications, and one generation release gate affecting 3,719 rows.

The local merge `6667bd44d` has the same Git tree as `e0c1e8822`. After the
merge, live MCP reported committed and preview g1613, 3,807 blocked and 1,253
optional goals. CLI status agreed with the board. Both also displayed the saved
pre-merge verdict, which counted 3,835 blocked and 1,234 optional. With no
mandatory work or dangling diagnostics, the already-converged verdict skipped
the automatic finalization in `goals_answer`.

Show the release once with its generation and affected row count. Show remaining
prerequisites and individually actionable ratifications alongside it. A model-free
finalization operation should report the saved checkpoint and post-check
generations, the verdict, and the graph, ledger, and diagnostic writes. Preserve
`done.generation` as the batch's committed generation and add `verdictGeneration`
or an explicit post-check field for the verdict's snapshot. Record the
canonical input identity behind a saved verdict and label it historical when
those inputs differ, including after a graph merge at the same local generation.
On a disposable checkout, replay a canonical tree change while keeping the
local generation and saved verdict, then verify that MCP and CLI distinguish
the historical verdict from current counts. Measure the final check,
publication, and response board phases separately. Preserve release freshness
and existing checks.

### Ratification and delivery evidence (2026-11-30)

After merging master at `8fadf6858`, Compile answered 88 audited append-only
proposals through `answer_diagnostic`, comprising 85 definitions and three
composition requirements. Each deterministic answer took about six to seven
seconds and published its own generation. Six pair reviews reopened, all
incident to the ratified requirement endpoints.

Preflight explicitly approved proposal IDs and group compatible inserts by
target document. Preserve each proposal's source, placement, relationships,
approval, and result. Compare final document bytes, graph facts, and incident
verdict invalidations with serial answers. Report placement conflicts and new
warnings per proposal or document group before publishing.

The architecture audit found nine rendered views and reviewed 18 heuristic
findings. Thirteen were genuine containment maps and five were mixed or
redundant flows. Surface the existing views alongside new findings and identify
the exact coverage each proposed view would add.

All 13 new native composite views passed graph gates and produced SVG
successfully while omitting all 87 expected children. With one explicit boundary, bracketed child declarations and no
edges, the embedded PlantUML detector chose class rendering. Explicit
component declarations corrected the detection in `a6cb222dc`, integrated
as `5e03d75c9`. During curation, check declared members and labels against
the SVG and report renderer classification when it conflicts with the intended
view. Track the finalization and rendering phases
separately. The 18-goal coverage checkpoint took 145.8 seconds end to end,
including finalization and rerendering.

Show native suite results and per-requirement ledger coverage as separate
measures. The delivery audit counted 44 previously recorded verification rows
and 3,618 requirements. Daily ledger counts should use a named snapshot and
distinguish recorded evidence from current verified coverage.

### Evidence discovery for existing deliverables (2026-11-30)

Published g1718 at `8829eee83` had 829 of 829 sections covered and 22 rendered
views. Of 3,618 requirements, 126 had engine-observed verification and 3,492
were unbound. The 141 entity-level Generate rows overlap that requirement
backlog. A passing native suite establishes the outcome of the suite. Each
requirement still needs a reviewed link between its criterion and the assertion
that checks it.

- Propose candidates linking exact requirement and criterion IDs to
  implementation paths, test paths, and exact test selectors. Group candidates
  by test and entity for review. Show the relevant assertion excerpt and record
  whether it covers the criterion, covers part of it, or supplies no evidence.
- Reuse one execution receipt across matching, independently fenced rows.
  Validate the exact selector, observed result, and current test and input
  fingerprints for each row. Edits to a shared test file can make several rows
  stale. Expose the affected rows so a single rerun can refresh them.
- Report unassessed or unbound evidence, failed runs, and observed
  implementation gaps separately. Show overlapping Generate rows as
  entity-level work so dispatch can start by reviewing existing evidence.

## The dogfood's rate (2026-09-08)

Measured on `docs/` under Claude Code with the pair cap: a `reconcile-section` batch
carries two or three sections and lands in about four minutes; 639 sections need some
five hundred such batches, and each landed section opens pairs faster than a pair
session settles them (2323 open goals at 47 sections covered). Levers, in order: a
section batch packed by section size instead of a flat estimate (a short section costs
little; a batch should hold ten of them); scopes gated like names (a scope the
documents never name as a bounded context is refused, and a case variant of an
existing scope folds into it; the run minted `Benchmark` beside `benchmark` and
`Jazyk` beside `public`); the `pairs-per-entity` limit from the pair volume entry.

## Field report: a doc-first project (2026-11-22)

A Claude Code session compiled an external project of 18 documents, 116 sections,
about 330 requirements, and 50 entities, written docs first. Reported, not yet
reproduced here:

- Judgment volume blocks generation. After extraction the board held 634 mandatory
  goals: 535 `rejudge-pair`, 182 `declare-edges`, 49 `review-entity`, 49
  `derive-criteria`, 31 `diagram-coverage`. Generate goals wait behind every one
  ("compile goal(s) open in the cone"). Rows of one table on a shared entity pair
  with each other (about 40 pairs from one networks table). Candidate levers: the
  `pairs-per-entity` limit from [pair judgment volume](#pair-judgment-volume-2026-09-05),
  a similarity floor on pair candidates instead of a shared entity alone, and sibling
  rows of one table or list left to `review-entity` by default. `settle_pairs` already
  settles a batch in one call; the report does not say whether the session used it.
- Oversized tool replies. `begin_goals` on a pair batch returned 151k characters and
  `goals` 155k, past the client's tool output limit, so the agent could not read its
  own batch contract. Each `reconcile-section` batch also repeated about 8k characters
  of the per-kind contract after the "(same agent contract ... unchanged)" marker.
  Wanted: a size bound with paging on `begin_goals` and `goals`, and the per-kind
  contract sent once per session.
- Tool list flapping. The MCP server disconnected and reconnected several times,
  dropping `write_document`, `release_work`, and `save_document_set` mid-session; the
  agent fell back to plain file writes. Tools unlocked by `edit-documentation` did not
  appear until the client's tool search ran.
- `release_work compile` covered only the sections dirty at its call. Documents
  written afterwards needed a second release, and nothing said so.
- 17 `broken-link` warnings from a README written before its targets stayed open after
  the targets existed. Link findings resolve when the deterministic checks re-run; a
  build that never closes may never re-run them. Unconfirmed.
- Long headings ("Phase 0 ... a go/no-go gate") mint long section and requirement IDs
  (`phase-0-de-risk-spike-1-2-weeks-a-go-no-go-gate`). A slug length bound is a
  candidate.
- Working well: the `upsert_entity` mention-unnamed refusal was clear.

## Field report: a stuck tier-0 goal (2026-11-25)

The same project's orchestrator ran about 15 parallel agents editing docs first, then
one compile from generation 72 to 96 on 0.2.2+203.g3f718b9, store version 7, about
600 sections. Reported, not yet reproduced here:

- A `place-anchors` goal outlived its alignment and blocked the board. At generation 72,
  `g:place-anchors:views.md` aligned with 23 proposals and sat parked. At generation 94 a
  README `reconcile-section` commit deleted 9 of those anchors' requirements ("source
  section gone"), and the `views.md` snapshot moved, so the pending alignment vanished.
  The goal stayed in `local/run.yaml` `parked:` with its frozen `change.proposals`. Then:
  `load alignment:views.md` reported no pending proposals; `place_anchor` on a surviving
  requirement refused `unknown-anchor`; `orphan_anchor` refused with a message listing the
  rejected ID among the batch's proposals; `mark_goal_failed` was accepted, but `done`
  (plain and `checkpoint`) still refused `undecided-proposal` for all 23. Only
  `abandon_goals` released the batch. Being tier 0, the goal held about 620 mandatory
  goals in every document; 40 of 602 sections were covered. Wanted: a commit never
  deletes anchors a pending `place-anchors` goal holds, or derivation drops or
  re-derives a goal whose alignment is gone; `done` accepts a goal marked failed; the
  anchor tier gates its own document only. Workaround found later: `read_open_work`
  showed the goal's expired open work (epoch 1, no mutations), and
  `discard_open_work` on it let the board re-derive fresh goals. Every refusal named
  the batch's proposals and none named that work or that tool, so the escape exists
  but went undiscovered for a whole run; the refusals should point at it.
- Placing the same anchor twice in one batch (to switch `reevaluate`) made `done` refuse
  `commit-skipped` "source not found" until the first placement was unstaged.
- A missing model. `~/.jazyk/config.toml` named a model the endpoint does not serve.
  `jazyk compile` got HTTP 404, logged it as "session stopped: refusal", parked about
  800 goals on the session limit, and advanced the generation. `compile_document_sets`
  over MCP closed the server twice with no error returned, likely the same cause.
  Wanted: a model preflight before the first session that fails fast and names the
  served models, and the tool returning the error instead of exiting. `--agent claude`
  ran cleanly.
- Reply size again: `done` with `beginNext` returned 60k to 110k characters and
  `open_work state=all` 54k of committed history. Wanted: replies under about 20k by
  default, and active work as the default filter.
- Status drift: `graph_status` read generation 72 while `jazyk status` read 70;
  "awaiting release" reasons stayed until the next derivation after `release_work`.
- `jazyk status` listed 31k unclaimed files, Android build output among them; the
  default source glob should honour `.gitignore`.
- `report_diagnostic` edit options refuse an empty `edit.new_text`, so a proposed
  deletion cannot be expressed.
- Doc churn outruns compilation. With many agents editing and compilation released
  rarely, hundreds of sections waited. Asked for: cheap incremental per-document
  reconciliation, independent document batches in parallel, and a short "N sections
  pending in these documents" status agents can cite.
- A compile wrote uncommitted `.jazyk/` changes into the shared main checkout while
  another agent merged and pushed there. The release agent saw hundreds of modified
  and deleted graph files plus about 200 new untracked diagnostic files
  (`stale-provenance`, `unjustified-fact`, `section-too-large`), burying every status
  check; a `git add -A` would have swept up a half-finished compile. Graph commits
  landed on the checked-out main between the
  release's merge and its push, which carried them unseen. The engine runs no `git
  commit` outside tests, so those commits came from the compiling agent. Asked for:
  guidance (in the `compile` skill and the generated project block) to compile in its
  own worktree and land graph state as its own merge, with document edits in separate
  commits from graph state; and fewer diagnostic files per run so status and diffs
  stay readable.
- Asked for: an integrity re-check after an external history rewrite of `.jazyk/`
  files, a configurable PII lint at compile time (the graph mirrors doc text), and bulk
  review of ratification proposals (394 pending `derive-criteria` proposals; group by
  document or ratify a section at once).
- Diagnostics mix kinds: about 74 `unjustified-fact` and `stale-provenance` findings
  that reconciliation clears sit beside findings that need a human. The stale
  `broken-link` findings recurred here.
- Working well: agents kept to docs-first scope and said "not reconciled" instead of
  faking it; skill-gated tools; a real contradiction found between two documents and
  confirmed against the shipped APK; gated anchor tools with named rules; atomic
  commits with overwrite notices; `jazyk explain <goal>` for diagnosing a block.

## Field report: a docs and code change (2026-11-25)

A coding agent on the same project wrote four documents first, committed them, then
implemented the code. Reported:

- Docs first settled questions the agent would have left vague (a button's wording,
  when a client may close, why a part cannot resume after a restart). The cost was
  another docs pass for each requirement added mid-task.
- The agent skipped every workflow skill (no `read_jazyk_skill`, `compile`, `bind`, or
  `verify`), for three reasons: the user was blocked, a docs edit does not authorize
  compilation, and the cost of each workflow was unknown. The graph stayed behind the docs and code,
  reported only as "pending reconciliation".
- The project guidance is long and abstract for a plain docs-then-code task. It does
  not say whether an authorized code change obliges compilation, whether `bind` works
  without a compiled graph, or whether `verify` needs one.
- Asked for: a model-free command listing sections changed since the last compile and
  requirements lacking code or test evidence (`jazyk status` may already cover part
  of this; check what it prints); a one-line cost note per workflow skill in
  `list_jazyk_skills`; a short minimal path for a docs and code change at the top of
  the generated project guidance.
- A second agent (map layers and exact-address geocoding) reported the same: docs first
  settled privacy wording, a cache key, and off behaviour, and surfaced three
  contradicting sentences elsewhere; it skipped every skill and tool for the same
  reasons, plus a task brief that never mentioned Jazyk. New asks: find the section
  that owns a feature by name (its brief named the wrong document); say whether a
  docs edit must be compiled in the same task or can wait for a separate pass; say
  whether code and tests cite requirement IDs; flag sentences elsewhere that a new
  section contradicts, cheaply and before a full compile. The MCP `search` tool may
  cover the first; check whether it returns sections for a feature name.
- A third agent, working in a git worktree, found the MCP server bound to the main
  checkout (`project_context` showed another base commit and 206 local changes), so
  the graph and guarded file tools could not reach its own tree; it used plain file
  tools and left reconciliation pending. Asked for: a worktree-aware project root, or
  `project_context` stating plainly which path the server serves; and a read-only
  "requirements affected by this diff" so an agent can report sync precisely without
  compiling. It found the docs-first and safety rules clear despite the length.
- A fourth agent (profile routing and a full-resolution viewer) also used no skill or
  tool, for the same reasons. New points: it could not tell whether a small behaviour
  addition to an existing section is a behaviour change or a repair, or whether pending
  reconciliation is a blocker or a note to report; the generated project block repeats
  the MCP server instructions almost verbatim. Asked for: a way to link code to a doc
  section without a full compile, and a short table of fix, doc tweak, and new
  behaviour with the tools each needs.
- A fifth agent (a docs-first change across three documents plus Kotlin and Go code)
  read only the `change-code` skill. The skill lists about 28 tools but says nothing
  for an agent editing with ordinary file tools in a git worktree: whether skipping
  `begin_generation` and `record_generation` is acceptable or leaves the graph
  inconsistent. Asked for one line there: after external edits, report pending
  reconciliation; the next compile picks it up. It also noted the duplicated project
  block and MCP instructions.
- A sixth agent, in a fresh git worktree, saw `jazyk status` report generation 0, 58
  open and 1321 blocked goals, and could not tell whether that was the worktree's own
  state (local counters and `local/` do not travel with git) or the project's, nor
  whether to reconcile there. Asked for: a status line saying the store is a fresh
  worktree copy and where the live graph is; the two or three tools a plain docs and
  code task needs, named so a client with deferred tools finds them in one search.
- Across the six agents: almost none ran a workflow skill (one read `change-code`
  only), and the asks converge on a short task-type recipe at the top of the
  generated project block (deduplicated against the MCP server instructions, which
  every subagent pays for twice), a cost note per workflow (is compile a paid session
  that needs approval, or included in an authorized docs edit), an external-edit note
  in `change-code`, worktree-aware status, and one model-free view mapping a docs diff
  to affected requirements and evidence.

## Sidecar compilation (2026-12-22)

Compilation moved off the path of feature work ([plan](../plans/sidecar-compilation.md)).
The field reports above asked for these, and they exist now:

- What a diff affects, without a model: [`jazyk trace`](./compiler/trace.md#trace-tool) and
  [`jazyk sync`](./compiler/trace.md#sync). They read the checkout they run in, and
  `change.root` names the one an MCP server serves.
- A link from code to a section without a compile: `jazyk sync --link`.
- The section that owns a feature: [`jazyk trace --query`](./compiler/trace.md#topics).
- A short recipe with ready tool calls in the project block. An agent that edited documents
  [compiles its own change](./compiler/trace.md#compiling-the-change) as the last step, with no
  approval and no other model.
- What a workflow costs, per skill in `list_jazyk_skills`.
- `jazyk status` in a fresh worktree: `holds a graph, no build here yet`.
- Judgment and pairs hold neither generation nor `converged`. A parked goal holds the goals
  of its own documents only.
- One page, one section, or one change of a backlog, compiled alone:
  [`select`](./frontends/mcp.md#a-part-of-the-documents). Its commit
  [takes in those sections](./compiler/graph.md#the-sections-a-commit-takes-in) and leaves the
  others as they are, and `goals` says how many sections wait elsewhere.
- A goal marked failed lets its batch commit. A placement whose text is gone needs no
  decision, and a later placement of the batch replaces the earlier one.
- Replies with a bound: `goals` says what it leaves out, a small batch opens lightly, and
  `done` says the state alone.
- A commit that can be reviewed: `done` names what it wrote
  [beside the edits](./frontends/mcp.md#what-a-commit-writes) of its batch, and a question or
  a triage writes one file.
- How the commits of documents and of the graph stay apart, in the `compile` skill.
- Many ratifications at once: [`jazyk ratify`](./frontends/cli.md#jazyk-ratify).

Left open, from the [live rounds](../plans/sidecar-compilation.md#live-rounds):

- [ ] A build with models on `f2` under the new order of work, measured against the last one.
  One on `f1`, with its sessions on an ACP agent,
  [converged](../plans/sidecar-compilation.md#results).
- [ ] A short extraction method for the sessions of a build. Only a
  [small batch](./frontends/mcp.md#a-small-batch) of a conversation has one. The skill is 25k
  characters, and the contract holds parts that no batch of sections needs (the ledger,
  tasks, assets). Shorten either only against the [benchmark](./benchmark/benchmark.md).
- [ ] The JSON of a batch that is not small repeats what its instructions say. The diff of a
  section is there as added lines, as added sentences, and marked in its text.
- [ ] A batch that is not small holds three sections at most, for the rounds of a build's
  session. An agent over MCP that compiles a whole project has no such limit.
- [ ] `stage` for the sessions of a build. Their toolset is what the benchmark measures.
- [ ] A cheap look for contradictions between documents within a small compile.
- [ ] Served file tools cannot delete or move a file.
- [ ] Replies of MCP name the set in their IDs also when the project has one, and the loop tools
  leave it out there. Both are accepted. Drop it once the editor and the hosted service no longer
  count on it.
- [ ] Text left out by a commit that also touched code shows only where a link stands on it.
- [ ] The project block and the MCP instructions say the same, so a client that reads both
  pays twice.
- [ ] A topic is looked up in documents, requirements, and component names. Code is not
  searched.
- [ ] A document that code embeds, e.g. a prompt, shows no source file that embeds it.
- [ ] An editor that shows the new fields (links, follow-ups, answers, backlog). The page
  builds the descriptor of a [tab](./frontends/wasm.md#links-and-follow-ups) itself, and
  announces [`links`](./frontends/gui.md#backends-and-capabilities) there once it shows them.
- [ ] From the report about a stuck goal: a model preflight before a build, refusals that
  name `discard_open_work`, an integrity check after a history rewrite of `.jazyk/`, and a
  lint for personal data.

## Field report: a large project at work (2027-01-01)

Coding agents of a doc-first project with 949 sections and 13,167 requirements used Jazyk
for five weeks. Most wrote features, and one line of sessions compiled the documents. The
review read 17,540 tool calls and 158 reports of `report_feedback`.

What held up:

- Agents without an MCP server ran `jazyk trace` before a change and `jazyk sync` after it.
  They committed the links together with the code.
- Follow-ups led to repairs. One said that new text stood in a section about something else.
  Within minutes the text had a section of its own, linked to its code and its test.
- The compile read every section, left no failed goal, and converged.

What got in the way, and is repaired:

- Waiting. Jazyk's own tools took 21 of 24 agent hours. On a copy, opening a batch went from
  86 seconds to 8, a staged write from 3 seconds to under 0.1, and `done` from 314 seconds
  to 14.
- [Pairs](./compiler/reconciler.md#pairs). Two shared words were enough for a comparison. The
  project went from 56,463 candidates to 19,791. This one went from 13,272 to 1,488, and
  still finds 98 of its 124 merges.
- Gates that refused good work, for about 200 rounds: a changed line that a statement covers,
  a long justification, a statement deleted in the same batch, and an entity named in the
  heading.
- Sessions of a build that lost their batch, e.g. after two minutes, after a checkpoint, or
  for a batch of another session ([`--only`](./frontends/mcp.md#mcp-into-acp-sessions)).
- A comparison with a remote branch that was thousands of commits behind.
- An update of `AGENTS.md` in every linked worktree, which agents took back more than two
  hundred times ([agent context](./frontends/agent-context.md)).
- Warnings about paths that exist, because a document names them from another folder or Git
  ignores them ([stated paths](./compiler/trace.md#stated-paths)).
- No way to compile a change without an MCP server:
  [`jazyk call`](./frontends/cli.md#jazyk-call). Four agents had started `jazyk mcp` from scripts
  of their own, and two of them gave up before their first write.
- Correct work that was thrown away. The other two had written down their sentences, and the
  commit also took in what others had changed on the same long page: about a thousand lines of
  its record, and 21 deleted requirements. Both agents took these for somebody else's files. A
  commit now takes in [the sections it is about](./compiler/graph.md#the-sections-a-commit-takes-in).
- Replies that grow with a project. `get_entity` answered with every requirement of an
  entity, up to 1.36 million characters, and agents searched the reply in a file. It answers
  [in pages](./compiler/tools.md#read-tools) now.

Left open:

- [ ] A build of a [selection](./compiler/compilation.md#selected-builds) still takes in every
  changed document when it starts. Its commits hold the text of others, which nobody has read.
- [ ] A [dual write](./compiler/graph.md#mutations) takes in the whole document that it edits.
- [ ] Two branches that each add a section to one page leave two sections with one `order` after
  a merge. The lines that Jazyk names in that page are off until its text changes again.
- [ ] The opening of a compile serving stands just under its inline limit. A longer contract
  or skill turns the skills into pointers, which costs a round. A new hint there has to take
  the place of another one.
- [ ] One of three candidate pairs of that project is loose, and so optional. Measure with a
  model what these pairs find before they go.
- [ ] Nothing says how much room abandoned work takes. Four batches of earlier versions held
  1.4 GB, because their records repeat the whole store.

### Builds of that project (2027-01-01)

Then `jazyk compile` read its changed sections, with each session on Claude Code. No session
failed. What slowed the builds down, and is repaired:

- Pauses. More than half of each session was Jazyk's own time, because the build and its session
  derived the same large board again and again. The build now renders the prompt from the
  [board it holds](./compiler/sessions.md#the-prompt), and the session derives
  [what it was given](./frontends/mcp.md#mcp-into-acp-sessions). On a copy, 75 seconds per
  session went to 13.
- Files that leave nothing to decide. Four of five open sections were small templates with one
  possible mark each. The harness [sets it](./compiler/goals/reconcile-section.md#inputs-that-leave-nothing-to-decide).
- A session for every few sentences. [Small batches](./compiler/reconciler.md#small-batches) of
  different documents share one.
- Sessions that start like a coding agent. Claude Code loaded tools and instructions that no
  batch needs, searched for the tools it does need, and opened a batch that was its own. A
  [lean session](./frontends/acp.md#lean-claude-sessions) finds
  [its batch open](./frontends/mcp.md#the-open-batch-of-a-build). On the same three sections, a
  session went from 8 requests to 4, and its tokens to about a third of their price.
- A build that nobody could follow. Every call of a Claude session stood as `{}` in the trace,
  `jazyk status` said 0 tokens, and a fresh checkout of a compiled project looked like a start
  from nothing. The output names the agent, what the graph holds already, what each call
  writes, [what each session used](./frontends/acp.md#what-a-session-used), and what the
  sessions said about jazyk.
- A build that reached its session limit said `incomplete`, like one that could not go on. It has
  [an exit code of its own](./frontends/cli.md#jazyk-compile). `--no-backlog` ends a build when
  every section is read, and the verdict says when only the backlog is left.
- Updates that change nothing looked like changes in the [journal](./compiler/graph.md#journal).
- A second model that judged every graph write. Codex with its automatic reviewer takes a tool
  without hints for a destructive one. The tools [say what they do](./frontends/mcp.md#tool-hints),
  and a session on the same three sections went from 106 seconds to 60.

Left open:

- [ ] Each session sends its contract and skills in the prompt, about 31,000 characters that are
  the same for every batch of a kind. Claude Code shares only the system prompt between
  sessions, so each session pays for this part again.

## Evidence audit (2026-09-25)

Every model-executed kind's contract was read against its gate: each duty the hints make
concrete is now a verdict the evidence names, checked against the staged work
([goal tools](./compiler/tools.md#goal-tools)). Left open:

- `curate-view` asks for the same decision on the twin view (the use-case and sequence
  views sharing a title); nothing checks it, because a default twin derives its members
  and the rule for when a curated twin must mirror is not stated.
- `done` re-runs each resolution's gate but not its evidence checks, so work staged
  after a mark (an `update_view` that re-adds a node claimed excluded) is not re-read
  against the verdicts.
- Advisory, judgment only: `derive-criteria`'s observer rule (a criterion uses the
  product, never inspects a contract or a specification: a lexical refusal would hit a
  sales contract or a slide deck's page), `review-entity`'s same-document duplicate
  delete (the pair's own `rejudge-pair` goal carries it), `reconcile-section`'s
  extraction duties (attributes, transitions, the page subject), and the placement and
  split judgments of `curate-view`, `split-view`, and `abstract-entity`.

## Stability review (2026-10-09)

A code review of every module for crashes, corruption, hangs, and lost updates, each
finding verified in code before a change. What landed, all docs-first with tests:

- The disk boundary. Every store, ledger, and drafts write lands through a sibling
  temporary file renamed into place; a file that exists but does not parse makes its
  owner read-only instead of reading as empty; a writer re-reads the generation under
  an OS advisory lock and refuses `store-moved`
  ([writes and unreadable files](./compiler/graph.md#writes-and-unreadable-files),
  [concurrency](./compiler/graph.md#concurrency)). The stored hash is pinned to
  SipHash-1-3 ([section](./compiler/model/section.md)).
- Bounds. Every shell command runs under the command timeout and reads exit `124`
  ([runners](./consumers/gen.md#a-test-that-could-not-run-says-nothing)); the ACP
  handshake, session calls, and the embedded agent's MCP calls wait at most the idle
  timeout; `read_text_file` is capped; a goal resolved and re-opened with the same
  change twice parks ([parked and failed](./compiler/reconciler.md#parked-and-failed)).
- Input. An unreadable document keeps its stored tree; repeated heading slugs take
  numeric suffixes; headings follow CommonMark spacing
  ([parsing](./compiler/parsing.md)).
- Cost. Derived indices are built once per derivation
  ([derived data](./compiler/graph.md#derived-data)); journal reads are bounded and the
  pair scorer's inputs are computed once per pass ([journal](./compiler/graph.md#journal),
  [pairs](./compiler/reconciler.md#pairs)); the local API keeps disk work off the async
  runtime, coalesces board derivations, and bounds the jobs it holds
  ([jobs](./frontends/gui.md#jobs)).
- Panic boundaries around GUI jobs, embedded agent turns, and proxy commands.

Left open, each an owner decision or a measurement:

- The validation ladder under NOW has run only on `f1` since the landing; the dogfood
  row of `bootstrap/VALIDATION.md` still reads "no result". Every change above is
  verified by unit tests and synthetic stores, not by a converging build of the
  dogfood.
- Pair judgment volume ([pair judgment volume](#pair-judgment-volume-2026-09-05)): the
  derivation is cheap now, the sessions are not; the degree cap and locality batching
  want measuring on `example-saas`.
- The fixed cost of a round ([NEXT](#next)): measure cached input through LocalRouter
  before cutting any payload.
