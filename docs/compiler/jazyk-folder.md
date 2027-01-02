# The .jazyk folder

Every file Jazyk keeps for a project, what it is for, its format, an example, where it
lives, and whether a repository commits it. The rules behind the graph files are in the
[graph store](./graph.md#storage-layout).

## What is committed

A repository commits the current state of the graph, never how it got there:

- The graph: the nodes the documents state (entities, requirements, criteria, views,
  diagnostics, redirects).
- The decisions: judgments made on purpose so a later build does not ask again (two
  similar entities kept apart, a pair of requirements judged consistent, an entity
  reviewed). Each decision names what it judged, so it lapses by itself when that
  changes.
- The sources: each document's sections as the graph last reflected them. They are what
  tells a build which sections changed since.
- The ledger: which deliverable files implement which requirement, and their last
  verdict.
- The trace: which files and tests implement which section or sentence, and which source
  paths belong to which component ([trace](./trace.md)).

History is what git is for. Work to do is never stored: every build computes it again
from the committed state and the documents on disk
([what needs building](./graph.md#what-needs-building)). A build's own progress (the batch
it is on, what it parked, its spend) lives in memory, in the build's run file on a local
machine, or in the host's database when hosted, and is gone when the build ends.

## Zones

- **Committed**: `.jazyk/` and the set directory `.jazyk/<set-id>/`, except the two
  folders below.
- **`local/`**: what one machine's runs leave behind: the commit counter, the last
  verdict, costs, controls, the journal, locks, an interrupted build's run file, task
  runs, stop flags, local sockets. Never committed. Machine state never sits at the
  top of `.jazyk/` or of a set directory: the project's goes in `.jazyk/local/`, a
  set's in `.jazyk/<set-id>/local/`.
- **`derived/`**: output rebuilt from the committed files: derived graph kinds, diagrams,
  docsgen. Deleting it loses nothing. Never committed.
- **The log directory**: transcripts, chats, feedback, replay snapshots. Outside the
  project, never committed ([logs](#logs)).

## Layout

```
.jazyk/
  jazyk.toml                         committed   project configuration
  .gitignore                         committed   generated: what a repository commits
  .gitattributes                     committed   generated: the merge driver for set files
  README.md                          committed   generated: this layout in brief
  local/                             local       project machine state
  <set-id>/                          one document set, e.g. my-set-ks8mf/
    store.yaml                       committed   store version
    graph/alignment.yaml             committed   pending anchor placement evidence, when used
    graph/entities/<id>.yaml         committed   one entity
    graph/requirements/<id>.yaml     committed   one requirement
    graph/criteria/<id>.yaml         committed   one criterion
    graph/views/<id>.yaml            committed   one curated view
    graph/diagnostics/<id>.yaml      committed   one finding or question
    graph/redirects/<id>.yaml        committed   one merged or deleted id
    graph/tombstones/<id>.yaml       committed   what one deleted node was
    graph/decisions/lookalikes/<pair>.yaml  committed   two similar entities kept apart
    graph/decisions/pairs/<pair>.yaml       committed   two requirements judged together
    graph/decisions/reviews/<id>.yaml       committed   one entity reviewed
    graph/decisions/conformance/<id>.yaml   committed   one instance checked against its type
    graph/decisions/structure/<id>.yaml     committed   one requirement judged not structural
    graph/decisions/curation/<id>.yaml      committed   one view's query matches reviewed
    graph/decisions/dismissed/<id>.yaml     committed   one follow-up accepted as it is
    sources/<doc path>.yaml          committed   one document as the graph last reflected it
    gen/ledger.yaml                  committed   the deliverable-wide ledger keys
    gen/entities/<slug>.yaml         committed   one entity's generation state
    gen/requirements/<id>.yaml       committed   one requirement's binding and verdict
    gen/criteria/<slug>.md           committed   one judged criterion's test setup
    gen/links/<id>.yaml              committed   one link from intent to code and tests
    gen/components/<id>.yaml         committed   the source paths one component owns
    local/                           local       this machine's state
    derived/                         local       rebuilt output
```

`<set-id>` is the set's id from `jazyk.toml`, made from its name when the set is
created: the name as a slug, then `-` and five random characters. A set named `My set`
lives in `.jazyk/my-set-ks8mf/`. The id never changes; renaming the set changes only its
`name` in `jazyk.toml`. Ids from older projects (`ds_7b91362a…`, `ds_main`) stay as they
are ([document sets](./document-sets.md#persistence-and-identity)).

`<id>`, `<pair>`, and `<doc path>` are [file ids](./graph.md#node-files): `:` written `~`,
`/` written `+`, other bytes `%XX`. A pair is the two ids joined by `~`, smaller first.

## Every file begins with what it is

Every YAML file Jazyk writes starts with two comment lines: one plain sentence saying
what the file is and that Jazyk writes it, and a schema line an editor's YAML support
follows for completion and validation. The lines are fixed per kind of file. They never
name an id, a date, or a count, so they never change and never conflict. A load skips
them like any YAML comment. E.g.:

```yaml
# Jazyk requirement: one obligation stated in your docs. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/requirement.json
id: req:shop-orders-4k7q
```

Each schema URL is published on jazyk.org ([schemas](../site.md#schemas)).

## Project files: `.jazyk/`

### `jazyk.toml`

The project configuration: document sets, globs, models, workflow defaults
([project settings](./project-settings.md)). Written by a person or `jazyk setup`.
Committed.

```toml
version = 1
[[sets]]
id = "my-set-ks8mf"
name = "My set"
docs = ["docs/**/*.md"]
roots = ["docs/main.md"]
```

### `.gitignore`

Generated. Ignores everything, then keeps the committed paths by name, so a new kind of
output never enters a commit by accident. `/*/` is every set directory; `/local/` and
each set's `local/` and `derived/` stay out because they are not named. Committed.

```
*
!/jazyk.toml
!/.gitignore
!/.gitattributes
!/README.md
!/*/
/local/
/*/*
!/*/store.yaml
!/*/graph/
!/*/graph/**
!/*/sources/
!/*/sources/**
!/*/gen/
!/*/gen/**
.*.tmp
```

### `.gitattributes`

Generated. Committed.

```
/*/store.yaml merge=jazyk
/*/graph/** merge=jazyk
/*/sources/** merge=jazyk
/*/gen/** merge=jazyk
```

Each line names a committed path of every set directory (`/*/` matches any set; the
project's `local/` holds none of these). When a merge finds such a file changed on both
sides, git runs the merge driver named `jazyk` instead of its own line-by-line merge
([merging through git](#merging-through-git)). Git takes the driver's command from the
repository's own configuration, which a repository cannot commit, so `jazyk setup`,
every build, and every `sync` or `dismiss` that writes register it there. Where it is not
registered (a fresh clone before the first of these, a merge on GitHub's website), git
merges the file as plain text.

### `README.md`

Generated when it is absent. This layout in brief: what is committed, what is local, what
is safe to delete. Committed.

### `<random>.tmp`

A new `jazyk.toml` while it is written; it is renamed over `jazyk.toml` at once and
never outlives the write. Ignored by git.

### `local/`

Project machine state. Never committed.

| File | What it is | Format |
|---|---|---|
| `project.lock`, `config.lock`, `documents.lock` | Coordinate project operations, configuration writes, and binary document imports across processes. | empty, advisory lock |
| `ide.json`, `ide-installer/` | The editor adapters' executable path and plugin installs ([editor setup](../frontends/lsp.md#editor-setup)). | JSON, files |
| `removed-sets/<id>.toml` | A removed set's definition, kept for restore ([document sets](./document-sets.md)). | TOML |
| `sync.yaml` | The hashes of documents and source files at the last sync, for a project without git ([the change](./trace.md#without-git)). Also the changed sections whose author was [asked for](./authority.md#edits-by-hand), the ones a sync took out of the change before the graph read them, the sentences that a compile of [a part of a section](./goals/reconcile-section.md#a-part-of-a-section) asked for, and the links that a change recorded in [a repository that ignores them](./trace.md#compiling-the-change). A project without configuration keeps it in the set's own `local/`. | YAML |
| `archive/<set-id>-v<N>/` | A store of another version, archived whole by a build ([store version](./graph.md#store-version)). | a set directory |
| `runtime/runs/<id>/` | One local task run: its frozen request, state, validated result, finalization lock, and cancel flag. `runtime/runs/.admission` admits one active run per project ([task runtime](./task-runtime.md#local-supervision-and-ownership)). | JSON, empty locks |
| `runtime/remote_runs/<id>.json`, `pending-<key>.json` | A run submitted to a remote runtime endpoint, and a submission not yet answered; `.cancel`, `.lock`, and `.ownership` beside them ([remote execution](./task-runtime.md#remote-execution-from-a-local-engine)). | JSON, empty flags and locks |
| `job-cancellation/<job>` | The stop flag of a GUI job, read by the task runs it owns ([jobs](../frontends/gui.md#jobs)). | text |
| `jobs-stopped` | Automatic builds stopped for a GUI that serves the whole project, until an explicit Build ([jobs](../frontends/gui.md#jobs)). | text |
| `acp-edit-sink-<pid>.sock` | The ACP proxy's edit socket while it runs, when it serves the whole project ([doc edit delegation](../frontends/acp.md#doc-edit-delegation)). | Unix-domain socket |
| `runtime-cancel-<pid>-<ms>-<n>` | One ACP session's stop flag for the task runs it owns, when the proxy serves the whole project. | text |

## Committed set files: `.jazyk/<set-id>/`

### `store.yaml`

The store version, the only thing a load checks before reading the rest
([store version](./graph.md#store-version)).

```yaml
# Jazyk store: the version of this set's files. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/store.json
version: 7
```

### `graph/<kind>/<id>.yaml`

One node of the [graph](./model.md). The file holds the node's own facts only: no
generation markers, and no mention a requirement adds by reference
([node files](./graph.md#node-files)).

| Kind | Header sentence |
|---|---|
| `entities/` | `Jazyk entity: one concept your docs name.` |
| `requirements/` | `Jazyk requirement: one obligation stated in your docs.` |
| `criteria/` | `Jazyk criterion: how one would observe a requirement is met.` |
| `views/` | `Jazyk view: what one diagram shows, curated.` |
| `diagnostics/` | `Jazyk diagnostic: a finding or question about your docs.` |
| `redirects/` | `Jazyk redirect: an id merged into another.` |

Every header sentence ends with ` Written by jazyk: edit the docs, not this file.`

An entity:

```yaml
# Jazyk entity: one concept your docs name. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/entity.json
id: ent:analytics-service
name: Analytics Service
stereotype: service
parent: ent:back-office
```

A requirement, with the sentence it came from:

```yaml
# Jazyk requirement: one obligation stated in your docs. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/requirement.json
id: req:services-4h2c
statement: The Platform is built from sixteen services.
entities:
- ent:platform
sources:
- doc: docs/services.md
  section: /services
  quote: The Platform is built from sixteen services.
```

A criterion, what a test checks:

```yaml
# Jazyk criterion: how one would observe a requirement is met. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/criterion.json
id: crit:services-4h2c-m2
requirement: req:services-4h2c
statement: Listing the Platform's services returns sixteen services.
given: The Platform is deployed.
when: Its services are listed.
then: Exactly sixteen services are listed.
provenance:
  derived:
    from: [req:services-4h2c]
    reasoning: the count the requirement states, made observable
```

A curated view:

```yaml
# Jazyk view: what one diagram shows, curated. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/view.json
id: view:class/data-layer-neighbours
kind: class
title: 'Data Layer: neighbours'
members:
- ent:billing-service
- ent:reporting-service
```

A diagnostic: a finding, a question for a person, or a goal a build could not finish:

```yaml
# Jazyk diagnostic: a finding or question about your docs. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/diagnostic.json
id: diag:goal-failed-3kq8
rule: goal-failed
severity: warning
subjects:
- docs/system.md#/platform
message: 'reconcile-section on docs/system.md#/platform failed: the section states two contradictory uptimes'
lifecycle: open
```

A redirect. An empty `to` says that the entity was deleted and no other took its place:

```yaml
# Jazyk redirect: an id merged into another. Written by jazyk: edit the docs, not this file.
# yaml-language-server: $schema=https://jazyk.org/schemas/redirect.json
id: ent:purchase
to: ent:order
```

### `graph/tombstones/<id>.yaml`

What a deleted node was, kept while something still names its id or a document still
states it ([tombstones](./graph.md#tombstones)). A reply uses it to say what a dangling
reference used to name, and a node created again under the same name takes its old id
back.

```yaml
# Jazyk tombstone: what a deleted node was. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/tombstone.json
id: ent:contacts-resolver
kind: entity
name: Contacts resolver
reason: merged into the store
```

### `graph/decisions/<kind>/<id>.yaml`

A judgment a session or a person made on purpose, kept so no later build asks again.
Each decision records a hash of what it judged; once that changes, the decision no
longer applies and the question comes back by itself. A decision with no subject left in
the graph is deleted by the sweep.

| Kind | Decides | Lapses when |
|---|---|---|
| `lookalikes/<pair>.yaml` | Two entities with similar names are different things ([dedupe](./goals/dedupe-candidates.md#verdicts-are-remembered)). | Their lookalike score changes (a rename, a new alias, a new document mentioning them). |
| `pairs/<pair>.yaml` | Two requirements that a finding ties were judged against each other ([rejudge-pair](./goals/rejudge-pair.md)). | Either statement changes, or no open finding ties them. |
| `reviews/<id>.yaml` | The statements on an entity were read together, and the entity was checked against them ([review-entity](./goals/review-entity.md#the-record-of-a-review)). | A statement is added or changes, or the entity's own facts change. |
| `conformance/<id>.yaml` | An instance was checked against its type ([conform-instance](./goals/conform-instance.md)). | The instance or its type changes. |
| `structure/<id>.yaml` | A requirement naming several entities states no structural link between them ([declare-edges](./goals/declare-edges.md)). | The statement changes. |
| `curation/<id>.yaml` | The nodes a curated view's query matched were reviewed: kept or excluded ([curate-view](./goals/curate-view.md)). | The query matches a node it does not list. |
| `dismissed/<id>.yaml` | A follow-up is accepted as it is ([dismissing](./follow-ups.md#dismissing)). | What the follow-up was about changes. |

```yaml
# Jazyk decision: two similar entities judged to be different things. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/lookalike.json
id: ent:audit-log~ent:audit-trail
verdict: separate
score: 0.5          # asked again when the score changes
```

```yaml
# Jazyk decision: two requirements judged against each other. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/pair.json
id: req:orders-holds-4k7q~req:payment-refund-2m9d
verdict: diagnosed
statements:
  req:orders-holds-4k7q: 9f2c41aa07b3d118
  req:payment-refund-2m9d: 41d0e7c2b9aa6f30
```

```yaml
# Jazyk decision: what the reviews of an entity have read. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/review.json
id: ent:order
facts: 554cea9f27e74ea7
read:
  req:orders-holds-4k7q: 9f2c41aa07b3d118
  req:payment-refund-2m9d: 41d0e7c2b9aa6f30
```

### `graph/alignment.yaml`

Pending [anchor placement evidence](./alignment.md#what-applies-and-what-is-proposed)
travels with the committed graph. The file retains an empty list after its last
placement clears, so an old local snapshot cannot revive the proposals.

### `sources/<doc path>.yaml`

One source document's sections as the graph last reflected them. A build compares the
document on disk with this file to know which sections changed since, and to move a
fact whose section was renamed or split ([alignment](./alignment.md)). No line numbers
and no whole-file hash, so an edit to one section changes only that section's entry. A commit
writes the entries of [the sections it took in](./graph.md#the-sections-a-commit-takes-in). The
other entries keep the text they have until a commit takes in theirs.

```yaml
# Jazyk source: docs/system.md as the graph last reflected it, used to spot edits. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/source.json
sections:
  /platform:
    title: Platform
    kind: root
    order: 0
    raw: |-
      # Platform

      The Platform is a retail software system.
    hash: d3365c01adbf8216
coverage:
  /platform: {state: covered}
```

### `gen/`

The [generation and verification ledger](../consumers/gen.md#the-ledger), one file per
row: which deliverable files implement which requirement, and what the last test run
said.

- `gen/ledger.yaml`: the deliverable-wide keys (`medium`, `build`, `support`,
  `contradicted`, `tasks`).
- `gen/entities/<slug>.yaml`: one entity's generation state: the fact hash and the
  requirements it was generated against.
- `gen/requirements/<id>.yaml`: one requirement's binding: implementing files and sites,
  one test per criterion, its last verdict and evidence.
- `gen/criteria/<slug>.md`: the setup file of one judged (`llm`) criterion test.
- `gen/links/<id>.yaml`: one [link](./trace.md#links) from a section, a sentence, or a
  requirement to the files and tests that implement it.
- `gen/components/<id>.yaml`: the source paths one
  [component](./trace.md#components) owns.

```yaml
# Jazyk ledger row: how one requirement is implemented and verified. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/ledger-requirement.json
id: req:main-js-2
entity: ent:sort-cli
files:
- main.js
tests:
  crit:main-js-2:
    verdict: pass
verdict: pass
```

## Local set files: `.jazyk/<set-id>/local/`

What this machine's runs leave behind. A fresh clone has none of it and works without it
([a fresh checkout](./graph.md#a-fresh-checkout)).

| File | What it is | Format |
|---|---|---|
| `build.yaml` | The commit counter, the last build's verdict, the latest builds' costs (each build's own and their sum), spend, open diagnostic counts, and each document's content hash at last reconcile (a document is unchanged when it and the recorded sections match). Its counter is the commit point readers check. | YAML |
| `run.yaml` | The open work this machine's commits recorded, with causes, the goals ended builds parked, pending anchor moves, and the resolved roots ([a build's progress](./graph.md#a-builds-progress)). A record leaves when its work resolves. Hosted builds keep the same in the host's database. | YAML |
| `runs/<run>.yaml` | One running build's progress: its sessions in flight, its session count and spend, and the goals it parked so far ([a build's progress](./graph.md#a-builds-progress)). Deleted when the build ends; swept when its build has no live open entry. | YAML |
| `control.yaml` | Workflow modes and the releases on this machine ([control plane](./control-plane.md#modes-and-releases)). | YAML |
| `journal/g<N>.yaml` | One entry per commit on this machine: its mutations, the goals it resolved, its cost ([journal](./graph.md#journal)). What `jazyk explain`, `ripple`, and the cost report read. | YAML |
| `undo/g<N>.yaml` | The nodes one conversational graph edit changed, as they were before it, with the placements pending for them. What [`revert`](./follow-ups.md#undo) restores. The latest fifty are kept. | YAML |
| `workers/<id>.yaml`, `open/<task>~<worker>.yaml` | Who is attached, and what each has open (goal batches, ledger rows, build runs), for information only ([workers and open work](./control-plane.md#workers-and-open-work)). | YAML |
| `decompile/drafts.yaml` | Draft documents awaiting the owner ([decompile](../consumers/decompile.md)). | YAML |
| `deliverable-baseline/` | Deliverable files as they were before a generation run touched them ([gen](../consumers/gen.md)). | files |
| `merged.yaml` | Source sections a git merge left for the next build to reconcile, written by the [merge driver](#merging-through-git); the next load drops their hashes in `sources/` and deletes the file. | YAML |
| `control.yaml.bad` | A `control.yaml` that did not parse, moved aside before the next write. | YAML |
| `jobs-stopped` | Automatic builds of this set stopped by a GUI Stop, until an explicit Build ([jobs](../frontends/gui.md#jobs)). | text |
| `cancel-<nonce>` | One worker session's stop flag while it runs ([sessions](./sessions.md)). | text |
| `acp-edit-sink-<pid>.sock`, `runtime-cancel-<pid>-<ms>-<n>` | The ACP proxy's edit socket and a session's task stop flag, when the proxy serves one set. | Unix-domain socket, text |
| `.lock`, `.ledger.lock`, `.committing` | The commit lock, the ledger's writer lock, and the marker present while a commit writes. | empty |

A socket path longer than the operating system allows (about 100 bytes) moves to the
user's runtime directory (`XDG_RUNTIME_DIR`) or temporary directory instead, under the
same name.

```yaml
# Jazyk build state: this machine's commit counter, last verdict, and costs. Written by jazyk, never committed.
# yaml-language-server: $schema=https://jazyk.org/schemas/build.json
generation: 12
verdict: {state: incomplete, open: 1, blocked: 75}
spent: {sessions: 8, rounds: 124, tokens: 0}
diagnostics: {info: 48, warning: 2}
docs:
  docs/services.md: b6630e71887ddd69
  docs/system.md: 025ab4fec81a8b05
```

```yaml
# Jazyk control: workflow modes and approved releases on this machine. Written by jazyk, never committed.
# yaml-language-server: $schema=https://jazyk.org/schemas/control.json
compile: manual
generate: manual
worker: any
released:
  compile:
    docs/system.md: 025ab4fec81a8b05
```

```yaml
# Jazyk journal entry: one commit to the graph and why it happened. Written by jazyk, never committed.
# yaml-language-server: $schema=https://jazyk.org/schemas/journal.json
build: g12
generation: 12
kind: session
batch: [g:reconcile-section:docs/system.md#/platform]
mutations:
- {op: upsert_requirement, id: req:system-platform-9k2d}
resolved_goals:
- {goal: g:reconcile-section:docs/system.md#/platform, justification: "One new obligation extracted; section covered."}
tokens: 4100
```

## Derived set files: `.jazyk/<set-id>/derived/`

Derived outputs are disposable. A load recomputes the derived graph kinds. Builds,
editor commands, and preview operations write their own projections.

| Path | What it is | Format |
|---|---|---|
| `graph/relationships/<id>.yaml` | One entity pair's typed connections, from requirement `edges` ([relationship](./model/relationship.md)). | YAML |
| `graph/state-machines/<id>.yaml` | One entity's states and transitions, from requirement `transition`s ([state machine](./model/state-machine.md)). | YAML |
| `diagrams/<kind>/<slug>.puml`, `.svg`, `.png` | One rendering per view ([output layout](./diagrams.md#output-layout)). | PlantUML, SVG, PNG |
| `docsgen/` | Generated requirements documentation ([docsgen](../consumers/docsgen.md)). | Markdown |
| `last-build/<doc path>` | Text reconstructed from the stored sections by `jazyk.showLastBuild` for the editor diff ([commands](../frontends/lsp.md#commands)). | UTF-8 text |
| `preview/<hash>.json` | Live graph previews ([live preview](./live-preview.md)). | JSON |

```yaml
# Jazyk relationship: connections between two entities, derived from requirements. Written by jazyk, never committed.
# yaml-language-server: $schema=https://jazyk.org/schemas/relationship.json
id: rel:analytics-service~order-store
members: [ent:analytics-service, ent:order-store]
contributions:
- {a: ent:analytics-service, b: ent:order-store, type: association, requirements: [req:storage-access-7f3m]}
```

## Files from earlier versions

Earlier versions kept some machine state at the top of `.jazyk/` or of a set directory.
Each moved to a `local/` folder; the engine reads the old place once and then removes
it:

- `runtime/` → `local/runtime/`. While a run an earlier version started is still
  active, the engine keeps using the old folder, so the run's supervisor finds its
  files. Once none is active, the folder moves.
- `job-cancellation/` → `local/job-cancellation/`. Its flags belong to the jobs of a GUI
  process that has ended; it is removed with the old `runtime/`.
- `<set-id>/jobs-stopped` and `jobs-stopped` → the same name in `local/`. A Stop that
  is still in effect stays in effect.
- `acp-edit-sink-<pid>.sock` → `local/`. A proxy creates its socket at start; an old
  socket whose process has ended is removed.

Other leftovers are no longer written or read and are safe to delete: `trace/`,
`sessions/`, and `agents-md.stamp` at the top of `.jazyk/`. A hosted workspace may
hold `local/records/` and `conversations.json` from earlier versions; the engine
leaves the first for the host to import and moves the second into the host's record
store when it has one ([host records](./hosted-runtime.md#host-records)). Git ignores all of them.

## Logs

Logs record what ran. Nothing reads them to compile, they grow with use, and they are
private to whoever ran it, so they live outside the project and never enter git.

- Locally, in the log directory: `JAZYK_LOG_DIR` when set, else the operating system's
  cache directory (`~/Library/Caches/jazyk` on macOS, `$XDG_CACHE_HOME/jazyk` or
  `~/.cache/jazyk` elsewhere), then `<project>-<key>/`, `<project>` the project
  directory's name and `<key>` the first eight hex digits of a hash of its absolute path.
  `jazyk status` prints the path. Files older than 30 days are removed when a build
  starts.
- In the browser, in the page's storage ([wasm](../frontends/wasm.md)). The engine
  writes no log files there: its in-memory workspace has no host log directory.
- Hosted, through the host's record store ([host records](./hosted-runtime.md#host-records)).

| Path in the log directory | What it is | Format |
|---|---|---|
| `<set-id>/trace/<run>.jsonl` | Session transcripts, one event per line ([trace events](./sessions.md#trace-events)). | JSON Lines |
| `<set-id>/sessions/<id>.jsonl`, `sessions/<id>.jsonl` | Chat conversations ([session store](../frontends/acp.md#session-store)). | JSON Lines |
| `<set-id>/feedback.jsonl` | `report_feedback` entries ([feedback](./tools.md#feedback-tool)). | JSON Lines |
| `<set-id>/snapshots/<batch>/` | Graph copies per batch for replays, written only by `jazyk compile --record` ([snapshots](./sessions.md#snapshots)). | a set's files |
| `<set-id>/benchmark/` | Benchmark results and per-case transcripts ([benchmark](../benchmark/benchmark.md)). | YAML, JSON |
| `.jazyk/trace/<run>.jsonl` | Transcripts of work on the whole project rather than one set. | JSON Lines |

```json
{"at":"2026-11-10T09:12:00Z","kind":"confusing","subject":"upsert_criterion","message":"The given/when/then fields read as required for a derived criterion."}
```

## Merging through git

A project can be compiled in more than one place, e.g. on jazyk.dev and on a laptop, and
the places meet only through git. The committed files are designed for that:

- They hold the current state only: no counter, no generation, no work queue, no history,
  no local path. Two places that did the same thing write the same bytes.
- Node ids and decision names come from natural keys
  ([identifiers](./model.md#identifiers)): different nodes never share a file, and the
  same node lands in the same file.
- After a merge, the next build computes what needs building from the merged state, the
  same as after any edit. Nothing is carried over that could disagree with it.

What still meets in one file is a real overlap: both places changed the same node,
decision, source, or ledger row. The merge driver `jazyk merge-file` merges such a file
field by field:

- Fields only one side changed take that side.
- Lists that are sets (`aliases`, `entities`, `members`) take the union.
- A ledger row takes the side with the newer verdict (`lastRun`).
- A [link](./trace.md#links) keeps the files, the tests, and the `refines` of both sides,
  and a [component](./trace.md#components) the paths of both. What one side removed and
  the other left alone stays removed. Where both sides recorded a different hash, the
  current branch's stays. If it no longer fits the merged text or code, the link reads
  `intent-changed` or `code-changed` like after any other edit.
- A decision both sides changed differently keeps the current branch's value. A
  decision whose hashes no longer match the merged graph simply lapses, and its
  question comes back.
- A source section both sides changed differently keeps the current branch's text and
  is listed for the next build to reconcile, as below.
- Any other field both sides changed differently keeps the current branch's value, and
  the driver lists the node's source sections in the set's `local/merged.yaml`. The
  next load drops those sections' `hash` in `sources/`, so the build sees them as
  changed and reconciles them again. Nothing is chosen silently. (The driver cannot
  edit `sources/` itself: git writes the merged tree after every driver has run.)

Two rules keep places from fighting:

- Compile a given document change in one place, then pull it everywhere else. Two places
  compiling the same edit reach the same ids but write different model text
  (`reasoning`, `definition`), and every such node becomes an overlap.
- Run the same store version everywhere. A binary that finds a store newer than its own
  refuses to write and asks for an upgrade; it never archives it
  ([store version](./graph.md#store-version)).

## Input processing decisions

`graph/decisions/inputs/<file id>.yaml` records a selected file's processing mode,
classification reason, and original byte SHA-256. The `id` is the project-relative
input path. These decisions are committed compiler state. A changed byte hash
invalidates reconciliation, not the processing mode. No user configuration is
required. See [asset classification](parsing.md#asset-classification).

## Requirement source storage

Version 7 stores requirement `sources` as a non-empty list. Only version 6
upgrades in place. Earlier stores archive and rebuild.
An in-place upgrade preserves requirement IDs and ledger bindings.

## Diagram decisions

`graph/views/` holds authored diagram definitions. Version 7 writes no default-view
files. `graph/decisions/diagram-coverage/` holds reasoned suppressions with baseline
measures, identities, hashes and provenance. Expired decisions remain inspectable
until their area disappears. Rendering files remain under derived output.

## Open changeset records

`local/open/<work-id>/` holds one open changeset:

- `opening.json` holds what the batch found when it opened: the store it read, the goals
  that were open, and the opening reply. It is written once, before the first event.
- `events.jsonl` records accepted staged calls and lifecycle events. An event carries the
  receipt, the batch, its staged mutations, and the nodes each mutation touches. It does
  not repeat the opening.
- `lease.json` holds the last heartbeat.
- `manifest.yaml` projects the latest event, including the owner epoch, opening
  generation, heartbeat and expiry.

`local/journal/open-work.jsonl` records the lifecycle audit. Runtime snapshots remain
local. These records never enter Git or source/delivery exports. Expiry unlocks work and
never deletes it. Explicit discard removes staged payload and retains a small lifecycle
audit receipt. A commit does the same. Both remove `opening.json`.

A fresh MCP opening persists one event at sequence `0`. It carries the receipt and the
staged state. Resume restores ownership from the event receipt, and the store the batch
read from `opening.json`. Later accepted staged calls append events. Work with no
staged targets has no overlap warnings or conflict notices.

The cost of a staged call follows the batch, not the project: the store of a large
project is written when the batch opens and never again. The log keeps its earlier events
until it is longer than `OPEN_WORK_LOG_BYTES`. The next event then takes the place of the
whole log.

Native local appends flush the event file before returning. Unix also flushes
the containing directory. On Windows, the first event and atomic replacements
flush a sibling temporary file and publish it with a write-through rename.
The same publication rule applies to Windows lease renewals.

Native local readers scan backward in bounded chunks for the latest
newline-terminated event and deserialize that event alone. An unterminated tail
is ignored on read and removed before the next append. Reads fail if the log has
no complete event or the latest complete event is invalid, and the error names the record.
Discarding such a [damaged record](../frontends/mcp.md#recoverable-changesets) removes its
folder, and the lifecycle audit keeps a line about it. A published graph
journal receipt takes precedence over an open event when commit recovery confirms
publication.

A search for active work opens no changeset whose log and lease are both older than the
time a lease lasts. Nobody can hold that one.

A periodic native local heartbeat atomically replaces `lease.json` under the
open-work metadata lock. It records the event's sequence and owner epoch
with the heartbeat and expiry timestamps. The heartbeat leaves the event
sequence, last activity, staged mutations, manifest and lifecycle audit unchanged.
It requires an active receipt with the current owner and epoch. Lock contention
defers renewal to the next scheduled heartbeat, which checks cancellation and
ownership again. An expired receipt cannot be renewed by a heartbeat. The next call of
its owner renews it, as long as nobody adopted or closed the work.

Readers apply a lease only to open work whose latest complete event has the same
sequence and epoch. The lease must extend expiry with a valid heartbeat timestamp.
Missing, malformed or stale leases leave the event's timestamps in effect.
Readers ignore temporary files from interrupted lease writes. An event
supersedes the lease, including during adoption or close.

Each event of an earlier version carries its opening too. Such work stays readable. Its
next save writes `opening.json`, and the events from there on leave it out. An earlier version
lists work of this one and respects its locks, and cannot resume or adopt it. Older
processes see expiry from events alone. Coordinate a restart of all native local
processes serving the same document set when switching to or from compact leases.

## Obsolete requirement fields

Requirement files may carry an obsolete `facets` field. The loader ignores it.
The next save omits it. No store version changes for this removal. Store version
7 still upgrades only version 6; earlier stores retain the archive policy.
