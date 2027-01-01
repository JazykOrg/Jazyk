# Trace

The trace links intent to code. Intent is what the documents state. Code is the files
that implement it and the tests that check it. An agent that implements a feature
records the links while it works, in one call.

The trace needs no compilation. A link points at a section or a sentence, so it works in
a project whose graph is empty or behind. Once the graph has requirements, a link
resolves to them.

- [`trace`](#trace-tool) reads: what a document is implemented by, and what a file is
  for.
- [`sync`](#sync) writes: it records links, confirms them, and reports what the
  [change](#the-change) left open as [follow-ups](./follow-ups.md).

## Intent anchors

An anchor names one piece of intent:

- A section, `docs/calendar.md#/calendar/reminders`. It stands for the section and
  everything under its heading. A document path alone stands for the whole document.
- A sentence: a section and a verbatim `quote` in it. It narrows a link to one
  obligation. The quote is matched ignoring whitespace, like every
  [quote](./model.md#provenance).
- A [requirement](./model/requirement.md) id. The id is followed through merges.
- The id of a [suggestion](./authority.md#working-against-a-suggestion) that waits for a
  person. It stands for the suggested text.

A call may shorten an anchor. A path ending names the one document it fits. A fragment
names the one section whose reference ends in it, or whose heading it is, so
`calendar.md#reminders` finds `docs/calendar.md#/calendar/reminders`. A quote finds the
one section that holds it, even when the call names another one. An anchor that fits
several places is rejected with the candidates.

## Links

A link joins one anchor to files and tests. One anchor has one link, however many files
implement it. One file can be in many links.

```yaml
# .jazyk/<set>/gen/links/lnk~calendar-reminders-1f0c2a9b.yaml
id: lnk:calendar-reminders-1f0c2a9b
doc: docs/calendar.md
section: /calendar/reminders
intentHash: 8d2f64c0a1b95e37
files:
  src/calendar/reminder.go: 1c9e02d47b6a8f35
tests:
  - path: src/calendar/reminder_test.go
    name: TestFiresTenMinutesBefore
    hash: 77ab01c2d3e4f506
    result: pass
    source: agent
```

- `id`: `lnk:`, the document and section in words, and a hash of the anchor. Two
  branches that link different sections write different files.
- `doc` and `section`, with an optional `quote`. Or `requirement`.
- `intentHash`: the hash of the anchored text when the link was last
  [confirmed](#confirming), ignoring whitespace. A quote anchor has none, because its
  quote is the text.
- `ownHash`: the same hash without the subsections that have a link of their own. Absent
  when none has one.
- `files`: each path with the hash its content had at confirmation. Paths are relative to
  the project root.
- `tests`: each test file, an optional test name, the hash of the file, and the last
  result with who ran it. `agent` means the agent reported the result. `jazyk` means
  `jazyk test` or `run_tests` ran it. A `pass` counts while the test file is as it was.
  A `fail` counts until a newer result is recorded. A reply marks a result Jazyk observed
  with `source: jazyk`. The command line prints every other one as `reported pass`.
- `refines`: the anchors this one elaborates, e.g. a design section that refines a
  product section.
- `note`: optional, why the link holds, for the next reader. `trace` shows it.
- `suggestion`: the [suggestion](./authority.md#suggestions) the text comes from, until
  the document says it.
- `authored`: the hash of text an agent wrote into a document a person owns
  ([edits by hand](./authority.md#edits-by-hand)).

A link can hold `refines` or `authored` without files. It then covers nothing.

A subsection with files of its own answers for itself. The link of the section around it
stands for the rest of that section. E.g. a new subsection that names its files leaves the
link of its parent `current`, and so does a later edit of that subsection. Linking or
unlinking a subsection keeps the link around it as current as it was.

Links are committed with the store. A merge of two branches that changed one link keeps
the files and the tests of both.

### Status

The status of a link is computed from the link, the documents, and the files on disk. It
is never stored.

| Status | Meaning |
|---|---|
| `current` | the text and the implementing files are as they were at confirmation |
| `intent-changed` | the section or requirement changed, or the quote no longer locates |
| `code-changed` | an implementing file changed and the intent did not |
| `intent-gone` | the section, quote, or requirement no longer exists |
| `code-gone` | a linked file no longer exists |
| `suggested` | the anchor is a [suggestion](./authority.md#suggestions) nobody accepted yet |

- `intent-changed`, `intent-gone`, and `code-gone` are
  [follow-ups](./follow-ups.md#trace).
- `code-changed` asks nobody to record anything. Code changes without a change of intent
  all the time. While the edit belongs to [the change](#the-change), one `info` per edited
  file names the other sections it implements and their tests. An older edit opens nothing,
  so a clean tree can show the status without a follow-up. The command line prints
  `current (code edited since, nothing to record)` for it. Agents read the bare name as a
  request to confirm the link.
- Editing a linked test file alone leaves the link `current`. In a link that names tests
  only, the tests are the implementing files.
- A named test that its file no longer contains is gone. `trace` shows `gone` as its
  result, it opens `test-gone`, and no confirmation renews it.
- A quote anchor stays `current` while its quote locates, whatever changes around it.
- A requirement anchor changes when the requirement's statement changes or its source
  quotes stop locating in the documents on disk. When their sections are gone too and
  nothing took over the text, it reads `intent-gone`.
- The sentence that reads in place of a lost quote is the nearest one by its words. It
  shares half of them, or it is a longer sentence that took all of them in. A sentence that
  stood in the document before the change is another one.
- An anchor follows text that moved. When the section reference is gone, the link finds
  the section with the same text, or the one place its quote still locates. It reads
  `current` there, and the next confirmation rewrites the anchor.
- A renamed heading with unchanged text below it is such a move.
- Text that was reworded on its way is followed too, as long as git shows what it said
  before. The link finds the section of the change that took over at least half of the old
  text, counted in runs of three words. It reads `intent-changed` there. The follow-up
  names both places, and confirming it rewrites the anchor.
- A section that only gave sentences to other sections, word for word, reads
  `intent-changed` too, because a sentence can mean something else under another heading.
  Everything it still says was confirmed. So its follow-up is an `info`, names where the
  sentences went, and has the confirmation ready. The same holds for a link on a whole
  document, and on a section with others below it.
- That takes a text with nothing new in it: no sentence, no heading below its own, and no
  line of code. What stayed is in its old order, and somebody had confirmed the text the
  change began with. Only git still shows that text.
- A section that has the old text only together with the ones below it takes it over when
  it is about as much that text as the other way around. A page the sentences are
  scattered over takes over nothing.
- A linked file that is gone is followed the same way: to the file git says it was
  renamed to, or to the one file of the same name with the recorded content.

### Coverage

- A section link covers its section and every section under it.
- A quote link covers the sentences its quote overlaps.
- A requirement link covers the sentences the requirement is quoted from.
- A quote or a requirement whose sentence was reworded covers the new sentence. Its
  `intent-changed` asks about it, so `unimplemented` does not.
- A file is covered by a link that names it, or by a [component](#components) that maps
  it.

## The change

The change is the unit of work a trace reply is about: what this branch and this working
tree did.

- With git, the change is every edit since the merge base with the default branch:
  commits, staged and unstaged edits, and untracked files that are not ignored.
- The default branch is `origin/HEAD`. When it is not set, it is the first of
  `origin/main`, `origin/master`, `main`, and `master` that exists.
- The same branch on this machine is the base when the work left it later than the
  remote one. A project that merges on one machine and pushes rarely had a remote that was
  thousands of commits behind, and its agents named a `base` in every call.
- On the default branch itself the change is the commits that are not pushed yet and the
  uncommitted edits. Without an upstream it is the uncommitted edits. So it is when more
  than twenty commits followed the upstream, a merge counted as one: they are no single
  piece of work. A commit ends such a change, so an empty one carries a note that `base`
  looks further back.
- Before the first commit everything is the change.
- `base` names another base, e.g. the target branch in CI.
- Git has 30 seconds for each question about the change, because a busy machine is slow.
  Without an answer in time the call is refused with the rule `git-failed`, and its message
  says to try again. A trace once took a project for one without git, because git listed
  its files too late.
- Every reply starts with `change`: the root it serves, the base it compared with, and
  how many sections and files changed. A serving bound to another checkout is visible
  that way. [Waiting text](#waiting-text) counts apart, as `waiting`. A trace of paths or of a
  topic leaves the note about the change out, because it is about something else.

### Waiting text

People often write the text first and commit it, and an agent implements it later. So text
that no code followed yet counts as part of the change:

- When the commits right before the base touched documents and no source file, their
  documents belong to the change.
- Jazyk looks at most twenty commits back. It stops at the first one that touched a source
  or test file. It passes over a commit that touched neither, e.g. one that only holds the
  graph.
- `change` counts the sections only they changed as `waiting`, so a clean working tree
  still reads as one. Its note names the commits.
- What only they opened reads `before: true`
  ([reading follow-ups](./follow-ups.md#reading-follow-ups)).
- A section waits as long as something the commits opened there is open: an added sentence
  that nothing [covers](#coverage), a link or a ledger row recorded for another text, or a
  link to a document or a heading that does not exist. A follow-up somebody
  [dismissed](./follow-ups.md#dismissing) is not open. An agent that had moved some
  sentences and committed the page with its links was once told that no code followed that
  commit.
- Text the commits only removed waits too, because nobody can tell whether the code follows.
  It waits no more when another section [took it over](#status), or when a link on the whole
  section was confirmed without it.
- When nothing waits any more, the change is what it is without those commits.
- The next commit that touches a source file ends it. What that commit left out stays
  visible where a link stands on the text.
- A named `base` is taken as it is. So is every base while the project has no source file.

### What changed

A changed section is a section whose own text was added or changed. Adding a paragraph
under one heading does not mark its parent. It is `added` when its reference is new, else
`edited`. A changed file is a source or test file that was added, changed, deleted, or
renamed.

- A new section that has the whole text of one that is gone has only moved, e.g. under a
  renamed heading. That is no change.
- Any other section that took the text of another one is changed. Two headings that trade
  their texts say something else than before, and so does a copy under a second heading.
- The number in the reference of a repeated heading does not count. A new section in front
  of one with the same title changes no other.
- A sentence is new in a section that did not have it before. When another section lost it,
  it moved there and is not new.

Source files are the files a set's `source` patterns select. A set without `source`
takes every file with the extension of a programming, markup, style, query, or interface
language. Configuration, data, and lock files are not source by default. Documents of
any set, `.jazyk/`, ignored files, and the files of a nested project are never source
files. A file is a test when its folder or its name says so, e.g. `tests/`,
`reminder_test.go`, or `ReminderTest.kt`.

### Without git

- The first `trace`, `sync`, or `follow_ups` records the hashes of the documents and
  source files in `.jazyk/local/sync.yaml`, and its `change` carries a note that says
  so. The change is what differs from them.
- A `sync` moves a section or a file out of the change once no follow-up of the change
  names it.
- The file keeps the sections that a `sync` moved out before the graph read them.
  [`unread`](#compiling-the-change) and the selection
  [`change`](../frontends/mcp.md#a-part-of-the-documents) hold them until they are compiled,
  because an agent compiles its change after it synced.
- The file is local. It is never committed.
- A project that its enclosing repository ignores counts as one without git.

## Trace tool

`trace({paths?, query?, suggest?, base?, cursor?})` is a read. It takes documents,
sections, source files, folders, ids, or a topic, and shows both directions.

For a document or a section:

```yaml
change: {root: /work/app, base: origin/main, sections: 2, files: 5}
documents:
  - path: docs/calendar.md
    sections:
      - section: docs/calendar.md#/calendar/reminders
        title: Reminders
        changed: edited
        edits:
          - was: Reminders fire five minutes before the event starts.
            now: Reminders fire ten minutes before the event starts.
          - now: A muted event fires none.
            from: docs/calendar.md#/calendar/events
        outdated:
          - {id: req:calendar-41c0aa12, statement: A reminder fires five minutes before the event.}
        links:
          - id: lnk:calendar-reminders-1f0c2a9b
            status: intent-changed
            files: [src/calendar/reminder.go]
            tests: [{path: src/calendar/reminder_test.go, result: pass}]
        components: [ent:calendar]
removed:
  - section: docs/calendar.md#/calendar/faxes
    requirements:
      - {id: req:calendar-faxes-2b71, statement: The app faxes a daily agenda.}
followUps:
  counts: {error: 0, warning: 1, info: 0}
  top: [...]
```

For a source file or a folder:

```yaml
files:
  - path: src/calendar/reminder.go
    intent:
      - {link: lnk:calendar-reminders-1f0c2a9b, section: docs/calendar.md#/calendar/reminders, status: intent-changed}
    component: ent:calendar
components:
  - component: ent:calendar
    name: Calendar
    paths: ["src/calendar/**"]
    stated: [docs/architecture.md#/calendar]
    uses: [ent:contacts]
    usedBy: [ent:notifications]
```

- With no arguments it shows the current [change](#the-change): the changed sections and
  files with their links. It leaves the components out. `answered` counts the answers of a
  person elsewhere that wait for an agent ([questions in sync](#questions-in-sync)).
- `query` looks a [topic](#topics) up.
- `suggest: true` adds [candidates](#candidates) to sections and files that no link
  covers. `note` says so when there is none.
- `edits` holds what the change did to the sentences of a section: at most three, the
  changed and the removed ones first, each cut to the words around the difference. `was`
  needs git. `moreEdits` counts the rest.
- A sentence that moved names the other section: `to` where it went, `from` where it came
  from. Under another heading it can say something else.
- All of a new section is new, so it lists only the sentences that moved there. One that
  took over most of the text of a section that is gone is compared with that section.
- A section asked for by name lists its requirements. In the current change a section lists
  the ones that quote a sentence the change wrote or moved there. A whole document or
  folder lists none, because they repeat its text. `moreRequirements` counts the ones left
  out.
- `outdated` lists the requirements of a section whose sentence is no longer there, and
  `moreOutdated` counts the rest. The text moved on and the graph did not.
- `removed` lists the sections and documents that the change removed while requirements or
  links still stand on them. The next compile settles the requirements
  ([background](./follow-ups.md#background)). `now` names the section that holds most of
  the text.
- `unlinkedSentences` counts the sentences of a section that no link, ledger row, or
  component covers. It is a hint and not a goal.
- `coveredBy` names the [components](#components) whose mapping covers the text of a
  section, so a change of it needs no link. `components` also lists the ones its
  requirements are about.
- A file that no link and no component covers lists the sections that name its path as
  `namedIn`. When the call names it, or its folder, `note` says that no document is linked to it.
  Tests are left out of that note.
- `intent` of a component names the sections whose requirements are about it, then the
  ones linked to its files. `openFollowUps` counts the follow-ups about it, its files, and
  its sections. It is left out at zero.
- A design section that is a component of its own lists itself under `components`.
- `authority: human` marks a document [a person owns](./authority.md).
- `followUps` holds the ones about what the reply shows. For a topic it only counts those
  of the change.
- The end of a path names the one file or folder that has it, e.g. `reminders.py`. `sync` reads
  a file the same way.
- A path that names nothing comes back under `unknown` with the nearest name, or with the paths
  that end in it. A call that names
  nothing else is refused. The refusal says that words to look for go into `query`.
- One reply lists at most twenty sections and twenty files, or eight sections of a topic.
  `cursor` continues. It describes at most five components, and `moreComponents` counts
  the rest.

### Topics

`query` finds the sections whose text on disk says a topic, the requirements that state
it, and the components it names.

- `says` holds the sentences of a section that say the topic, at most three, in the order
  of the text. `requirements` lists the ones that say it, and `moreRequirements` counts the
  others. `files` names the code behind the section. The name of the section asks for its
  links and tests.
- A word matches its other forms, e.g. `log` finds `logs` and not `catalog`. Words like
  `the` and `before` do not count.
- A word that few texts contain counts more. A section says the topic when it holds more
  than half of what the words count together. One that says it in a single short sentence
  comes first.
- When a word appears nowhere, `note` names it. When nothing matches, `note` says so.
- It matches words, not meaning, so it finds no contradiction.

### Candidates

A candidate is a file that probably implements a section, or a section a file probably
implements. No model finds them. These reasons count, and the best candidates come first:

- The section names the file in a code span, e.g. `limits.rs`.
- The change moved a sentence here from a section the file is linked to.
- [The change](#the-change) edited both, and few files and sections besides.
- The file contains a name the section writes in a code span, e.g. `doc-too-large`. A
  name that many files contain says nothing.
- The file contains the section's heading as a name, e.g. `quiet_hours` or `quietHours` for
  a section called Quiet hours. A single word is no such name.
- Both changed in the same commits, from the history of the document or the file. A
  commit that touched few files counts more.
- The file's name or folder repeats the words of the section's heading.

A candidate says why it was picked, e.g. `changed together in 3 commits`. Several reasons
add up, and the reply gives the strongest. One section or file gets at most five
candidates. A candidate is not a link until `sync` records it.

## Sync

`sync({links?, confirm?, components?, unlink?, refines?, requirements?, questions?,
suggestions?, authored?, base?, dryRun?})` records what an agent did and answers with what
is left.

```yaml
links:
  - intent: docs/calendar.md#/calendar/attendees
    quote: The editor expands each group into its members.
    files: [src/calendar/attendees.go]
    tests:
      - {path: src/calendar/attendees_test.go, name: TestExpandGroups, result: pass}
components:
  - {component: ent:calendar, paths: ["src/calendar/**"]}
confirm: change
```

- `links` records or extends links. Files and tests join what the link already has, and
  the link is confirmed. A test file given under `files` is recorded as a test, and
  `path::name` as one test in it.
- A link that names tests of a file keeps those when the file comes without a name. When
  the file changed since, `notes` says how to add another one. A link that lists the whole
  file keeps that when one of its tests is named. Only `unlink` takes something away.
  `notes` names what a link holds beside the files and tests the call gave.
- `confirm` [confirms](#confirming) links.
- `components` records [component mappings](#components).
- `unlink` removes links and mappings by id or anchor. With `files` or `tests` it removes
  only those from the link. A test goes by its name, or by `path::name`. A document or
  section that is gone still names the links that stood there, and all of them go.
- `refines` records `{from, to}`, the design anchor and the anchor it elaborates.
- `requirements` records facts without a compile
  ([requirements in sync](#requirements-in-sync)).
- `questions` leaves a question for a person ([questions in sync](#questions-in-sync)).
- `suggestions` and `authored` serve documents a person owns
  ([authority](./authority.md)).
- `dryRun` writes nothing. Its reply counts under `wouldRecord` instead of `recorded`,
  and its follow-ups are the ones the real call would leave. It only counts the items of
  `requirements`.
- With no arguments it writes nothing and only reports.
- A named test is recorded only when its file contains the name. The last part of a
  runner's name is enough, e.g. `test_expand` of `TestGroups::test_expand`. Otherwise the
  file is recorded without the name, and `rejected` says so.

Each item stands alone. A valid item is recorded. An invalid one comes back under
`rejected` with a repair, e.g. the nearest existing path or section.

```yaml
change: {root: /work/app, base: origin/main, sections: 2, files: 5}
recorded: {links: 1, components: 1, confirmed: 1}
confirmed: [docs/calendar.md#/calendar/reminders]
rejected:
  - item: links[1]
    error: no file src/calendar/attendes.go
    repair: did you mean src/calendar/attendees.go?
followUps:
  counts: {error: 0, warning: 2, info: 3}
  top:
    - id: f:intent-changed:lnk:calendar-reminders-1f0c2a9b
      severity: warning
      note: "docs/calendar.md#/calendar/reminders changed and its code did not: src/calendar/reminder.go"
      excerpt: Reminders fire ten minutes before the event starts.
      do: change the code to match and link it again, or confirm this id when it already does what the text says
      call: {sync: {confirm: [lnk:calendar-reminders-1f0c2a9b]}}
    - id: f:unlinked-change:app/calendar
      severity: warning
      note: "changed, and no link or component says what for: AttendeePicker.kt"
      do: link the section each file implements, or map the folder to a component
  more: 3
unread:
  count: 2
  sections: [docs/calendar.md#/calendar/reminders, docs/calendar.md#/calendar/attendees]
  note: the graph does not hold what this change wrote there. Compile it when the text is final
  call: {begin_goals: {select: [change]}}
```

- `top` lists at most eight follow-ups of the change, the most severe first. `more` counts
  the rest, which [`follow_ups`](./follow-ups.md#reading-follow-ups) lists. One that was open
  [before the change](./follow-ups.md#reading-follow-ups) is counted under `before` and not
  listed, because it came back with every reply. `trace` lists it.
- `confirmed` names the places whose links the call confirmed, at most twenty.
- `ids` lists the requirements, the questions, and the suggestions the call created.
- `notes` says what the call did that its arguments do not say, e.g. that a link of a
  changed section also vouches for a file the call did not name, or where a
  [suggested text](./authority.md#suggestions) goes. A link that the call also
  [confirms](#confirming) needs no note about its other files, because the confirmation
  covers them.
- `newFiles` names the source files the change added to a [component](#components), under
  that component. At most five components and five files of each. The agent can check that
  the design text still describes them. A new file that no component owns is not in it.
- `answered` counts the answers of a person outside the change that wait for an agent
  ([questions in sync](#questions-in-sync)).
- `unread` names the changed sections of the change that nobody has
  [read](./compilation.md#convergence) into the graph, at most ten
  ([compiling the change](#compiling-the-change)).
- What else the compiler has left and what waits for a person elsewhere stays out
  ([background](./follow-ups.md#background)). It asks nothing of the agent, and it stood under
  every reply while nothing about it changed. A question about the change is a follow-up.

Some follow-ups group what one edit left open, so a large change stays readable:

- `code-changed` is one per edited source file. It names the sections the file implements
  whose text did not change, at most ten and the ones with the fewest files first, and the
  test files they link. Tests and deleted files are not reported. None of them asks for
  anything, so a `sync` reply neither lists nor counts them. In a `trace` reply several of
  them are one entry of `top`, `f:code-changed`, which stands last.
  [`follow_ups`](./follow-ups.md#reading-follow-ups) lists each of them.
- `code-gone` is one per link. It also says when the text changed. When the file became a
  folder or moved, its `call` links what stands in for it.
- What rows of the [ledger](#existing-bindings) leave open is one per section, or one per
  file that is gone.
- `unlinked-change` is one per folder and names its changed files. Tests and deleted
  files are not reported.
- `unmapped-code` is one per new folder, the topmost one that holds no mapped file.
- `unimplemented` is one per document and names its sections. A section under another
  listed one is only counted, because a link of the upper one covers both. A sentence that
  only points somewhere else, e.g. `See [receipts](receipts.md).`, states nothing to
  implement. Neither does the text under the title of a new document with sections, because
  it introduces them.
- When the change edited few files, the `call` of `unimplemented` links its sections to
  the source and test files the change edited. It leaves out a file that is linked to
  another text of the change, unless the file contains the section's heading as a
  [name](#candidates). Test files stand under `tests`. `do` says that these files are a guess.
- That `call` quotes the passage the change added to a section with other text, so the link
  does not claim the rest. With more than two such passages it names the section.
- A sentence that moved is not new, but the link of the section it left stays behind. When
  nothing covers the sentence in its new place, `unimplemented` is an `info` that names the
  section it left, and its `call` links the code of that section. More than ten files are
  no `call`. An agent that had to look for this code linked the wrong file first.
  `unallocated-intent` does not repeat it.
- A `call` that confirms is there only when text and code both changed, or when the section
  only [gave sentences away](#status). Where else the code did not change, `do` names both
  ways out.
- `dependency-rule` is one per file and target component.
- `broken-link` is one per document or heading that is missing, and names the sections
  that link to it.
- When design sections name the path of every changed file, or of a folder above it,
  `unlinked-change` or `unmapped-code` offers that mapping. `unmapped-component` and
  `unimplemented` do not repeat it.

### Compiling the change

The agent that wrote a sentence, or the code for it, knows what it says. So a piece of work ends
with that text in the graph, and no backlog grows behind it.

- `unread` in the reply of [`sync`](#sync) and of
  [`follow_ups`](./follow-ups.md#reading-follow-ups) names the sections that are left. `call` opens
  them with [`begin_goals`](../frontends/mcp.md#a-part-of-the-documents). The agent writes down what
  they say, and `done` commits it. No other model runs and nobody has to
  [approve](./control-plane.md#compiling-needs-no-approval) it.
- It names what the change wrote. It also names the [text committed before it](#waiting-text)
  that a link of the change stands on, because whoever implemented a text has read it. The rest of
  the backlog is no work of this agent.
- Of a long section that nobody has read it takes only
  [those sentences](./goals/reconcile-section.md#a-part-of-a-section). What else stands there waits
  for a compile of the section. A PlantUML block that the change added or edited is
  [a section of its own](./parsing.md#section-tree), and `sections` names it too.
- `call` selects `change`. A repository that ignores `.jazyk/` does not say which links the change
  recorded. There `sync` keeps their IDs in `.jazyk/local/sync.yaml` until the change ends, so later
  calls know the committed text that they stand on.
- It is no follow-up. It has no severity, nobody dismisses it, and the
  [strict check](../frontends/cli.md#strict-check) does not ask for it, because a project can go
  without a graph.
- It is left out when nothing of the change is unread. A serving without the
  [goal tools](./tools.md#goal-tools) leaves it out too.
- In a session that holds a goal batch it has no `call`. `note` names the batch to finish with
  `done` first. An agent whose `done` was refused once saw no `unread` in the next reply and
  had to find out whether the graph held its text.
- On the command line it names `jazyk compile --select change`, which starts a model session.
- An agent that skips it breaks nothing. The next compile reads the text.

### Confirming

Confirming says that the code implements the text as both stand now, and that the linked
tests pass. It stores their current hashes. Nothing checks it, so it is asked for only
where the text changed.

- Recording a link confirms it, also one that is there already. Files and tests of it that
  are gone give way to the new ones.
- `confirm: change` confirms every link whose text and code the change both edited. The
  agent worked on both sides. It also confirms a link whose text or files only moved, and
  one whose section only [gave sentences away](#status). Editing a test alone does not
  answer a changed intent.
- `confirm: change` leaves a link whose intent changed while its code did not. Someone
  has to look at the code once. It is confirmed by id. `notes` names the places it left,
  because an agent once took them for confirmed.
- It also leaves a link whose code alone changed, because nobody has to vouch for it
  ([status](#status)).
- The change holds every edit of the working tree, also the edits of somebody else who
  works in it. An agent that shares a checkout confirms by id, section, or file.
- An agent that knows its code contradicts one of the sections does not use
  `confirm: change`. It confirms the others by name and reports that one.
- `confirm: [...]` takes link ids, anchors, files, and follow-up ids. A file confirms
  every link that names it, and a section every link at it or below it.
- A linked file can have changed before this change too, after somebody last confirmed the
  link. The confirmation covers that older edit as well. The follow-up that asks for it names
  the file, the last commits since then by their subject, at most three, and the git command
  that shows them, because an agent that learns it afterwards has confirmed an edit it never
  read. `notes` of the call names them again, with the place. Only a repository that holds
  the links can tell.
- A requirement that only the ledger binds is confirmed the same ways, and by its id. That
  records a link with the files and tests of its row
  ([existing bindings](#existing-bindings)). A row that reads `current` needs none.
- Confirming a link whose quote was reworded moves it to the nearest sentence. So does
  confirming a requirement whose sentence was reworded, because the graph still holds the
  old one. The id of a link follows its anchor, so it can change.
- A link whose intent or code is gone cannot be confirmed. It is relinked or unlinked.
- A named test that is gone keeps its place in the link, without a new hash. It is
  relinked or unlinked.

### Requirements in sync

`requirements` records facts the agent already knows, so extraction does not have to find
them again. Each item takes the arguments of
[`upsert_requirement`](./tools.md#write-tools) with an `intent` anchor instead of
separate `doc` and `section`:

```yaml
requirements:
  - intent: docs/calendar.md#/calendar/attendees
    quote: The editor expands each group into its members.
    statement: The attendee editor expands each group into its members.
    entities: [ent:attendee-editor, ent:group]
```

- It is a [conversational graph edit](./tools.md#conversational-graph-edits): it applies
  and reports its follow-ups. The items of one set land in one commit.
- It is optional. The next compile extracts what nobody recorded.

### Questions in sync

`questions` leaves what the agent could not decide where a person finds it, so it outlives
the agent's last message:

```yaml
questions:
  - intent: docs/calendar.md#/calendar/reminders
    question: Should a reminder of a cancelled event still fire?
    reason: The document only says when a reminder fires.
```

- Each one is a [`question`](./model/diagnostic.md#rules-catalog) about the section. A
  person answers it where [every question](./model/diagnostic.md#answers) is answered.
- It is an `info` [follow-up](./follow-ups.md#findings-and-goals) until it is answered or
  [dismissed](./follow-ups.md#dismissing). It stops nobody: the agent takes the smallest
  option and goes on.
- A section can hold several questions. The same question about it is recorded once.
- A question goes along when its section is renamed or its text
  [moves](#status). The next `sync` that writes, or the next compile, rewrites its subject.
- A question whose section is gone says so and stays open. Whoever took the text away
  knows whether the question went with it, and dismisses it then.
- The answer starts no model session. It waits for the agent that works on the project
  next: the question becomes a `warning` with the `answer`
  ([findings](./follow-ups.md#findings-and-goals)). An agent that is told the answer acts on
  it and dismisses the question.

## Components

A component is an [entity](./model/entity.md) that owns code, e.g. a service, a module,
or a layer. Design documents describe components, their responsibilities, and what they
depend on. A mapping says which source paths a component owns.

```yaml
# .jazyk/<set>/gen/components/ent~calendar.yaml
id: ent:calendar
name: Calendar
paths: ["src/calendar/**"]
```

- `id` is what the call named: an entity, or a design section, e.g.
  `docs/architecture.md#/calendar`.
- A section reads as the entity that goes by its heading, once the graph has read the
  section. Until then the graph knows such an entity from another document only, and it can
  be a concept. E.g. `Quiet hours` are times a person sets, and the design section of that
  name describes the module that keeps them. A new section is not read yet when requirements
  came with a sentence that [moved](#status) there.
- Of several entities with that name, the component is the one called a module, component,
  service, package, layer, or subsystem.
- `name` is what the component was called when the mapping was recorded. It names the
  component after its id is gone.
- `paths` are glob patterns relative to the project root. A folder stands for everything
  in it.
- A file belongs to the component with the most specific matching pattern.
- One mapping per component. Recording it again adds the paths, also when one call names
  the entity and another its section. A path of it that matches no file any more gives way to
  the new ones. `unlink` removes paths.
- A mapping covers the text of the sections named after its component.
- A mapping whose entity was deleted opens `dangling-reference`.

A mapped file has a trace without a link of its own:

```
src/calendar/ledger.go → ent:calendar (mapping) → requirements naming ent:calendar
  or an entity it contains → their sections
```

Most code needs only its component. A link refines it where a file carries a specific
obligation.

### Stated paths

A design sentence that names a source path in a code span is a candidate mapping, e.g.
"`calendar/` owns events and reminders".

- The path resolves against the project root, then against the document's folder, then as
  the unique folder or file whose path ends in it. `calendar/` resolves to
  `src/calendar/`. Three dots stand for folders a path leaves out:
  `src/.../reminders.py` resolves to the unique file that fits around them.
- A file, and a path that resolves by its end, count when the sentence starts with them.
  Further on they are only mentioned.
- A section about tests says where they are and owns no code, so a path in it is no candidate.
  Its heading, or one above it, has the word `test`, `tests`, or `testing`.
- A folder that holds several documents and no source file beside them is no candidate. Neither
  is one that holds all code of the project in several folders. A component that owns everything
  answers for every edit and says nothing about any.
- The component is the entity the section [reads as](#components), else the entity the
  sentence is about, else the section itself. A sentence is about an entity when it starts
  with its name or names it right after the path, e.g. "`calendar/` holds the Calendar". An
  entity it mentions further on does not count.
- A resolved path that no mapping confirms opens
  [`unmapped-component`](./follow-ups.md#architecture). `sync` confirms it.
- A path that starts with an existing top-level folder and does not resolve opens
  `stated-path-missing`, unless a set selects it as a document or git ignores it. A build writes
  what git ignores, so a fresh checkout does not have it. A mapping that matches no file opens
  the same follow-up.

### Architecture guidance

- A new source folder that no component maps opens `unmapped-code`. The agent maps it to
  a component, or records the design in a document it may edit. It is an `info` when
  every file in the folder has a link.
- A changed section whose requirements reach no mapped component opens
  `unallocated-intent`, in a project that has mappings.
- None of them blocks. A project without design documents dismisses them or maps its
  folders to sections.

### Dependency rules

A document can deny a dependency, e.g. "The calendar never imports the mail module." When
both components are mapped, the engine checks the rule:

- A rule is a sentence or a requirement that names one mapped component, a denied
  dependency (`must not`, `never`, `may not`, `does not`, or `cannot`, with `depend on`,
  `import`, `use`, `call`, `access`, or `reference`), and then another mapped component.
- The check reads the import lines of the first component's files. It reports a line that
  refers to the second component's path as `dependency-rule`, with the file and the line.
- It reports only what a document denies. An undocumented dependency is not a finding.

### Design and product documents

A design section that links to a product section with a Markdown link elaborates it.
`trace` shows the relation in both directions, as `refines` and `refinedBy`. `sync`
records an explicit `refines` where the prose has no link.

### Links between documents

A Markdown link to a document or a heading that does not exist opens
[`broken-link`](./follow-ups.md#trace). E.g. somebody deletes a section other documents
point to.

- A link names a heading by its anchor as GitHub writes it, by an `id` or a `name` in the
  text, or by its [reference](./parsing.md#references). A link inside one document counts
  too.
- Only the headings of Markdown documents that a set selects are checked. The anchor of a
  source line and of a text fragment is not.
- `do` names what stands in for it: the path a document moved to, the heading that
  [took over the text](#status), else the nearest name.
- It belongs to the change when the change edited a section that holds such a link, or took
  away what the link names.

## Existing bindings

A row of the [ledger](../consumers/gen.md#the-ledger) that `bind` or `generate` wrote
reads as a link on its requirement. It is projected on every read and never copied.

- Its files, tests, and verdicts keep the ledger's own hashes and meaning.
- Its status follows the
  [ledger's derived status](../consumers/gen.md#status-is-derived-never-stored): a row
  whose requirement changed reads `intent-changed`, one whose files changed reads
  `code-changed`.
- The documents count before the next compile does. A row whose sentence was reworded
  reads `intent-changed`. A row whose sentence is gone, with none in its place, reads
  `intent-gone`.
- A file that git saw move is followed.
- One follow-up speaks for every row of a section that is open for the same reason, and
  one `code-gone` for every row of a file.
- A row opens nothing of its own while a link at its text names its code. A row whose
  sentence is gone opens nothing once the change edited or deleted its code, because the
  next compile drops the requirement.
- `confirm` and `unlink` do not change ledger rows. `bind`, `generate`, and `verify` do.
- Confirming a row records a link beside it. The link says that somebody looked. The row
  waits for its tests to run again, e.g. with `jazyk test`.
- `trace` shows the link and not the row when both stand on one requirement.
- `trace` gives the day a test of a row ran as `ran`. The code can be newer, and then the
  row reads `code-changed`.

### What a link settles

A link also stands in for a ledger row. A link that names files or tests and reads
`current` or `code-changed` settles the requirements it [covers](#coverage).

- They open no [`bind`](./goals/bind.md), [`generate`](./goals/generate.md), or
  [`derive-criteria`](./goals/derive-criteria.md) goal.
- A requirement without a current row reads `linked`
  ([derived status](../consumers/gen.md#status-is-derived-never-stored)).
- An entity whose requirements are all settled opens no `generate` goal. An entity that
  was generated before opens none for requirements that were added or reworded since,
  while links settle those.
- A file or test that a link names is not
  [unclaimed](../consumers/bind.md#the-unclaimed-report).
- When the text changes, the link settles nothing until it is
  [confirmed](#confirming) again.

A current row keeps its own status, because Jazyk ran its tests. A row that waited for
an implementation reads `unverified` once a link names one, so its test runs again. That
run records the link's files in the row.

A test of a link that the ledger holds too, with the same file and name, shows the
result of the ledger's last run over the file as it is now, with the source `jazyk`.
Otherwise it shows what the agent reported.

Somebody can still bind or generate a settled requirement by name. `begin_binding` takes
any requirement, and `jazyk gen <entity> --force` generates any entity.

## Several document sets

A trace covers the project, because one branch changes documents and code of several
sets.

- A link is stored in the first set that selects its document. A component mapping of an
  entity is stored in the entity's set.
- Graph ids carry their set, e.g. `ent:<set>::calendar`
  ([API and agents](./document-sets.md#api-and-agents)).
- `setId` narrows a reply to one set. It is optional, except for
  [`revert`](./follow-ups.md#undo) in a project with several sets: a generation number
  belongs to one set.
