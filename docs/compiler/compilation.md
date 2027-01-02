# Compilation

A project opens all [document sets](./document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

A build brings the [graph](./model.md) in line with the documents and the rest of the
system in line with the graph: docs, graph, diagrams, deliverable, and tests as one fixed
point. The [reconciler](./reconciler.md) computes what is stale and orders the work;
this file describes what a build does with it, from dirty set to verdict. The
[control plane](./control-plane.md) decides whether anyone may act on the work at all.

The compiler runs builds that reconcile a document set and bring its graph, diagrams, deliverables and tests into agreement.

## A build

```
parse all documents → align section trees against sources/ → compute the work (change records, in memory)
  → derive the board: "compile: N goals (k reconcile-section, ...), b blocked"
  → sessions, one batch each, earliest ready tier first, newest evidence first:
      tier 0  place-anchors        (a document's alignment proposals)
      tier 1  reconcile-section    (link levels, roots first)
      tier 2  rejudge-pair, review-entity, retrace, conform-instance
      tier 3  diagram-coverage (review and author diagrams)
      tier 4  derive-criteria, bind, generate, verify   (once generation is released)
    every commit recomputes derived data and decisions, re-derives the board
    GC bursts fire as cones quiet: declare-edges, dedupe-candidates, curate-view,
      split-view, abstract-entity
  → checks (deterministic)
  → render every view to diagrams, docsgen
  → verdict: converged with counts, or incomplete with the open work
```

The first build and every rebuild run the same lifecycle. The first build starts from an
empty graph, so every section is dirty. A rebuild with no changes derives zero goals and
makes zero LLM calls.

- Parse and align. [Parsing](./parsing.md) produces section trees;
  [alignment](./alignment.md) applies what is certain mechanically and proposes the rest.
  The [dirty set](./reconciler.md#dirty-set) is computed as change records in memory
  ([what needs building](./graph.md#what-needs-building)); nothing about it is
  written.
- Derive the board. The terminal prints the summary first
  ([`jazyk compile`](../frontends/cli.md#jazyk-compile)). E.g.:
  `compile: 27 goals (12 reconcile-section, 9 rejudge-pair, 6 retrace), 3 blocked`.
- Sessions. The [scheduler](./reconciler.md#scheduling) takes the earliest ready tier,
  groups goals by locality, fills one batch under the context budget, and runs one
  [session](./sessions.md) for it. The session sees exactly the batch's goals, the
  loaded graph for their locality, and one summary line for the rest. Write tools stage
  mutations; `done` runs the batch gates; the changeset commits atomically
  ([changesets](./graph.md#changesets)).
- Commit. Derived data recomputes (relationships, state machines, query membership), a
  resolved goal's decision lands in `graph/decisions/` when its kind has one, the
  journal entry records resolved goals with their justifications and
  opened goals with their causes ([journal](./graph.md#journal)), the deterministic sweep
  runs ([garbage collection](./graph.md#garbage-collection)), and every view whose
  `.puml` changed renders again ([diagrams](./diagrams.md#rendering)). The board
  re-derives; the live trace and the [GUI board](../frontends/gui.md#board) show counts
  ticking down. A goal the board re-derives with the same `change` it was just resolved
  under is a cycle (the commit left the finding behind it true); the second cycle in one
  build parks the goal ([parked and failed](./reconciler.md#parked-and-failed)), so one
  goal never spends the build cap.
- Text saved while the build runs. In `manual` mode the build leaves it to the next one,
  because [nobody asked for it](./control-plane.md#compiling-needs-no-approval) yet, and names the
  documents. A document can be half written at that moment. The sections of the
  document that did not change are still read. When the new text leaves
  [anchors to place](./goals/place-anchors.md), the whole document waits for the next build,
  because its sections are read once the anchors have a place. In `auto` mode the running build
  takes it in.
- The tail. When no goal is ready or a budget is spent, the [checks](#checks) run, the
  [requirements documents](../consumers/docsgen.md) regenerate, and the
  [verdict](#convergence) lands in `local/build.yaml`. The tail needs no model.

A user stop retains completed commits and drops the active session. It saves the
incomplete verdict and spend, then ends its run. It runs no further
checks, rendering, or docsgen. The build's progress (what it parked and why) stays in
its run file until the next build resumes or replaces it
([a build's progress](./graph.md#a-builds-progress)). The next Build reads current
saved documents, derives the board, and runs the ordinary lifecycle. Stop is not a
failed session and creates no cancellation diagnostic.

Sessions run concurrently, up to the executor's `max_sessions`, and builds run beside
each other and beside agents; commits are the only synchronization
([concurrent work](./control-plane.md#concurrent-work)).

## Selected builds

A build can carry a selection: the part of one document set it runs. A selection is a
list of items, each a project-relative path that can name a part of its document:

- A document path selects every section of the document.
- A folder path selects every document of the set under it, at path boundaries.
- A document path with `lines` (`[first, last]`, one-based, inclusive) selects the
  sections whose lines overlap the range. A heading section covers its heading line up
  to the next heading. A range inside a fenced block selects the section that holds
  the block. Selecting part of a section selects the whole section: the section is the
  unit a session reconciles.
- A document path with `section`, a section reference, selects that section and every
  section under it. With `alone: true` it leaves out the ones under it. With `only`, a list of
  sentences, it asks for [a part of the section](./goals/reconcile-section.md#a-part-of-a-section)
  when that is long and nobody has read it.

E.g.:

```json
[{"path": "docs/orders.md"}, {"path": "docs/billing.md", "lines": [12, 40]},
 {"path": "docs/billing.md", "section": "/billing/refunds"}, {"path": "docs/api"}]
```

The command line and an agent write an item as text: `docs/orders.md`,
`docs/billing.md:12-40`, `docs/billing.md#/billing/refunds`. The word `change` stands for the
sections of the set that [the change](./trace.md#what-changed) touched. Of the
[text committed before it](./trace.md#waiting-text) it takes only what a link that the change
recorded or confirmed stands on. The sections under them stay outside unless the change
touched them too, so a new sentence under the title of a document does not select the whole
document. A PlantUML block that the change added or edited is a section of its own and comes
with the one that holds it. In a conversation it asks for the sentences of the change alone
where a long section is unread. A build reads the section. A document or a folder with that name
comes first. A change that touched no section of the set selects nothing.

The whole set still parses and aligns, and the dirty set lands for every document
([dirty set](./reconciler.md#dirty-set)). Only goal execution narrows. A goal is in the
selection when its target lies in the selected sections or on a node anchored there:

- `place-anchors` on a document with a selected section, or with a proposal for a fact that
  stands in one. The sentence of such a fact went to another document, and the section cannot
  be read before somebody says where the fact belongs.
- `reconcile-section` on a selected section.
- A goal on a node anchored in a selected section: a requirement whose `source` points
  into one, an entity with a mention in one, a criterion of such a requirement, and a
  node derived (`from`) from any of these. A pair target is in the selection when
  either member is. This covers `rejudge-pair`, `review-entity`, `retrace`,
  `conform-instance`, `derive-criteria`, the GC kinds, and the ledger kinds.
- Nothing else. A `scope:<scope>` target, a view, and a diagnostic stay outside.

Membership is computed again at every board derivation, so the requirements and
entities a session creates in a selected section join the selection, and the goals
they open run in the same build. [Readiness](./reconciler.md#selection) is computed
over the selected goals alone. Goals outside the selection keep their state and stay on
the board with the readiness `outside the selection`. They count in the verdict as
usual, so a selected build that empties its selection reports `incomplete` while other
work stays open. Its report carries `selection` with the items and the counts of
selected goals resolved and remaining.

A selection takes effect in [`jazyk compile --select`](../frontends/cli.md#jazyk-compile),
in the [goal loop of a conversation](../frontends/mcp.md#a-part-of-the-documents),
in compile and workflow jobs ([selected builds](../frontends/gui.md#selected-builds)), and
in the selected board the editor reads before it runs one.

A build may contain a build selection that identifies the part of one document set whose goals the build runs.

## Compile and garbage collection

Goals come in two classes, and a build interleaves them in bursts.

- Compile goals bring the graph in line with the documents: dirty sections, changed
  statements needing re-judgment, dangling references, instance conformance, stale
  ledger rows. They are mandatory.
- Garbage collection (GC) goals restructure and tidy: decoupling, splitting, combining.
  An entity over its requirement cap, a level over its fan-out
  ([fan-out](./reconciler.md#fan-out)), a view over its member cap, lookalike
  duplicates, missing edges, view curation. They are optional until a hard threshold
  makes them mandatory ([escalation](./reconciler.md#escalation)).

GC also names the store's deterministic sweep at commit (orphaned facts deleted,
tombstone redirects left, stranded diagnostics settled): the sweep is the mechanical
half, the GC goals the judgment half ([garbage collection](./graph.md#garbage-collection)).

[GC gating](./reconciler.md#gc-gating) ties the classes together. A GC goal becomes
ready when the open or parked compile work that blocks its cone has settled. Cones
become ready independently. The scheduler runs ready GC goals in their cone, often in the session that just finished the cone
([bubbling](./reconciler.md#bubbling)). The trace prints one line per burst. E.g.:

```
gc burst: abstract-entity ent:order (54 > 50)
```

A GC session sees the cone's final counts, so an entity that doubled its requirements
this build is abstracted once, holistically. GC mutations can reopen compile goals: a
split entity changes the facts of the new parents and children, so their reviews lapse,
and the statements it moved meet new neighbors without a pair decision, so the next
derivation finds compile work in that cone and the loop returns to it. [Flip detection](./reconciler.md#flip-detection) and the budgets
bound the alternation; compile outranks GC when the build budget is tight.

## Edit paths

Every human edit enters as one of four paths, and all four end the same way: the next
derivation computes the work the edit left, goals derive, sessions run, fixed point
restored. Every path
journals its own generation, so the root of every ripple is itself a generation
([journal](./graph.md#journal)).

- Edit prose. Parse, align, dirty sections, `reconcile-section`, cascade. The journal
  entry is `edit`.
- Edit a quote-provenanced fact through a diagram, the GUI inspector, or chat. The
  fact's provenance names the sentence, so the edit is a dual write
  ([dual-write tools](../frontends/acp.md#dual-write-tools): `revise_requirement`,
  `add_requirement`, `retract_requirement`, `edit_fact`). The model proposes the
  sentence rewrite, the human accepts it, and the prose replacement commits with the
  graph mutation in one changeset (journal entry `dual-write`). Changing a
  class-diagram arrow's cardinality rewrites the sentence behind the requirement that
  declared it. A prose replacement re-anchors overlapping criterion quotes in the
  same section in the same changeset. Criterion IDs and acceptance conditions stay
  in place. The commit absorbs the new section hashes, so the edit does not dirty the
  document it just changed. A human edit is the review: the person just read the
  sentence, and the mention it adds to each entity it names is the quote they
  confirmed, so a `dual-write` commit writes each touched entity's review decision with
  its new fact hash and opens no `review-entity`; an answer whose chosen option carries a suggested edit lands the
  same way (journal entry `answer` with the prose edit). An accepted
  [suggestion](./model/diagnostic.md#suggestions) without `facts` is an edit of the
  prose alone. A revised statement still
  owes its judgment against other
  requirements: its pair decisions no longer match its statement, so `rejudge-pair`
  derives per neighbor ([pairs](./reconciler.md#pairs)). A deletion leaves dangling
  references as usual, and `retrace` derives on them. When no proposed rewrite is accepted, the edit falls
  through to the decree path: the compiler never rewrites a source document without an
  accepted proposal.
- Edit a derived fact, or add a fact with no prose behind it: a decree. The changeset
  lands graph-only with `decree` provenance (journal entry `decree`). Downstream goals
  derive normally. Upward, the decreed fact is a `provenance-pending` finding, and a
  [`ratify`](./goals/ratify.md) goal derives, blocked on a human: docsgen renders the
  sentence the docs should gain as a `ratification-pending` diagnostic whose prompt's
  `edit` option inserts it
  ([ratification proposals](./model/diagnostic.md#ratification-proposals)). Accepting
  the proposal is one changeset (journal entry `ratify`): the sentence lands in the
  document, the fact's provenance flips to `quote` on that sentence, the diagnostic
  resolves, and the `ratify` goal is gone. The commit absorbs the new section hashes
  like a dual write, so the inserted sentence dirties no section and no
  `reconcile-section` follows it: the flip is the ratify changeset's own work, never a
  later session's. An accepted proposal is a human edit too: the accepting `ratify`
  commit writes the touched entities' review decisions, so the mention the landed
  sentence adds opens no `review-entity`; a sentence the person reworded no longer
  matches its pair decisions, and `rejudge-pair` derives per neighbor. Retracting
  deletes the decree and writes no review: the facts that remain were not what the
  person read, so `review-entity` derives. The compiler never overwrites a
  decree; it files diagnostics against it. Derived facts a GC session creates
  (`abstract-entity`'s new parents) take the same path.
- Edit the deliverable or tests. Ledger statuses flip (`stale-code`, `stale-test`;
  [status is derived](../consumers/gen.md#status-is-derived-never-stored)) and
  `verify` goals derive. The rerun's verdict decides what follows: an `unimplemented`
  outcome (a `fail` on a row with no implementing files) derives `generate`; a `fail`
  on a row with implementing files is a `failing` row, a finding, never a goal; a gone
  artifact derives `bind` ([the cascade](../consumers/gen.md#the-cascade)). The
  [unclaimed report](../consumers/bind.md#the-unclaimed-report) feeds decompile drafts.

Deletion runs the same paths in reverse. A removed section leaves its anchors homeless:
`place-anchors` and `reconcile-section` decide what the facts anchored there become
(re-recorded elsewhere, revised, or deleted). The sweep at commit deletes what is left
without provenance and leaves tombstone redirects; the live nodes that referenced the
dead ones are `node-deleted` and `view-member-gone` findings at the next derivation, and
they derive [`retrace`](./goals/retrace.md) goals on the views, instances, and derived facts that
depended on them. Derived data (relationships, state machines, query membership) simply
recomputes.

Anything the deliverable needs that the documents do not state is an ambiguity.
Generation does not stall on one: it chooses with best judgment, records the choice as an
`invented-choice` diagnostic graded by the scope of the invention (error, warning,
suppressible info; [invented choices](../consumers/gen.md#invented-choices)), and the
unattached remainder of the deliverable measures the debt
([the unattached remainder](../consumers/gen.md#the-unattached-remainder)).
Ratification is how the debt is repaid: every derived and decreed fact carries a
proposal for the sentence the docs should gain, and the graph converges toward fully
quoted.

## Checks

The checks are deterministic lint over the whole graph. They run at the end of every
build and on [`jazyk check`](../frontends/cli.md#jazyk-check), file their findings as
sticky diagnostics ([rules catalog](./model/diagnostic.md#rules-catalog)), and never
re-ask a question a person already answered. Sessions never see them: an empty file has
no section to schedule, and a link only feeds levels, so both are invisible to the model.
Every check run journals a `checks` entry under its own generation.

A commit that [takes in a part](./graph.md#the-sections-a-commit-takes-in) runs them too. It
files and settles only the findings about what it wrote: about a node it changed, about a
section it took in, or about a document that has no other change left. The others wait for the
run at the end of the work.

- Coverage: `suspicious-non-normative` for a `non-normative` section whose text
  still looks normative ([coverage](#coverage)). Unprocessed sections are pending
  compiler work, not document diagnostics.
- `stale-provenance`: an anchor no session addressed, a quote that fails to locate.
- `failing-binding`: a ledger row whose implementing files exist and whose tests fail,
  the deliverable contradicting the statement, or whose criterion tests stay red after
  a generation over the current facts ([what the verdict means](../consumers/bind.md#what-the-verdict-means)).
- Criteria: `criterion-missing` for a requirement that has no
  [criterion](./model/criterion.md) while its binding waits for one: the set has a
  nonempty `source`, the generate [release](./control-plane.md#the-generate-release)
  covers it, and no [link settles it](./trace.md#what-a-link-settles). Before the release
  the waiting `derive-criteria` goal says the same, and a set without `source` binds
  nothing. A finding for every requirement once added 51 files to a compile of twelve
  sections. One that is on file stays while the requirement has no criterion, also when
  the release is over. Two agents once read that it no longer holds, although nobody had
  written a criterion, and the next release would have filed it again.
  `criterion-restates` for a
  criterion whose normalized text equals its requirement's statement;
  `criteria-conflict` (`warning`) for two criteria about one entity whose `given` and
  `when` are the same and whose `then` differ: the same situation observed two ways is
  a contradiction written into the evidence, most often a stated example that disagrees
  with its rule ([criteria skill](./skills/criteria.md)). The check reads the split
  fields only, never the free-text statement. None of these holds the verdict: criteria
  serve the ledger work and are written with it
  ([`derive-criteria`](./goals/derive-criteria.md#created-when)).
- `unused-entity`: an entity with no requirements and no children: a grouping that
  holds children is used as their container, so an area a front door names and never
  states a rule about draws no warning. `unreachable-entity`: an entity not
  reachable from the declared [roots](./project-settings.md#roots) over relationships,
  shared requirements, and containment (a child through its `parent` and back), so a
  level under a grouping is as reachable as the grouping. It opens only once every section of
  the set is read, because an unread one can hold the tie. One that stands stays until the
  entity is reachable.
- `unstable-extraction`: a natural key deleted and recreated across recent builds
  ([flip detection](./reconciler.md#flip-detection)).
- `duplicate-requirement`, the mechanical part: near-identical statements on one
  entity, both quote-anchored. Near-identical means the words of three or more
  characters of the two [normalized statements](./graph.md#mutations) overlap by at
  least 80% of their union, so `1.5` and `2.5` stay distinct words. Any shared source quote is a
  warning. Repeated normalized statements at other locations produce an info.
  Near-identical statements across documents also produce an info. Both signals
  request consolidation into one requirement with the union of its sources.
  Rephrased duplicates are [`rejudge-pair`](./goals/rejudge-pair.md)'s judgment, and a
  pair a session already judged is left to it: when an open `contradiction` or
  `duplicate-requirement` diagnostic names both statements, the check files nothing,
  since a one-subject twin beside the session's two-subject finding is the same
  finding twice.
- Input readability, over the files the docs glob matches: `parse-error` for an
  unreadable input or failed format projection. Unknown formats compile as blobs.
  Earlier `unsupported-format` findings resolve on the next check.
- Document quality, prose problems a human can fix, surfaced where the human writes
  ([LSP](../frontends/lsp.md) shows them inline): `section-too-large` (a body over 6000
  chars), `doc-too-large` (over 40 sections), `empty-file` (a matched file with no
  content), `broken-link` (a relative link to a missing document in a supported format).
  Link checks read current matched documents through the filesystem
  abstraction, including documents never compiled. A document's entry in `sources/` does
  not make a deleted file exist. Each missing source-target pair has one sticky
  warning. Its message names the source location and target and asks the author to
  create the target or fix the link. Repeated links share the warning. A check
  resolves it once the target exists or the link disappears. Source reads and LSP
  also expose current link findings without a build or model call, using the same
  [parser and target resolution](./parsing.md#references).
  The thresholds are [registry constants](./graph.md#limits). The docs absorb detail by
  dividing, not bloating: these two size diagnostics tell the human where to split, and
  incoming links keep the parts bound to the whole.
- `pinned-fact-drift`, when the [ledger](../consumers/gen.md#the-ledger) exists: a
  code-span literal in a requirement's statement that looks pinned (a path, an
  identifier, a value: it carries a digit, dot, slash, dash, colon, or underscore) and
  appears in none of the requirement's bound files. The docs say `us-east-1` and the
  code never mentions it: one of them is wrong, and no model is needed to notice. The
  diagnostic carries a [prompt](./model/diagnostic.md#prompts) (the docs are right and
  the code must change, or the value is stale here, or a freeform reply), and a human
  answer sticks.
- Justification closure: `unjustified-fact` for a fact or rendered element whose
  provenance walk does not end in a verbatim quote in a live section, or in `derived`
  or `decree` provenance with live upstream nodes and an open ratification proposal
  ([provenance](./model.md#provenance)).
- Containment consistency: `containment-mismatch` when the part of a `composition` edge
  has a `parent` in a different containment branch from the whole. The part may have no
  parent. Otherwise, its parent and the whole must be the same entity or one must
  contain the other ([containment](./model/entity.md#containment)).
- `level-shape` checks hard fan-out and derived groupings with fewer than two
  children. It never checks for a diagram. Missing diagram coverage becomes
  review work, not a structural consistency error.
- Conformance, the mechanical part: `nonconformant-instance` when an instance carries an
  attribute name its type does not declare. Value and link conformance is
  [`conform-instance`](./goals/conform-instance.md)'s judgment.
- State machine checks, wherever transitions exist: `unreachable-state`,
  `dead-end-state`, `nondeterministic-transition`, `unhandled-event`
  ([state machine](./model/state-machine.md#checks)).
- Provider check, wherever «interface»-like entities exist: `provider-missing` for an
  «interface» some entity depends on with no `realization` toward it,
  `provider-ambiguous` for one with more than one.
- Cross-class flip detection: `unstable-derivation`, parking the oscillating pair
  ([flip detection](./reconciler.md#flip-detection)).
- `unratified`: a [decompiled](../consumers/decompile.md#ratification) draft no human
  has edited since the draft landed (`info`). An edit to the document clears it.

The checks also settle stranded diagnostics: every open judged diagnostic whose subjects
are all missing from the graph is resolved and journaled (`settle-diagnostics`), so a
store deleted into a stranded state heals at the next build or board poll instead of
staying wedged. [The sweep](./graph.md#the-sweep) also resolves legacy
`uncovered-section` markers, including those for sections still awaiting processing.
Unfinished work files no diagnostic: it is open work, and the verdict counts it.

Deterministic Checks: Deterministic checks inspect reflected sources, the graph and relevant ledger evidence and report findings before the build verdict.

## Convergence

The build runs deterministic checks before deriving its verdict. The checks record
findings as diagnostics, and unprocessed sections remain reconciliation work.
Idempotent upserts leave unchanged conclusions in place without opening another cascade.

The verdict in `local/build.yaml` is
`verdict: {state, open, backlog, failed, blocked, optional}`:

- `converged` when the graph reflects the documents and nothing failed: no extraction
  goal ([tiers](./reconciler.md#tiers) 0 and 1) is open or parked, and no mandatory goal of
  either class failed. The counts ride with it: `backlog`, `blocked` (goals waiting on a
  human: unanswered prompts, ratification proposals, gated ledger work), and
  `optional` (standing advice). Printed as
  `converged, 12 backlog, 2 blocked, 1 optional advised`.
- `incomplete` otherwise, with `open` (open mandatory goals, those this build parked
  included, and the unread sections below), `backlog`, `failed` (open `goal-failed`
  diagnostics on mandatory work), `blocked`, and `optional`. Printed as
  `incomplete: 15 open (12 backlog), 1 failed, 2 blocked, 5 optional advised`.

A changed section is unread until a batch has read it. The verdict and the
counts of the board carry it under `open`, never under `blocked`, because the graph does not
reflect it. It counts whether somebody
[asked for it](./control-plane.md#compiling-needs-no-approval) or not. An agent asked
to compile a project once read `converged, 12 blocked` and "the graph reflects
the docs". It stopped, and none of the twelve sections had been read.

The backlog is the part of `open` that is not extraction: judgment, diagram reviews,
restructuring over a hard limit, and released ledger work. A build works through it like
any other goal, after extraction. What a bounded build leaves stays open for the next
one. [`--no-backlog`](../frontends/cli.md#jazyk-compile) leaves all of it. A backlog of zero is
not printed.

A build whose verdict write is refused ([concurrency](./graph.md#concurrency)) reports
`unsaved` with the reason and is not converged, whatever its verdict: the verdict never
reached `local/build.yaml`. Printed as
`converged (not saved: store-moved: ...)`.

A mandatory [fan-out](./reconciler.md#fan-out) goal
([`abstract-entity`](./goals/abstract-entity.md) on a node, or on `scope:<scope>` for
the top level) counts in the backlog while it is open and holds `converged` once it
failed: it is a mandatory GC goal, and the rules above already count it. An optional
fan-out goal rides under `optional`. A level a
session declared genuinely flat carries a `goal-failed` diagnostic until a human bumps
the node's limit ([per-node bumps](./graph.md#per-node-bumps)), resolves the diagnostic,
or the level changes again ([parked and failed](./reconciler.md#parked-and-failed)), so
a verdict never hides an over-fan-out level.

A build with open blocked goals is `converged, 2 blocked`, never silently done.
A hard per-build cap (8 × the distinct goals derived so far in the build + 64 sessions)
backstops the loop. The count is cumulative: every goal id any board of this build has
carried, recomputed after every commit, so a project whose deeper link levels derive
their goals only after the roots ingest gets a cap sized for the whole build, not for
its first board. The bound stays finite: goal ids are finite, and a goal that keeps
coming back parks on its reopen cycle ([parked and failed](./reconciler.md#parked-and-failed)).
Work still open when the cap runs out [stays open](./reconciler.md#a-build-that-stops-early):
the verdict counts it, the report names why the build stopped, and the next build derives
the same work. What sessions tried and could not finish is parked, and the next build
resumes it first ([a build's progress](./graph.md#a-builds-progress)). A session that exhausts its
round budget without meeting its gate leaves its goals open, so the verdict counts them;
a build that stopped before extraction finished is never reported as converged.

The verdict speaks to work completion, never to document health: a graph can converge
with open `error` diagnostics standing. So the verdict never travels alone. Open
diagnostic counts by severity (suppressed excluded) ride beside it: in `local/build.yaml`
(`diagnostics`), in the empty-board `goals` reply, in the final `done` reply, and in
`await_changes` (`openDiagnostics`). An agent deciding "done" sees the open errors in
the same breath as `converged`. Costs ride there too: `costs {sessions, tokens,
by_kind, by_class}`, and [`jazyk ripple <generation>`](../frontends/cli.md#jazyk-ripple)
renders the whole build's causality with cost beside it.

The shape of the containment tree rides beside the verdict as well.
[`jazyk status`](../frontends/cli.md#jazyk-status) prints one shape line: the nodes per
depth (the scope root's parentless entities at depth 1, their children at depth 2, and so
on) and the fan-out histogram (how many nodes hold how many direct children, bucketed
against the `children-per-entity` soft and hard values). The line is derived from the
graph like the board counts. It says at a glance whether the graph is a navigable pyramid
or a flat list, before anyone opens a diagram. E.g.:

```
shape: 3 / 9 / 31 / 118 nodes per depth; fan-out 2-9: 14, 10-15: 2, over 15: 0
```

Build Verdict: The build verdict records convergence or incompleteness, distinguishes mandatory work from blocked and optional work, and reports whether the result was saved.

## Coverage

Every section carries a coverage state in the store, except a `code-block` section,
which owes no mark of its own: its parent keeps its whole body and the parent's mark
covers the block. A `diagram` section is input parsed as prose and owes its mark like
any section. A section owes a mark when it has a body of its own: a heading section's
body is its text after the heading line, a `preamble`'s body is its whole text
([section tree](./parsing.md#section-tree)), so a one-line preamble owes its mark.

- `unprocessed`: not yet reconciled.
- `covered`: the model claimed it; its content is reflected in the graph.
- `non-normative`: the model marked it as carrying no requirements (examples, prose,
  navigation). A `note` is required.

Coverage is the completeness meter of a build and part of its termination criterion.
Unprocessed sections derive `reconcile-section` goals and appear in coverage and build
progress, without document warnings. Checks flag `non-normative` sections whose text
still looks normative (`suspicious-non-normative`). "Looks normative" is a cheap
deterministic signal: the body says `shall`, uses obligation verbs (supports, manages,
handles, provides, requires, allows, stores, can be performed, is responsible), or
holds definition-list bullets (`` - `name` - description ``).

Section Coverage: Section coverage records which source bodies are reflected in the graph and identifies those that still need reconciliation.

## Incremental builds

There is no separate incremental mode:

- Nothing changed → empty dirty set → zero goals, zero LLM calls.
- A cosmetic edit → one `reconcile-section` session that stages no mutations → graph
  unchanged, nothing written but the section's new text in `sources/`, nothing
  downstream.
- Exact moves preserve source locations mechanically.
  An uncertain move with placement candidates opens `place-anchors`.
  Reconciliation reviews quotes that no longer locate and sources flagged for reevaluation,
  including a still-locating quote.
- A real edit → sessions for that section, then for the goals its commit opens. The rest
  of the graph is not visited: a change reaches exactly its cone, never the pyramid.

Idempotence and convergence replace per-stage caching. The graph, its decisions, and
its sources are the cache. The trace a one-sentence edit leaves (`orders.md`: "held orders expire
after 21 days" becomes "30 days"), as [`jazyk ripple`](../frontends/cli.md#jazyk-ripple)
renders it:

```
edit g87 docs/orders.md#/orders/holds (human)
└─ reconcile-section docs/orders.md#/orders/holds g88: req:orders-6 revised (quote, statement, transition guard)
   │  recomputed at commit: relationships and machines of orders
   ├─ rejudge-pair req:orders-6~req:payment-9 g89: consistent
   └─ bind req:orders-6 g90: row stale (requirement-changed), test rewritten, no file implements 30 days → unimplemented
      └─ generate ent:order g91: files rewritten
         └─ verify req:orders-6 g92: pass
gc: no goals derived
converged: 4 sessions, 1 recomputes, 29k tokens
```

Every line is a journal entry; every indent is a goal with its cause and justification
on record. The recompute line describes derived relationships and state machines following the
requirement without a session. The renderer updates diagram output when the emitted
PlantUML changes or an output is missing. Authored view membership remains as saved. The `bind` line shows the
cascade's rule: the re-bind reruns the test, and only an `unimplemented` row (a `fail`
with no implementing file) opens `generate`. The verify line is a journal entry without
a session: a programmatic row runs its command and records the verdict, and only the
four goals that needed a model cost tokens.

## Multi-location obligations

Coverage accepts any requirement source in the section, including an attached source
on an existing requirement. Justification closure accounts for each stale source
separately. `stale-provenance` reports each missing anchor. `duplicate-requirement`
is a consolidation signal, never a reason to retain redundant obligation nodes.
The sweep removes vanished locations before deleting a requirement with no sources.

## Review and author diagrams

The compilation sequence is extraction, requirement and structural review,
diagram review, criteria and implementation, verification, final checks.
Diagram review uses explicit authored nodes and existing semantic facts. Missing
diagrams open review work, not level-shape or flow-placement errors. Level-shape
still checks fan-out and invalid groupings. Existing diagrams still receive
curation, split and retrace work. Reading entity context never starts a session.
