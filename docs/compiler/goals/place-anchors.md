# The place-anchors goal

`place-anchors` decides where the anchors that [alignment](../alignment.md#anchor-relocation)
could not place with certainty belong in one document. An anchor is a requirement's
`source` quote or an entity mention. The deterministic pass moves what is certain by
itself, and leaves the rest as proposals
([what applies and what is proposed](../alignment.md#what-applies-and-what-is-proposed));
this goal spends judgment on exactly those. For each proposal the session compares the
anchor's previous location and wording with the candidate sections and either places
the anchor as it stands, places it and marks it for re-evaluation, or leaves it
homeless. The session writes no entities, no requirements, no coverage, and no
diagnostics: it moves provenance and sets a flag, and the
[`reconcile-section`](./reconcile-section.md) goals that follow do the rest.

- Class: compile. Mandatory. Readiness tier 0.
- Unit: one document. Goal id `g:place-anchors:<doc path>`, e.g.
  `g:place-anchors:docs/orders.md`.
- Skill: none. The contract paragraph carries the whole rule.

## Created when

The board derives placement goals from pending alignment evidence
([what needs building](../graph.md#what-needs-building)). Alignment compares the
stored sections with the current document and records a proposal when an anchor may
belong to another section. A sentence that was edited within its section opens no
placement goal, because the section's own goal re-records it. A sentence that moved opens
none either while only one section can have it, because
[alignment moves its anchor](../alignment.md#what-applies-and-what-is-proposed). Store
evidence in [`graph/alignment.yaml`](../jazyk-folder.md#graphalignmentyaml). Later edits
refresh candidates from the current sections. The `alignment-pending` finding
counts the proposals, and the goal's `change` carries the proposals for its
document. An anchor with no candidate follows the ordinary stale-source rules.

E.g.:

```yaml
- kind: alignment-pending
  subject: docs/orders.md
  via: alignment
  detail: {proposals: 3, ops: {edited: 1, split: 1, deleted: 1}}
```

`cause` is the build's `edit` journal entry that first saw the document change, when
this machine's journal holds one ([goal derivation](../reconciler.md#goal-derivation)).
The document edit behind it is one of the [edit paths](../compilation.md#edit-paths).
One goal covers each document with outstanding proposals. Intake can write the
current section tree under `sources/` before placement. The pending record
preserves the exact historical source. Completing the goal clears its decided
proposals and lets [reconciliation](./reconcile-section.md) proceed for affected
sections. A later edit can open the goal again.

## Readiness

- Placement runs at tier zero ([readiness](../reconciler.md#readiness)). A
  document with pending alignment must settle its anchors before ingestion so
  extraction can reuse the existing requirements.
- Locality is the document ([batching](../reconciler.md#batching)). A batch is one
  document's goal. In a conversation the goals of several documents with few proposals
  [share one](../../frontends/mcp.md#one-batch-for-an-edit).
- Parked placement resumes first on the next build. Open or parked placement
  goals hold every tier 1 goal of the set, and the later goals whose sources lie in the
  same document. A failed placement blocks only its document's sections.

## Gate

Every proposal computed for the document is decided, by a `place_anchor` or
`orphan_anchor` staged in the session or already committed:

- `mark_goal_done({goal, justification})` is validated against the block plus what the
  session has staged. While one proposal is undecided the claim is rejected with
  `undecided-proposal`, naming each one.
- A goal marked failed keeps its undecided proposals, and `done` commits the rest of the batch.
- A proposal counts only while it is pending. One whose requirement another edit deleted
  since the batch opened needs no decision
  ([what is proposed](../alignment.md#what-applies-and-what-is-proposed)).
- `done` runs the same gate over every goal in the batch
  ([validation gates](../graph.md#validation-gates)), on top of the per-mutation gates:
  a replacement `quote` supplied to `place_anchor` must locate whitespace-insensitively
  in the target section. Omitting `quote` retains the stored wording. If that wording
  no longer locates, the moved anchor stays pending reevaluation by `reconcile-section`.
  An entity with several proposed mentions is decided by one call.
- Ending an MCP session without `done` leaves accepted placements staged for
  [recovery](../../frontends/mcp.md#recoverable-changesets). Use
  `done({checkpoint: true})` to save valid partial work while unclaimed goals remain
  open. An undecided proposal still prevents claiming the goal
  ([commit](../sessions.md#commit)).
- `mark_goal_failed({goal, reason})` is for a document whose candidates make no sense
  together (the text was replaced wholesale). A failed goal becomes a `goal-failed`
  [diagnostic](../model/diagnostic.md) on the document; the anchors stay where they were, their quotes do not
  locate, and the `stale-provenance` [check](../compilation.md#checks) reports them
  until a human edits the document or a later session decides.

The placement commit clears the decided proposal. A placement whose stored quote
does not locate in its new section is an `anchor-stale` finding on the target section.
That section's `reconcile-section` goal lists the anchor as stale
([created when](./reconcile-section.md#created-when)). A `reevaluate: true`
placement records pending reevaluation. The target section derives
`reconcile-section` even when the replacement quote locates. An orphaned anchor is
stale on the nearest surviving ancestor of its old section, or the document's root
section, so reconciliation can re-record or delete the fact.

The reevaluation flag belongs to the exact placed requirement source, including
its quote. Other sources of the same requirement retain their own placement and
reevaluation state.

## Hints

Computed by the harness and rendered under the goal block:

- The proposal count and the section changes that explain them: `moved`, `split`,
  `merged`, `edited`, `deleted`, each with its similarity
  ([phases](../alignment.md#phases)).
- Per proposal: the anchor's kind (requirement or mention), the candidate count, and
  whether the stored quote locates in the best candidate. `quote locates: yes` means the
  sentence stands there as it was, and also somewhere else or beside a version of it.
  `no` means the wording changed and `reevaluate: true` or a fresh quote is likely.
- `load docs/<doc>#/<ref>` for a candidate section whose body is not in the loaded
  set.
- The tools that resolve the kind: `place_anchor` with `reevaluate`, `orphan_anchor`.

## What the model sees

The session prompt is [assembled](../sessions.md#the-prompt) like every session's: the
agent contract, the project block, the goals block, the loaded set. The goal block
carries the contract paragraph from
[`prompts/goals/place-anchors.md`](./prompts/goals/place-anchors.md): read the section changes
first; decide exactly one outcome per proposal; place as-is when the same statement is
made in a place that still governs the same subject; re-evaluate when the wording, the
scope, or the surrounding section changed what it means; orphan when no candidate makes
the statement any more; prefer placing over orphaning, and re-evaluating over placing
as-is when in doubt about meaning; a candidate that differs only in spelling,
punctuation, formatting, or list position means the same thing; write nothing else.
Then the change in one line, the gate in one line, and the hints. No skill is active
unless the batch holds another kind.

The initially loaded set holds `alignment:<document>` in full, followed by
candidate section stubs. The alignment item is also available through `load`.
Its budgeted body holds:

- The section changes block: every operation the deterministic pass computed for the
  document and for the old sections whose anchors it holds, so the model knows whether
  it is looking at a rename, a move, a split, or a merge before it reads a quote.
- The proposals, one item per anchor: the requirement's `statement` or the entity's
  name, the previous location and the stored quote with its old excerpt, and the
  candidates in descending similarity, capped at three per anchor, each with its
  section reference, title, similarity, whether the quote locates, the `nearest` text
  when it does not, and an excerpt of up to three lines of context on each side. An
  over-budget excerpt truncates with a `read_section` pointer
  ([policy](../context.md#policy)).
- The candidate sections as stubs, loadable by handle.

E.g.:

```
## Goals
- [g:place-anchors:docs/orders.md] mandatory
  [contract paragraph]
  Change: 3 proposals (1 edited, 1 split, 1 deleted), aligned in g412.
  Gate: every proposal decided.
  Hints: req:orders-6 quote locates in candidate 1; ent:hold mention: 2 candidates;
  load docs/orders.md#/orders/expiry

## Loaded (6.1k of 24k chars)
- alignment:docs/orders.md   3 proposals, 3 section changes
- docs/orders.md#/orders/expiry   stub   [loadable: h:docs/orders.md#/orders/expiry:body]
Skills: none active; extraction, judgment, flow-views, structural-views, abstraction, conformance (load_skill)
```

`jazyk preview <goal>` renders the prompt before it is spent
([preview](../sessions.md#preview)).

## Tools

`inspect_input` reads a selected file's byte identity and processing decision without parsing it.

The `place-anchors` toolset ([toolsets](../tools.md#toolsets)):

- The [read tools](../tools.md#read-tools): `load`, `expand`, `unload`, `graph_status`,
  `search`, `read_section`, `get_entity`, `get_view`, `diagnostics`.
- The [goal tools](../tools.md#goal-tools): `mark_goal_done`, `mark_goal_failed`,
  `load_skill`, `done`.
- `place_anchor({id, section, quote?, reevaluate})`: moves the anchor to `section`. A
  `quote` must locate there and becomes the stored quote; without one the stored quote
  stays. An entity listed with several mentions is decided once; all of them move.
  `reevaluate: true` records pending reevaluation so the target `reconcile-section`
  goal re-reads the anchor. An unlocatable stored quote also makes the anchor stale.
- `orphan_anchor({id})`: no home. The anchor stays where it was, listed as stale for the
  document, and the `reconcile-section` goal that sees it re-records or deletes the
  fact.
- [`report_feedback`](../tools.md#feedback-tool).

No entity or requirement mutation, no `set_coverage`, no `report_diagnostic`: the
session places, it does not extract or judge. The rule of thumb the contract states:
place as-is when the same statement is made in a place that still governs the same
subject; re-evaluate when the wording, the scope, or the surrounding section changed
the meaning; orphan when the statement is gone. An orphaned anchor loses its id and its
history once the following session deletes it, so placing wins whenever a candidate
holds the statement, and re-evaluating costs one re-check, never information.

## Source identity

An anchor names one requirement source, including its document, section, and quote.
Placement or orphaning changes only that source and preserves the other locations.

`place_anchor` and `orphan_anchor` accept `from: {doc, section, quote}` to
select one source. A requirement with several proposals requires this selector.
`section` is the reference inside the document or the one the proposal shows, e.g.
`/orders/holds` or `docs/orders.md#/orders/holds`.
Completion and proposal retirement identify each source by its quote as well as
its document and section.

`list_views` and `list_diagram_suppressions` inspect authored diagrams and decisions.
