# The review-entity goal

`review-entity` judges one entity whose fact set changed. The session loads the entity
in full and reads its requirements, gathered across all documents, as a whole. It
refreshes the `definition` when it drifted (and `stereotype` and `parent` the same way,
only when the statements as a whole support the change), merges lookalike entities that
are one concept, adds missing entity references, declares the edges structural
statements imply, merges confirmed equivalent requirements while retaining their sources,
files [diagnostics](../model/diagnostic.md) (`contradiction`, `duplicate-entity`,
`duplicate-requirement`, `ambiguity`, `missing-link`, `lint`, `decision`), and settles
open diagnostics that lapsed. It sees the entity's whole statement set, which makes it
the net for conflicts the [pairwise judgment](./rejudge-pair.md) cannot pair lexically.

- Class: compile. Mandatory. Readiness tier 2.
- Unit: one entity. Goal id `g:review-entity:ent:<slug>`.
- Skill: [`judgment`](../skills/judgment.md).

## Created when

Work is computed, never stored ([what needs building](../graph.md#what-needs-building)).
The goal derives for an entity whose fact hash differs from its
[`reviews/` decision](../jazyk-folder.md#graphdecisionskindidyaml), or that has none: a
new entity, or one whose facts changed since its last review. The finding is an
`entity-changed` [change record](../graph.md#change-records), computed per derivation,
`via` naming what differs.

The persisted review fingerprint includes the entity's name, aliases, definition,
stereotype, parent, attributes, authored mentions, and direct children. For each
requirement that names the entity, the fingerprint includes its ID, normalized
statement, exact source documents, sections and quotes, provenance, and transition.
Each authored edge touching the entity contributes its endpoints and type. The
loader compares this fingerprint with the saved decision.

Local commits use change records to identify affected reviews. Changing a
requirement's statement, exact source, provenance, or transition affects its
entities. Changing only the requirement's entity list affects the entities added
or removed. A parent-only move records the old and new parents. An edge-only edit
records the endpoints of each newly added composition edge. Entity field edits,
mention edits, and merges also record the affected review targets. Local publication
updates the fingerprint for entities with no open entity change record.

Resolving the goal writes the entity's decision to
`graph/decisions/reviews/<entity>.yaml`. The decision records the result's fact hash,
so the session's own repairs do not reopen the goal.

```yaml
# Jazyk decision: an entity reviewed against its requirements. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/review.json
id: ent:order
facts: 554cea9f27e74ea7
```

Mutations on other entities (a neighbor added to a statement's `entities`) change their
own hashes as usual. A `dual-write` commit and an accepting `ratify` commit write the
review decision of each entity they touch: a human edit is the review, and the mention
the landed sentence adds is the quote the person confirmed
([edit paths](../compilation.md#edit-paths)). A revised statement still changes its pair
decisions' hashes, so its pairs are judged; a retract changes the entity's hash as
usual.

E.g.:

```yaml
- kind: entity-changed
  subject: ent:order
  via: entities
  detail: {requirements: [req:orders-6, req:orders-9], fields: []}
```

Lookalike candidates are not stored: they are computed at derivation from the name
index and rendered as hints. A cross-document lookalike whose score is high derives a
`dedupe-candidates` GC goal as well ([dedupe-candidates](./dedupe-candidates.md)); the
review runs first, because its cone is not quiet until it does, and a merge it stages
removes the pair.

## Readiness

- Tier 2: ready when the sections that mention the entity, and those its requirements
  come from, are extracted ([sources of a goal](../reconciler.md#sources-of-a-goal)). Its
  statements reflect their sections before they are read as a whole.
- Locality is the node neighborhood ([batching](../reconciler.md#batching)): the
  entity's review batches with the `rejudge-pair` goals on its requirements and with
  the reviews of entities sharing requirements or relationships; pairs come first in
  the batch order. The review of a lookalike candidate batches with this one when it is
  open, so one session judges the merge from both sides.
- A merge the session stages rewrites every reference at commit
  ([mutations](../graph.md#mutations)); the absorbed id becomes a redirect and derives
  nothing further.

## Gate

`mark_goal_done({goal, justification, evidence})` carries `evidence` with the state of
the definition and one verdict per item the hints list: each lookalike, each open
diagnostic, each part a stated composition leaves outside its whole, each unreferenced
statement, and each project lint rule. A list the hints leave empty is omitted:

```yaml
evidence:
  definition: current            # or refreshed
  lookalikes:
    - {id: ent:backend-system, verdict: merged}
    - {id: ent:reorder-point, verdict: separate, reason: "a threshold on Order; statements are about it directly"}
  diagnostics:
    - {id: diag:ambiguity-3, verdict: stands}
  parts:
    - {id: ent:order-line, verdict: parented}
  unreferenced:
    - {id: req:returns-4, verdict: word-match, reason: "names the Order as the place of the refund"}
  lint:
    - {rule: 1, verdict: clean}
```

The harness validates the claim over the store plus what the session has staged, and
refuses a false one naming the rule. An entry is due for what the hints listed when the batch
opened. What another commit brought in since then needs none. An agent with two open batches
once filed its findings in one of them, and the other one then asked for 38 verdicts on them.

- `definition` is `current` or `refreshed` (`bad-evidence` when absent). `refreshed`
  requires an `update_entity` with `definition` on the target staged in this session;
  `current` requires none (`definition-unbacked` otherwise). The harness cannot judge
  whether a definition fits; it checks that the claim is made and agrees with the
  staged mutations.
- Every lookalike the hints listed has a verdict (`lookalike-unjudged`). `merged`
  requires a `merge_entities` staged in this session naming the target and the
  candidate (`merge-unbacked`); `separate` requires a `reason`, or an open
  `duplicate-entity` diagnostic naming both when the merge is not certain
  (`reason-required`; a placeholder such as `n/a` counts as absent).
- Every open diagnostic the hints listed on the entity or its statements has an entry
  under `diagnostics` (`diagnostic-unjudged`): `stands`, `resolved` (a
  `resolve_diagnostic` on it staged in this session), or `refiled` (that resolve plus
  a new `report_diagnostic` of the same rule). A claim the staged work does not back is
  `diagnostic-unbacked`, and so is `stands` on a diagnostic naming a `(deleted)`
  subject: it cannot stand as filed, so it is resolved, refiled or not. Live criterion
  and document-section subjects are valid alongside entity and requirement subjects.
- Every part the composition hint listed has an entry under `parts`
  (`part-unjudged`): `{id: <the part>, verdict: parented | edge-fixed | kept,
  reason?}`. `parented` requires the part's `parent` to be the stated whole, or under
  it, once the staged work applies; `edge-fixed` requires a staged `update_requirement`
  whose `edges` drop the listed composition (a reversed edge corrected)
  (`part-unbacked` otherwise); `kept` requires a `reason`, the generic rule-carrier
  the [judgment skill](../skills/judgment.md) keeps parentless (`reason-required`). A
  local model reviewing an entity checked exactly what the evidence named and left the
  prompt's other duties undone, so each duty the hints make concrete is a verdict the
  evidence names.
- Every unreferenced statement the hints listed has an entry under `unreferenced`
  (`unreferenced-unjudged`): `{id, verdict: referenced | word-match, reason?}`.
  `referenced` requires the requirement to name the entity after this session's staged
  `update_requirement` (`unreferenced-unbacked` otherwise); `word-match` is written to
  the entity's `not_about` at commit, so the hint never offers it again while the
  statement stands ([fields](../model/entity.md#fields)). A session once judged three
  word matches in free text and expected the same hints back on the next build.
- When the project declares lint rules, every rule on the `## Project` block's `lint`
  line has an entry under `lint`: `{rule: <its number>, verdict: clean | filed}`.
  `filed` requires a `lint` diagnostic staged in this session, or open, on the entity or
  one of its statements; `clean` says every quote on the entity was read against the
  rule. A missing entry is refused as `lint-unchecked`. A local model once reviewed an
  entity whose quote carried the planted em dash, read the quote, and marked the goal
  done without checking the rule, since nothing it had to claim named it.
- The justification is present.

`done` runs the same gate over every goal in the batch and the per-mutation gates on
what was staged ([validation gates](../graph.md#validation-gates)): `parent` stays
acyclic and consistent with a stated `composition`
([containment](../model/entity.md#containment)); a merge across named scopes is
refused ([the natural key under containment](../concepts/identity.md#the-natural-key-under-containment));
an `update_requirement` that passes `section` or `quote` re-anchors provenance and its
quote must locate; a `delete_requirement` carries a reason; a `lint` diagnostic names a
rule the project declares ([linting](../project-settings.md#linting)).

Staging nothing is a correct outcome when everything is coherent: `evidence` with
`definition: current` and every lookalike `separate`. The error asymmetry is stated in
the skill and enforced by nothing but judgment: a wrong merge or delete destroys
information, a missed duplicate only leaves a finding for the next build; when in doubt,
keep both and file a diagnostic. `mark_goal_failed({goal, reason})` is for an entity
whose statement set is too contradictory to say what the entity is. A failed goal
becomes a `goal-failed` [diagnostic](../model/diagnostic.md) on the entity; no review
derives on it while that is open, and it blocks convergence.

Entity Review: Entity review judges an entity’s supported definition, references, structural facts, and diagnostics once its authored evidence settles.

## Hints

Computed by the harness and rendered under the goal block:

- The changed requirements (ids and statements) and the fields that changed since the
  last review, from the finding's `detail`.
- Lookalike candidates from the name index, partitioned: name-similar (`ent:<slug>
  (<name>): <definition>`, a variant or a synonym, a merge when they are one concept),
  and related but separate (a name that extends this one or that this one extends: a
  field, a part, a child concept, never a merge suggestion by default). A shared word
  proves nothing.
- Statements whose prose names this entity or an alias (word-bounded, code spans
  stripped) without referencing it, minus matches that belong to a referenced compound
  name, capped at six, with the note that they are word matches, not judgments. A
  missing reference is what strands an entity unreachable from the roots
  (`unreachable-entity`, [checks](../compilation.md#checks)).
- Multi-entity requirements on this entity that declare no `edges`, when the
  statements are structural (the `declare-edges` GC goal advises the same; the review
  may settle it while the statements are loaded).
- Composition edges on the entity's requirements whose part has no `parent`, or whose
  part's `parent` disagrees with the stated whole, with the note that `update_entity`
  on the part sets it. A part whose `parent` sits under the stated whole (a scene under
  a chapter under the manuscript) satisfies the composition and is not listed, since
  two sessions once reparented the same entities back and forth between nested wholes.
  The line names the direction (`whole -> part`), since a reversed edge once read as a
  stale hint.
- Open diagnostics naming the entity's requirements, with `(deleted)` markers; those
  naming the entity itself ride in the loaded set. Harness-owned rules
  (`goal-failed`, `ratification-pending`, `criterion-missing`, `unstable-*`) are
  left out: a review can neither add a criterion nor clear the check that refiles it,
  and listing them once made every review recite seven "stands" entries and write a
  three-sentence justification the gate refused. The build
  settles them, and a review never resolves them
  ([lifecycle](../model/diagnostic.md#lifecycle-and-triage)).
- `level views: <view id> (this entity), <view id> (the level above)`: the structural
  level view of the entity when it has children and of the level it sits in, so a
  review reads the drawing without guessing view ids
  ([level views](../model/view.md#membership)).
- The project's lint rules, numbered, with their severities, on the `## Project`
  block's `lint` line; the evidence takes one entry per number ([the prompt](../sessions.md#the-prompt),
  [linting](../project-settings.md#linting)).
- The requirement count against `requirements-per-entity` when past the soft limit,
  as information only: splitting is [`abstract-entity`](./abstract-entity.md) work,
  ready once this review resolves ([the limits registry](../graph.md#limits)).
- `load ent:<slug>` in full, `skill judgment`, and the tools per finding.

## What the model sees

The session prompt is [assembled](../sessions.md#the-prompt) like every session's: the
agent contract, the active skills, the project block, the goals block, the loaded set.
The goal block carries the contract paragraph from
[`prompts/goals/review-entity.md`](./prompts/goals/review-entity.md): read the requirements as a
whole; refresh the definition, stereotype, and parent only when the statements support
it; set the part's `parent` where a stated composition leaves it unset; judge every
listed lookalike, merging name variants and synonyms and keeping
fields, parts, states, roles, thresholds, instances, and child concepts apart; add a
missing reference with `update_requirement` passing only `id` and `entities`. Merge
confirmed equivalents and retain all their sources. Keep genuinely distinct requirements.
Keep uncertain pairs and record the unresolved distinction. Only report what the author can
act on, with severity `error` only when two statements cannot both hold; add missing
edges with `update_requirement` passing only `id` and `edges`; resolve lapsed
diagnostics and refile those naming a dead subject; when in doubt keep both and file;
mark done with no mutation when everything is coherent. Then the change in one line,
the gate in one line, and the hints.

The `judgment` skill is active from the first round: the review asymmetry, the three
pair verdicts, entity review whole, findings, severity, verdict quality
([the review asymmetry](../concepts/judgment.md#the-review-asymmetry),
[calibration](../concepts/judgment.md#calibration)).

The initially loaded set for the batch holds:

- The entity in full ([policy](../context.md#policy)): `definition`, `aliases`,
  `scope`, `stereotype`, `parent` with its chain, `attributes`, mentions each with one
  parent chain, and every requirement on it across all documents with `statement`,
  quote, section, entities, edges and transition. One hop of related entities as
  stubs with edge counts. An over-budget list becomes a handle
  (`h:ent:order:requirements`, `h:ent:order:related`).
- The lookalike candidates as stubs.
- The unreferenced statements, each with its id, statement, and section: the ones
  whose quote and statement both name the entity without referencing it (a paraphrase
  that added the name fails on the quote; a sentence split into several statements
  fails on the statement for the parts not about it), omitting the ones the entity's `not_about` already holds (judged word matches in
  an earlier review).
- The open diagnostics naming the entity or its requirements.

E.g.:

```
## Goals
- [g:review-entity:ent:order] mandatory
  [contract paragraph]
  Change: 2 requirements changed in g413 (req:orders-6 revised, req:orders-9 created).
  Gate: definition claimed; one backed verdict per listed lookalike, unreferenced
  statement, open diagnostic, and composition part.
  Hints: lookalikes: ent:order-item (related, separate by default); unreferenced:
  req:payment-3 "Orders on hold are not charged"; 1 open diagnostic;
  skill judgment

## Loaded (11.4k of 24k chars)
- ent:order       full: 9 requirements, parent ent:order-service   [3 more edges: h:ent:order:related]
- ent:order-item  stub (definition only)   [2 edges loadable: h:ent:order-item]
- req:payment-3   stub   docs/payment.md#/payment/holds
- diag:contradiction-3   open, error, subjects req:orders-6, req:payment-9
skills: judgment (active); extraction, flow-views, structural-views, abstraction, conformance (load_skill)
```

`jazyk preview <goal>` renders the prompt before it is spent
([preview](../sessions.md#preview)).

## Tools

`inspect_input` reads a selected file's byte identity and processing decision without parsing it.

The `review-entity` toolset ([toolsets](../tools.md#toolsets)):

- The [read tools](../tools.md#read-tools): `load`, `expand`, `unload`, `graph_status`,
  `search`, `read_section`, `get_entity`, `get_view`, `diagnostics`.
- The [goal tools](../tools.md#goal-tools): `mark_goal_done`, `mark_goal_failed`,
  `load_skill`, `done`.
- `update_entity({id, definition?, add_aliases?, stereotype?, parent?, attributes?})`:
  the living definition, refreshed, never forked.
- `merge_entities({keep, absorb, reason})`: the absorbed name becomes an alias; its
  requirements, attributes, children, and edges follow; a redirect remains.
- `update_requirement({id, entities?, edges?})`: a missing reference or a missing edge,
  passing only `id` and the one field.
- `delete_requirement({id, reason})`: remove a fact that independently fails to state
  a valid obligation. Use `merge_requirements` for equivalent obligations to retain their sources.
- `report_diagnostic({rule, severity, subjects, message, reasoning, prompt?})`, rules
  `contradiction`, `duplicate-entity`, `duplicate-requirement`, `ambiguity`,
  `missing-link`, `lint`, `decision`.
- `resolve_diagnostic({id, reason})`.
- [`report_feedback`](../tools.md#feedback-tool).

No creation tools: review judges what extraction recorded. No `delete_entity`: a
duplicate is merged, and an entity left with nothing is removed by the sweep with a
tombstone ([garbage collection](../graph.md#garbage-collection)). No coverage and no
view tools. A merge's tool reply previews the goals it opens at commit
([bubbling](../reconciler.md#bubbling)): the reviews of the entities whose statements
gained a reference. A merge opens no `retrace`, because it rewrites every reference
mechanically.

`merge_requirements` consolidates duplicate obligations found during entity review.
It preserves every source location and redirects the absorbed requirement.

`list_views` and `list_diagram_suppressions` inspect authored diagrams and decisions.
