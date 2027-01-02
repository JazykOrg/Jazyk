# Diagnostic

A diagnostic is a first-class node recording a judgment: a contradiction, an ambiguity,
a conformance finding, a pending decision, an uncovered section. Because diagnostics are
nodes, they keep their id across builds and get edited, not regenerated. Human triage
survives recompilation by construction. Diagnostics record findings and questions;
[goals](../reconciler.md#goal-derivation) carry work and are never stored.

Diagnostics enter the graph through the `report_diagnostic` and `resolve_diagnostic`
[write tools](../tools.md#write-tools). Sessions file the judged rules
(`contradiction`, `duplicate-entity`, `duplicate-requirement`, `missing-link`,
`ambiguity`, `lint`, `decision`, `nonconformant-instance`) and no others. The harness
files the rest: the deterministic [checks](../compilation.md#checks), the commit that
lands a `derived` or `decree` fact, generation, and decompilation.

## Fields

- `rule`: the rule that produced it. The id is `diag:<rule>-<hash>`. See
  [identifiers](../model.md#identifiers).
- `severity`: `error`, `warning`, `info`, or `none`. `none` is a considered judgment
  recorded but not surfaced. See [judgment](../concepts/judgment.md).
- `subjects`: the node ids or section references it concerns. Subjects must exist. A
  finding about an attribute subjects its entity and names the attribute in `message`.
  See [validation gates](../graph.md#validation-gates).
- `message`: the human-facing text.
- `reasoning`: why this severity was chosen.
- `lifecycle`: `open` or `resolved`.
- `triage`: `null`, `acknowledged`, `suppressed`, or `wontfix`. Set by a human, never
  changed by the compiler.
- `prompt`: an optional question or proposal attached to the finding. See
  [prompts](#prompts).
- `answer`: the human response, once one arrives. See [answers](#answers).
- `created` and `updated`: generation markers.

## Locations

A diagnostic keeps its semantic `subjects`. File locations are a read projection,
never a second source of truth. All frontends use the same resolver.

- A requirement resolves to its source. An entity resolves to its defining mention:
  the first of its `mentions`, written mentions first, then the ones its requirements
  add, in document order ([node files](../graph.md#node-files)). A finding about an
  entity concerns the entity, which is defined in one place, so its other mentions
  are not locations of the finding. An entity with no mentions resolves to nothing.
- A criterion resolves to its own source and its owning requirement.
- Derived provenance follows `from` references. Redirects resolve before traversal.
  Cycles stop at visited nodes.
- A relationship follows its contributing requirements. A state machine follows its
  subject and transition requirements. A view follows its provenance and members.
- Document and section subjects resolve directly. A proposed edit contributes its
  target and `old_text`, even when another subject already has a location.
- Ledger ownership adds implementing files, anchored sites, and test artifacts for
  affected entities, requirements, and criteria. These are related locations, not
  claims that the diagnostic was measured on a particular code line.
- The same diagnostic counts once per file and once globally. Multiple subject
  paths to a file never multiply its count. Resolved and suppressed findings do
  not count. Severity `none` is not surfaced.
- A finding with no supported location stays project-wide. No frontend assigns an
  arbitrary file or searches the message for a filename.

## Prompts

A diagnostic can carry a `prompt`: a question for the document owner, with optional
suggested resolutions. The prompt lives on the node, so it survives rebuilds exactly
like the finding itself, and every frontend renders the same question from the same
place.

```yaml
prompt:
  question: "orders.md says 21 days, payment.md says 30. Which one holds?"
  options:
    - label: "21 days; fix payment.md"
      edit: {doc: docs/payment.md, section: /payment/rules,
             old_text: "within 30 days", new_text: "within 21 days"}
    - label: "30 days; fix orders.md"
      edit: {doc: docs/orders.md, section: /order/lifecycle,
             old_text: "within 21 days", new_text: "within 30 days"}
    - label: "Both are right; they cover different order kinds"
      answer: "The bounds differ on purpose; make each document name which orders it covers."
  freeform: true
```

- `question`: one sentence, addressed to a person.
- `options`: up to 4 choices. Each has a `label` and exactly one of:
  - `edit`: a suggested edit, `{doc, section, old_text, new_text, facts?}`, the
    same shape the [dual-write tools](../../frontends/acp.md#dual-write-tools) use.
    `old_text` non-empty: `new_text` overwrites it, and an empty `new_text` takes it out;
    `old_text` empty: `new_text` is appended to the end of the section's body. Choosing an
    `edit` is deterministic: no model runs.
    - Whoever files the finding can name a statement in place of the location:
      `{subject, old_text?, new_text, facts?}`. `subject` is a requirement or a criterion,
      and `old_text` is the part of its quote that changes. Without `old_text` the whole
      quote changes. The harness finds the place and stores the shape above. When the
      section holds `old_text` more than once, it stores the whole quote with that part
      replaced, so the edit lands on the right sentence.
    - `facts`: optional, the fact changes the rewrite implies for the requirements it
      touches, each `{id, field, value}`. `id` is a requirement quoted from the
      edit's section; `field` is one of `statement`, `entities`, `edges`,
      `transition`; `value` is the field's new content in the shape
      [`edit_fact`](../tools.md#chat-tools) and `update_requirement` take. The model
      proposing the option fills it when the rewrite changes a structured fact, e.g.
      a transition's destination. See [answers](#answers).
  - `answer`: a prefilled reply. Choosing it hands the reply to the model.
- `freeform`: whether a typed reply is accepted (handled like an `answer`).

E.g., an option whose rewrite changes where a transition lands:

```yaml
- label: "Make the midpoint match the Theo arc table (rival)"
  edit:
    doc: docs/arcs.md
    section: /arcs/the-midpoint
    old_text: "Theo moves from acquaintance to ally."
    new_text: "Theo moves from acquaintance to rival."
    facts:
      - id: req:arcs-29
        field: transition
        value: {subject: ent:theo, from: acquaintance, to: rival,
                trigger: "Ines confronts Theo about the survey"}
```

Who writes prompts: [sessions](../sessions.md) (`rejudge-pair`, `review-entity`,
`abstract-entity`, and chat sessions) attach them through `report_diagnostic`
([write tools](../tools.md#write-tools)) and maintain them the same way: re-reporting
the finding is a natural-key upsert and carries the new prompt. `update_diagnostic`
replaces the question alone; it is served on the chat path and the raw MCP servings
([toolsets](../tools.md#toolsets)), never in a goal session's toolset. The
deterministic [checks](../compilation.md#checks) attach them mechanically where the
resolution is enumerable (`pinned-fact-drift`, `unstable-derivation`); the commit that
lands a `derived` or `decree` fact attaches the
[ratification proposal](#ratification-proposals). A prompt is optional; most
diagnostics carry none. A diagnostic with an unanswered prompt is the `prompt-unanswered`
change and opens the blocked [`answer` goal](../goals/answer.md), which rides in the
verdict's `blocked` count; an info-severity diagnostic whose rule is neither `decision`
nor `question` derives no goal from its prompt (an observation's prompt is advice, not a
standing question).

Gates: an `edit` option's `old_text` must locate in its section
(whitespace-insensitively) when it is non-empty, `label` is required, and `edit` and
`answer` are mutually exclusive per option. With a `subject`, `old_text` must locate in a
quote of it or in a section that holds one, and the error shows the quotes. One error names
every option that failed. Each of an edit's `facts` names a
requirement quoted from the edit's section and an editable field, and its `value`
passes the same gates `update_requirement` runs on that field (a transition's subject
among the requirement's entities, edge ends among them,
entities that exist); facts apply in order, so a `transition` after an `entities`
change is judged against the new list.
A [criterion](./criterion.md) is a subject like any node: a test case that contradicts
the rule it exercises is a `contradiction` with the requirement and the criterion as
its two subjects. `duplicate-requirement` names both sides in `subjects`; one subject is refused, since
a finding whose message names a second statement that its subjects do not is a
finding the other side never sees.
The `section` takes either reference form: `/ref` or the full `doc.md#/ref` the loaded
set displays.

## Answers

Answering is a human act, through any frontend ([LSP code actions](../../frontends/lsp.md#capabilities),
[chat sessions](../../frontends/acp.md#questions-in-chat), the
[GUI](../../frontends/gui.md#questions), the terminal's
[`jazyk answer`](../../frontends/cli.md#jazyk-answer)). The response lands on the node:

```yaml
answer:
  choice: 2        # option index, null for a freeform reply
  text: "The bounds differ on purpose; ..."
  status: handling # applied | handling | handled | failed
  error: null      # why a failed answer could not be acted on
```

- Choosing an `edit` option applies it as a dual write, journaled as `answer` (the entry
  carries the prose replacement and the graph mutation), or as `ratify` for a
  ratification proposal; `dual-write` is the kind the
  [chat dual-write tools](../../frontends/acp.md#dual-write-tools) land. See
  [journal](../graph.md#journal). The file changes on disk, the section hashes
  are absorbed in the same changeset (no recompile owed), and the diagnostic resolves
  immediately with the option's label as the reason (`status: applied`). A requirement
  whose own quoted sentence the edit rewrites is re-anchored in the same changeset, its
  statement mechanically updated when the replaced text appears in it verbatim. Anchors
  the engine cannot re-anchor mechanically go stale normally and the next build
  reconciles them.
- The rewrite carries its fact changes in the same changeset. Each of the option's
  `facts` applies after the re-anchoring as an `update_requirement` on its one field,
  through the gates that tool runs ([prompts](#prompts)). The changeset is all or
  nothing: a fact change the gates refuse fails the whole answer with the reason, the
  document and the graph stay as they were, and no answer is recorded, so the
  diagnostic stays answerable (`update_diagnostic` can re-author the option).
- A re-anchored requirement whose `transition` no listed fact sets follows the rewrite
  mechanically (a ratification proposal's edit excepted: the accepted fact already
  holds its value). The harness diffs the requirement's old quote against its new
  quote word by word (case-insensitive; a word is a run of letters, digits,
  apostrophes, and hyphens) into replaced runs, each removing some old words and
  inserting some new ones:
  - `from` and `to`: a state whose words no replaced run touches stays. When the
    state's words occur once in the old quote and one replaced run removes exactly
    them and inserts at least one word, the state becomes the inserted words.
  - `trigger`: a trigger whose words no replaced run touches stays. When its words
    occur once in the old quote and every run touching them lies inside them and
    replaces words with words, each run is spliced into the trigger.
  - A state or trigger the old quote does not name stays.
  - Anything else is ambiguous (a state removed with nothing in its place, a run
    wider than the state, a state named twice): the transition stays as it was, the
    `review-entity` goals the revised requirement opens on its entities re-read it,
    and the answer's reply names the requirement.

  E.g.: the old quote "Theo moves from acquaintance to ally." rewritten to "Theo moves
  from acquaintance to rival." replaces one run, `ally` → `rival`, exactly the `to`
  state: the transition becomes `to: rival` in the same changeset. Rewritten to "Theo
  turns against her.", one run removes `moves from acquaintance to ally`, wider than
  either state: the transition stays and the review decides.
- The answer settles the conflict the diagnostic concerned. Nothing ties its statements any
  more ([pairs](../reconciler.md#pairs)), so no `rejudge-pair` goal follows. The goals that
  the rewrite opens stay: `review-entity`, which reads the new statement beside the others,
  `declare-edges`, and `derive-criteria`. So a conflict the rewrite creates elsewhere is
  still caught.
- Choosing an `answer` option or replying freeform journals an `answer` entry
  and records the text with `status: handling`. The chat's agent handles the reply
  with its tools. A native reply uses a standalone
  [answer session](../../frontends/acp.md#answer-sessions) when it has neither a chat
  handler nor [accepted input to a named active conversation](#answers-during-a-conversation).
  The handler resolves the diagnostic or updates its prompt and leaves it open.
  The standalone session records `handled` or `failed` with the failure in `error`.
- A reply to a [`question`](../trace.md#questions-in-sync) starts no session, because a
  coding agent asked it. It is recorded as `handled`, and the question stays open as a
  [follow-up](../follow-ups.md#findings-and-goals) until an agent acted on the answer. A
  named active conversation gets it like any other reply.
  The retract option of a ratification proposal runs deterministically without a model.
  A refused retract records no answer ([retract](../goals/ratify.md#retract)). Declining
  a [suggestion](#suggestions) runs no model either.
- An `answer` is a human record, like `triage`: the compiler never overwrites it, and
  a re-detected condition on a node that carries one is not re-asked. A rejected
  suggestion stays rejected across rebuilds.

## Lifecycle and triage

- `open`: the finding stands.
- `resolved`: the condition has cleared. Set through `resolve_diagnostic` with a
  reason, or by the checks when a deterministic finding clears. A ratification proposal
  resolves only through accept or retract; `resolve_diagnostic` on it is refused.
- `triage` is orthogonal to `lifecycle`. A `suppressed` diagnostic stays in the graph and
  keeps being updated, but frontends do not surface it. The compiler shall never
  overwrite a human-set `triage` value. A triage change is journaled as a `triage`
  entry. See [journal](../graph.md#journal).
- A judged diagnostic whose subjects are all gone from the graph is resolved by the
  checks and journaled as `settle-diagnostics`.
- A merge ends the open `contradiction` or `duplicate-requirement` whose statements it
  makes one. The commit resolves the finding beside the merge. A finding that names a
  further requirement or a criterion stays open.
- Some rules are the build's own bookkeeping, settled by the harness or a person and
  never a session's to judge: `goal-failed` (see below), `ratification-pending`
  (accept or retract), and `unstable-derivation` with every other `unstable-` rule (a
  human's ruling). The `diagnostics` read marks them
  `owner: harness`, `resolve_diagnostic` refuses them naming the owner, and the
  review hints leave them out of the open diagnostics a review judges
  ([review-entity](../goals/review-entity.md#hints)).
- A `goal-failed` diagnostic records a goal a session marked failed: its `subjects`
  name the goal's target. For `rejudge-pair` they name both live requirements.
  Deleting or absorbing either requirement retires that failure.
  A failure recorded on a deleted-subject cleanup names the surviving requirement
  while its carrying diagnostic stays open. The recorded goal keeps its original
  pair target in both cases. The `message` gives the goal kind and the session's
  reason. The diagnostic carries the goal kind and its computed `change` at failure. No goal
  of that kind derives on that target while it is open. The store resolves it by itself
  when the same goal's computed change differs from the hash (the work changed, so it is
  worth trying again); otherwise a person answers or resolves it, and the goal derives
  again. Unfinished work files no diagnostic: a goal a build parked is open work the
  verdict counts ([convergence](../compilation.md#convergence)).

## Rules catalog

| Source | Rule | Severity | What it catches |
| --- | --- | --- | --- |
| [parsing](../parsing.md#format-handlers), filed by the checks | `unsupported-format` | warning | retired, resolves when checks run; opaque inputs compile as blobs |
| parsing, filed by the checks | `parse-error` | error | a matched file its format handler cannot read (not valid UTF-8, or unreadable) |
| [coverage](../compilation.md#coverage) | `suspicious-non-normative` | warning | a `non-normative` section whose text still looks normative |
| [`review-entity`](../goals/review-entity.md), [`rejudge-pair`](../goals/rejudge-pair.md) sessions | `contradiction` | warning or error | requirements on an entity that cannot all hold |
| `review-entity`, [`dedupe-candidates`](../goals/dedupe-candidates.md) sessions | `duplicate-entity` | warning | two entities that look like one concept |
| `review-entity`, `rejudge-pair` sessions, checks | `duplicate-requirement` | warning or info | warning: the same obligation recorded twice; info: the same fact intentionally restated in different documents (both kept) |
| checks | `failing-binding` | warning | a bound requirement whose implementing files exist and whose tests fail: the deliverable contradicts the statement |
| checks | `criterion-missing` | warning | a requirement with no criterion while its binding waits for one: the set has a nonempty `source`, generation is released, and no link settles it. One on file stays until the requirement has one |
| checks, `upsert_criterion` gate | `criterion-restates` | warning | a criterion whose normalized text equals its requirement's statement |
| checks | `criteria-conflict` | warning | two criteria about one entity with the same `given` and `when` and different `then`: one situation observed two ways |
| `review-entity` sessions | `missing-link` | warning | a concept the documents rely on but never define; a dead file link is `broken-link`'s finding, never this rule's |
| sessions | `ambiguity` | info, warning, or error | a statement open to more than one reading |
| sessions, chat | `decision` | info, warning, or error | a choice the documents leave open, the `prompt` carrying the question and its options; unanswered, it opens the blocked `answer` goal |
| [`sync`](../trace.md#questions-in-sync) | `question` | info | what an agent could not decide while it worked; unanswered, it opens the blocked `answer` goal. Several can stand on one section. |
| [`conform-instance`](../goals/conform-instance.md) sessions, checks | `nonconformant-instance` | warning | an instance that does not conform to its type: an attribute name the type does not declare (mechanical), a value or a link the type's statements rule out (judged) |
| `review-entity` sessions, [docsgen](../../consumers/docsgen.md#plain-english-lint) | `lint` | configurable | a project lint rule violated |
| [checks](../compilation.md#checks) | `unused-entity` | warning | an entity with no referencing requirements and no children |
| checks | `unreachable-entity` | warning | an entity not reachable from the declared roots |
| checks | `stale-provenance` | warning | a `quote` that fails to locate in its section |
| checks | `unstable-extraction` | warning | a natural key deleted and recreated across recent builds |
| checks | `unstable-derivation` | warning | a natural key a GC commit and a compile commit flip back and forth; the pair parks, both justifications ride in `reasoning`, and the `prompt` asks which direction holds |
| checks | `section-too-large` | warning | a section body over 6000 chars; split it |
| checks | `doc-too-large` | warning | a document over 40 sections; split it |
| checks | `empty-file` | warning | a matched file with no content |
| checks | `broken-link` | warning | a relative link to a missing document in a supported format. Subjects are the source document and normalized target, with current source locations in the message. The check ignores links that escape the project root. A missing heading is a [follow-up](../trace.md#links-between-documents) and is never stored |
| checks | `pinned-fact-drift` | warning | a literal the docs pin (a path, id, or value in a code span) that the requirement's bound files never mention |
| checks | `unjustified-fact` | error | a fact or rendered element whose provenance walk ends in neither a verbatim quote in a live section nor a `derived` or `decree` fact with live upstream nodes and an open ratification proposal |
| checks | `containment-mismatch` | warning | a `composition` edge whose part sits in a different branch of the containment tree than its whole |
| checks | `unreachable-state` | warning | a state no path from the initial state reaches |
| checks | `dead-end-state` | info | a state with no outgoing transition: the final state, or a requirements gap |
| checks | `nondeterministic-transition` | warning | two transitions out of one state on one trigger with overlapping guards |
| checks | `unhandled-event` | info | a state and a trigger the subject's requirements name with no transition out of that state on that trigger; silent under two transitions |
| checks | `provider-missing` | warning | an interface-like entity something depends on with no `realization` toward it |
| checks | `provider-ambiguous` | warning | an interface-like entity with more than one realizer |
| [sessions](../sessions.md#resolving-failing-parking) | `goal-failed` | warning, or info on an optional goal | a goal a session marked failed, with its reason; no goal of that kind derives on its target until its computed change differs or a person resolves it |
| the store | `ratification-pending` | info | a `derived` or `decree` fact with no sentence in the documents; the `prompt` proposes one |
| [generation](../../consumers/gen.md), [`derive-criteria`](../goals/derive-criteria.md) sessions | `invented-choice` | error, warning, or info | a choice generation made that the documents leave open, graded by the scope of the invention: error when the invention is the product, warning for an unspecified behavior, suppressible info for an unspecified detail |
| [decompilation](../../consumers/decompile.md#ratification) | `unratified` | info | a drafted document no human has edited since the draft landed |
| `sync`, `write_document` | `doc-suggestion` | info | text an agent suggests for a document a person owns; the `prompt` lands it or declines it ([suggestions](#suggestions)) |
| [project settings](../project-settings.md) | lint rules | configurable | project-specific lint over the graph |

## Ratification proposals

A `derived` or `decree` fact has no sentence in the documents behind it. The commit that
lands such a fact files one `ratification-pending` diagnostic on it, mechanically; the
fact is a `provenance-pending` finding at every derivation, which the blocked
[`ratify` goal](../goals/ratify.md) derives from. The diagnostic is the proposal; the goal
is the count on the board. Each pending fact belongs to one open proposal.
Derived criteria of the same requirement that append to the same section share one
proposal. Their sentences appear together as paragraphs, with all criterion ids in
`subjects`. Replacement edits, decrees, and different requirements stay separate.
An unanswered proposal absorbs new criteria of that requirement at commit, including
compatible proposals left by earlier commits. Answered proposals are never merged.
Accept inserts the combined text once and quotes each criterion's own sentence.
Retract removes every listed criterion. Freeform replies instruct an answer session,
including on combined proposals. They are never inserted as document text.
Ratifying or retracting one member separately refreshes the remaining proposal.

- `subjects`: the fact's node. For an attribute, the entity, the `message` naming the
  attribute.
- `severity`: `info`. A proposal is a question for the author, not a fault in the
  documents, and the counts that ride beside a verdict leave proposals out: an org
  handbook once showed "diagnostics: 264" of which 238 were proposals, burying one
  error and four findings. `jazyk status` counts them on their own line.
- `reasoning`: for a derived fact, the session's reasoning and its `from`; for a decree,
  the author, the time, and the note.
- `prompt`: the question, one `edit` option that inserts the proposed sentence, and one
  `answer` option labeled retract, with `freeform: true`. A freeform reply instructs
  an answer session, as for other questions. The reply is never inserted as document
  text.

E.g.:

```yaml
diag:ratification-pending-2:
  rule: ratification-pending
  severity: info
  subjects: [ent:order-pricing]
  message: "ent:order-pricing is derived and no document states it."
  reasoning: "abstract-entity, g420: req:orders-3 and req:orders-9 share one concern, pricing, separable from the order itself."
  lifecycle: open
  prompt:
    question: "Should docs/orders.md state the pricing module?"
    options:
      - label: "Insert into docs/orders.md /orders/service"
        edit: {doc: docs/orders.md, section: /orders/service, old_text: "",
               new_text: "The order service contains a pricing module that computes totals and applies discounts."}
      - label: "Retract"
        answer: "retract"
    freeform: true
  created: g420
  updated: g420
```

The sentence and its target:

- The sentence is the fact's own text: a requirement's `statement`; an entity's `name`
  and `definition`; an attribute as a sentence naming the entity, the attribute, and its
  type or value. A session that stages a derived fact writes it to be read as prose,
  because the statement is the proposal.
- A decree on a fact that had a quote targets the fact's former source section, and
  `old_text` is the former quote: the edit overwrites the sentence.
- A new derived fact targets the section named by the most primary source locations of
  its `from` facts. A `from` fact no document states counts with the location of the
  facts it was derived from. With no such location, use the subject's primary location,
  then the first available location among its entities. A new decree uses the same
  fallback.
  An insertion leaves `old_text` empty and appends the sentence to the section's body.
- The target is always an existing section. An oversized section or document keeps its
  `section-too-large` or `doc-too-large` advice to split; the proposal never creates a
  document, and it follows the section wherever a split moves it.

The two ways out, for one proposal or for every proposal of a document at once
([by document](../goals/ratify.md#by-document)):

- Accept. Choosing the `edit` is a dual write journaled as `ratify`: the sentence lands in
  the document (as the human edited it), the section hashes are absorbed in the same
  changeset, and in the same changeset the fact's provenance flips to `quote` with the
  landed sentence as the quote (`source` on a requirement, a mention on an entity, the
  attribute's `provenance`). The diagnostic resolves with `status: applied`, the fact is
  no longer a `provenance-pending` finding, the goal is gone. No session runs. A reworded
  statement is unread and opens a `review-entity` as usual. The mention that the sentence
  adds opens none ([edit paths](../compilation.md#edit-paths)).
- Retract. Choosing the retract option runs `retract_decree`
  ([mutations](../graph.md#mutations)) with reason `retracted`, journaled as `ratify`,
  deterministically. A node created by derivation or decree is deleted. A field decreed
  over a quoted fact returns to the prior value and source recorded in the decree's
  journal entry, so its provenance is `quote` again. A deletion's cone opens the usual
  goals (`retrace` on the views and instances that referenced it, `review-entity` on the
  entities whose facts moved). A deleted entity's requirements and mentions move to its
  `parent` first, so nothing is orphaned. See
  [the human path](../goals/ratify.md#the-human-path).

The owner may also write the sentence anywhere in their own words. The next build's
`reconcile-section` matches it by natural key and refreshes the fact's provenance to
`quote` ([requirement identity](./requirement.md#identity),
[entity fields](./entity.md#fields)); the proposal resolves and the goal closes. The
proposal is a convenience, never the only door.

Docsgen renders every open proposal on the subject's page and groups the proposals of one
target document together ([docsgen](../../consumers/docsgen.md)); the LSP shows the
diagnostic at the target section with `Apply:` and `Answer:` code actions; the GUI board
shows the goal blocked with the reason `awaiting ratification`. A `derived` or `decree`
fact with no open proposal is `unjustified-fact`.

## Suggestions

A `doc-suggestion` holds text an agent proposes for a document a person owns
([authority](../authority.md#suggestions)).

- `subjects`: the section the text is for, as `doc.md#section`. The section may not
  exist yet.
- `message`: the text and the reason.
- `prompt`: one `edit` option that lands the text and one `answer` option that declines
  it, with `freeform: false`.
- Landing it writes the document, as a person's own edit does. The changed section is
  then owed extraction like any other. No model runs for the answer.
- When code is linked to the landed text, the links of the section around it stay as they
  were ([working against a suggestion](../authority.md#working-against-a-suggestion)).
- A suggestion that carries `facts` is a revised requirement. Landing it is a dual
  write, like every `edit` option, and owes nothing.
- Declining it records the answer with `status: applied`, resolves the diagnostic, and
  leaves the document as it is. No model runs. Code linked to the text then has no
  reason to exist: see [`rejected-intent`](../follow-ups.md#authority).
- An unanswered suggestion is not in the diagnostic counts. It is the follow-up
  `pending-suggestion`.
- Another suggestion for the same section replaces an unanswered one and keeps its id.
  An answered one stays as it is, and the new text gets its own diagnostic.

## Answers during a conversation

A question answer can name the active `sessionId`. The native frontend records
the answer through the normal answer API, then sends its handling contract to
that conversation as an ordered input. It does not spawn a second handler for
the accepted input. Without a named active conversation the existing standalone
answer workflow applies. Failed input admission falls back to that workflow.
Several independent answers can be submitted while an earlier answer is handled.
Freeform steering text never resolves a diagnostic by itself.
