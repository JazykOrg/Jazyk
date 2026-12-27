# Follow-ups

A follow-up is something an edit broke or left open, named so an agent or a person can
act on it. Follow-ups guide work without blocking it. An edit applies, and its reply
lists the follow-ups it opened and resolved.

Follow-ups serve the agent that implements a feature. The
[goal board](./reconciler.md) schedules the compiler's own sessions. Both read the same
state.

## What a follow-up is

- It is derived. Every read computes the follow-ups from the documents, the graph, the
  [links](./trace.md#links), and the files. No list of them is stored.
- It exists while its condition holds. No call marks one done. Repairing the state
  closes it, whoever repaired it.
- It says what is wrong, where, and one action that repairs it.

A follow-up has these fields:

- `id`: stable while the condition holds. A finding of this page is
  `f:<kind>:<target>`. A stored [diagnostic](./model/diagnostic.md) keeps its `diag:` id,
  and a goal keeps its `g:` id.
- `kind`: one name of the [catalog](#catalog).
- `severity`: `error`, `warning`, or `info`.
- `target`: the node, section, file, folder, or link it is about.
- `note`: what is wrong, in one sentence.
- `do`: one action that repairs it. It is left out when `note` says it already. A list with
  several questions says what to do with one at the first of them only.
- `call`: optional. The arguments of the tool call that does it, when there is only one
  sensible call, e.g. `{sync: {unlink: [lnk:calendar-reminders-1f0c2a9b]}}`. The command
  line prints it as a command to paste.
- `excerpt`: optional. The text it is about, e.g. the sentence that changed.
- `answer`: optional. What a person [answered](./model/diagnostic.md#answers).
- `before`: optional. `true` when it was open before the [change](./trace.md#the-change):
  the change only touched the same section, or only [waiting text](./trace.md#waiting-text)
  opened it.

A list leaves out `kind` and `target` when the `id` says them. E.g.:

```yaml
id: f:dangling-reference:req:contacts-1f0c2a9b
severity: error
note: names ent:contacts-resolver ("Contacts resolver"), which was deleted ("merged into the store")
do: update_requirement to name another entity, or delete_requirement
excerpt: The Contacts resolver merges two entries that share an address.
```

## Severity

- `error`: something is broken now. A reference names nothing, linked code is gone, a
  linked test fails, or a person rejected the text the code implements.
- `warning`: a likely gap in the current [change](./trace.md#the-change), e.g. a section
  that changed while its linked code did not.
- `info`: worth knowing, e.g. a link without a test. It can stay open.

Interactive work never stops on any of them. `jazyk follow-ups --strict` fails on an error
or a warning that the change opened ([strict check](../frontends/cli.md#strict-check)).

## Catalog

### Graph integrity

| Kind | Severity | Exists while |
|---|---|---|
| `dangling-reference` | error | a requirement, criterion, view, or component mapping names a node that does not exist. A derived fact whose `from` names one is a `warning`. |
| `unquoted-fact` | warning | a conversational edit gave a quote its section does not contain, so the fact is recorded as derived |
| `unattached-requirement` | warning | a requirement names no entity |
| `doc-graph-drift` | warning | a conversational edit deleted a fact and a document still states it, in a section that is not marked `non-normative` |
| `unexplained-non-normative` | info | a section is marked `non-normative` without a note |

### Trace

| Kind | Severity | Exists while |
|---|---|---|
| `intent-changed` | warning | a linked section or requirement changed and its linked code did not. A section whose text [moved with other words](./trace.md#status) counts as changed. `info` when the change edited both and nobody confirmed the link yet, or when the section only [gave sentences](./trace.md#status) to other ones. |
| `code-changed` | info | the change edited a linked source file, and the linked text did not change. It asks for no record ([status](./trace.md#status)). |
| `intent-gone` | error | a link names a section, quote, or requirement that no longer exists. `info` when the linked files are gone too. When the change edited them, the `unlink` stands ready in its `call`. For a [ledger row](./trace.md#existing-bindings): its sentence is gone and its code is as it was. |
| `code-gone` | error | a link names a file that no longer exists, whether its text changed or not |
| `test-gone` | warning | a link names a test that its test file no longer contains |
| `unlinked-change` | warning | the change edited source files that no link and no component covers |
| `unimplemented` | warning | the change added or rewrote sections that no link covers. `info` when they only took over sentences of a linked section ([sync](./trace.md#sync)). |
| `untested` | info | a link the change touched names code and no test. Prose has none, e.g. the chapter of a book. |
| `failing-test` | error | a linked test failed when it last ran |
| `broken-link` | warning | a document links to a document or a heading that does not exist ([links between documents](./trace.md#links-between-documents)) |

### Architecture

| Kind | Severity | Exists while |
|---|---|---|
| `unmapped-code` | warning | the change added a source folder that no component maps |
| `unmapped-component` | info | a document names an existing path for a component and no mapping confirms it |
| `stated-path-missing` | warning | a document names a source path that is not in the project |
| `unallocated-intent` | info | the change touched a section whose requirements reach no mapped component |
| `dependency-rule` | warning | code of one mapped component uses another against a stated rule |

### Authority

| Kind | Severity | Exists while |
|---|---|---|
| `review-intent` | info | an agent wrote a section of a document a person owns, and nobody reviewed it |
| `pending-suggestion` | info | a suggested sentence waits for a person |
| `rejected-intent` | error | a link stands on a suggestion a person rejected |

### Findings and goals

- An open [diagnostic](./model/diagnostic.md) that a judgment or a check filed is a
  follow-up under its `diag:` id, with the severity it carries. The build's own
  bookkeeping (`goal-failed`, `ratification-pending`, `criterion-missing`, `unstable-*`)
  stays out, as does a triaged diagnostic.
- A question somebody left for a person
  ([questions in sync](./trace.md#questions-in-sync)) is one of them. Its `do` says who
  answers it and what to do then.
- A finding that offers a choice of edits puts its question to the person: `do` says to ask it.
  For a `contradiction` without such a choice, `do` says that the person decides which text
  holds. Any other finding has no `do`. Its reasoning is no action, and
  [`diagnostics`](./tools.md#read-tools) shows it.
- A finding a person answered is at least a `warning` until somebody acted on it. Its
  `answer` is an instruction: bring the text and the code in line with it, then
  [dismiss](#dismissing) the finding. In a document a person owns, a
  [suggestion](./authority.md#suggestions) is enough for that. While an
  [answer session](../frontends/acp.md#answer-sessions) works on the reply, it asks for
  nothing.
- An `unjustified-fact` stays out when `dangling-reference` or `unquoted-fact` already
  names the same node.
- A finding of a [check](./compilation.md#checks) stays out once its condition no longer
  holds, e.g. an `unused-entity` that got a requirement. For a `section-too-large`, a
  `doc-too-large`, and an `empty-file` the text on disk decides. The next compile resolves
  the finding in the graph.
- A `broken-link` comes from the text on disk and closes with it. The one a check filed is
  not listed beside it, and its triage holds for both.
- Goals reach an agent as counts. `background` names how many goals the compiler has
  open, by [phase](#background). A judgment reaches the list when it filed a finding.

## Edit replies

A conversational edit applies and answers with its consequences. A conversational edit
is a graph write outside a goal batch
([conversational graph edits](./tools.md#conversational-graph-edits)).

```yaml
committed: true
generation: 42
effects:
  graph: [...]
followUps:
  opened:
    - id: f:dangling-reference:req:contacts-1f0c2a9b
      severity: error
      note: names ent:contacts-resolver ("Contacts resolver"), which was deleted ("merged into the store")
      do: update_requirement to name another entity, or delete_requirement
  resolved: [f:unattached-requirement:req:contacts-9]
  counts:
    opened: 14
    resolved: 1
    openInGraph: {error: 14, warning: 3, info: 0}
  background: the next compile has 4 more goals (3 retrace, 1 review-entity). You have nothing to do for them
```

- `opened` compares two states of the graph, before and after the commit: its
  [integrity](#graph-integrity), and the links and component mappings that stand on a node
  that is gone. It lists at most eight, the most severe first. `counts.opened` has them
  all.
- `resolved` lists at most twenty ids that no longer hold.
- `counts.openInGraph` counts the ones of this kind that hold now, across the set.
  [`follow_ups`](#reading-follow-ups) also reads the documents and the code, so it can
  list more.
- `background` says how many goals the edit opened for the next compile, by kind. The agent
  owes nothing for them.
- `advice` holds the messages of [gates](./graph.md#validation-gates) that a goal batch
  would have enforced, e.g. `near-duplicate`. The edit applied.
- `revived` lists nodes that came back under the id they had before their deletion
  ([tombstones](./graph.md#tombstones)).
- `swept` lists what the commit's [sweep](./graph.md#the-sweep) deleted or dissolved, e.g.
  a derived entity nothing names yet, and the attributes it removed. It lists at most
  twenty, and `moreSwept` counts the rest.
- `unnamed` lists, for a [revised sentence](./tools.md#chat-tools), the entities the
  requirement still lists although the sentence no longer names them, as `{id, name}`.
  `unnamedNote` says how to take one off.
- `effects` is the [edit effects](../frontends/acp.md#edit-effects) block.

## What an edit refuses

A conversational edit is refused only when:

- it is malformed, e.g. a grouping of fewer than two members, or an in-place edit names
  no existing node or section;
- it has nothing left to apply, e.g. it names no field to change, or it gives an existing
  fact only a quote that its section does not contain;
- it carries a stale content hash, so applying it would overwrite newer work;
- it would break an invariant the engine computes with: unique ids, an acyclic
  containment tree, an existing `parent`, exactly one provenance per fact;
- it is ambiguous, so the engine cannot tell which node it means.

Everything else applies:

| Edit | What happens |
|---|---|
| Delete an entity that requirements, criteria, or views name | It is deleted. Each node that names it opens `dangling-reference`. |
| Delete an entity that has children | It is deleted. Its children move to its parent. |
| Dissolve an entity a document states, or one with requirements | It dissolves. Requirements that named it name its parent, and with no parent they dangle. The sentences that state it open `doc-graph-drift`. |
| Delete a requirement its document still states | It is deleted. The sentence opens `doc-graph-drift`. |
| Give a new fact a quote that does not locate in its section | The fact is recorded as derived, its reasoning keeps the quote, and `unquoted-fact` opens. |
| Give an existing fact such a quote | The rest of the edit applies. The fact keeps the provenance it has, and `advice` says so. |
| Group entities of different levels or scopes | They are grouped under the nearest parent they share. |
| Mention an entity with a sentence that does not name it | It applies. |
| Create an entity with a name close to an existing one | It is created. `advice` names the lookalike, and the next compile judges the pair. |
| Create an entity whose name looks like syntax | It is created. `advice` says why the name looks wrong. |
| Record a requirement that names no entity | It is recorded. `unattached-requirement` opens. |
| Name an entity that does not exist in a requirement, a criterion, or a view | It applies. `dangling-reference` opens and closes when the entity is created. |
| Give an edge or a transition whose ends the requirement does not list | The ends join the requirement's `entities`. |
| Take an entity off a requirement's `entities` while an edge names it | The edge goes too, unless the edit gives the `edges`. |
| Take the subject of a requirement's transition off its `entities` | The subject stays listed, and `advice` says so. |
| Mark a section `non-normative` without a note, or one that yielded a requirement | It is marked. |
| Restate a requirement as a criterion | It is recorded. `advice` says so. |

A goal batch keeps every gate. The gates protect the graph from an automated extraction
nobody watches ([validation gates](./graph.md#validation-gates)). The two rows on taking
an entity off a requirement hold in a batch as well.

## Dismissing

`dismiss({id, reason})` records that a follow-up is accepted as it is, or that somebody
acted on an answer. It leaves the lists and the counts.

- `id` is the id of any reply. The graph tools write the document set into theirs, as in
  `diag:ds_main::question-04db`, and both spellings name the same follow-up.
- The decision is a file under `graph/decisions/dismissed/`, with the reason and a hash of
  what the follow-up was about. When that changes, the follow-up returns. The file is
  committed with the change, as the tool and the command say.
- The decision holds for as long as the follow-up is about the same thing. A dismissed
  `unmapped-code` covers files the folder gets later. A dismissed `unlinked-change`
  returns when another file of the folder changes.
- A diagnostic is dismissed through its [triage](./model/diagnostic.md#lifecycle-and-triage)
  as `suppressed`. Triage keeps no reason. One that a person answered is resolved instead.
- Dismissing `intent-changed` does not confirm the link. Confirm it when the code is
  right ([confirming](./trace.md#confirming)).
- `dismiss({id, undo: true})` withdraws the decision.
- A dismissal whose follow-up is gone is removed at the next [`sync`](./trace.md#sync).

## Undo

`revert({generation})` restores the nodes one conversational graph edit changed.

- The commit keeps a copy of every node it changed under `local/undo/`, for the latest
  [fifty edits](./graph.md#budgets-and-thresholds). The copies are never committed to a
  repository.
- The copies show the nodes as they stood once the commit had
  [taken in its documents](./graph.md#the-documents-a-commit-takes-in). So a fact stays at the
  place it moved to with a renamed heading or a moved sentence.
- A node that changed again since then is left alone. The reply lists it under `kept`.
- A [placement](./alignment.md#what-applies-and-what-is-proposed) that was pending for a
  node comes back with it.
- A revert is an edit like any other. It commits a generation, reports its follow-ups,
  and can be reverted.
- Documents and code revert through git. `documents` lists the ones the edit also wrote.
- A generation without copies is refused as `nothing-to-revert`, with the generations
  that have some.

## Reading follow-ups

`follow_ups({scope?, kinds?, severity?, cursor?, limit?})` lists them, the most severe
first and the current change's before the rest of the project's.

- `scope` is `change` (the default), `project`, or a path. A path selects the follow-ups
  about a document, a source file, or a folder.
- `kinds` and `severity` narrow the list. A finding is listed under its
  [rule](./model/diagnostic.md#rules-catalog), e.g. `question`. `severity: warning` keeps
  warnings and errors, and `milder` counts the ones it leaves out.
- One reply lists at most twenty. `cursor` continues.

```yaml
change: {root: /work/app, base: origin/main, sections: 2, files: 5}
counts: {error: 1, warning: 2, info: 0}
items:
  - id: f:code-gone:lnk:calendar-reminders-1f0c2a9b
    severity: error
    note: "linked files are gone: src/calendar/reminder.go"
    do: link the file that implements it now, or unlink this one
answers:
  - id: diag:question-6nym
    severity: warning
    note: Should a reminder of a cancelled event still fire?
    answer: No, a cancelled event is silent.
    do: bring the text and the code in line with the answer, then dismiss this id. Where a person owns the document, a suggestion is enough for the text
background:
  note: left for the compiler, which also looks for contradictions. Your change does not wait for it. When the user asked for it, begin_goals goes on with it
  unextracted: 2
  judgment: 11
elsewhere: 4
```

- `answers` lists what a person answered outside the change and nobody acted on yet. It
  waits for the next agent, whatever that agent works on. `counts` leaves it out, and so
  does the [strict check](../frontends/cli.md#strict-check).
- `elsewhere` counts the other follow-ups outside the change. Both are there only for the
  scope `change`.
- `unread` names the sections of the change that the graph has not read, with the call that
  opens them ([compiling the change](./trace.md#compiling-the-change)). It is there only for the
  scope `change`.
- A follow-up belongs to the change when the change touched what it is about: its
  section, a linked file, or the stored file of its link, its mapping, or a node it
  names. A section below its section counts too, also one the change took away.
- A finding of a section the change touched can be older than the change. When git tracks
  the graph and the stored finding did not change, it reads `before: true`. It is listed
  after the change's own. `counts` keeps it apart, under `before`. The
  [strict check](../frontends/cli.md#strict-check) ignores it. The same holds for a graph
  integrity follow-up whose nodes did not change, for a section or a document that was too large
  before, and for what only
  [waiting text](./trace.md#waiting-text) opened, e.g. a section a person committed and
  nobody implemented yet.
- When git does not track the graph, every `dangling-reference` belongs to the change.
  When git does not track the links, so does every `failing-test`.

`jazyk follow-ups` is the same list on the command line
([`jazyk follow-ups`](../frontends/cli.md#jazyk-follow-ups)).

### Background

`background` counts what the compiler has left, so an agent knows how current the graph
is:

- `unextracted`: sections whose text the graph does not reflect yet.
- `outdated`: requirements whose sentence is no longer in the documents. `trace` lists
  the ones of a section it shows ([trace tool](./trace.md#trace-tool)).
- `judgment`: open compile goals that judge facts or review diagrams, without the optional
  ones. The [verdict](./compilation.md#convergence) counts them in its backlog too.
- `human`: questions and ratifications that wait for a person.

A count of zero is left out. So is the whole block when nothing is left. A set nobody
compiled yet only counts what waits for a person, because its graph has nothing to fall
behind. A reply of [`sync`](./trace.md#sync) has no such block.

An agent never has to empty them, and `note` says so. The sections of its own change stand
under `unread` as well ([compiling the change](./trace.md#compiling-the-change)). The
[compiler](./compilation.md) does the rest, when someone runs it. The next compile rewrites an
outdated requirement or deletes
it. It extracts and judges the newest changes first
([batch order](./reconciler.md#batch-order)), so a project with a backlog keeps up with
current work. Criteria, binding, and generation are not in these counts: they start on
request. Restructuring is not either, because it changes no fact.
[`jazyk status`](../frontends/cli.md#meters) counts it.

A build can run in a worktree of its own on the default branch and commit only
`.jazyk/`. Agents keep working in theirs, and git merges the graph
([merging through git](./jazyk-folder.md#merging-through-git)).
