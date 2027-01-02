# The review-entity goal

`review-entity` judges one entity by its whole statement list. The session sees the
entity and the statements that all documents make about it, similar ones next to each
other, and compares them topic by topic. It files what cannot both hold, merges what is
said twice, and keeps the entity true to its statements: `definition`, `stereotype`,
`parent`, references, lookalikes, and open [diagnostics](../model/diagnostic.md).

The list finds the conflicts between documents, whatever words they use. No pair of
statements is proposed to a model by itself ([pairs](../reconciler.md#pairs)).

- Class: compile. Mandatory. Readiness tier 2.
- Unit: one entity. Goal id `g:review-entity:ent:<slug>`.
- Skill: [`judgment`](../skills/judgment.md).

## Created when

Work is computed, never stored ([what needs building](../graph.md#what-needs-building)).
The goal derives for an entity when one of these holds:

- No review of it is recorded.
- A statement on it is [unread](#what-a-review-reads).
- Its own facts differ from the ones last reviewed: name, aliases, definition,
  stereotype, attributes, or a composition stated on it.
- A statement that a review read is gone from it.

Nothing else opens a review. A new mention, a new child, a move to another parent, another
source, a moved quote, or a transition leaves every statement as it was read.

These changes are reviewed already, and the goal does not derive for them:

- What a review wrote on its own entity.
- The own facts of another entity that a judgment set, e.g. the definition of a grouping
  that an [`abstract-entity`](./abstract-entity.md) goal made. The session that set them
  read the statements behind them. A new composition is the exception: its part may need a
  parent.
- A merge of two statements. Who read one of them has read the survivor.
- The own facts that a person confirmed: a `dual-write` or an accepted `ratify`
  ([edit paths](../compilation.md#edit-paths)).

A new or changed statement is unread whoever wrote it, a person included. Nobody compared
it with the others yet.

The finding is an `entity-changed` [change record](../graph.md#change-records), `via`
naming what differs. A local commit writes one for each entity that it makes due. E.g.:

```yaml
- kind: entity-changed
  subject: ent:order
  via: entities
```

Lookalike candidates are not stored: they are computed at derivation from the name
index and rendered as hints. A cross-document lookalike whose score is high derives a
`dedupe-candidates` GC goal as well ([dedupe-candidates](./dedupe-candidates.md)); the
review runs first, because its cone is not quiet until it does, and a merge it stages
removes the pair.

### The record of a review

Resolving the goal writes the entity's decision to
`graph/decisions/reviews/<entity>.yaml`:

```yaml
# Jazyk decision: what the reviews of an entity have read. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/review.json
id: ent:order
facts: 554cea9f27e74ea7
read:
  req:orders-6: 9f2c41aa07b3d118
  req:orders-9: 41d0e7c2b9aa6f30
```

- `facts` is the hash of the entity's own facts as the session left them.
- `read` holds the hash of each statement that a review read. The hash ignores case and
  punctuation, as in a [pair decision](./rejudge-pair.md#created-when).
- Only what the session saw counts as read. A statement that another commit added or
  changed since the batch opened stays unread.
- An entity that a commit made out of another one takes over what was read of its
  statements. So a grouping is not read from the start.
- A review that lets a finding stand has judged the statements that the finding ties. It
  writes their [pair decisions](./rejudge-pair.md#created-when).
- A record of an older version holds `facts` alone, a hash of the entity with all its
  statements. While that hash matches, everything on the entity counts as read.

## What a review reads

The session gets one list of statements for the batch. A statement on several entities
of the batch stands in it once.

- A statement is unread for an entity until a review of the entity showed it. A statement
  whose text changed is unread again.
- The list holds the unread statements and the read ones closest to them. `*` marks an
  unread statement, `-` a read one.
- Each unread statement brings the 40 read ones closest to it. The closest one of every
  statement goes in first, then the second closest, until the list of an entity holds
  72,000 characters. In one large project, the other side of 86 percent of the known
  contradictions was among these 40.
- One review shows up to 60,000 characters of unread statements. More of them are split
  over several reviews of the entity, along the [near order](#near-order). The goal derives
  again as soon as a part is done, with fewer unread statements.
- When nothing is unread, the list holds the 40 statements closest to the entity's name
  and definition.

These sizes are [registry constants](../graph.md#budgets-and-thresholds).

### Near order

The list puts similar statements next to each other, whatever document they come from.

- Two statements are as close as the words they share weigh, against the weight of all
  their words.
- The words are those of the statement's [normalized form](../graph.md#mutations), each by
  its stem. Function words (articles, prepositions, pronouns, auxiliaries, quantifiers such
  as `their`, `once`, `every`) do not count, and neither does a word under three letters
  that is no number.
- The stem drops one suffix (`ing`, `ed`, `s`) from a word that keeps three letters, then a
  trailing `e` from a stem longer than three letters. So "files" and "filed" both land on
  `fil`.
- A word weighs more the fewer statements of the list carry it: one more each time their
  number halves. A list counts as at least 1,000 statements, since a short one says little
  about how common a word is.
- The order starts with the first statement by id. The next one is always the closest one
  that is left. When none of the rest shares a word, the first one left by id follows.
- The same statements always give the same order.

## Readiness

- Tier 2: ready when the sections that mention the entity, and those its requirements
  come from, are extracted ([sources of a goal](../reconciler.md#sources-of-a-goal)). Its
  statements reflect their sections before they are read as a whole.
- Locality is the node neighborhood ([batching](../reconciler.md#batching)): the
  review batches with the reviews of entities sharing requirements or relationships, as
  many as their statements leave room for. The review of a lookalike candidate batches
  with this one when it is open, so one session judges the merge from both sides.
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
- Every open diagnostic the hints listed has an entry
  under `diagnostics` (`diagnostic-unjudged`): `stands`, `resolved` (a
  `resolve_diagnostic` on it staged in this session, or the merge that
  [ends it](../model/diagnostic.md#lifecycle-and-triage)), or `refiled` (that resolve plus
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

- What opened the goal, how many statements are on the entity, and how many of them are
  unread.
- Lookalike candidates from the name index, partitioned: name-similar (`ent:<slug>
  (<name>)`, a variant or a synonym, a merge when they are one concept),
  and related but separate (a name that extends this one or that this one extends: a
  field, a part, a child concept, never a merge suggestion by default). A shared word
  proves nothing. A candidate that was kept separate is not listed again while that
  [decision](./dedupe-candidates.md#verdicts-are-remembered) applies.
- Statements whose prose names this entity or an alias (word-bounded, code spans
  stripped) without referencing it, minus matches that belong to a referenced compound
  name, capped at six, with the note that they are word matches, not judgments. A
  missing reference is what strands an entity unreachable from the roots
  (`unreachable-entity`, [checks](../compilation.md#checks)).
- Composition edges on the entity's requirements whose part has no `parent`, or whose
  part's `parent` disagrees with the stated whole, with the note that `update_entity`
  on the part sets it. A part whose `parent` sits under the stated whole (a scene under
  a chapter under the manuscript) satisfies the composition and is not listed, since
  two sessions once reparented the same entities back and forth between nested wholes.
  The line names the direction (`whole -> part`), since a reversed edge once read as a
  stale hint.
- Open diagnostics that this review can settle: those naming the entity itself, a
  statement it shows as unread, or a subject that is gone, with `(deleted)` markers. A
  finding between statements that were all read before was judged then. Harness-owned rules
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
- `skill judgment`, and the tools per finding.

A statement on several entities without `edges` is not listed. It has its own
[`declare-edges`](./declare-edges.md) goal.

## What the model sees

The session prompt is [assembled](../sessions.md#the-prompt) like every session's: the
agent contract, the active skills, the project block, the goals block, the loaded set.
The goal block carries the contract from
[`prompts/goals/review-entity.md`](./prompts/goals/review-entity.md):

- Compare the statements topic by topic, wherever they stand in the list, and take every
  pair that cannot both hold and every pair that says the same.
- File a contradiction with both claims quoted and one `edit` option per side.
- Merge confirmed equivalents and retain all their sources. Keep genuinely distinct
  requirements. When each of two statements says something the other one leaves out, keep
  both.
- Refresh the definition, stereotype, and parent only when the statements support it. Set
  the part's `parent` where a stated composition leaves it unset.
- Judge every listed lookalike, merging name variants and synonyms and keeping fields,
  parts, states, roles, thresholds, instances, and child concepts apart.
- Add a missing reference with `update_requirement` passing only `id` and `entities`.
- Only report what the author can act on, with severity `error` only when two statements
  cannot both hold. Resolve lapsed diagnostics and refile those naming a dead subject.
- When in doubt keep both and file. Mark done with no mutation when everything is coherent.

Then the change in one line, the gate in one line, and the hints.

The `judgment` skill is active from the first round: the review asymmetry, the three
pair verdicts, entity review whole, findings, severity, verdict quality
([the review asymmetry](../concepts/judgment.md#the-review-asymmetry),
[calibration](../concepts/judgment.md#calibration)).

The initially loaded set for the batch holds:

- A card per entity: `definition`, `aliases`, `scope`, `stereotype`, `parent`,
  `attributes`, its direct children by name, and its first mentions. The rest of its
  neighborhood is behind [handles](../context.md#expansion-handles)
  (`h:ent:order:mentions`, `h:ent:order:related`, `h:ent:order:requirements`).
- The [list](#what-a-review-reads) of statements, each with its transition. With several
  entities in the batch, each statement names the ones it is on. The list is the work
  itself, so it does not count against the
  [budget of the loaded set](../context.md#the-loaded-set).
- The lookalike candidates as stubs.
- The unreferenced statements, each with its id, statement, and section: the ones
  whose quote and statement both name the entity without referencing it (a paraphrase
  that added the name fails on the quote; a sentence split into several statements
  fails on the statement for the parts not about it), omitting the ones the entity's `not_about` already holds (judged word matches in
  an earlier review).

The list carries no quotes, and a conflict needs no load. An `edit` option names the
statement it corrects, and the harness finds the place. The error of an option whose words
miss shows the quote ([prompts](../model/diagnostic.md#prompts)).

E.g.:

```
## Goals
- [g:review-entity:ent:order] mandatory
  [contract paragraph]
  Change: statements: 9; unread: 2; via: entities (g413 via entities)
  Gate: definition claimed; one backed verdict per listed lookalike, unreferenced
  statement, open diagnostic, and composition part.
  Hints: lookalikes: ent:order-item (related, separate by default); unreferenced:
  req:payment-3 "Orders on hold are not charged"; 1 open diagnostic;
  skill judgment

## Loaded (2.4k of 96k chars)
- ent:order       card, 9 statements   [more edges: h:ent:order:related]
- statements      9 of 9 on ent:order, 1.3k chars beside the budget
- ent:order-item  stub (definition only)   [2 edges loadable: h:ent:order-item]
- req:payment-3   stub   docs/payment.md#/payment/holds
skills: judgment (active); extraction, flow-views, structural-views, abstraction, conformance (load_skill)

### Statements (9 of 9 on ent:order)
No review has read a statement marked `*` yet. One marked `-` was read before. ...
- req:orders-2: An order is paid before it ships.
* req:orders-9: A wholesale order ships before it is paid.
- req:payment-9: A payment hold releases after 14 days.
* req:orders-6: An order on hold expires after 30 days. [held → expired]
...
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
