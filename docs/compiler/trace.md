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

A call may shorten an anchor. `docs/calendar.md#reminders` names the one section whose
reference ends in `/reminders`. A quote given with a document alone finds its section. An
anchor that fits several sections is rejected with the candidates.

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
- `files`: each path with the hash its content had at confirmation. Paths are relative to
  the project root.
- `tests`: each test file, an optional test name, the hash of the file, and the last
  result with who ran it. `agent` means the agent reported the result. `jazyk` means
  `jazyk test` or `run_tests` ran it.
- `refines`: another anchor this one elaborates, e.g. a design section that refines a
  product section. A link can carry `refines` without files.
- `note`: optional, why the link holds.

Links are committed with the store. A merge of two branches that changed one link keeps
the files and the tests of both.

### Status

The status of a link is computed from the link, the documents, and the files on disk. It
is never stored.

| Status | Meaning |
|---|---|
| `current` | the text and the files are as they were at confirmation |
| `intent-changed` | the section or requirement changed, or the quote no longer locates |
| `code-changed` | a linked file changed and the intent did not |
| `intent-gone` | the section, quote, or requirement no longer exists |
| `code-gone` | a linked file no longer exists |
| `suggested` | the anchor is a [suggestion](./authority.md#suggestions) nobody accepted yet |

- `intent-changed`, `intent-gone`, and `code-gone` are
  [follow-ups](./follow-ups.md#trace). `code-changed` is not. Code changes without a
  change of intent all the time.
- A quote anchor stays `current` while its quote locates, whatever changes around it.
- A requirement anchor changes when the requirement's statement changes or its source
  quotes stop locating in the documents on disk.
- An anchor follows text that moved. When the section reference is gone, the link finds
  the section with the same text, or the one place its quote still locates. It reads
  `current` there, and the next confirmation rewrites the anchor.
- A renamed heading with unchanged text below it is such a move.

### Coverage

- A section link covers its section and every section under it.
- A quote link covers the sentences its quote overlaps.
- A requirement link covers the sentences the requirement is quoted from.
- A file is covered by a link that names it, or by a [component](#components) that maps
  it.

## The change

The change is the unit of work a trace reply is about: what this branch and this working
tree did.

- With git, the change is every edit since the merge base with the default branch:
  commits, staged and unstaged edits, and untracked files that are not ignored.
- The default branch is `origin/HEAD`. When it is not set, it is the first of
  `origin/main`, `origin/master`, `main`, and `master` that exists.
- On the default branch itself the change is the commits that are not pushed yet and the
  uncommitted edits. Without an upstream it is the uncommitted edits.
- `base` names another base, e.g. the target branch in CI.
- Every reply names the root it serves and the base it compared with. A serving bound to
  another checkout is visible that way.

A changed section is a section whose own text was added or changed. Adding a paragraph
under one heading does not mark its parent. A changed file is a source or test file that
was added, changed, deleted, or renamed.

Source files are the files a set's `source` patterns select. A set without `source`
takes every file with a programming language, markup, or build format extension.
Documents of any set, `.jazyk/`, and ignored files are never source files. A file is a
test when its folder or its name says so, e.g. `tests/`, `reminder_test.go`, or
`ReminderTest.kt`.

### Without git

- The first `trace`, `sync`, or `follow_ups` records the hashes of the documents and
  source files under `local/sync.yaml`. The change is what differs from them.
- A `sync` moves a section or a file out of the change once no follow-up of the change
  names it.
- The file is local. It is never committed.

## Trace tool

`trace({paths?, query?, suggest?, base?, cursor?})` is a read. It takes documents,
sections, source files, folders, or a topic, and shows both directions.

For a document or a section:

```yaml
root: /work/app
documents:
  - path: docs/calendar.md
    sections:
      - section: docs/calendar.md#/calendar/reminders
        title: Reminders
        changed: true
        requirements:
          - {id: req:calendar-41c0aa12, statement: A reminder fires ten minutes before the event.}
        links:
          - id: lnk:calendar-reminders-1f0c2a9b
            status: intent-changed
            files: [src/calendar/reminder.go]
            tests: [{path: src/calendar/reminder_test.go, result: pass}]
        components: [ent:calendar]
followUps: [...]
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
    findings: 0
followUps: [...]
```

- With no arguments it shows the current [change](#the-change): the changed sections and
  files with their links.
- `query` finds sections by their text on disk, and requirements and components in the
  graph.
- `suggest: true` adds [candidates](#candidates) to sections and files that no link
  covers.
- One reply lists at most twenty sections and twenty files. `cursor` continues.

### Candidates

A candidate is a file that probably implements a section, or a section a file probably
implements. No model finds them:

- Files and sections that changed in the same commits, from the history of the document
  or the file. A commit that touched few files counts more.
- Files whose name or folder repeats the words of the section's heading.

A candidate says why it was picked, e.g. `changed together in 3 commits`. It is not a
link until `sync` records it.

## Sync

`sync({links?, confirm?, components?, unlink?, refines?, requirements?, suggestions?,
authored?, base?, dryRun?})` records what an agent did and answers with what is left.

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
  the link is confirmed. A test file given under `files` is recorded as a test.
- `confirm` [confirms](#confirming) links.
- `components` records [component mappings](#components).
- `unlink` removes links and mappings by id or anchor. With `files` it removes only those
  files from the link.
- `refines` records `{from, to}`, the design anchor and the anchor it elaborates.
- `requirements` records facts without a compile
  ([requirements in sync](#requirements-in-sync)).
- `suggestions` and `authored` serve documents a person owns
  ([authority](./authority.md)).
- `dryRun` reports what would be recorded and writes nothing.
- With no arguments it writes nothing and only reports.

Each item stands alone. A valid item is recorded. An invalid one comes back under
`rejected` with a repair, e.g. the nearest existing path or section.

```yaml
change: {root: /work/app, base: origin/main, sections: 2, files: 5}
recorded: {links: 1, components: 1, confirmed: 3}
rejected:
  - item: links[1]
    error: no file src/calendar/attendes.go
    repair: did you mean src/calendar/attendees.go?
followUps:
  counts: {error: 0, warning: 2, info: 3}
  top:
    - id: f:intent-changed:lnk:calendar-reminders-1f0c2a9b
      severity: warning
      note: docs/calendar.md#/calendar/reminders changed and src/calendar/reminder.go did not
      excerpt: Reminders fire ten minutes before the event starts.
      do: check the code, then sync confirm this id or change the code
    - id: f:unlinked-change:app/calendar
      severity: warning
      note: AttendeePicker.kt changed, no link names it and no component maps it
      do: link it to the section it implements, or map its folder to a component
  more: 3
background: {unextracted: 2, judgment: 11, restructuring: 0, human: 3}
```

`top` lists at most five follow-ups of the change, the most severe first. `more` counts
the rest, which [`follow_ups`](./follow-ups.md#reading-follow-ups) lists.

### Confirming

Confirming says that the code implements the text as both stand now. It stores their
current hashes.

- Recording a link confirms it.
- `confirm: change` confirms every link whose code changed, alone or together with its
  intent. The agent worked on both sides.
- `confirm: change` leaves a link whose intent changed while its code did not. Someone
  has to look at the code once. It is confirmed by id.
- `confirm: [...]` takes link ids, anchors, and follow-up ids.
- A link whose intent or code is gone cannot be confirmed. It is relinked or unlinked.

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
  and reports its follow-ups.
- It is optional. The background compiler extracts what nobody recorded.

## Components

A component is an [entity](./model/entity.md) that owns code, e.g. a service, a module,
or a layer. Design documents describe components, their responsibilities, and what they
depend on. A mapping says which source paths a component owns.

```yaml
# .jazyk/<set>/gen/components/ent~calendar.yaml
component: ent:calendar
name: Calendar
paths: ["src/calendar/**"]
```

- `component` is an entity id, or a design section before any extraction, e.g.
  `docs/architecture.md#/calendar`. A section mapping reads as the entity's once an
  entity with the heading's name exists.
- `paths` are glob patterns relative to the project root. A folder stands for everything
  in it.
- A file belongs to the component with the most specific matching pattern.
- One mapping per component. Recording it again adds the paths. `unlink` removes them.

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
  `src/calendar/`.
- The component is the entity the section is about: the entity named like the heading,
  else the entity its sentence names, else the section itself.
- A resolved path that no mapping confirms opens
  [`unmapped-component`](./follow-ups.md#architecture). `sync` confirms it.
- A path that starts with an existing top-level folder and does not resolve opens
  `stated-path-missing`. So does a mapping that matches no file.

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

## Existing bindings

A row of the [ledger](../consumers/gen.md#the-ledger) that `bind` or `generate` wrote
reads as a link on its requirement. It is projected on every read and never copied.

- Its files, tests, and verdicts keep the ledger's own hashes and meaning.
- Its status follows the
  [ledger's derived status](../consumers/gen.md#status-is-derived-never-stored): a row
  whose requirement changed reads `intent-changed`, one whose files changed reads
  `code-changed`.
- `confirm` and `unlink` do not change ledger rows. `bind`, `generate`, and `verify` do.
- A requirement that a current link covers needs no `bind`
  ([bind](./goals/bind.md)).

## Several document sets

A trace covers the project, because one branch changes documents and code of several
sets. The tools take no `setId`.

- A link is stored in the first set that selects its document. A component mapping of an
  entity is stored in the entity's set.
- Graph ids carry their set, e.g. `ent:<set>::calendar`
  ([API and agents](./document-sets.md#api-and-agents)).
- `setId` narrows a reply to one set.
