# The reconcile-section goal

`reconcile-section` brings the graph in line with one section whose text changed, whose
anchors went stale, or that was never processed. The session reads the section body
with its diff marked, extracts the statements the section makes and the entities they
need, updates what drifted, addresses every stale anchor, and marks the section
`covered` or `non-normative`. It records the facts as stated, even when sections
disagree: judging is the job of the [`rejudge-pair`](./rejudge-pair.md) and
[`review-entity`](./review-entity.md) goals that follow, and `report_diagnostic` is not
in this toolset. A conflict noticed here is not lost; the judgment goals see the
statements side by side.

- Class: compile. Mandatory. Readiness tier 1.
- Unit: one section. Goal id `g:reconcile-section:<doc>#/<ref>`, e.g.
  `g:reconcile-section:docs/orders.md#/orders/holds`.
- Skill: [`extraction`](../skills/extraction.md), unless
  [nothing is new](#nothing-new) in the section.

The shared batch prompt omits whole-file blob instructions when all reconcile
targets are known non-blob sections. It retains them when any reconcile target
is a blob or its kind cannot be determined.

## Created when

The board derives reconciliation goals from section change records and coverage
([what needs building](../graph.md#what-needs-building)):

- `section-dirty`: intake finds a new section or compares the current section
  hash against the prior [source record](../jazyk-folder.md#sourcesdoc-pathyaml).
  An exact move carries references without adding dirtiness
  ([section diffing](../parsing.md#section-diffing)). When a previous section exists,
  intake records its hash and a bounded diff in `detail`. The previous section of a renamed
  or [carried](../alignment.md#what-applies-and-what-is-proposed) one is the section it was.
  The record includes the counts of lines `added` and `removed`, with up to twenty nonblank
  lines in each of `addedLines` and `removedLines`. `addedSentences` holds up to twenty
  sentences the edit added or changed, each of them whole. Each line of a fenced block
  counts as a sentence of its own. A line that only wraps unchanged sentences anew is no
  difference. `wasMarked` is the coverage state the section had before the edit, and is left
  out when it had none. `movedHere` lists the requirements whose sentence the edit
  [moved here](../alignment.md#what-applies-and-what-is-proposed) word for word, each with
  the section it left (`from`). A requirement whose sentence was reworded on its way is a
  stale anchor here instead. `movedAway` lists those whose sentence it moved to another
  section, word for word or reworded, each with that section (`to`). A section that only lost
  sentences word for word
  [stays read](../alignment.md#what-applies-and-what-is-proposed) and derives no goal. The
  source tree can hold the current text before section coverage is
  recorded. Use the outstanding change record for the diff and the coverage state to track
  unfinished reconciliation.
- `anchor-stale`: a requirement's or a criterion's `source` or an entity mention whose
  quote no longer locates in the section on disk, or a requirement anchor pending
  reevaluation from `place_anchor` ([place-anchors](./place-anchors.md#gate)). A criterion
  that quotes the same sentence as its requirement
  [goes along](../alignment.md#what-goes-along) and is not listed apart. So does an entity
  mention that a requirement of the entity quotes too: a session that settles the requirement
  settles the mention. A pending anchor
  can already have a quote that locates. Read it in context to decide whether the
  requirement still holds. An orphaned anchor lands on the nearest surviving
  ancestor of its old section. `detail.anchors` lists the anchor IDs.
- Unprocessed coverage: a section with a body of its own whose coverage is
  `unprocessed` derives the goal ([coverage](../compilation.md#coverage)); its `change`
  is `{unprocessed: true}`.

An opaque input that [leaves nothing to decide](#inputs-that-leave-nothing-to-decide)
derives no goal.

Successful reconciliation records coverage for the current section and retires
its outstanding change evidence. The source tree can already carry the current
text from intake. A goal's `cause` is the build's `edit` journal entry that first
saw the change, when this machine's journal holds one. An unmarked section still
derives work on a fresh store or after an incomplete session.

Several findings on one section fold into one goal whose `change` merges their details
(the lists join, and what the body no longer holds drops out of `addedLines` and
`addedSentences`, as a requirement that left the section again does from `movedHere`, and
one that came back from `movedAway`)
([change records](../reconciler.md#change-records)).
A section without a body of its own (a bare heading, a document title whose content
sits in child sections) derives no goal from its dirt or from unprocessed coverage:
there is nothing to extract and nothing to mark, and the coverage meter does not count
it ([coverage](../compilation.md#coverage)). A stale anchor orphaned onto such a
heading still rides there, since the anchor is the work. A fresh build once handed three such
headings to a session, which had to guess between `covered` and `non-normative` for
text that was not there.
A section whose own body did not change is not dirty when its parent heading changed:
a heading rename that moves children is an exact move. A section removed from the
document derives nothing here: the sweep kills the quotes anchored in it
([garbage collection](../graph.md#garbage-collection)), and what those facts held up
surfaces as [`retrace`](./retrace.md) goals.

E.g.:

```yaml
- kind: section-dirty
  subject: docs/orders.md#/orders/holds
  via: section
  detail:
    doc: docs/orders.md
    section: /orders/holds
    previous: 8f3a1c
    added: 1
    removed: 1
    addedLines: [Held orders expire after 14 days.]
    removedLines: [Held orders expire after 21 days.]
    addedSentences: [Held orders expire after 14 days.]
    wasMarked: covered
```

### Nothing new

A changed section can hold nothing the graph lacks, e.g. after sentences moved between
sections or were deleted. Nothing is new in a section when:

- it had a mark before the edit, and a recorded quote holds each sentence the edit added
  whole; or
- sentences moved into it, and a recorded quote holds each of its sentences whole.

Its goal asks for a look at what the edit took away or moved, and for a coverage mark. It
activates no skill, and its last hint says why. A page whose sentences had only been moved
once cost an agent the whole extraction skill, 25k characters, with nothing to extract.

When nothing is new in any section a batch reads, the batch carries a
[contract of its own](./prompts/goals/reconcile-section-nothing-new.md) in place of the
full one, which is mostly about extraction. It asks for what such an edit can leave: a
statement that reads differently in its new place, an anchor whose sentence is gone, and
the mark. The contract of a [small batch](#a-few-new-sentences) covers this case too.

### A few new sentences

Most edits of a conversation add or change a few sentences. A
[small batch](../../frontends/mcp.md#a-small-batch) carries
[a contract of its own](./prompts/goals/reconcile-section-small-batch.md) in place of the
full one. It always says how a section is marked and what the gate checks. Its other parts
come with the goals that need them:

- how a new sentence becomes a requirement with its edges and its transition, a criterion, or an
  attribute,
- what a requirement that moved here needs, and what one that moved away does,
- what a stale anchor needs,
- how an entity or an attribute that lost its sentence is renewed,
- what a [derived criterion](../model/criterion.md#lifecycle) needs when its requirement gets
  a new statement.

The agent reads each part once. A later batch of the same serving brings only the parts that
are new to it. Agents that had added one sentence twice reported the rules about moved
sentences as text that did not concern them.

A sentence is new when no recorded quote holds it whole, and the edit added or changed it or
nobody read its section before. The [gate](#gate) stays the same. A session of a build reads
the full contract also for a single new sentence, because the
[benchmark](../../benchmark/benchmark.md) measures it with that one.

### A part of a section

A conversation can ask for some sentences of a long section that nobody has read: the ones its
[change](../trace.md#compiling-the-change) wrote or implemented there. The rest of the section is
no work of that agent. An agent once added one sentence to a page of a project with 1,200 unread
sections, and it had to record 30 requirements before its change was compiled.

- The goal is the one of the section. Its `change` lists the sentences under `only`. The prompt
  shows them, what the edit left behind, and the requirements that the section has. It leaves out
  the text of the section.
- A sentence that only points elsewhere or leads to a list is not asked for. Neither is one that a
  recorded quote holds whole.
- The goal needs no coverage mark. A mark that comes anyway is left out with a note, unless every
  sentence and every fenced line of the section is accounted for.
- A sentence without a fact does not hold the [gate](#gate). The reply of `done` names it once under
  `unrecorded`, because only the agent can say whether it states something. Nobody asks for it
  again while this change lasts.
- The commit leaves the section unread, for a compile of the whole section. Failing such a goal
  leaves no failure behind.
- The lines of a fenced block are no sentences here. They are neither asked for nor counted, and
  they wait for a compile of the whole section. A PlantUML block is
  [a section of its own](../parsing.md#section-tree), so one that the change wrote is asked for
  beside the sentences.
- A section in which at most five other sentences are unread (`READ_ALONG_SENTENCES`) is read
  whole and gets its mark. Reading these costs less than coming back for them. An agent that had
  implemented a whole short section was once asked for a part of it. The sessions of a build read
  whole sections as well.

## Readiness

- Tier 1: ready when no tier 0 goal is open or parked, the document carries no
  `alignment-pending` record, and the document's link level is reached
  ([readiness](../reconciler.md#readiness)). Levels order the first extraction of a
  document; an edit to a document the graph knows waits for none
  ([link levels](../reconciler.md#link-levels)). They run breadth-first over the
  document link graph from the [roots](../project-settings.md#roots): a root document's
  sections run before the documents it links to, so the entity a parent introduced for a
  part exists before the part's sections ask what "the system" means
  ([incoming links](#incoming-links)). Documents unreachable by links run
  last, in path order.
- Locality is the document ([batching](../reconciler.md#batching)): one document's
  goals batch in document order, adjacent sections together, filling until the context
  budget says stop. A section whose body alone exceeds its share loads truncated with
  `read_section` pointers. The session budget grants at least eight rounds per section
  in the batch ([budgets](../sessions.md#budgets)).
- A goal a commit opens on the same document (an `anchor-stale` written by a
  `place_anchor` on a section the batch did not hold) joins the running session when it
  fits the locality and the budget, otherwise a later batch
  ([bubbling](../reconciler.md#bubbling)).

## Incoming links

A document set describes one subject by splitting it across files. A parent lists its
parts and links to a file per part; the file details the part. The link is what says
which entity the file is about, and the parent's session has already recorded it: the
list item yielded a requirement, and that requirement introduced the part's entity
([enumerations](../concepts/statements.md#enumerations)). A link introduces an entity
only when the sentence carrying it names that entity (its name or an alias in the
quote): `[User Management](./user.md)` introduces User Management, while a scene's
`setting: the upstairs room` line linking to `settings.md` introduces no Scene, since
the sentence's own entity is not what the linked page is about.

So the loaded set for a section names every incoming link the graph already resolved:

```
## Linked from
- docs/slides.md#/slides "[Introduction](./slide-intro.md)" introduced ent:introduction (Introduction)

primarySubject: ent:introduction (Introduction)
```

The block always resolves the subject question, so the session never guesses what "the
system" means:

- One introduced entity: `primarySubject: ent:introduction`. The session reads "the
  system", "this", and "it" as that entity, and its requirements reference it instead
  of minting a second one under the document's own heading.
- Several introduced entities: `candidateSubjects` lists them, and the statement's own
  section decides which one it constrains. "The system" in a detail document still
  means the part being detailed, never the containing application.

Without the block, a file linked as a part yields requirements tied to nothing the
parent knows, the part's entity keeps only the parent's one-line mention, and
[generation](../../consumers/gen.md) sees an entity with a name and no content.

A link is resolved by locating the target document in the verbatim quote of an existing
entity mention or requirement `source`, so the binding is deterministic and needs no
model judgment. Links the graph has not resolved are not listed: the link levels run a
parent's sections before the documents it links to
([readiness](../reconciler.md#readiness)), so by the time the part's session runs, the
parent's requirement exists. The block is capped at twelve links.

## Gate

The gate holds when all of the following are true for the section, over the store plus
what the session has staged:

- A coverage mark is staged or recorded: `covered`, or `non-normative` with a note
  ([coverage](../compilation.md#coverage)).
- A `covered` prose claim has a requirement or [criterion](../model/criterion.md)
  sourced from the section, staged in the session or already recorded.
- A `covered` claim accounts for every sentence the edit added or changed
  (`addedSentences` in the goal's `change`, still in the body). A sentence is accounted
  for in one of three ways:
  - A quote staged in this session for the section overlaps it.
  - A quote the graph already holds for the section contains it whole, e.g. one that a
    placement or a conversation saved after the edit. A quote from before the edit holds
    only a part of a sentence that gained a clause.
  - The `set_coverage` note names it and says why it imposes no obligation. Four of its
    words in a row name it, or all of a shorter one. The text of a link stands for the link.

  A sentence that only points somewhere else, e.g. "See [Refunds](refunds.md).", states
  nothing and needs none of them.

  The refusal (`added-line-unaccounted`) quotes the sentences that are left and nothing
  else. A gate that compared lines once refused a good quote because a paragraph was
  wrapped differently, and an agent shortened the quote to get past it. A section edited
  by adding "Written as separate paragraphs:" above three quoted paragraphs was
  once marked covered with the note "no new or changed sentences", and the deliverable
  kept one paragraph per sentence.

  A record of an older version lists no sentences. Each sentence that stands on one of its
  `addedLines`, in whole or in part, counts in their place. The lines themselves once
  refused a quarter of the `done` calls on a large project: an agent had repeated the
  sentence that ends in the middle of a line, and the gate asked for the line.
- A `non-normative` note is not one of the three rejected reasons ("it states a fact,
  not a requirement", "it describes content or appearance, not behavior", "it is not a
  requirement on the system"). The `suspicious-non-normative` check judges the rest
  after the build.
- Every stale anchor listed in the goal's `change` is addressed: re-recorded through
  `upsert_requirement` with a fresh verbatim quote (the natural key resolves to the
  anchor and updates it in place, [identity](../model/requirement.md#identity)), revised
  through `update_requirement` on the same `id`, or deleted with `delete_requirement`.
  To replace a sole source in the target section, pass the exact `section` and
  current verbatim `quote` to `update_requirement`. Include `statement` only when
  it needs revision. This form replaces the requirement's sources in the named
  section and preserves its sources elsewhere. For multiple sources in the
  section, stage each retained exact quote with `add_requirement_source`. An
  accepted completion clears reevaluation for the flagged sources that this section
  owns. A separately flagged source in another section still owes reassessment.
  If those sources support a revised statement, pair the quote calls with a
  statement-only `update_requirement` on the same ID. A stale mention is refreshed by an
  `upsert_entity` carrying a fresh `mention` in the section; a mention left dead is
  pruned by the sweep at commit.
- Every stale criterion is addressed: quoted anew with `update_criterion`, or deleted with
  `delete_criterion`. One that quotes the same sentence as its requirement needs a call only
  when the requirement's `statement` changes.
- Every staged quote locates whitespace-insensitively in the section it names, and
  that section belongs to the document the quote claims (`wrong-document`).

`mark_goal_done({goal, justification})` is validated against these and rejected naming
the failing rule and the section. It answers for its own section only: a mark on a section
that another goal of the batch reads is checked with that goal. `done` runs the same gate
over every goal in the batch ([validation gates](../graph.md#validation-gates)) and returns
the rule to repair.
See [completion and parking](../sessions.md#resolving-failing-parking) and
[commit](../sessions.md#commit).

- A dishonest `covered` claim or an untouched stale anchor refuses completion.
  The changeset remains staged for repair.
- Ending an MCP session without `done` retains accepted staging for
  [recovery](../../frontends/mcp.md#recoverable-changesets).
- An explicit `done({checkpoint: true})` can save valid staged work and accepted outcomes
  while other goals remain open, with their stale anchors as they are. Coverage honesty,
  provenance, and store integrity gates still apply.
- `mark_goal_failed({goal, reason})` is for a section that cannot honestly be
  reconciled: its stale anchors match nothing it says and nothing it deletes, or its
  text contradicts itself sentence by sentence. A failed goal becomes a `goal-failed`
  [diagnostic](../model/diagnostic.md) on the section. It holds convergence and no other
  goal ([readiness](../reconciler.md#readiness)), and `done` commits the rest of the batch.

Extraction order inside the goal is deliberate: requirements first, entities only as
requirements need them. An entity that no statement needs is noise
([what is an entity](../model/entity.md#what-is-an-entity)).

## Hints

Computed by the harness and rendered under the goal block:

- The diff summary from the record: lines added and removed; or `unprocessed`.
- The count of requirements already sourced from the section, with the note that an
  unchanged statement is a no-op, not a re-extraction.
- The requirements whose sentence moved here, by the section it left, each with its criteria.
  The same words can say something else under another heading, so the statement is read again
  in its new place, and the criteria with it.
- The words such a statement took from the heading its sentence left. They are in the
  statement, and neither in the sentence nor in a heading of its new place. E.g. "Files are
  deleted after ninety days." moved from Free plan to Team plan, and its statement still
  says "On the free plan". An agent that only marked the section as read would keep it. A
  criterion of the requirement that says them is named too, unless it quotes a sentence of
  another section. The words can be the name of an entity the requirement lists, when the
  name holds the heading and more. E.g. "It never reads the clock." stood under Reminders,
  and its statement says "The reminders module never reads the clock". Words that the quote of
  another requirement says are no such words when both moved from the same section. E.g. "It then
  never fires." moved together with "A reminder in quiet hours waits.", so its statement can
  say "reminder".
- The requirements whose sentence moved away, by the section it went to. They explain removed
  lines, and that section looks after them.
- For a section nobody read before: each requirement of the section above that names at least
  two of its other sections and not this one. E.g. "The package has these modules." stands
  above one section per module, and the statement names the modules. A new section leaves the
  quote as it is, so nothing else shows that the list is out of date.
- Each stale anchor: the id, its `statement` or the entity's name, the dead quote, and the
  text of the section that comes nearest to it, when one does. A long quote starts shortly
  before the words where the two differ, because its beginning alone would read the same. A
  requirement names the criteria that quote the same sentence. An entity names the call that
  renews its mention. Its mention goes away by itself otherwise.
- Each attribute the section stated whose quote is gone, with the nearest text. No gate asks
  about it, and it opens no goal of its own.
- Each name that the edit took out of the section and that no section of the set says any
  more, while an entity or an attribute still goes by it. E.g. an edit wrote "notice" for
  "lead time" everywhere, and `ent:event` still has an attribute `lead time`. Its quote is
  renewed with the sentence, so nothing else shows that the name is out of date. Plural
  forms and upper case do not count as another name. One section shows the line when several
  lost the name. No gate asks about it, because the thing can keep its name. An alias is not
  named, because it can hold an old name for a [search](../tools.md#read-tools).
- The subject: `primarySubject: ent:<slug>` when the loaded set resolves exactly one
  entity another document introduced for this document, `candidateSubjects` when
  several, so the session never guesses what "the system" means
  ([incoming links](#incoming-links)). An introduced entity counts only when this
  document names it (its name or an alias in the text) or is titled with its name: a
  settings document linked from a scene's setting is not about the Scene, and the
  hint says so instead (`linked from N other document(s); none of their entities is
  named here`).
- The known entities named in the document (name and id, eight at most, then a
  count), or a line saying none is, with `search` before creating; on an empty graph
  the line says to create without a search, since the search round is a guaranteed
  miss.
- `load docs/<doc>#/<ref>` when the body is not loaded in full.
- For a code-block section, its line count: coverage needs a requirement per behavioral
  step ([code blocks](../concepts/statements.md#code-blocks-state-obligations)).
- `skill extraction`, and the tools that resolve the kind: `upsert_requirement`, then
  `set_coverage` exactly once. When [nothing is new](#nothing-new), a line that says so in
  its place.

## What the model sees

The session prompt is [assembled](../sessions.md#the-prompt) like every session's: the
agent contract, the active skills, the project block, the goals block, the loaded set.
The goal block carries the contract paragraph from
[`prompts/goals/reconcile-section.md.mustache`](./prompts/goals/reconcile-section.md.mustache): apply the extraction
skill to every sentence, code block step, test case, and list item; record each
obligation as one atomic `statement` in clear wording with its entities, edges,
transition and a verbatim quote; leave an unchanged statement alone,
re-record a changed one, delete one the section stopped making; read a statement that moved
here in its new place; honor every stale anchor; search before creating an entity and read "the system" as the entity another
document introduced, never minting a sibling for the document's own subject; record
the facts as stated; account for each normative sentence by the requirement id that
carries it; set coverage exactly once, with the three rejected reasons named; stage nothing when the section already yielded everything
it states. Then the change in one line, the gate in one line, and the hints.

The `extraction` skill is active from the first round: the kind names it, and loading a
section brings it anyway ([skills](../sessions.md#skills)). A batch in which
[nothing is new](#nothing-new) starts without it, and with the short contract. The skill
carries the
sentence test, granularity, enumerations, code blocks, test cases, quotes, entities,
edges, transitions, attributes, stability, and coverage honesty; the doctrine
behind it is [statements](../concepts/statements.md).

The initially loaded set for the batch holds, per section:

- The section body, whole, with the diff marked from the record (each added line
  prefixed `+ `, the removed lines listed under it), or truncated with `read_section` pointers when it exceeds its share
  of the budget; its parent chain as titles, for orientation.
- Under the body, the requirements already sourced from the section: id, `statement`,
  quote, entities, edges and transition. An unchanged statement is a no-op, and a
  coverage claim sees what the section already yielded.
- The stale anchors, each with its statement or entity name, its dead quote, and its
  former section.
- The linked-from block: mentions and requirement quotes in other documents whose links
  resolve to this document, capped at twelve, and the `primarySubject` or
  `candidateSubjects` line ([incoming links](#incoming-links)).
- The known entities: those mentioned in the document first, then the rest of the graph
  as a count with a `search` pointer; each a stub (name, one definition line,
  stereotype) ([policy](../context.md#policy)).

E.g.:

```
## Goals
- [g:reconcile-section:docs/orders.md#/orders/holds] mandatory
  [contract paragraph]
  Change: 1 line added, 1 removed (edit g412); 1 stale anchor.
  Gate: coverage mark staged or recorded; stale anchors addressed; every quote locates;
  every added sentence accounted for.
  Hints: 3 requirements already sourced; stale req:orders-6 "held orders expire after
  21 days", nearest now "Held orders expire after 14 days."; primarySubject: ent:order
  (Order); 14 known entities, search before create; skill extraction

## Loaded (9.8k of 24k chars)
- docs/orders.md#/orders/holds   section body, with the diff marked; 3 requirements sourced
- linked from docs/main.md#/systems   "[Orders](./orders.md)" introduced ent:order
- ent:order    stub (definition only)   [7 requirements loadable: h:ent:order:requirements]
- ent:hold, ent:payment   stubs
skills: extraction (active); judgment, flow-views, structural-views, abstraction, conformance (load_skill)
```

`jazyk preview <goal>` renders the prompt before it is spent
([preview](../sessions.md#preview)).

## Tools

`inspect_input` reads a selected file's byte identity and processing decision without parsing it.

The `reconcile-section` toolset ([toolsets](../tools.md#toolsets)):

- The [read tools](../tools.md#read-tools): `load`, `expand`, `unload`, `graph_status`,
  `search`, `read_section`, `get_entity`, `get_view`, `diagnostics`.
- The [goal tools](../tools.md#goal-tools): `mark_goal_done`, `mark_goal_failed`,
  `load_skill`, `done`.
- Entity tools: `upsert_entity` (with `mention`, `stereotype`, `parent`, `attributes`
  where the section states them), `update_entity` (`add_aliases` for a wording found
  under another name), `retract_entity_mention` (an independent incorrect mention),
  `delete_entity`.
- Requirement tools: `upsert_requirement` (statement, entities, section, quote, edges,
  transition), `update_requirement`, `delete_requirement`.
- Criterion tools: `upsert_criterion` (the stated criteria: a test case's lead-in, an
  example sentence, a threshold bullet, each on the requirement it exercises),
  `update_criterion`, `delete_criterion` ([criterion](../model/criterion.md)).
- `set_coverage({section, state, note?})`, once per section, after its extraction.
- [`report_feedback`](../tools.md#feedback-tool).

Deliberately absent: `report_diagnostic` (extraction records, judgment judges),
`merge_entities` (a lookalike met here becomes an alias on the existing entity or a
finding for `review-entity`), the view tools (diagrams are reviewed after semantic facts are
written; curation is [GC](../graph.md#garbage-collection)), `place_anchor` and
`orphan_anchor` (alignment's, decided before this goal is ready).

The stale anchor contract has three outcomes, and the gate accepts nothing else: the
fact still stands and the session re-records it with a fresh verbatim quote; the fact
changed and the session revises it with the new `statement` and `quote`; the fact is
gone and the session deletes it. A revised statement opens `rejudge-pair` goals at
commit, and a deleted one opens `retrace` goals on what pointed at it; the tool reply
previews both ([bubbling](../reconciler.md#bubbling)).

## Whole-file inputs

An opaque input has one `blob` section at `/`. Its envelope contains byte identity
and incoming document context. The session decides its role as a whole file.
`covered` requires an existing or staged requirement whose quoted reference names that input,
and a coverage note naming the requirement ID. The envelope cannot source a quote.
A blob session may re-anchor an existing requirement within its original referring
section when the replacement quote selects this blob. Other cross-document
requirement writes remain rejected. A list reference quote includes the linked
item as well as its lead-in when the lead-in alone does not select the input.
Invalid blob coverage is rejected before staging, so a failed goal can be saved
without retaining an unsupported coverage claim. An explicitly failed goal may
finish without marking its sections. Its failure remains visible and blocks
convergence. Staged coverage claims still pass their normal validation.
The blob follows prose documents in ingest order and waits for referring documents, by the
rules of [readiness](../reconciler.md#readiness): neither for one outside the selection nor, when
somebody asked for the blob, for one nobody asked for. Its coverage is invalidated when its bytes
or referring section context changes. A `non-normative` mark requires a specific
reason and is rejected while a requirement references the input. Delivery remains
[referenced-asset generation](../../consumers/gen.md#referenced-assets).

`classify_input` selects whole-file asset processing or normal document parsing. See [asset classification](../parsing.md#asset-classification).

### Inputs that leave nothing to decide

The gate leaves most opaque inputs one possible mark. The harness sets it, and no session
reads the file:

- No document links the file: `non-normative`, with a note that says so.
- The sections that link the file are read, and a requirement quotes the link: `covered`,
  with a note that names every requirement whose quote selects the file.

The [sweep](../graph.md#the-sweep) writes the mark. Until then the file derives no goal.
A session decides the rest:

- A file that a document links and no requirement quotes. Its links can state an obligation
  that the graph lacks.
- A file whose format has a [handler](../parsing.md#format-handlers). It can be read as a
  document instead.

A section that links the file and is not read yet holds the file back, because its session
can change the requirement. A project once had hundreds of small templates among its
documents, and each of them would have taken a model session to get the one mark it could have.

## Concept extraction

Search existing requirements before creating one. Attach a source to the matching
obligation, even when another section or document states it. A vanished sentence
removes only the source in this section with `remove_requirement_source`. Delete
the requirement only after its last source is gone. Coverage and stale-anchor
justification inspect every source in the reconciled section.

Source tools: `add_requirement_source`, `remove_requirement_source`, `merge_requirements`.

`list_views` and `list_diagram_suppressions` inspect authored diagrams and decisions.
