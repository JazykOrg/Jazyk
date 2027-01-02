# Tools

The tool registry is the graph's only interface for models. One registry, one set of
schemas, served two ways:

- in-process, to [sessions](./sessions.md) during compilation,
- over stdio as an MCP server (`jazyk mcp <toolsets>`), to external agents. See
  [MCP](../frontends/mcp.md).

Both servings dispatch the same implementations, so the tools an external agent uses are
exactly the tools the compiler uses. Read tools are public. Write tools stage into an
open changeset: a session's batch, an MCP batch claimed with `begin_goals`, or a raw
changeset per call in writable chat or under `jazyk mcp graph --write`. Chat also
accepts independent atomic transactions through `edit_graph`. A compiler worker
without an open batch is rejected toward `begin_goals`.

An open compiler worker advertises only its goal kinds' tools, the read and goal
tools, and the compilation lifecycle. Writable chat keeps authored mutation tools
and `edit_graph` visible alongside the batch tools. Hidden writes still pass the same scope checks and
are refused outside that batch's toolset. Repair reads, `mark_goal_failed`, and
`abandon_goals` remain available after a gate refusal.

The catalog is deliberately small. Weak models handle few, simple tools better than many
clever ones. No tool enqueues work: the model writes graph state, the harness derives the
[goals](./reconciler.md#goal-derivation).

Every reply is one JSON object. Wherever a reply travels as text (the MCP text content,
the tool message the embedded agent hands its model, the chat pane's expanded row) it
is pretty-printed with two-space indentation, one field per line: a person reading a
transcript or watching an IDE's tool call reads the same shape the model does, never a
single line. The trace keeps its condensed one-line summaries beside the full payload.

## Read tools

Graph-facing servings carry the graph read tools. The first four maintain the
[loaded set](./context.md#the-loaded-set); the rest are lookups whose subject joins the
loaded set as a stub.

- `load({target, depth?})`: load a node and its immediate neighborhood into the loaded
  set. `target` is any node id, a section reference (`docs/orders.md#/orders/holds`),
  or a view id. `depth` is the hop count along the [axes](./context.md#axes), default
  `1`. The reply carries the rendered items and the re-rendered status block; whatever
  the budget cut off arrives as [expansion handles](./context.md#expansion-handles).
  Loading an already loaded target is a [repeat](./sessions.md#repeated-calls). Past
  the high-water mark the call is refused until something is unloaded
  ([policy](./context.md#policy)); the refusal's candidates never name the target
  itself, and a target held as a stub reloads in place, its stub's chars discounted. A node staged this session and not yet committed
  is refused with `staged-target`: the loaded set renders the committed snapshot, the
  staged node is exactly what the write call sent, and it loads after `done`.
- `expand({handle})`: load the frontier behind a handle, under the same policy. A
  frontier that does not fit is refused with its size estimate and an unload
  suggestion. Expanding a closed handle is a repeat.
- `unload({target})`: drop an item from the loaded set. Its handles close and later
  replies stop rendering it. Frees budget for the rest of the session.
- `graph_status({})`: re-render the status block in full
  ([rendering](./context.md#rendering)). A condensed form rides on every mutating
  reply, so this call is for a model that lost track.
- `search({query, kind?})`: deterministic lookup over names and aliases: normalized
  exact match, then alias, then substring, then token overlap. `kind` narrows to
  `entity` (default) or `view` (matched on `title`). Returns `{hits}`, up to 8
  `{id, name, definition}` entries. `queries: [..]` in place of `query` answers
  several names in one call as `{results: [{query, hits, ...}]}`, one entry per
  query in order, so the search-before-create doctrine costs one round per section,
  not one per name. No embeddings, no LLM. A miss is an answer, not a
  dead end: `hits` is empty and the result carries an inventory of the requested
  kind, including staged nodes, with up to 25 ids and names. Entity misses return
  `entityCount`, `entities`, and a `next` line guiding reuse or creation of an entity. In
  a conversation an entity miss leaves the inventory out and points at
  [`trace`](./trace.md#trace-tool), which searches the documents too. In a
  [batch of a conversation](../frontends/mcp.md#a-batch-in-a-conversation) the inventory names
  up to 200 entities. A call with `queries` says all this once, beside `results`,
  for the names that missed. An agent once got the same 25 of 69 names for every name it had
  asked about, and listed the files of the graph to see the others. A later miss in the same
  batch of a conversation leaves the names out and says so, because the agent has them.
  View misses return `viewCount`, `views`, and a `next` line guiding `get_view` with
  a listed id, or reading entities and requirements directly with `get_entity` or
  `load`. A view miss never suggests creating an entity. When the view inventory is
  truncated, the caller can refine the query to find an unlisted title. A bare empty
  list reads as "ask again", and models loop on it; the inventory and next step
  let the caller proceed.
- `read_section({ref, line?})`: one section's raw body and its child titles. A bare
  document name (`orders.md`, or `orders.md#`) reads the document's root section, the
  way a reader opens a file to see what it is about. The body is capped at 400 lines and
  16 KiB from `line` (default `1`); when more remains the reply carries `truncated:
  true`, `totalLines`, and `nextLine`. A single longer line returns a UTF-8-safe prefix.
- `get_entity({id, query?, offset?})`: one entity with its definition, stereotype, parent,
  children, attributes, mentions, requirements, relationships, and its derived state machine
  when one exists; `parent`, `stereotype`, `attributes`, and `children` appear only
  when set, so a review can tell an absent parent from an unknown one.
  The lookup sees the session's own staged entities, same as `search`.
  The mentions, the requirements, and the relationships list up to 30 entries each from
  `offset` (default `0`). A cut list makes the reply carry `truncated: true`, `nextOffset`, and
  the length of each list (`requirementCount`, `mentionCount`, `relationshipCount`). `query`
  takes words. The requirements and the mentions that say most of them come first, in their text
  or in the path of their section. A list longer than 30 leaves out what says none of them. In a
  large project one entity had 1,175 requirements. Its reply was larger than the agent could
  take, so the agent searched a file that held it, with the words that `query` takes.
- `get_view({id})`: one view with its members in order, its exclusions, query, and
  collapse list, the relationships among its members as the rendering draws them
  (`{a, b, type, cardinality?, count?}`, lifted where a member is hidden or
  collapsed), the path of its rendering under `derived/diagrams/`
  ([output layout](./diagrams.md#output-layout)), and `children`: the members that
  hold a [level](./concepts/levels.md#levels) of their own, each with the id of its
  level view. These are the drill-down links the rendering carries
  ([drill-down](./diagrams.md#drill-down)). `children` is computed from the
  containment tree and the [level views](./diagrams.md#level-views) at call time,
  never stored on the view.
- `diagnostics({lifecycle?, rule?, subject?, offset?})`: the diagnostics, `open` by
  default (`lifecycle` takes `open`, `resolved`, or `all`; `rule` and `subject` narrow
  further). One reply lists at most 50 entries from `offset` (default `0`); `count` is
  the number that match, and a cut listing carries `truncated: true` and `nextOffset`. Each entry carries id, rule, severity, lifecycle, triage, subjects,
  message, whether it carries an unanswered prompt, and `owner: harness` on the
  build's own bookkeeping rules (`goal-failed`, `ratification-pending`,
  `criterion-missing`, `unstable-*`), which no session resolves
  ([lifecycle](./model/diagnostic.md#lifecycle-and-triage)). Without a `rule`, those
  bookkeeping entries are counted per rule under `bookkeeping` rather than listed, and
  `rule` lists them: a novel compile's listing carried 222 `ratification-pending`
  entries, one per derived criterion, and Codex read it as a truncated wall that hid its
  three judgment findings. This is the read surface for
  document health; without it an agent can only learn diagnostic state by reading the
  out directory off disk.

MCP read tools: MCP read tools retrieve scoped graph and input evidence without staging graph mutations.

## Write tools

Write tools stage [mutations](./graph.md#mutations) into the open changeset. Every
staged mutation passes the [validation gates](./graph.md#validation-gates) when staged;
a mutating reply previews the goals the mutation will open
([bubbling](./reconciler.md#bubbling)) and re-renders the condensed status block. The
refusals below are a batch's. A [conversational edit](#conversational-graph-edits)
applies what the graph can represent and reports the rest as follow-ups.
A write call is all or nothing: a refused call stages nothing and leaves no trace in
what later calls see as staged (a `group_entities` that hits the mutation budget
midway stages neither the grouping nor any reparent).

- `upsert_entity({name, definition?, aliases?, scope?, stereotype?, parent?, attributes?, mention?, provenance?, note?})`
  → `{id, created}`. Keys on `name` plus `scope`, and `parent` joins the key when
  given; a match updates instead of duplicating. Without `parent`, exactly one entity
  with that name and scope may exist, whatever its parent; several matches is an error
  naming the candidates and asking for `parent`
  ([the natural key under containment](./concepts/identity.md#the-natural-key-under-containment)).
  Exactly one of `mention: {section, quote?}` (the quote provenance) or
  `provenance: {derived: {from, reasoning}}` (an entity the documents do not state,
  as [`abstract-entity`](./goals/abstract-entity.md) creates; `from` lists the graph nodes
  it follows from, never a section) is required; a session
  never stages a decree. In a conversation the
  [decision of a person](#a-decision-no-document-states) can stand in place of both.
  A mention without a `quote` takes the first sentence of the section that names the entity or
  one of its aliases. When none does, the call is refused. `stereotype` is free-form
  judgment. `parent` must resolve
  and keep the tree acyclic ([containment](./model/entity.md#containment)).
  `attributes` are `[{name, type?, value?, provenance?}]`, keyed by `name` within the
  entity; an attribute without its own provenance takes the call's quote. A name
  variant of an existing entity is rejected toward reusing that entity and recording
  the wording as an alias; a `note` overrides and is kept on the new entity as
  `distinct_from`, so the pair is never asked about again. A name that looks like syntax rather
  than a concept is rejected unless `note` explains it
  ([what is an entity](./model/entity.md#what-is-an-entity)); a name starting with an
  article passes when a document writes it capitalized mid-sentence ("upstairs at The
  Lantern Room"), since the article is then part of a proper name. Omit `scope` unless the
  documents explicitly name a bounded context.
- `update_entity({id, name?, definition?, add_aliases?, remove_aliases?, stereotype?, parent?, remove_parent?, attributes?, remove_attributes?})`:
  a rename keeps the id. `add_aliases` records a wording; `remove_aliases` takes one
  back, so a session repairs an alias it judged unsupported instead of leaving an
  invented wording in the graph. `remove_parent: true` takes the entity out of the
  containment tree: the judgment skill keeps a generic rule-carrier (Department beside
  Operations, Sales, Finance) parentless, and a session that had set one could not
  undo it, since the contract forbids an empty string as a value. `attributes` upserts by name; attributes not named
  stand. `remove_attributes` takes attributes away by name: one the documents state no
  longer, or the old name of one that `attributes` records under another name in the same
  call. A name the entity does not have is refused, and the refusal lists the ones it has.
  A call that gives no field to change is refused.
  `parent` obeys the same gates as on create. No gate compares `parent` with committed
  `composition` edges: composition consistency is the `containment-mismatch`
  [check](./compilation.md#checks).
- `retract_entity_mention({id, section, quote, reason})` removes one
  entity mention from the graph without changing prose or other mentions.
  `source: {doc, section, quote}`, as [`get_entity`](#read-tools) shows a mention, stands
  for `section` and `quote`.
  It preserves independent requirements, attributes, and provenance. A mention
  supplied by a live requirement cannot be retracted independently: the refusal names
  the requirement. Take the entity off it, delete it, or relocate it instead. The normal
  orphan sweep still applies.
  The call must name one current mention and the reason must be nonempty. A call that
  names none, or several, is refused with the mentions the entity has.
  Use `edit_graph` to combine independent mention retractions with asset
  classification. A failed edit rolls the transaction back.
- `delete_entity({id, reason})`: in a batch, rejected while any requirement references
  the entity or any entity names it as `parent`; the error lists them. The batch's own
  staged work counts: a requirement it deleted, or pointed at another entity, references
  this one no longer. In a
  [conversational edit](#conversational-graph-edits) it applies: the children move to
  the entity's parent, and each requirement that names it dangles. A dangling reference
  from a requirement, a criterion, a view, a transition, or a `from` list is a
  `view-member-gone` or `node-deleted` finding at the next derivation
  ([change records](./graph.md#change-records)), and [`retrace`](./goals/retrace.md)
  derives. The reply says so.
- `merge_entities({keep, absorb, reason})`: the store rewires every reference
  (requirement `entities`, `edges`, `transition.subject`, entity `parent`, view
  `members`, `excluded`, `collapse`, diagnostic `subjects`, provenance `from`),
  unions aliases, mentions, and attributes, and leaves a redirect. A merge that would
  make the survivor its own ancestor is rejected. See [mutations](./graph.md#mutations).
- `upsert_requirement({statement, entities, section?, quote?, provenance?, edges?, transition?})`:
  the store mints the id; any id supplied is ignored. Exactly one of `section` plus
  `quote` (the source) or `provenance: {derived: {from, reasoning}}` is required.
  Idempotency comes from the natural key (the source section plus the
  punctuation-insensitive `statement`; a derived requirement keys on the statement
  within its `from` set), resolved the moment the call is staged, against the store and
  the session's own staged statements alike
  ([identity](./model/requirement.md#identity)). A match returns the existing id with
  `updated: true` and refreshes its `statement` and `quote` in place, never minting a
  duplicate; the model sees the resolution, not a misleading fresh id. A statement
  re-extracted from the same source sentence whose content subsumes or is subsumed by
  the existing statement is the same fact reworded: it also updates in place, and the
  reply carries `matched` with the statement it landed on. Subsumption is tight: the
  longer statement adds at most two content words to the shorter and adds no negation
  (`not`, `never`, `no`, `unless`, `except`, `otherwise`, `cannot`), so "An Order is paid within
  21 days of placement" and "When an Order is not paid within 21 days of placement,
  Orderly cancels it", two facts from one sentence, stay two requirements. The words
  compare with the obligation modals (`shall`, `must`, `will`) set aside and a plural
  or verb ending (`-s`, `-ies`) reduced, so "the system empties the Cart" is "the system
  shall empty the Cart" restated, not a second requirement. An added `cannot`, `can`,
  `may`, `should`, `might`, or `could` blocks the match like a negation: a permission
  or a recommendation is not the obligation. A stale
  anchor in the same section whose statement subsumes or is subsumed by the new
  statement resolves the same way, so re-recording a reworded statement lands on the
  anchor's id; there the dead quote is the signal, so any subsumption counts. `edges` are `[{a, b, type?, cardinality?}]`,
  directional, both ends among `entities`, `cardinality` the multiplicity at `b` (how
  many `b` per `a`) ([edges](./model/requirement.md#edges)).
  `transition` is `{subject, from, to, trigger?, guard?}` with `subject` among
  `entities` ([transition](./model/requirement.md#transition)). Real revisions go through
  `update_requirement`.
- `update_requirement({id, statement?, entities?, edges?, transition?, remove_transition?, section?, quote?})`:
  a revision keeps the id. A field given replaces the stored one whole. A call that gives
  no field to change is refused. `section` plus
  `quote` re-anchor the provenance; the quote must locate verbatim in the section.
  This is the path for a stale anchor whose statement changed meaning: new
  `statement`, new `quote`, same id. Omitting both leaves the anchor untouched, which
  is what a call that only adds an entity reference or declares `edges` wants. Passing
  the `statement` as the `quote` is the common miscall, so every rejection on
  `section` or `quote` names the requirement's existing anchor and says to drop the
  two fields when only `entities`, `edges`, `transition` were meant to
  change. Under an [`abstract-entity`](./goals/abstract-entity.md) goal a re-point is
  a swap: `entities` may replace the goal's target with a sub-entity and never drops
  another entity the statement names (`entities-dropped`); the refusal carries the
  list to send, the stored entities with the target swapped for the sub-entity.
  - An entity taken off `entities` takes the stored edges that name it along, unless the
    call gives `edges`. After such a swap those edges name the sub-entity instead.
  - The subject of the stored `transition` stays on the list, unless the call gives
    `transition` or takes it off. `advice` says so.
  - `remove_transition: true` takes the stored `transition` off, for a sentence that states
    no change of state any more. It wins over a `transition` in the same call.
  - An empty `edges` list takes every edge off, unless another field of the call is empty
    too ([validation and errors](#validation-and-errors)).
- `delete_requirement({id, reason})`: allowed while views or `from` lists reference the
  requirement; the references left dangling derive `retrace`. The mentions its entities had
  through it go with it ([derived data](./graph.md#derived-data)), and so does a
  [placement](./alignment.md#what-applies-and-what-is-proposed) that was pending for it.
- `place_anchor({id, section, quote?, reevaluate})`: move one anchor (a requirement's
  source, or every proposed mention of an entity) to `section`, in a
  [`place-anchors`](./goals/place-anchors.md) session, or in a conversation for any
  pending placement. A `quote` must locate
  verbatim in the section and replaces the stored one; omitted, the stored quote stays.
  An entity with several proposed mentions takes the section alone, each mention
  keeping its own quote. A placed requirement carries the mentions derived from its
  source with it. A stored quote that does not locate in the new section leaves the
  anchor stale, and the target section's
  [`reconcile-section`](./goals/reconcile-section.md) goal lists it; a target section
  whose text differs from `sources/` reconciles anyway, moved statements included.
  `reevaluate: true` records pending reevaluation. The target
  `reconcile-section` goal re-reads the anchor even when the quote locates.
  The `id` must be one of the batch's proposals, and in a conversation one with a pending
  placement (`unknown-anchor` otherwise).
- `orphan_anchor({id})`: leave one proposed anchor homeless; it stays a stale anchor
  on its old document while that section still exists, for the
  [`reconcile-section`](./goals/reconcile-section.md) goal there to re-record or
  delete. The [sweep](./graph.md#the-sweep) behind the commit removes a vanished source
  location once no pending placement protects it. It records `requirement-deleted`
  only when no other source or independent provenance remains. The sweep also
  prunes vanished mention anchors. Same `id` rule. A later decision of a batch about an
  anchor replaces the earlier one.
- `report_diagnostic({rule, severity, subjects, message, reasoning?, prompt?})`. `rule`
  is one of the judged rules: `contradiction`, `duplicate-entity`,
  `duplicate-requirement`, `missing-link`, `ambiguity`, `lint` for violations of the
  project's own [lint rules](./project-settings.md#linting), `decision` for a choice
  the documents leave open, or `nonconformant-instance` for an instance whose values
  or links its type's statements rule out. Free-form rule names are rejected, so
  findings stay comparable across builds ([rules catalog](./model/diagnostic.md#rules-catalog)).
  Keys on rule plus subjects (`invented-choice` adds the choice sentence to the key):
  re-reporting the same finding updates it. `reasoning` (why this severity) is optional.
  `prompt`
  attaches a question with suggested resolutions
  ([prompts](./model/diagnostic.md#prompts)); a `decision` requires one. Its gates: at
  most 4 options, each with a `label` and exactly one of `edit` or `answer`, an
  `edit`'s `old_text` must locate in its section when non-empty, an `edit` names its place
  with `doc` and `section` or with the `subject` whose quote it changes, and each of an
  `edit`'s `facts` (`{id, field, value}`, the fact changes the rewrite implies) names a
  requirement quoted from that section and passes the gates `update_requirement` runs
  on the field. A diagnostic with an
  unanswered prompt opens the blocked [`answer`](./goals/answer.md) goal. The reply
  carries the finding's `id` (a re-report answers with the id it updates), and the
  session's own staged findings are visible to `diagnostics` and `resolve_diagnostic`,
  and to `update_diagnostic` on servings that expose it.
- `update_diagnostic({id, prompt})`: replace the prompt on an open diagnostic (pass
  `null` to remove it). The finding itself is edited through `report_diagnostic`'s
  natural-key upsert; this tool only maintains the question. Never touches a human-set
  `answer` or `triage`.
- `resolve_diagnostic({id, reason})`. Refused on a harness-owned rule
  (`goal-failed`, `ratification-pending`, `criterion-missing`, `unstable-*`), naming the
  owner: a person or the build settles those (a `criterion-missing` clears when a
  [`derive-criteria`](./goals/derive-criteria.md) goal lands a criterion) ([lifecycle](./model/diagnostic.md#lifecycle-and-triage)).
- `set_coverage({section, state, note?})`: `state` is `covered` or `non-normative`.
  `non-normative` requires the `note`; a placeholder note (`<nil>`, `none`, `n/a`)
  counts as absent. `non-normative` is rejected for a section that already yielded a
  requirement, in the store or in this session's own staged work: the mark and the
  statement contradict each other, and the statement is the evidence. One that this
  session deletes is no evidence. The rejection names the statements and asks for
  `covered`. A repeated call for the same section
  within one session replaces the earlier mark: a changeset carries at most one
  coverage mark per section. For prose, a `covered` claim requires a requirement
  or criterion sourced from that section. The `done` gate enforces it
  ([coverage](./compilation.md#coverage)).
  A `code-block` reference (`docs/steps.md#/steps/code-block-1`) resolves to the
  containing section. Its parent's one mark covers the block. A source diagram
  keeps its own section reference and goal
  ([section tree](./parsing.md#section-tree)).

There is no write tool for relationships or state machines. They are
[derived data](./graph.md#derived-data), recomputed on every commit from requirement
`edges` and `transition`. Diagram analysis also reads criteria and containment.

- `upsert_criterion({requirement, statement, kind?, measure?, given?, when?, then?, entities?, section?, quote?, provenance?})`
  → `{id, created}`: the observable evidence one requirement is met
  ([criterion](./model/criterion.md)). Keys on `requirement` plus the
  punctuation-insensitive `statement`. Exactly one of `section` plus `quote` (a stated
  criterion: a test case, an example, a threshold bullet, or descriptive prose
  supporting the whole observation, quoted verbatim from its own section) or
  `provenance: {derived: {from: [the requirement id], reasoning}}` (a
  criterion the documents do not state, ratified toward prose). `kind` is `positive`,
  `negative`, `boundary`, or `quality` with `measure`. A new criterion without a `kind` is
  `positive`, and one that exists keeps its own. Refused: a `requirement` that
  does not resolve (`unknown-requirement`), a statement equal after normalization to
  the requirement's or to any other requirement's (`criterion-restates`, naming the
  requirement it restates), a quote that does not locate.
- `update_criterion({id, statement?, kind?, measure?, given?, when?, then?, entities?, section?, quote?})`:
  a wording or kind repair; the id and the owner stay. Pass `section` and `quote`
  together to link a pending derived criterion to existing supporting prose without
  editing that prose. The quote must locate verbatim. This clears derived provenance
  and resolves its ratification proposal (or removes that member from a shared
  proposal). On a criterion that already has a quote, `section` and `quote` replace it.
- `delete_criterion({id, reason})`: a criterion the documents no longer support.

MCP write tools: MCP write tools stage, validate and commit changes to authored graph facts and their provenance.

### Grouping tools

Two write tools in the graph group build and unbuild
[levels](./concepts/levels.md#levels). A [grouping](./concepts/levels.md#groupings) is
an entity with derived provenance from its members and no mentions. Each tool stages
one changeset under the same gates as the other write tools. They serve the fan-out
variant of [`abstract-entity`](./goals/abstract-entity.md)
([fan-out](./reconciler.md#fan-out)).

- `group_entities({name, definition, members, stereotype?, reasoning})` → `{id, moved}`:
  stage one derived entity and reparent every member under it, as one changeset. The
  new entity takes provenance `derived` with `from` exactly the `members` and
  `reasoning` why, the members' shared current parent as its `parent` (none for a
  grouping at the [scope root](./concepts/levels.md#the-scope-root)), and the
  members' scope. `stereotype` comes from the existing vocabulary or is omitted;
  there is no grouping stereotype. Gates: at least two `members`; every member
  resolves; all members share one current parent (a grouping never crosses levels);
  `name` passes the `near-duplicate` gate against existing names, the same gate as
  `upsert_entity` ([validation gates](./graph.md#validation-gates)), so a lookalike
  of an existing area reuses that entity ([naming](./concepts/levels.md#naming));
  the refusal's advice follows where the lookalike sits: a sibling of the members
  that already holds children is the area, and the members move under it; a sibling
  with no children is a peer that carries the area's word, never the members'
  parent, so the grouping takes the heading's name; a lookalike elsewhere in the tree
  names another level's concept, and the grouping qualifies its name, since a move
  under it would cross levels; `definition` and `reasoning` are non-empty. The reply
  carries the new `id` and `moved`, the member ids reparented under it.
- `dissolve_entity({id, reason})`: the inverse, for a grouping with derived provenance
  and no mentions. Its children reparent to its parent (they become parentless when
  the grouping was at the scope root), and the entity tombstones with a redirect to
  its parent. Refused on an entity a document states (`stated-entity`): revise the
  documents instead. Refused in a batch on an entity that requirements reference
  (`not-a-grouping`), counted as for `delete_entity`.
  The deterministic sweep applies the same operation to a derived
  grouping left with fewer than two children ([the sweep](./graph.md#the-sweep)). On
  an entity this session staged and has not committed, the call withdraws it from the
  changeset instead: the create, every move under it, and every requirement re-pointed
  to it drop, so a sub-entity created and then found empty leaves nothing behind. The
  reply names what dropped (`withdrawn`).

`update_entity`'s `parent` stays the single-move path: one child under one new parent,
under the same gates.

## View tools

Every view is an explicitly authored diagram definition. All catalog kinds are
editable and deletable. Mutations stage behind the normal session gates.

- `upsert_view({kind, title, purpose, members?, query?, collapse?, excluded?,
  area?, description?, relationships?, labels?, notes?, groups?, layout?,
  fragments?, links?, section?, quote?, decision?, reasoning})` searches kind and
  normalized title, then creates or updates one diagram. Source section and quote
  record quoted authorship; model choices record derived sources and reasoning.
  Human decision provenance is available on the explicit writable chat path.
- `update_view({id, title?, members?, add_members?, remove_members?, query?,
  collapse?, exclude?, clear_excluded?, purpose?, description?, area?, relationships?, labels?,
  notes?, groups?, layout?, fragments?, links?, reasoning})` edits the authored
  definition. Empty lists clear collections. An empty `members` with a nonempty
  `add_members` or `remove_members` counts as omitted. A nonempty `members` with
  either nonempty delta is refused. `clear_excluded: true` clears prior exclusions
  before applying `exclude`, so an empty list can remove all exclusions. Omitted
  fields remain unchanged.
- `delete_view({id, reason})` deletes the definition and its rendering, never its
  semantic facts. No recomputation recreates it.
- `list_views({entity?, area?, kind?, offset?, limit?})` returns bounded summaries
  and definitions. Entity matching includes participation and area context.
- `list_diagram_suppressions({})` reads active or expired decisions and measures.
- `suppress_diagram_coverage({id, reason, expectedAreaHash?})` stages a reasoned
  decision for a heuristic finding. Source-backed obligations cannot be waived. The
  decision holds for the area as the session reads it. With `expectedAreaHash` an area with
  another hash refuses it (`area-moved`), and the error shows the current one. The
  [page](../frontends/gui.md#api) of a person can be older than the graph.
- `unsuppress_diagram_coverage({id, reason})` removes the decision.

Diagram review receives view mutations and suppression tools for its area.
Curation, splitting and retrace retain their view mutation slices. Diagram reads
are available in every read surface and never expand mutation authority. Loading
`diagrams` supplies selection guidance, not permission to edit.

The editor exposes these same gated operations through the explicit human
[`POST /api/diagrams/edit`](../frontends/gui.md#api) endpoint. It does not call a model.

## Goal tools

Every session sees the goal tools. They record goal resolutions in the journal; a
resolution of a kind that ends in a judgment also writes that judgment as a decision
under `graph/decisions/` (`rejudge-pair` a pair, `review-entity` a review,
`conform-instance` a conformance, `declare-edges` judged not structural a structure,
`dedupe-candidates` kept apart a lookalike), so the next derivation stops finding the
work ([what needs building](./graph.md#what-needs-building)). They stage no other
graph mutation ([resolving, failing, parking](./sessions.md#resolving-failing-parking)).

- `mark_goal_done({goal, justification, evidence?})`: claim one goal of the batch
  resolved. `justification` is mandatory and concise, one or two sentences of why the
  goal is complete; the journal records it and `jazyk ripple` shows it beside each
  step. A longer one refuses nothing. The journal keeps its first 600 characters. The
  serving validates the claim against the goal kind's gate when staged and
  again at commit, and rejects a false one with the gate named (each gate is stated on
  the kind's page under `goals/`). The ledger kinds read the landed ledger, never the
  changeset: a [`bind`](./goals/bind.md#gate) claim needs a current row recorded by
  `record_binding`, a [`generate`](./goals/generate.md#gate) claim a record with the
  live `factHash`, existing files, and `run_tests` run since, a
  [`verify`](./goals/verify.md#gate) claim a verdict standing on a current row; the
  rejection (`bind-gate`, `generate-gate`, `verify-gate`) names what is missing and
  the call that lands it. `evidence` carries what the gate reads for kinds
  that ask for it, one shape per kind: [`rejudge-pair`](./goals/rejudge-pair.md)
  `{verdict: duplicate | contradiction | consistent, carried_by?}`;
  [`review-entity`](./goals/review-entity.md) `{definition: current | refreshed,
  lookalikes: [{id, verdict: merged | separate, reason}], unreferenced: [{id, verdict:
  referenced | word-match, reason}], diagnostics: [{id, verdict: stands | resolved |
  refiled}], parts: [{id, verdict: parented | edge-fixed | kept, reason}], lint:
  [{rule, verdict: clean | filed}]}` (one entry per item the hints list; omit a list
  the hints leave empty, and `lint` when the project declares no lint rules; an empty
  list is a placeholder, as everywhere); [`declare-edges`](./goals/declare-edges.md)
  `declared` or `not-structural`; [`dedupe-candidates`](./goals/dedupe-candidates.md)
  `merged` or `separate`; [`curate-view`](./goals/curate-view.md) `[{id, verdict:
  added | excluded}]`, one per matched node; [`conform-instance`](./goals/conform-instance.md)
  `{attributes: [{name, verdict}], links: [{to, verdict, carried_by?}]}`, one per
  declared attribute and per link; [`derive-criteria`](./goals/derive-criteria.md)
  `{requirements: [{id, criteria: [ids], verdict: complete | stated-only |
  open-question}]}`, one per listed requirement; the other kinds read the staged work
  alone. Each entry the page's gate requires is checked against the staged work, and a
  missing or unbacked one is refused with the rule the page names (`*-unjudged` for a
  listed item without a verdict, `*-unbacked` for a verdict the staged work does not
  carry), since a model checks exactly what the evidence names. The tool's description
  carries the same list, so the shape is never guessed. A goal outside the batch is
  rejected.
- `settle_pairs({verdicts: [{goal, verdict, justification, severity?, message?,
  reasoning?, prompt?}]})`: one claim for several `rejudge-pair` goals, served in the
  [`rejudge-pair`](./goals/rejudge-pair.md#tools) slice only. Each entry is one
  pair's verdict and does what the single calls it stands for would do, under the
  same gates:
  - `consistent`: stages nothing, marks the goal done with the justification.
  - `duplicate`: stages a requirement merge and marks the goal. The first side
    survives; the merge preserves source locations from both sides and ends the finding
    that ties them. The same rule applies to pairs from one document or several documents.
  - `contradiction`: stages a `contradiction` diagnostic on the pair with the entry's
    `severity` (`error` or `warning`, required), `message` (required), `reasoning`,
    and `prompt`, then marks; when an open `contradiction` already names both sides
    (filed by an earlier batch, or by this session against a statement it was not
    paired with), that one carries the verdict, no second is filed, and the entry
    needs only `goal`, `verdict`, and `justification`. A new one resolves an open
    `duplicate-requirement` that names only the two.
  - `resolved`: resolves every open `contradiction` or `duplicate-requirement`
    diagnostic naming both sides, the justification as the reason, then marks. A
    pair with no such diagnostic is refused (`no-pair-diagnostic`); a refile after a
    resolve is a `report_diagnostic` call.

  The reply lists one result per entry, in order: the goal, the verdict, and the
  diagnostic ID it staged or resolved, the surviving requirement ID for a merge,
  or the violated rule and the repair. An entry
  the gate refuses stops nothing: the other entries land, and a refused entry leaves
  nothing staged. Nothing outside the batch's own goals is accepted, and a goal of
  another kind is refused (`wrong-kind`). Each accepted entry records one resolution
  with its own justification and evidence, so the journal's `resolved_goals`, the
  `goal` trace events, and `jazyk explain` keep one entry per goal, as with
  `mark_goal_done`. The repeated-call guard counts per accepted entry
  ([repeated calls](./sessions.md#repeated-calls)).
- `evidence` may arrive as a JSON string: the tool parses it
  before the gate reads it, and a refusal says what shape arrived (a bare array, a
  string that is not JSON, an object with other keys), since a local model once met the
  same `bad-evidence` line for every shape it tried.
- `mark_goal_failed({goal, reason})`: always available. A goal that cannot be
  accomplished (documents too deeply contradictory, a target that no longer makes
  sense) must be failable, or the board fills with dishonestly resolved goals. The
  reason is a sentence saying what blocked the goal; a placeholder (`placeholder`,
  `TODO`, under twelve characters) is refused as `bad-reason`, since a failed
  mandatory goal holds convergence and one once landed by a slip. The commit files a
  `goal-failed` [diagnostic](./model/diagnostic.md) on the goal's target with the
  reason, so the failure surfaces on the thing itself everywhere it renders. The
  failed goal stays closed while the diagnostic applies. A failed mandatory goal holds
  convergence; a failed optional goal is recorded and stands
  ([parked and failed](./reconciler.md#parked-and-failed)).
- `load_skill({name})` or `load_skill({names: [...]})`: load one or several
  [skills](./sessions.md#skills) from the status block's index. Batch results name
  each skill and return its payload or error independently. A failed entry does not
  prevent other requested skills from loading. Already delivered skills return a
  reference without repeating their text. The registry constant `skills-per-session`
  sets the cap; a refusal names the cap and the skills already rendered.
- `done({summary, goals?, checkpoint?, beginNext?})`: end the session and request commit. `goals`
  supplies final claims as `{goal, justification, evidence?}` entries, where `id` can stand
  for `goal`. Each runs
  the same gate as `mark_goal_done`. Use it to resolve the final goals and commit
  in one call. A repeated goal or an invalid claim refuses the call. The refusal names every
  problem, and [the claims that hold are kept](./sessions.md#commit), so the next `done` needs
  only the ones that change. Earlier staged work and claims stay available for repair.
  `checkpoint: true` saves valid
  staged work and accepted outcomes while unclaimed goals remain open. Runs the batch
  gates per goal kind: every goal of the batch marked done or failed, every stale
  anchor addressed (its quote locates again, or a staged mutation
  re-records, revises, or deletes it), every proposal decided, every dirty section carrying a
  coverage mark, staged or already recorded, and every `covered` claim honest. Failed goals
  and the ones a checkpoint leaves open
  [keep theirs](./sessions.md#commit) for later. A gate
  failure leaves the changeset open and names the repair. Goals neither marked done
  nor failed when `done` commits park. A session ending without `done` retains staging
  without committing ([budgets](./sessions.md#budgets)). Over MCP, `beginNext: true` claims the next
  ready batch in the same call ([compilation tools](#compilation-tools)). `done` is
  exempt from the repeated-call guard, so repairing a rejected `done` is legitimate.

## Chat tools

The [chat serving](../frontends/mcp.md#toolsets) carries tools built for a conversation
about the project. They are not in any session's toolset: they stage the human paths
(dual write, decree, ratification, answer) that sessions never take.

Native and hosted chat expose `release_work({stage, select?, setId?})` for an explicit user
request to generate. It records approval for the current stage without
changing manual modes. It does not approve ratification, diagnostic answers,
credentials, or publication. A compile needs no approval. For the stage `compile` the tool
asks an attached agent to do it. See
[release handling](../frontends/mcp.md#the-control-plane-over-mcp).

Dual-write tools (see [ACP](../frontends/acp.md#dual-write-tools) and
[edit paths](./compilation.md#edit-paths)): a quote-provenanced fact lives in the prose,
so a chat edit moves the prose and the graph together, or not at all:

- `revise_requirement({id, new_text, statement?, entities?, edges?, transition?, section?,
  quote?, reason?})` replaces the selected verbatim source and its prose in one changeset.
  A requirement with multiple sources needs a `section` (`doc#section`). Give the exact
  `quote` when that section has several sources. Other locations stay attached. The update
  stores `new_text` as the selected source quote.
  - `statement`, `entities`, `edges`, and `transition` each replace the stored field, as in
    `update_requirement`. Without `statement`, a statement that repeats the old sentence
    follows the new one, and any other statement stays.
  - Without `entities`, the reply's `unnamed` lists the entities the old sentence named, the
    new one does not, and the requirement still lists ([edit
    replies](./follow-ups.md#edit-replies)).
  - The document's stored hashes absorb the edit ([mutations](./graph.md#mutations)). A stale
    quote is refused with the current section text as repair guidance.
- `add_requirement({doc, section, after_quote?, text, statement, entities})`: insert
  `text` into the section (after the located `after_quote`, or at the section's end)
  and stage the requirement sourced from it. The entities must exist; search before
  naming them.
- `retract_requirement({id, reason, section?, quote?})` removes the selected
  sentence and source in one changeset. A requirement with multiple sources needs
  a `section` (`doc#section`). Give the exact `quote` when that section has several sources.
  Other locations stay attached. Removing the last source from a quoted requirement deletes it.
  `retrace` derives where a view or instance referenced the deleted requirement.
- `edit_fact({id, field, value, note?, source?, provenance?, decision?})`: set one authored field on one node
  (`statement`, `edges`, `transition`, `definition`, `stereotype`, `parent`,
  an attribute's `type` or `value` as `attributes.<name>.type` or
  `attributes.<name>.value`, a view's `members`). When the fact is
  quote-provenanced and the person accepted a sentence rewrite in conversation, the
  call carries the accepted sentence as `note`: the serving locates the quote and
  commits the prose replacement with the graph mutation as one dual write. A
  requirement with several sources requires the exact `source: {doc, section, quote}`.
  The rewrite replaces only that source. Other sources remain attached. A graph-only
  edit requires exactly one of derived `provenance` or an explicit human `decision`.
  Model judgment uses derived provenance. A human decision records a decree.
  The edit carries a [ratification proposal](./model/diagnostic.md#ratification-proposals)
  and derives the blocked [`ratify`](./goals/ratify.md) goal. The compiler rewrites
  prose only after the person accepts the sentence. Ids,
  `created`, `updated`, `mentions`, and provenance itself are never edited directly.
- `retract_decree({id, reason})`: undo one decree. A node created by decree is deleted;
  a field decreed over a quoted fact returns to the prior value and source the decree's
  journal entry recorded. The open `ratify` goal closes.
- `bump_limit({id, limit, value, note?})`: raise one node's own threshold above the
  [built-in limit](./graph.md#per-node-bumps): `limits: {<limit>: value}` on the
  entity or view, recorded with decree provenance in the journal. The `limit` must be
  a registry name that applies to the node's kind, `value` positive. This is how a
  size goal is dismissed: the goal stops deriving until the count crosses the raised
  threshold.
- `answer_diagnostic({id, option?, text?})`: record a human answer the agent relays
  from conversation. An `edit` option applies as a dual write and resolves the finding
  before the tool returns (a ratification proposal's `edit` option also flips the
  fact's provenance to `quote` in the same changeset); an `answer` option or `text`
  records the reply and the tool's response carries the handling contract back to the
  calling agent. See [questions in chat](../frontends/acp.md#questions-in-chat) and
  the [`answer`](./goals/answer.md) goal.
- `answer_diagnostic({document, decision: accept | retract})`: the same tool for every
  open ratification proposal of one document, on the person's explicit decision
  ([by document](./goals/ratify.md#by-document)). The reply is
  `{document, decision, answered: [ids], open?: [{id, reason}]}`.

Project tools (see [ACP](../frontends/acp.md#project-tools)):

- `init_project({dir?})`: scaffold `jazyk.toml` and the starter layout. Offered only
  where no `jazyk.toml` exists.
- `update_project_settings({settings, baseHash})`: edits to the `workflow` and `gen`
  keys of `jazyk.toml`, rendered as minimal edits under the project lock and a
  configuration hash ([project settings](./project-settings.md)). The agent, executor,
  and model settings are not editable. `auto` for `workflow.compile` or
  `workflow.generate` is refused (`needs-human`): only a human switches a mode to
  `auto` ([control plane](./control-plane.md#modes-and-releases)).

Conversational MCP tools: Conversational MCP tools apply authorized document and graph edits with preserved provenance and scoped repair.

## Loop tools

The tools an agent uses while it implements a feature. Every writable chat serving lists
them without a [workflow skill](../frontends/agent-workflows.md). They need no batch, no
release, and no compile, and none starts a session. Each has a
[command line twin](../frontends/cli.md#jazyk-trace) with `--json`, for agents without MCP.

- `trace({paths?, query?, suggest?, base?, cursor?})`, a read: what implements a
  document, what a file is for, or what the current change touches
  ([trace tool](./trace.md#trace-tool)).
- `sync({links?, confirm?, components?, unlink?, refines?, requirements?, questions?,
  suggestions?, authored?, base?, dryRun?})`, a write: record links and mappings, confirm
  them, and report the follow-ups of the change ([sync](./trace.md#sync)).
- `follow_ups({scope?, kinds?, severity?, base?, cursor?, limit?})`, a read: what the
  change or the project left open
  ([reading follow-ups](./follow-ups.md#reading-follow-ups)).
- `dismiss({id, reason, undo?, base?})`, a write: accept one follow-up as it is, or close an
  answer you acted on ([dismissing](./follow-ups.md#dismissing)).
- `revert({generation})`, a write: undo one conversational graph edit
  ([undo](./follow-ups.md#undo)).

- Each takes an optional `setId` ([several sets](./trace.md#several-document-sets)).
- A read-only serving lists `trace` and `follow_ups`. A worker that holds one goal batch
  lists none of them.
- An argument a tool does not know is refused as `unknown-argument`. `sync` names it
  under `rejected` and records the rest.
- An open batch takes in what a loop tool records beside it. The agent has nothing to do for
  that, so the reply does not mention it.

## Agent tools

A Jazyk agent's conversational run carries five agent tools beside its serving's
tools: `spawn_agent`, `wait_agents`, `agent_status`, `message_agent`, and
`cancel_agent`. They start and manage [sub-agents](../frontends/subagents.md#agent-tools).
The [agent runtime](./agent-runtime.md#sub-agents) answers them; no serving lists
them, so an external agent never sees them. `agent_status` and `wait_agents` are
read-only. A sub-agent's [write scope](../frontends/subagents.md#write-scope) is
checked before any of its tool calls dispatch.

## Feedback tool

`report_feedback({kind, subject?, message})` is the model's channel back to jazyk's own
developers. It reports that a prompt, a skill, a tool, a schema, or an error message is
ambiguous, wrong, confusing, or missing something, not that the project's documents are.
The channel is the project's feedback log: locally each call appends one line to
`<set-id>/feedback.jsonl` in the project's [log directory](./jazyk-folder.md#logs),
outside the repository, and the reply names that `file`. Nothing is transmitted anywhere;
a hosted project's log is kept by its host
([host records](./hosted-runtime.md#host-records)). The tool description and
the serving instructions say so, since an agent whose own guard screens outbound data
once refused the call as an export to an external destination.
Findings about the documents are [diagnostics](./model/diagnostic.md); findings about
jazyk are feedback. [`jazyk compile`](../frontends/cli.md#jazyk-compile) prints what its own
sessions reported, and its report lists the entries in `feedback`, so nobody has to open the
log to notice them.

- `kind`: one of `ambiguous`, `wrong`, `confusing`, `missing`, `other`. An unknown value
  is recorded as `other` rather than rejected.
- `subject`: what the feedback is about, e.g. a tool name, an argument, an instruction,
  a skill.
- `message`: what was unclear and what would have helped. Trimmed to 4000 characters.

The tool never touches the graph. It stages no mutation, counts against no mutation
budget, and passes no gate beyond a non-empty `message`, so a confused model is never
bounced while asking for help. It is in every [toolset](#toolsets), including the
read-only MCP serving.

Each call appends one JSON line to the feedback log, with the payload plus the
references that identify the caller: the timestamp, the source (`session` or `mcp`), the
batch (the goal ids of the open batch, absent when none is open), the serving mode for an
MCP call, the model, the codec, the store generation, the run's transcript name, and the
MCP client name when one is known. The log is append-only and is never read back by the
compiler. The [GUI](../frontends/gui.md#feedback) renders its history.

A session records at most 5 feedback entries (an MCP serving, 5 per open batch, per
ledger claim, and across its calls outside both). Beyond
that the call is acknowledged without a record, so a confused model cannot flood the
log.

The reply is `{recorded, note}`. The note tells the model to continue with its best
judgment: feedback is not an escape from the goal.

## Spend tool

`report_spend({tokens, cached?})` records what an external agent's run billed for the
open batch. A session the embedded agent runs measures its own spend from the response
usage ([budgets](./sessions.md#budgets)); a session an external agent drives over MCP
([compilation over MCP](../frontends/mcp.md#compilation-over-mcp)) spends tokens only its
driver can see, so its journal entry carries none unless the agent says what it billed.

- `tokens`: the tokens the agent's endpoint billed for this batch, input and output of
  every round. A whole number above zero.
- `cached`: the input tokens among them the endpoint served from its prompt cache.
  Optional, at most `tokens`.

The figure is the agent's own report of its bill, never an estimate by jazyk; an agent
that does not know its usage does not call the tool. The reply is
`{recorded, tokens, cached}`. A second call in the same batch replaces the first: the
figure is the batch's whole spend so far, not an increment. At the batch's commit the
`session` entry's `tokens` and `cachedTokens` take the reported figure and
`tokensSource: agent` says where it came from ([journal](./graph.md#journal)), so the
cost report can count it apart from measured spend. The tool stages no mutation,
counts against no mutation budget, and passes no gate beyond the number check. It is in
every [toolset](#toolsets), the read-only servings included; outside an open batch it
is refused toward [`jazyk spend`](../frontends/cli.md#jazyk-spend), which stamps a
committed entry after the fact.

## Compilation tools

Compilation over MCP is goal-based: the agent claims goal batches from
[the board](./reconciler.md#goal-derivation), staging graph writes into an open
changeset exactly as an in-process session does. Several batches may be open per
serving ([compilation over MCP](../frontends/mcp.md#compilation-over-mcp)).

- `goals({full?, select?})` returns the board. The default compact reply summarizes counts,
  ready batches, and blocked goals. `full: true` lists every goal with its kind,
  class (`compile` or `gc`), `mandatory`, target, unit, `change`, `cause`, state, hints, and
  [readiness](./reconciler.md#readiness) (`ready`, or the blocking reason as a
  sentence), plus `gated` and `openBy` from the
  [control plane](./control-plane.md). The reply groups the ready goals into the
  batches the scheduler would form, each under its id. A batch id is
  `b<generation>-<n>`: the generation the board derives from and the batch's index
  within it. Batch ids are derived with the board, so a commit re-derives both and an
  id from an earlier generation names nothing. When no goal is open the reply carries
  the build [verdict](./compilation.md#convergence) with its counts instead; nothing
  to do is an answer.
- `begin_goals({batch?, goals?, select?, full?})` claims the named batch (`batch`, an ID from
  the `goals` reply) or the scheduled batch containing all named `goals`. The reply
  includes every goal in that batch. With neither selector it takes the next ready
  batch (the highest ready tier, one locality, filled to the context budget:
  [batching](./reconciler.md#batching)), and none of the backlog while changed sections wait
  to be read ([the control plane](../frontends/mcp.md#the-control-plane-over-mcp)). In a
  conversation `select` keeps it, and `goals`, inside
  [a part of the documents](../frontends/mcp.md#a-part-of-the-documents). A
  `batch` the current board does not hold is
  refused, and the reply carries the current batches so the agent picks again without
  a second `goals` call. The claim reloads the store, syncs section trees in memory,
  opens a changeset, and returns the batch id, its goals, the assembled
  [session prompt](./sessions.md#the-prompt) as `instructions`, and the initially
  [loaded set](./context.md#the-loaded-set) as `package`. In a
  [conversation](../frontends/mcp.md#a-batch-in-a-conversation) the reply is shorter. The serving's toolset for the
  batch is the union of its goal kinds' [toolsets](#toolsets). The first batch of a
  serving ships the agent contract, the goal contracts, and the active skills in full; later
  batches elide what the agent already saw. `full: true` repeats everything for a client that lost
  its context. Claiming a goal of the generate stage under a `manual` mode without a release is
  rejected `awaiting-release`. In a session's serving, which already holds its batch, the
  protocol line's `begin_goals({batch})` names that batch and answers with a short
  acknowledgement ([execution](./sessions.md#execution)).
  [Exact pair review scope](../frontends/mcp.md#exact-pair-review-scope) opens a
  caller-selected set of pair goals with verified evidence fingerprints.
- `stage({edits})`: stage several writes of the open batch in one call, e.g. everything one
  section states: its entities, its requirements, and its coverage mark. An agent that sent
  one call per fact once made ninety calls for twelve short sections, and wrote scripts to
  send them.
  - `edits` is an ordered list of `{tool, arguments}` with the batch's write tools.
  - An entry can instead hold [what one section states](#an-entry-for-a-section).
  - Each write stands alone and faces the gates it faces as a call of its own. `results`
    holds the replies of the accepted ones in order. A refused one stages nothing and comes
    back under `rejected`, as `{edit, at?, tool, error}` with the zero-based index of its
    entry. The others stay staged.
  - A write that names a refused entity waits for it. The batch keeps it, and stages it as it
    was sent once an entity with that name or alias is there. So the agent sends the entity
    alone. An entity never waits for itself: one that is refused again says why. `waiting` counts the kept writes by entity, e.g. `{"Link": 14}`, and `note` says
    that they are kept. An agent once had 58 writes held back by two refused entities. It
    read a list of their places and sent all of its 77 writes again.
  - A kept write that goes in answers in `results` with `waited: true`. One that is refused for
    a reason of its own then comes back under `rejected`, with `waited: true` and its section
    and statement in place of `edit` and `at`. It is kept no longer.
  - A write that the agent sends again itself replaces the kept one. The same statement or
    name makes it the same write.
  - A later write can name an entity an earlier one creates, by its name or by the id it will
    get, `ent:` and the name in kebab case.
  - `opens` lists the goals all of them will open, and the status block comes once. In a
    [conversation](../frontends/mcp.md#a-batch-in-a-conversation) the status block is left
    out. There `opens` lists only the goals that read a section, wait for a person, or
    [retrace](./goals/retrace.md) what a write took the ground from. The others are
    [backlog](./compilation.md#convergence) or start on request.
  - A session's own serving does not list it, because its batch comes with the toolset the
    [benchmark](../benchmark/benchmark.md) measures.
- `done({summary, edits?, leaveOut?, beginNext?})`: the same tool as in [goal tools](#goal-tools):
  run the batch gates, commit atomically, write the journal entry with `resolved_goals` and
  `opened_goals`, re-derive the board, and return `{committed, next}` naming the next
  ready batch. `beginNext: true` claims it in the same call and carries its
  `instructions` and `package` in the reply. The commit that
  [converges](./compilation.md#convergence) the graph, or leaves no open goal on the
  board (blocked and optional goals aside), claims nothing. It runs the deterministic tail
  ([checks](./compilation.md#checks), rendering, docsgen, verdict) and reports the
  verdict and the generation rows that became ready.
  - `edits` takes the last writes in the shape `stage` takes, so a small batch needs one
    call. They are staged first, and `staged` answers for them as `stage` does. After a
    commit it leaves the status block out, because the loaded set went with the batch. When one is
    refused nothing is committed. The accepted ones stay staged and the claims under `goals` are
    kept, so the next `done` sends only the refused ones again.
  - While a kept write waits, `done` commits nothing, keeps the claims too, and answers
    `edits-waiting`. With `leaveOut: true` it commits without the writes that wait, and `leftOut`
    counts them as `waiting` does.
  - `changedSince` says that a document
    [changed while the batch was open](./graph.md#a-document-that-changes-while-a-batch-is-open).
- `abandon_goals({reason})`: discard the selected own changeset. Its goals remain
  derivable. Only an identity-only lifecycle receipt remains.

### An entry for a section

An entry of `edits` can hold everything one section states:
`{section, entities?, requirements?, coverage?, note?, justification?}` in place of
`{tool, arguments}`. It stands for the ordinary calls, in this order, so every gate applies.
An agent that read twelve sections once wrote a script, because every call repeated the
section and every claim repeated the goal. E.g.:

```json
{
  "section": "docs/orders.md#/orders/totals",
  "entities": [{"name": "Order", "quote": "An order carries a total."}],
  "requirements": [{
    "statement": "An order carries a total.",
    "quote": "An order carries a total.",
    "entities": ["Order"]
  }],
  "coverage": "covered",
  "justification": "The one sentence of the section is a requirement."
}
```

- `entities` take the arguments of `upsert_entity`, with a `quote` from the section in place
  of `mention`. Without one, the first sentence of the section that names the entity is its
  quote. An agent that added an entity to four requirements had left the quote out, and all five
  writes waited for it. An attribute can carry a `quote` in place of its `provenance`.
- `requirements` take the arguments of `upsert_requirement` without `section`. Each can carry
  `criteria`, which take the arguments of `upsert_criterion` without `requirement` and
  `section`. So a criterion the section states needs no second call for the ID of its
  requirement.
- `coverage` and `note` are the `state` and the `note` of `set_coverage`. A `non-normative`
  section without a `note` takes the `justification` for it.
- `justification` marks the section's goal done, as `mark_goal_done` does. The claims come
  after every write of the call, so the order of the entries does not matter. An entry of
  which a write other than an entity was refused claims nothing. A repair of a stale anchor is
  an ordinary entry.
- Its result is `{section, entities, requirements, criteria, coverage, goal}` with the IDs,
  and leaves out what the entry did not hold. `notes` carries what else the replies said, each
  with its `at`.
- A refused part names its place, e.g. `"at": "requirements[2]"`. It is sent again alone, under
  the same `section` and with the `justification`. A refused requirement takes its criteria
  with it. A refused criterion is sent again within its requirement, which stays as it is.
- When all that an entry lacks is an entity, its claim waits with the parts that name it, and is
  taken with the last of them. An agent once sent the refused entity alone, as told, and then
  learned that the justification of the section had been dropped.
- `accepted` counts every part that was staged.

## Generation tools

[Generation](../consumers/gen.md) is a workflow over the graph, so its steps are tools
too. Any agent that speaks MCP can be the generation worker; `jazyk gen` is one such
worker in-process (the [`generate`](./goals/generate.md) goal; its session runs in
the `generate` serving, see [toolsets](./sessions.md#toolsets)). These tools read the graph and the
[ledger](../consumers/gen.md#the-ledger) (`gen/`); they never mutate the
graph. An agent may edit deliverable files with its own tools. When the profile sets
[`serve_files`](./project-settings.md#acp), the serving adds `read_text_file`,
`write_text_file`, `list_files`, and `search_files`, sandboxed to the deliverable
([file and command tools](./goals/generate.md#file-and-command-tools)). The sandbox
holds after symlinks resolve: a path is relative, carries no `..`, and its deepest
existing ancestor canonicalizes under the canonical deliverable directory, so a link
inside the deliverable that points outside is refused (`bad-path`) like `..` would be,
and neither `list_files` nor `search_files` walks it. A path that starts with the deliverable directory's
own name while the deliverable holds no directory of that name is normalized under
the root, and the reply's `note` says so
([file ownership](../consumers/gen.md#file-ownership-and-conventions)).
The file inventory includes `.github` and `.gitignore` within the selected source
scope. Other hidden paths keep the shared
[file-role exclusions](./document-sets.md#matching-and-file-roles).
For named document sets, the deliverable root is the project root. File tool paths
are project-relative, including Source subdirectories. `deliverable/index.html`
stays `deliverable/index.html` when Source includes `deliverable/**`. A quoted
Markdown link is relative to its document; use the package's `referencedAssets.path`
for a file tool call. The served schemas name the current path root. A direct tool
session with an explicit deliverable directory keeps paths relative to that directory.

- `generation_tasks({entity?})`: entities whose facts differ from the ledger, the targets of
  the open `generate` goals: `{entity, reason, changed, ready, blockedBy?}` where
  `changed` lists the requirement ids added, removed, or reworded since the entity was
  last generated and `blockedBy` is the board's readiness reason for a row that is not
  ready (its graph or criteria work is open, or a release). `begin_generation` refuses a
  row that is not ready with the same reason (`not-ready`).
- `begin_generation({entity})`: the full package for one entity: the instructions (the
  generation contract: both halves per entity, traceability markers, the two test
  kinds, the parts protocol), the entity's loaded set, its requirements in generation
  groups (by component where containment exists), the change diff, the deliverable
  directory, the `factHash`, the manifest of already generated files with what each
  holds, and the deliverable's
  [medium](../consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated)
  and build. Layout, file names, and run commands are the worker's choices, recorded
  in the manifest; the medium is not, it is already decided, or the package carries
  `mediumNote` asking the worker to decide it first with `record_medium`. Opening
  records the current entity for this serving and makes the worker visible. Other
  workers can open the same entity. A conflicting later recording is refused.
  An owned generation batch receives the full generation and execution contracts
  in its opening prompt. Its replies omit those repeated instructions, including
  when the worker reopens a different entity. The current package data remains.
  A standalone serving carries both full contracts.
- `record_medium({form, produced, toolchain?, artifact?})`: record what the
  deliverable is made of when no session has
  ([the medium](../consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated)):
  `produced` is `written` or `built`, `artifact` is required when built. Replaces an
  earlier decision until an entity is generated, refused (`medium-settled`) after.
- `record_generation({entity, factHash, manifest, choices?})`: record the entity
  generated. The worker writes the deliverable files itself; the `manifest` binds
  them to the graph: `{files: [...], supportFiles?: [...], tests: [{requirement, criterion?, kind,
  label, artifact, name, run, cwd}], build?, tasks?}`, `supportFiles` the deliverable-wide
  files ownership never applies to
  ([file ownership](../consumers/gen.md#file-ownership-and-conventions)), `tasks` the
  saved task ids the generation uses beyond its tests, which keeps a session-owned
  utility task from being [swept](../consumers/gen.md#session-tasks-are-swept-when-unused). A `files`
  path an entity outside the entity's component group records is refused
  (`bad-manifest`) naming the owner, and so is a `files` list with no implementing
  file while a requirement of the entity has no row naming one. A path that restates
  the deliverable directory's name is normalized under the root and named in the
  reply's `note`. Marking strips every single-line marker comment from the
  manifest files and records each as an anchored site on its requirement's row
  ([traceability](../consumers/gen.md#traceability)), then updates both ledger maps
  and [prunes rows](../consumers/gen.md#deletion-prunes-the-ledger) whose requirement
  left the graph; the `generate` goal's gate reads the landed record. A criterion
  entry names both `requirement` and `criterion`. It creates or refreshes that
  criterion's test declaration with no invented verdict. A current bound test keeps
  its artifact, selector, kind, and assertions. Its `run` and `cwd` may change to a
  shared suite task, clearing evidence until the same selector runs again.
  Missing or stale required tests keep the generation gate open;
  programmatic evidence still comes from `run_tests`. Recording one entity does not
  require an immediate test run. Finish the related source changes in the assigned
  batch, then run the shared suite at a useful execution milestone. `choices` lists
  what the worker had to invent, each `{choice, scope, reasoning, requirements?}`,
  recorded as [`invented-choice`](../consumers/gen.md#invented-choices) diagnostics
  graded by scope. A `factHash` that no longer matches the live graph is recorded but leaves the
  entity pending, so a graph that moved mid-goal is never masked.

## Binding tools

[Binding](../consumers/bind.md) creates the ledger rows generation and verification
work from. Same worker model as generation: the agent searches and edits with its own
tools; jazyk holds the ledger. These tools never mutate the graph.

- `binding_tasks({entity?})` (rows sorted by entity with a `byEntity` count, since generation
  works per entity and a session once bound an entity's rows by hand to make its task
  useful): requirements owing a binding, the targets of the open
  [`bind`](./goals/bind.md) goals, with a deterministic `reason` from
  [when binding runs](../consumers/bind.md#when-binding-runs). Requirements that a
  [link settles](./trace.md#what-a-link-settles) are not listed.
- `begin_binding({requirement, deferInstructions?})`: the package for one requirement: the instructions
  (the [bind contract](../consumers/bind.md#the-bind-goal): search before write, both
  directions get a test, the two test kinds, falsifiability, the naming scheme), the
  statement, quote, and hash, the loaded set, the deliverable directory, the decided
  [medium](../consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated)
  and build when they exist, the test conventions already recorded in the ledger, and
  `existingTests`, the deliverable files that name the requirement by id, slug, or
  statement hash (a test left under an earlier id is found here, never by hand).
  An owned worker batch receives the execution contract in its opening prompt, so
  this reply carries only the full binding contract. A standalone serving carries
  both contracts.
  Opening records the current requirement for this serving and makes the worker
  visible. Other workers can open the same requirement. A conflicting later
  recording is refused.
- MCP callers can set `deferInstructions: true` to receive `instructionSkill`
  in place of inline instructions. Reuse the bind skill body only when its
  `contentHash` matches. Fetch it with the returned `read_jazyk_skill` call
  when the body is missing or its digest has changed. A new worker or a worker
  resuming without that body fetches it before acting. Per-requirement evidence
  and gates are the same in either response. Saved-task guidance is available
  separately through the `execute-task` skill.
- `record_binding({requirement, files, tests?, test?, verdict?, evidence?})`: record the
  row: the implementing files (an empty list is a finding), one test per
  [criterion](./model/criterion.md) under `tests`
  (`[{criterion, kind, label, artifact, name, run, cwd?, verdict, evidence?}]`; a
  requirement with criteria is refused without them, the package lists them with
  suggested names), and for a requirement without criteria the requirement-level
  `test` (`{kind, label, artifact, name, run, cwd}`) with its `verdict`; with criteria
  the first criterion's test stands in as the row's headline and the verdict aggregates. Rejects a test
  whose artifact does not exist or does not contain the declared name, the same shape
  gate `record_generation` applies. The row's
  [derived status](../consumers/gen.md#status-is-derived-never-stored) classifies the
  requirement (`verified`, `unimplemented`, `failing`); the `bind` goal's gate reads
  the landed row.

## Decompilation tools

[Decompilation](../consumers/decompile.md) produces documents, never graph writes. It
stays outside the goal board: released scopes are its worklist.

- `decompile_tasks({})`: the released scopes with their unclaimed files and inventory
  summaries.
- `begin_decompile({scope})`: the package for one draft: the inventory slice, the test
  files with their assertions, the lint rules, and the
  [drafting contract](../consumers/decompile.md#draft-goals).
- `submit_draft({path, content, scope?})`: validate the draft (lint rules, extractable
  statements, evidence anchors) and write it into the docs tree. Records the draft hash
  for [ratification](../consumers/decompile.md#ratification) and consumes the release
  of `scope` when given.

## Verification tools

Verification runs the tests the ledger records and feeds verdicts back. Same worker
model: `jazyk test` is the built-in worker; any MCP agent is another. These tools write
only the ledger, never the graph.

- `verification_tasks({filter?, entity?})`: rows needing action, the targets of the
  open [`verify`](./goals/verify.md) goals, with their derived
  [status](../consumers/gen.md#status-is-derived-never-stored) and a `reason`
  (`not-generated`, `artifact-gone`, `never-run`, `requirement-changed`,
  `test-changed`, `code-changed`, `runner-failed`). A `failing` row is a finding for
  the author, never a reason: it is listed again only when its test or files change
  ([created when](./goals/verify.md#created-when)). Requirements the graph holds but the
  ledger does not appear as `missing`, so ungenerated work is never silent. A
  requirement that a [link settles](./trace.md#what-a-link-settles) reads `linked` and
  is listed only under `filter: all`. Rows whose
  requirement left the graph are not listed: they are not work, and the next
  `record_generation` [prunes them](../consumers/gen.md#deletion-prunes-the-ledger).
  Deterministic; no model involved.
- `begin_verification({requirement})`: the package for one row: the statement, quote,
  and hash; the loaded set; the manifest files; and either the run command
  (`programmatic`) or the criteria and confirm-steps (`llm`).
  A saved-task reference includes instructions to use `run_tests` and inspect
  per-case evidence, not infer a verdict from the container's exit code.
  `criterionTests` lists every bound test with its criterion id, statement hash,
  kind, artifact, and current verdict. LLM entries include the criteria text.
  A mixed row includes both execution guidance and LLM judgment guidance.
- `run_tests({requirements?, all?})`: execute the recorded programmatic tests. Its
  next-step guidance distinguishes a failed generated candidate from an open
  document diagnostic. It permits authorized candidate repair through existing
  generation tools and re-verification, never automatic regeneration or silent
  prose changes. See [derived statuses](../consumers/gen.md#status-is-derived-never-stored).
  Execution runs the
  [build](../consumers/gen.md#the-build) first, once, then each selected row's command.
  `requirements` selects rows (requirement or entity ids); empty runs every
  non-verified row; `all: true` reruns every programmatic row, verified ones included,
  the green-light check a worker wants before it stops. Verdicts and evidence are
  recorded as a side effect and returned. `llm` rows are
  skipped here; they go through `record_verdict`. This is how a worker verifies without
  hand-rolling the harness, and it serves in the generation toolset too.
  Shared `task:<id>` references execute once per selection, after the build. Mixed
  selections also run their legacy commands locally; hosted responses list those
  commands as pending. Task criteria reuse the imported case evidence.
  The reply separates selected ledger verdicts from `suite` counts across the
  already executed tasks. `suite.failures` includes at most 20 exact failed case
  identities and their run, task and report, within 32 KiB. Oversized or excess
  entries remain counted in `omittedFailures`; included identities are never
  truncated. No requirement or entity owner is inferred for a case. A selected
  pass does not imply the entire suite passed. This summary starts no extra run
  and changes no verdict, gate or goal.
  An explicitly selected unbound requirement is returned as skipped with binding
  guidance. An empty execution cannot be reported as passing that requirement.
- `record_verdict({requirement, verdict, factHash?, evidence?, criteria?})`: record a `pass` or
  `fail` verdict with its evidence, rebaselining the test and files hashes. A stale
  `factHash` is recorded but the row stays pending, the same protection
  `record_generation` has. The `verify` goal's gate reads the landed verdict.
  When multiple LLM criteria are bound, `criteria` is required. It contains one
  `{criterion, verdict, factHash, evidence?}` entry for each LLM test. Copy the ids
  and hashes from `criterionTests`. Duplicate, missing, stale, or programmatic
  entries are rejected before any verdict changes. A single LLM headline retains
  the short form. A programmatic headline with LLM criteria uses the explicit list.
  The headline verdict summarizes the LLM entries; it cannot replace programmatic
  evidence. Changing implementing files invalidates earlier criterion evidence.
  A fresh verdict or report restores only the tests it actually judged.

## Validation and errors

Every call is validated by the [gates](./graph.md#validation-gates). An error names the
violated rule and how to repair the call. E.g.:

```
quote not found in docs/cli.md#/cli/commands; copy the sentence verbatim from the section
```

Errors are part of the tool design. They are written for a model that will read them and
try again. An empty optional string, list, or all-empty object counts as absent
unless the tool preserves it as literal input or an explicit replacement below.
An all-empty item inside a list is dropped as filler. Calls that differ only in
filler are equivalent. Some endpoints require every schema field, so a model
supplies empty values for fields it means to omit.

- Every call normalizes its arguments once, before validation or the repeated-call
  guard. Empty filler is removed at any depth, so calls that differ only in filler
  compare equally. The exceptions below preserve literal data and deliberate edits.
  A top-level `null` stays, since some tools read it as "remove".
- `write_text_file` preserves supplied `content`, `old_text` and `expectedHash`
  before validation. File bytes and edit guards are literal data. Empty `content`
  can delete a matched region. Empty `old_text` or `expectedHash` is refused, never
  treated as permission for an unconditional overwrite. An omitted `expectedHash`
  on a replacement takes the hash the serving last returned for that path
  ([file tools](./goals/generate.md#file-and-command-tools)), never none.
- `write_document` preserves supplied `text` and `old_text` the same way.
- Diagram writes preserve explicitly empty membership, collapse, exclusion and
  authored presentation lists. These lists express deliberate replacements. An
  empty `members` beside nonempty membership deltas counts as absent; the deltas
  determine that edit. Nonempty replacement and delta lists cannot be combined.
  `update_view` uses `clear_excluded: true` to clear old exclusions before its
  additive `exclude` entries are applied.
- A `transition` that names no state (`from` and `to` both empty) is a filled-in blank
  and counts as absent.
- An empty `edges` list in `update_requirement` or `revise_requirement` takes every edge
  off when no other field of the call is empty. Beside another empty field it is a
  filled-in blank: the stored edges stay, and the reply's `note` says so. An empty `value`
  for the field `edges`, in `edit_fact` or in the `facts` of an option, takes them off too.
- An argument that a tool does not know changes nothing. A serving answers the call without it,
  and the reply names it: `ignoredArguments` has the `given` ones and the `known` ones of the
  tool. An agent once asked a serving for its own change with an argument this serving did not
  take, and got a batch of unrelated work without a word. The [loop tools](#loop-tools) have
  their own rule.
- A field also answers to the name another reply or entry gives it: `anchor` for the `id` of
  `place_anchor` and `orphan_anchor`, as in `alignmentProposals`, and `coverage` for the
  `state` of `set_coverage`, as in [an entry for a section](#an-entry-for-a-section). When
  both are given, the tool's own name counts.
- An empty `new_text` beside a nonempty `old_text` takes that text out, e.g. in an option of
  a finding's `prompt`. It does not count as absent.
- A fact that arrives with its quote and a derivation both (an entity's `mention`, a
  requirement's or a criterion's `section` and `quote`, beside `provenance.derived`)
  keeps the quote, its one provenance, and the derivation is dropped. So is a `decision`
  beside a quote. The reply says so in `note`. A quote that does not locate is still
  refused (`bad-quote`).
- A refusal names the case it met. An exclusive pair that arrives with both says to
  drop one and which; with neither, it says which to give. E.g., a prompt option with
  both `edit` and `answer` is told to keep `edit` when the option changes the document.

The named errors a caller meets beyond the gates:

- `repeated-call`: the third identical call in a session
  ([repeated calls](./sessions.md#repeated-calls)); `load` of a loaded target and
  `expand` of a closed handle count.
- `context-full`: `load` or `expand` past the high-water mark of the context budget;
  the error names what to unload ([policy](./context.md#policy)).
- `unknown-handle`: `expand` on a closed or unknown handle; the error names the open
  handles ([expansion handles](./context.md#expansion-handles)).
- `unknown-anchor`: `place_anchor` or `orphan_anchor` on an id outside the batch's
  proposals, or on one with no pending placement.
- `wrong-document`: a quote from a document the reconciled section merely links to.
- `undecided-proposal`: `done` in a `place-anchors` session with a proposal undecided, unless
  its goal is marked failed.
- `stated-entity`: `dissolve_entity` in a batch on an entity a document states; revise
  the documents instead ([grouping tools](#grouping-tools)).
- `nothing-to-revert`: `revert` on a generation that kept no copy, e.g. one a batch
  committed or one past the undo depth. The error lists the generations that can be
  reverted.
- `awaiting-release`: a ledger `begin_*`, or a `begin_goals` for a goal of the generate stage,
  under a `manual` mode with no release
  ([the generate release](./control-plane.md#the-generate-release)). A `done` of such goals whose
  release was replaced by a newer one.
- `work-running`: `release_work` for a generation beside an open graph batch of another
  stage.
- `batch-open`: `begin_goals` without `batch` or `goals` on a serving whose open batches
  already hold every ready goal; the error lists the open ids. `await_changes` on a serving
  with an open batch.
- `batch-required`: a write tool, goal tool, `done`, or `abandon_goals` without
  `batch` on a serving with several open batches; the error lists the open ids
  ([the control plane over MCP](../frontends/mcp.md#the-control-plane-over-mcp)).
- `open-work-owner`: another session adopted the work, or somebody closed it. The serving
  forgets its batch, and `begin_goals` opens other work. Staged data remains persisted
  with the work. An expired lease alone refuses nothing
  ([recoverable changesets](../frontends/mcp.md#recoverable-changesets)).
- A ledger `record_*` retains its row-conflict guards. Staged graph `done` reports
  field overwrites as successful commit data, not a conflict refusal.
- `store-busy`: the commit lock stayed held past `STORE_LOCK_WAIT`; nothing changed,
  retry ([concurrency](./graph.md#concurrency)).
- `session-complete`: a write tool, goal tool, `done`, `abandon_goals`, or
  `begin_goals` on a scoped serving whose batch already committed, or `begin_goals` when
  none of its goals is open for it any more; the error names the
  batch and says to end the turn ([`--only`](../frontends/mcp.md#mcp-into-acp-sessions)).
  A checkpoint that leaves goals open ends nothing.
- A compiler write or goal tool outside an open worker batch: rejected toward
  `begin_goals`. Conversational graph writes need no batch.
- A tool outside a worker batch's toolset is not served; a cached write still
  reaches the `wrong-toolset` gate. Chat exposes `edit_graph` for independent edits.

## Toolsets

Sessions see subsets, not the whole catalog: the union of the batch's goal kinds'
toolsets ([toolsets](./sessions.md#toolsets)). Every subset carries the
[read tools](#read-tools), the [goal tools](#goal-tools),
[`report_feedback`](#feedback-tool), and [`report_spend`](#spend-tool); they are listed
once here, not per kind. Each kind's page under `goals/` repeats its slice.

Compile goals:

- [`place-anchors`](./goals/place-anchors.md): `place_anchor`, `orphan_anchor`.
- [`reconcile-section`](./goals/reconcile-section.md): `upsert_entity`,
  `update_entity`, `delete_entity`, `upsert_requirement`, `update_requirement`,
  `delete_requirement`, `upsert_criterion`, `update_criterion`, `delete_criterion`
  (the stated criteria: test cases, examples, thresholds), `set_coverage`. No `report_diagnostic`: extraction records,
  judgment goals judge.
- [`derive-criteria`](./goals/derive-criteria.md): `upsert_criterion`,
  `update_criterion`, `delete_criterion`, `report_diagnostic` (`invented-choice`,
  `ambiguity`).
- [`rejudge-pair`](./goals/rejudge-pair.md): `update_requirement`,
  `delete_requirement`, `update_entity` (a wording the pair's quotes settle, such as a
  nickname, lands as an alias instead of being dropped until a review), `report_diagnostic`
  (`contradiction`, `duplicate-requirement`), `resolve_diagnostic`, and the batch claim
  `settle_pairs` ([goal tools](#goal-tools)).
- [`review-entity`](./goals/review-entity.md): `update_entity`, `merge_entities`,
  `update_requirement` (a review adds missing `edges` when requirements tie entities
  structurally), `delete_requirement`, `report_diagnostic`, `resolve_diagnostic`.
- [`retrace`](./goals/retrace.md): the [view tools](#view-tools), `upsert_entity`,
  `update_entity`, `delete_entity`, `merge_entities`, `upsert_requirement`,
  `update_requirement`, `delete_requirement`, `report_diagnostic` (`missing-link`,
  `decision`).
- [`conform-instance`](./goals/conform-instance.md): `update_entity`,
  `update_requirement`, `report_diagnostic` (`nonconformant-instance`,
  `duplicate-entity`, `ambiguity`), `resolve_diagnostic`.
- [`bind`](./goals/bind.md): the `generate` serving below.
- [`generate`](./goals/generate.md): the `generate` serving below, plus the file
  tools when the profile sets `serve_files`.
- [`verify`](./goals/verify.md): the `verify` serving below, plus the read-only file
  tools (`read_text_file`, `list_files`, `search_files`) when the profile sets
  `serve_files`.
- [`ratify`](./goals/ratify.md), [`answer`](./goals/answer.md): no session, no
  toolset. The human path runs through the [chat tools](#chat-tools), the LSP, and the
  GUI.

GC goals:

- [`declare-edges`](./goals/declare-edges.md): `update_requirement`.
- [`dedupe-candidates`](./goals/dedupe-candidates.md): `merge_entities`,
  `update_entity`, `report_diagnostic` (`duplicate-entity`).
- [`curate-view`](./goals/curate-view.md): the view tools.
- [`split-view`](./goals/split-view.md): the view tools.
- [`abstract-entity`](./goals/abstract-entity.md): `upsert_entity` (derived
  provenance), `update_entity`, `upsert_requirement` (derived provenance, the docs
  proposals `ratify` follows), `update_requirement`, `upsert_view`, `update_view`,
  `group_entities` and `dissolve_entity` (the [fan-out](./reconciler.md#fan-out)
  variant, see [grouping tools](#grouping-tools)), and `report_diagnostic`
  (`decision`, for structure the documents cannot yet support). No deletes, no
  merges, no `delete_view`; a dissolve leaves a redirect, it is not a delete.

Graph-facing servings (`jazyk mcp <toolsets>`, see [MCP](../frontends/mcp.md#toolsets))
carry the read tools, `report_feedback`, `report_spend`, `await_changes`
([the work loop](../frontends/mcp.md#the-work-loop)), and `recent_edits`
([watching edits](../frontends/mcp.md#watching-edits)):

- `jazyk mcp compile`: the [compilation tools](#compilation-tools) (`goals`,
  `begin_goals`, `stage`, `done`, `abandon_goals`), the [goal tools](#goal-tools), and the
  write tools and view tools, gated behind an open batch and narrowed to the batch's
  goal kinds.
- `jazyk mcp generate`: the [binding tools](#binding-tools), the
  [generation tools](#generation-tools), and `run_tests`. Binding and generation share
  the serving because they share the worker persona: search and edit the deliverable,
  record into the ledger. A `bind` or `generate` session sees this serving plus the
  goal tools.
- `jazyk mcp verify`: the [verification tools](#verification-tools). A `verify`
  session sees this serving plus the goal tools.
- `jazyk mcp decompile`: the [decompilation tools](#decompilation-tools).
- `jazyk mcp benchmark`: the [benchmark cases](../benchmark/benchmark.md#agent-run-benchmarks)
  against sandbox stores.
- `jazyk mcp graph`: the read tools, `trace`, and `follow_ups`; `--write` adds the raw
  write tools, the view tools, the other [loop tools](#loop-tools), and the
  [task runtime tools](#task-runtime-tools), each graph write committing as its own
  changeset, so the next build derives the goals the write opened. The writes are
  conversational edits.
- `jazyk mcp runtime` by itself serves the [task runtime tools](#task-runtime-tools).
- `jazyk mcp all`: `compile`, `generate`, `verify`, `decompile`, and `chat` in one
  serving ([MCP](../frontends/mcp.md#toolsets)).
- `jazyk mcp chat`: the [loop tools](#loop-tools), the compilation, binding,
  generation, and verification lifecycles, the [chat tools](#chat-tools),
  `update_diagnostic`, and `answer_diagnostic`. Native
  and hosted chat also expose scoped `release_work` and guarded project file tools.
  Authored graph write tools commit directly outside a batch. `edit_graph` groups
  related mutations into one independent atomic changeset. Prose edits use the dual
  write path. Deliverable writes use the binding and generation ownership gates.
  The chat serving lists a core catalog and adds a workflow's tools when its skill
  is read; `--all-tools` lists everything
  ([skill-gated tools](../frontends/agent-workflows.md#skill-gated-tools)).

Tool input and output shapes are specified in [`tools.schema.yaml`](./tools.schema.yaml).

## Task runtime tools

[Task execution](task-runtime.md#tools-and-access) supplies the shared task and run
tools to generation, binding, verification, writable MCP, and ACP sessions.

## Conversational document writes

`write_document({path, text, baseHash?, old_text?, replaceAll?, reason?})` replaces one
prose document. A document a person owns is not written: the call files
[suggestions](./authority.md#suggestions), and `reason` says why. A read returns the current `hash`, which the write sends as
`baseHash`. Omitting the hash creates a new document exclusively. A stale hash
refuses the write. With `old_text`, the write is a literal edit, the same as
`write_text_file`'s ([file tools](./goals/generate.md#file-and-command-tools)):
`old_text` must match exactly once, or at least once with `replaceAll: true`, and
`text` replaces it. A refusal counts the matches and names a whitespace-only near
match. An edit without `baseHash` takes the hash the serving's own last
`read_document` or `write_document` of that path returned, and is refused toward
`read_document` when there is none. An edit sends only the changed region, so a
long document is never resent whole for a small change. The
tool works before compilation and starts none. It validates
document-set membership and safe paths, refuses binary documents, and uses the
same document writer as the editor. ACP document edits use the editor sink when
one is attached. Normal document saves dirty the affected sections for the next
build. Editing an identified compiled fact uses the existing dual-write tools.

General questions need no project discovery. The conversational policy is
rendered from `goals/prompts/conversation/agent-main.md.mustache`, also used in `AGENTS.md`.
`list_jazyk_skills` and `read_jazyk_skill` expose the built-in
[workflow skills](../frontends/agent-workflows.md). They are read-only and require
no graph or set ID. A readable skill does not grant its required capabilities.
Detailed lifecycle packages
apply to requested lifecycle work. A document edit does not authorize compilation,
generation, task execution, or a workflow release. A tool repair hint grants no
new authority.

## Conversational graph edits

Writable chat exposes the authored graph mutation tools for entities,
requirements, criteria, views, input classification, coverage, anchors, and
findings. A single call outside a goal batch commits immediately. No compiler
goal, `begin_goals`, or workflow release is needed. Reads and reviews remain
read-only requests. Within authorized work, the agent may make relevant graph
repairs without asking for a separate build. Search before creating nodes and
explain the edit's reason and downstream work.

A conversational edit is open ([validation gates](./graph.md#validation-gates)). It
applies whenever the graph can represent it, and its reply carries `followUps`: what it
broke or left open, what it resolved, and how many goals it opened for the next
compile ([edit replies](./follow-ups.md#edit-replies)). E.g., deleting an entity that
three requirements name succeeds and returns three `dangling-reference` follow-ups. A
message of a gate that a batch would have enforced comes back as `advice`.
[What an edit refuses](./follow-ups.md#what-an-edit-refuses) lists the exceptions.

`edit_graph` takes `edits`, a non-empty ordered list of `{tool, arguments}`.
Each entry calls an authored graph mutation tool. It validates and stages all
entries in one session and commits them as one atomic changeset. The mutation
budget applies to the entire list. Nested transactions, lifecycle tools, task
execution, file writes, and human-answer tools are not entries. Prose dual writes
use their dedicated tools. Results contain each entry's reply, `committed`, the
new `generation`, and any pending reconciliation effects. Failed validation or
commit saves none of the transaction's graph mutations.

Ordinary calls in an open compiler batch keep staging under its scope and gates.
`edit_graph` is an explicit independent chat transaction, even when a batch is
open. It leaves that batch's goals and staged mutations intact. A successful
independent commit reports that the batch will rebase. On `done`, the batch
replays against the latest generation and reports any overwritten fields.
The usual integrity and completion gates can refuse the replay and name what
needs repair. The same rules apply when another chat or worker commits to the
set. A scoped compiler worker remains within its goal assignment. Read-only
servings permit only reads.

Document parsing for a chat edit is local and uses no model. Source alignment and
its journal entries persist only with a successful graph transaction, so quotes
can refer to current input sections before the first build. A failed edit does
not save an unrelated document sync.

Both paths keep one provenance per fact, containment, byte-hash, mutation budget, store
version, locking, and stale-generation checks. A reference that names nothing and a
quote that does not locate apply and open follow-ups.
They edit authored nodes. Relationships and state machines remain derived from
requirements. Search and reconciliation hints guide judgment. A missing build
goal is not an integrity failure. Pending goals are derived normally after the
commit. A graph edit never releases work, starts a build or model session, runs a
task, or publishes anything by itself.

Graph-only `edit_fact` calls on entities and requirements take exactly one of
`provenance: {derived: {from, reasoning}}` and `decision` (the user's explicit
human decision). The former records model judgment as `derived`; the latter
records a `decree` with the decision as its note. Neither infers a human decision
from the fact that a model called the tool. Both retain ratification proposals.
With neither argument, a quoted fact and an accepted sentence in `note` still use
the prose dual-write path. View curation does not decree an entity or requirement.

### A decision no document states

A person can decide something and want it in no document. In a conversation
`upsert_requirement`, `upsert_entity`, and `upsert_criterion` take `decision` for that, the
person's own decision in words, in place of a quote or `provenance`. The new fact is a `decree`
with the decision as its note, and it retains a ratification proposal as any decree does.

- `decision` is for what the person said, never for what the model infers.
- The call works outside a goal batch and as an entry of `edit_graph`. A goal batch reads
  documents, so it refuses `decision` and names `edit_graph`, which leaves the batch alone.
- A fact that is there already keeps its ID. A derived or decreed requirement with the same
  statement takes the decision as its origin. One that a document states keeps its quote, and a
  criterion that is there already keeps its origin. `advice` in the reply then says that the
  decision was left out (`decision-kept-out`).
- For an entity that is there already, the decision is the origin of the fields that the call gives.
- `edit_fact` decrees one field of a fact.
- Over ACP [the person confirms the call](../frontends/acp.md#permissions) if the agent asks
  before graph writes.

An agent that was told to record such a decision once wrote a derived requirement first and then
set its statement again with `edit_fact`, because no tool took the decision with a new fact.

## Conversational repairs

In a conversation the file tools write any selected source file, and any project file
that is no document where the set
[selects no sources](./document-sets.md#project-configuration). A read and a write
name the entity the ledger records the file for in `owner`. No claim comes first.
[`sync`](./trace.md#sync) records the new state of the file and its links.

In a generation or binding session, a source read reports the recorded owner and the
`begin_generation` call needed before repair when the session does not already own that
component group. The session claims that entity before writing and records generation
after the requested files and their directly affected tests are repaired. Recording
ends the claim. A narrow repair does not authorize unrelated goals or deployment.

Chat exposes `update_criterion` as a committed single-call edit when no goal batch
is open. It validates the same fields as a compiler criterion update and keeps
existing evidence links. The call requires at least one field to change. With an open batch, the update stays staged behind its
gates. `edit_fact` names its supported node kinds explicitly and directs criterion
edits to `update_criterion`. No compile batch is needed solely to edit a criterion.

## Input classification

`inspect_input` returns the byte hash, size, and classification of a selected
input without invoking a parser.

`classify_input` takes `path` (project-relative), `mode` (`asset` or `document`),
`sha256` (the original byte digest), and `reason`. In chat without an open goal
batch, it commits the decision and input-tree replacement atomically. No
`begin_goals` is required. With an open batch, it stages the
change under that batch's scope and gates. Both paths validate the current byte
hash and reject stranded quoted provenance at commit. Its response includes the
decision and replacement sections that need reconciliation. The standalone reply
also confirms the commit and its generation. See [asset classification](parsing.md#asset-classification).

## Asset links

`link_asset` creates a relative file symlink at a Source `path` to an asset `target`.
Both arguments are project-relative. `sha256` guards the target bytes. The target
must be a selected, classified or opaque asset in this set. Source selection,
entity ownership, protected-path, and project-boundary gates apply. Ownership gates
generation and binding sessions only. A destination
must not exist. The tool never overwrites an existing file or link.

`inspect_asset_link` returns the stored relative target, resolved project path,
current byte hash, and availability. `remove_asset_link` removes only the link,
with `expectedTarget` guarding the stored relative target. It never deletes the
asset. Text writes refuse a symlink or a path resolving into input documents.

Only direct relative file links are supported. Directory links, target link chains,
cycles, missing targets, protected paths, and external or nested-project targets
are rejected. Target changes remain asset input changes and invalidate dependent
generation evidence. Native filesystems keep actual symlinks. Virtual filesystems keep symlink entries
with relative targets. No separate project file records link targets.

## Requirement source tools

`upsert_requirement` accepts a section and quote and unions that source on its
natural-key match. `add_requirement_source` accepts `id`, `section`, and `quote`.
`remove_requirement_source` accepts `id`, `section`, `quote`, and `reason`.
`merge_requirements` accepts `keep`, `absorb`, and `reason`. Source attachment
and removal preserve obligation hashes. A duplicate pair verdict merges its sides. The
reply of a merge names under `resolved` the findings that
[end with it](./model/diagnostic.md#lifecycle-and-triage).

## Authored diagram operations

View creation and updates accept purpose, description, area, relationship
selection, labels, notes, groups, direction hints, sequence fragments and links.
Every model mutation requires reasoning and live sources. All kinds are editable
and deletable. Diagram-coverage sessions receive view writes and area-scoped
suppression operations. Other sessions retain their goal-specific write slices.
Reads list views and suppression status without authorizing writes.

`update_view` accepts an explicit human `decision` in writable chat. It records
that decision as decree provenance after applying the field edits. Source
quotation uses `upsert_view` with `section` and `quote`, including existing views.
Suppression accepts `decision` for an explicit human choice; model suppression
records derived provenance with the area's sources and reasoning.

## Open work tools

`open_work({node?, goal?, state?, cursor?, limit?})` lists persisted work, the latest activity
first. An entry names up to 5 of its goals and 5 of its targets, and says how many there are
(`goalCount`, `targetCount`). `damaged` names the records that it cannot read.
`read_open_work({id})` returns its manifest and staged mutations.
`adopt_open_work({id, expectedEpoch, reason})` transfers expired work explicitly.
`discard_open_work({id, expectedEpoch, reason})` discards own or expired work. A damaged
record has no epoch, so any number removes it.
`unstage({mutationIds})` withdraws selected atomic staged calls and validates the
remaining changeset. Whole atomic calls are withdrawn together. Dependent
creates cannot be withdrawn without their consumers. Withdrawal invalidates goal
claims, which must be marked again against the retained work. `begin_goals({workId, ownerToken})` resumes owned persisted work.
The opening reply supplies `ownerToken`, and later replies of the batch leave it out;
discovery never reveals it. Adoption
rotates the token and advances the owner epoch.

Accepted writes return overlap warnings with foreign identity and staged changes.
Warnings explicitly describe conflicts the second committer will see. No override
is required. `done` reports committed field overwrites and pending notices; overlap
alone never refuses a commit or opens a mandatory review goal. Existing integrity
and completion gates remain in force.

`update_view` requires `reasoning`. `query: null` removes a query. Null optional
presentation fields remove their overrides. Purpose and area remain present.
