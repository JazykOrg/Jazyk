# Graph store

A project opens all [document sets](./document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

The graph store is the persistent home of the [semantic graph](./model.md). It owns
identifiers, enforces invariants, recomputes derived data, records every change, and
writes the typed dirtiness each commit causes. The store is deterministic code. No LLM
runs inside it. Each document set owns one graph, edited in place across builds.

## Storage layout

The store lives in the set's directory (`.jazyk/<set-id>/`, beside `jazyk.toml`;
`--out DIR` moves it). Every file, its format, an example, and whether a repository
commits it is listed in [the .jazyk folder](./jazyk-folder.md). The schema is
[`graph.schema.yaml`](./graph.schema.yaml). A `jazyk-out/` directory from before the name
changed is never read and never compiled ([glob](./project-settings.md#glob)): move it to
`.jazyk/` to keep its graph, or leave it and the next build reconciles from empty.

A set directory has three zones:

- Its top level holds committed state only: `store.yaml`, the graph
  (`graph/entities/`, `requirements/`, `criteria/`, `views/`, `diagnostics/`,
  `redirects/`), its decisions (`graph/decisions/`), its
  [tombstones](#tombstones) (`graph/tombstones/`), the sources (`sources/`), and the
  ledger with the [trace links](./trace.md#links) (`gen/`).
- `local/` holds what this checkout's runs leave behind and the next run on the same
  checkout reads: `build.yaml`, `control.yaml`, `journal/`, workers, leases, drafts, and
  the locks.
- `derived/` holds what is rebuilt from the committed files: the derived graph kinds,
  diagrams, docsgen, the last-build copies, previews.

Logs (transcripts, chats, feedback, replay snapshots) are not in the project at all
([logs](./jazyk-folder.md#logs)).

All files are YAML, keys in a fixed order and maps sorted by key, so builds diff cleanly
in git. Every file the store writes starts with two fixed comment lines naming its kind
and its schema ([every file begins with what it is](./jazyk-folder.md#every-file-begins-with-what-it-is)).

The store owns the committed state, `local/build.yaml`, `local/journal/`, and
`derived/graph/`. `derived/diagrams/` is build output the renderer rewrites after every commit
([output layout](./diagrams.md#output-layout)). The rest belongs to the control plane, the
frontends, and the consumers.

Each source file under `sources/` holds:

- `sections`: map of internal reference → `title`, `kind`, `order`, `parent`, `raw`,
  `hash`.
- `coverage`: map of internal reference → `state`, `note`, `claimedBy`. See
  [coverage](./compilation.md#coverage).

A record holds no line numbers and no whole-file hash, so an edit to one section
changes only that section's entry. A load recomputes each section's `lines` from the
`raw` texts in document order. The content hash of the source file at last reconcile is
local, in `local/build.yaml`.

What a set directory commits is the current state of the graph and nothing about how it
got there: the [graph](./model.md) under `graph/`, its decisions under
`graph/decisions/`, the sources under `sources/`, the ledger under `gen/`, and
`store.yaml`. Work to do is never stored ([what needs building](#what-needs-building)).

- `store.yaml`: `version`, the store version, `7`.
- `graph/decisions/<kind>/<file id>.yaml`: one judgment made on purpose so no later
  build asks again: two similar entities kept apart (`lookalikes/`), two requirements
  judged against each other (`pairs/`), an entity reviewed (`reviews/`), an instance
  checked against its type (`conformance/`), a requirement judged not structural
  (`structure/`), a curated view's query matches reviewed (`curation/`). Each records a hash of what it judged and lapses when that changes
  ([the .jazyk folder](./jazyk-folder.md#graphdecisionskindidyaml)).
- `graph/decisions/dismissed/<file id>.yaml`: one [follow-up](./follow-ups.md#dismissing)
  someone accepted as it is, with the reason and a hash of what it was about.
- `graph/tombstones/<file id>.yaml`: what a deleted node was, while something still
  names it ([tombstones](#tombstones)).
- `sources/<doc path>.yaml`: one document's section tree as the graph last reflected
  it, described below.

`local/build.yaml` holds what one checkout's runs leave behind:

- `generation`: bumped on every commit. See [the generation](#the-generation).
- `verdict`: `{state, open, backlog, failed, blocked, optional}`, the last build's
  [convergence](./compilation.md#convergence) with its counts.
- `run_costs`: map of run id → one build's own
  `{sessions, unmeasured, tokens, by_kind, by_class, by_model}`, one `{sessions, tokens}` line per
  goal kind, per class (`compile`, `gc`), and per model that an agent named, for the
  latest builds. `unmeasured` counts the sessions whose agent reported no tokens. A build that opens while no other build runs on the set clears the
  map and adds its own entry. A build that opens beside a running build keeps the
  other entries, so builds running at once never reset each other's
  ([concurrent work](./control-plane.md#concurrent-work)). A build writes only its
  own entry, under the store lock.
- `costs`: the same fields, the sum of `run_costs`. The cost
  of every build, by goal kind and by document, is read from the [journal](#journal)
  instead ([`jazyk status --costs`](../frontends/cli.md#jazyk-status)).
- `spent`: `{sessions, rounds, tokens}`, the budgets the builds used. A build adds its
  spend to the value on disk under the store lock, never to an earlier copy.
- `diagnostics`: open diagnostic counts by severity, suppressed excluded.
- `docs`: map of document path → the content hash of the source file at last
  reconcile. A document without an entry (a fresh checkout, a document another branch
  changed) takes part in [alignment](./alignment.md) as changed. Its unchanged sections
  match their records exactly, so nothing dirties. So does a document whose sections are
  not the recorded ones although the hash matches. Git took `sources/` back then, e.g.
  somebody discarded the changes under `.jazyk/`, and the sections that say something else
  than their record are unread again. A record of an older version can lack the
  [fenced blocks](./model/section.md#fields). It matches when the sections that hold them do,
  so a new version asks nobody to read them again.

A load reads the committed files and `local/build.yaml`. Two branches that built without
changing the graph commit the same bytes.

### Node files

Every node of the graph is one file under `graph/<kind>/`, so two branches that change
different nodes touch different files and git merges them without a conflict.

- The file name is the file id: the node id with `:` written as `~` and `/` written as
  `+`. Lowercase ASCII letters, digits, `-`, `_`, and `.` stay as they are. Every other
  byte (an uppercase letter, a byte of a non-ASCII character, a literal `~`, `+`, or `%`,
  a leading `.`) is written `%XX` in uppercase hex. E.g.:

  ```
  ent:order            → graph/entities/ent~order.yaml
  view:class/shop      → graph/views/view~class+shop.yaml
  ent:čaj              → graph/entities/ent~%C4%8Daj.yaml
  rel:order~payment    → derived/graph/relationships/rel~order%7Epayment.yaml
  ```

- The encoding is reversible: the load reads each id back from its file name. No two
  ids share a name, on a case-insensitive file system too.
- A file id longer than 180 bytes is shortened: its first 160 bytes (cut before an
  escape it would split), then `%~`, then the 16 lowercase hex digits of the 64-bit
  FNV-1a hash of the whole id. E.g.: `ent~a-very-long-name…%~3f2a9c0d1e4b5a67.yaml`.
  The load reads the full id from the file. The plain form never writes `%~`, so a
  shortened name never meets a plain one; two shortened ids meet only when both their
  prefixes and their hashes agree.
- A file starts with its two header comment lines, then the node's full `id`, then the
  node's fields in a fixed order, maps sorted by key, ending in a newline, so a file
  read alone, piped, or pasted says what it is and which node it is. A redirect file
  holds `id` and `to: <surviving id>`, one hop: a merge or a dissolve that redirects an
  id to a survivor repoints every redirect into that id at the survivor too. The load
  checks that the `id` matches the file name; a mismatch makes the store read-only.
  Nothing in a file changes unless the node's own facts change: the same graph always
  writes the same bytes.
- A file holds only what the node states. Two kinds of fact are derived and stay out of
  it, so a commit elsewhere in the graph never rewrites it:
  - When the node was created and last changed. The [journal](#journal) records every
    commit's mutations, and `jazyk explain` and `jazyk ripple --back` read a node's
    history from it ([generation markers](./model.md#shared-fields)).
  - An entity's `mentions` omit every mention that equals the `source` of a requirement
    referencing the entity ([derived data](#derived-data)), whitespace aside. A load adds
    those sources
    back, after the written mentions, in document order: by
    [link level](./reconciler.md#link-levels) from the stamped `roots` (roots first),
    then by document path, then by position in the document. So the first of them is
    the most upstream place a requirement names the entity, and every checkout orders
    them the same way. A file that lists one of them anyway, e.g. from an earlier version,
    keeps it until the entity's own mentions change. A commit about something else does not
    touch the file.
- A save writes the files whose bytes changed and deletes the files of nodes that left
  the graph. A file whose name does not decode, or whose content does not parse, makes
  the store read-only ([writes and unreadable files](#writes-and-unreadable-files)).
- Relationships and state machines are rebuilt under `derived/graph/`.
  Missing derived files are recomputed from current facts. Views remain authored
  files under `graph/views/`; a query expands only an existing view.

Graph store format: The graph store format defines the committed node and source files, their stable identities and encoding, and how compatible versions open or migrate.

### Committed and local state

A repository commits the state a checkout needs to resume compiling without a rebuild.
Everything else is local: rebuilt on demand, or what one checkout's runs leave behind.

- Committed, per set: the top level of the set directory. `store.yaml`, the graph
  (diagnostics open and resolved, so a judgment stays sticky across checkouts), its
  decisions, `sources/`, and `gen/` ([the ledger](../consumers/gen.md#the-ledger)). The
  current state only: no work queue, no history.
- Local, per set: `local/` and `derived/`.
  - `local/build.yaml`, `local/control.yaml`, workers, leases, and locks change on
    every run, so two branches would conflict on them at every merge. The workflow
    defaults come from `jazyk.toml`, which is committed
    ([modes and releases](./control-plane.md#modes-and-releases)).
  - `local/journal/` is the history of this checkout. Every commit mints
    `g<generation>.yaml`, so two branches add different files under the same names. See
    [a fresh checkout](#a-fresh-checkout).
  - `derived/` is rebuilt from the committed files.
- Local, per project: `.jazyk/local/`.
- Logs are outside the project ([logs](./jazyk-folder.md#logs)).

A command that writes anything else under a set directory writes it under `local/` or
`derived/`. The generated `.jazyk/.gitignore` states this split
([persistence and identity](./document-sets.md#persistence-and-identity)), and
`.gitattributes` names the merge driver for the committed files
([merging through git](./jazyk-folder.md#merging-through-git)). The
[hosted runtime](./hosted-runtime.md#source-and-delivery-projections) publishes the same
committed files.

### A fresh checkout

A checkout carries the committed state and none of the local state. The first command
loads it as is. Nothing starts from empty.

- A document edited outside Jazyk (on GitHub, in another editor) holds sections that
  hash differently from its committed record under `sources/`. The next sync marks those
  sections dirty, and only they reconcile ([dirty set](./reconciler.md#dirty-set)). A
  document without a local content hash is compared section by section; one whose
  sections all match dirties nothing.
- The derived kinds and the by-reference mentions are recomputed at load. `derived/` is
  rewritten at the next build's tail.
- The journal starts empty and the generation at `0`. History from before the checkout
  is absent: `jazyk ripple` and `jazyk explain` see only local generations, a goal about
  work done elsewhere has no known cause, [flip detection](./reconciler.md#flip-detection)
  counts moves from the checkout on, and `retract_decree` on a decree made elsewhere
  finds no prior value. It deletes the decreed fact, and the next reconcile of its
  section extracts the quoted fact again.
- `local/control.yaml` is absent: modes read the `jazyk.toml` defaults and nothing is
  released.
- `local/build.yaml` is absent: the verdict and the costs read empty until the next
  build.

### The generation

The generation is a local counter in `local/build.yaml`. Two branches that commit from
one base each bump it from the same number, so a committed counter would conflict on
every parallel commit. No committed file names a generation: no node marker, no record
cause, no verdict. The journal that the generation numbers is local too, so two
checkouts can count the same numbers without ever meeting. No node id and no record
identity carries a counter ([identifiers](./model.md#identifiers)), so two branches never
mint one id for two different things.

### Writes and unreadable files

Every file the store writes (a node file, a decision, a source, a journal entry,
`local/build.yaml`) lands through a sibling temporary file renamed into place, so a
reader or a crash never sees a half-written file. The temporary file is flushed to disk
(`fsync`) before the rename, and the directories the renames landed in are flushed
before and after `local/build.yaml` is written, so a crash never leaves an empty file
or a commit point ahead of the files it covers. Native replacement preserves the
existing file permissions. `save` writes `local/build.yaml` last: its generation is the
commit point a reader checks. A write that fails is reported with its path and the
error, never dropped.

A YAML write skips a file whose serialized bytes already equal the file on disk. A save
rewrites only the node files and doc records that changed, so a commit that touches one
node leaves the others in place, and a save with nothing changed writes nothing. A
process remembers, per node file and doc record, a fingerprint of the value it last
wrote or found there and the file's identity then (length, modification time, inode).
A node whose fingerprint and file identity both still match is not serialized again;
any other writer's replacement of the file changes its identity, so that file is
compared byte for byte as before. The order holds: changed node files and records
first, then the deletions of removed nodes and lapsed decisions, then the journal entry,
then `local/build.yaml`. A commit always
changes `local/build.yaml` (its generation moves), so the commit point is always
written after the files it covers. A reader's generation check stays sound: an
unchanged file reads the same before and after the commit.

An existing file that does not parse during store load makes the store read-only.
The load reports the file and the parse error, reads continue with what did parse,
and every writer (`apply`, the sweep, a verdict write, a persisting alignment)
refuses with `store-unreadable` naming the file until it is repaired or removed.
Unreadable journal entries follow the [journal recovery rule](#journal).
A node file is never
read as empty because it failed to parse: that would let the next commit overwrite it,
and the sweep would collect the requirements of a document whose record did not load.

### Store version

`store.yaml` carries `version: 7`. The current layout keeps graph, decisions,
sources, and ledger committed; machine state remains local.

- Files of a folder the version does not name are ignored, never deleted. The
  tombstones, the dismissed follow-ups, the trace links, and the component mappings
  live in such folders, so a release that does not know them reads, compiles, and
  commits the same store. They never change the version.
- Version 6 loads its authored graph without untouched default views.
  The next writable build opening rewrites the store under the lock, preserving
  curated view IDs, provenance and content.
  Older versions archive and rebuild. No earlier layout migration is supported.
- A store whose version is newer than the binary's is never archived and never
  written. Jazyk refuses to work on it:
  - Every command that works on the set (`compile`, `check`, `watch`, `preview`,
    `explain`, `ripple`, `context`, `query`, `gen`, `test`, `decompile`, `docsgen`,
    `viewer`, `release`, `answer`, `spend`, `monitor`) stops before it reads the graph,
    prints `store-newer` (naming both versions and asking for an upgrade of Jazyk), and
    exits with 2. `jazyk status` reports the set as `store-newer` and exits with 1.
  - The store reads as empty and read-only, and every writer refuses with
    `store-newer`: a commit, the ledger, the journal, the control state, workers,
    leases, and the rendered output under `derived/`. No file lands in the set
    directory.
  - A build, a generation, a verification, or a decompile stops at its opening,
    before it writes any file or runs any session, whichever frontend starts it.

  A project compiled in two places with different releases loses nothing, and neither
  does an older Jazyk left running against a newer project, e.g. after a rollback.
  Version 4 releases that carry the newer-store guard read a `store.yaml` the same way.
- A store of an older version than 6, or with no version (no `store.yaml` and no
  `status.yaml`), is archived whole to
  `.jazyk/local/archive/<set-id>-v<N>/` at the start of a build (an existing archive of
  the same set and version is replaced), and the store starts empty. The next build
  reconciles from the empty graph, the same way a first build does. Outside a build,
  such a store reads as empty and read-only: a writer refuses with `store-version`
  until a build archives it.
- A `store.yaml` that exists and does not parse is not a version mismatch. The store
  is read-only with `store-unreadable` naming the file, and a build does not archive
  it: a torn or hand-broken file never costs the graph.
- When the archive itself fails (the archive cannot be replaced, the rename is refused),
  the build does not proceed over the old directory: the store is read-only and the
  error names the directory.

## Mutations

A mutation is one operation on the graph. Sessions stage operations through the
[write tools](./tools.md#write-tools) and [view tools](./tools.md#view-tools).

- Entity tools create, update, delete, merge, group, and dissolve entities.
  `retract_entity_mention` removes an independently sourced mention.
- Requirement tools create, update, delete and merge obligations.
  `add_requirement_source` and `remove_requirement_source` manage source locations.
- Criterion and view tools create, update and delete their respective nodes.
  Diagram coverage tools can record or remove a suppression.
- Anchor tools place or orphan anchors. Input tools classify files and record coverage.
- Diagnostic tools report, update and resolve findings.

Dual-write operations can stage `edit_doc_prose`. The [chat tools](./tools.md#chat-tools)
and GUI inspector also stage fact edits, decree retractions, and limit bumps. `mark_goal_done` and
`mark_goal_failed` are not mutations: they record goal resolutions in the journal and
clear or keep change records ([goal tools](./tools.md#goal-tools)). Relationships, state
machines have no mutation at all: they are
[derived data](#derived-data).

Their semantics:

- Upserts key on a natural key, not an id. For entities the natural key is `name` plus
  `scope`, and `parent` joins the key when the caller supplies it. An upsert without
  `parent` matches when exactly one entity with that name and scope exists, whatever its
  parent; several matches is an error naming the candidates and asking for `parent`. See
  [the natural key under containment](./concepts/identity.md#the-natural-key-under-containment).
  For requirements the natural key is entity scopes plus the punctuation-insensitive
  `statement`, so a punctuation or spacing edit to a sentence matches its existing
  requirement and refreshes the `statement` and `quote` in place. Punctuation-insensitive
  means case, spacing, and punctuation fall away; a comparison operator, a sign, and a
  decimal point stay, so `under 30 s` and `under 3.0 s`, or `> 30` and `< 30`, are
  different statements. A derived requirement
  keys on its punctuation-insensitive `statement` within its `from` set; a decreed one
  keys on the statement alone. For criteria the natural key is the owning requirement
  plus the punctuation-insensitive `statement`, whatever the provenance. For views the
  natural key is `kind` plus `title`. An
  upsert that matches an existing node updates it instead of creating a duplicate. This
  makes retries harmless.
- The store mints ids from natural keys: `ent:<slug>`, `req:<stem>-<hash>`,
  `crit:<stem>-<hash>`, `view:<kind>/<slug>`, `diag:<rule>-<hash>`. No id carries a
  counter, so two branches that create different nodes never mint the same id, and two
  branches that extract the same statement mint the same one. A mutation never
  supplies a new id, only references existing ones. See
  [identifiers](./model.md#identifiers).
- Every staged create carries exactly one [provenance](./model.md#provenance): a located
  quote (the `mention` of an entity, the `source` of a requirement, the `provenance` of
  an attribute), a derivation (`from` naming live nodes, with `reasoning`), or a decree
  (author, time, note). A session can stage quotes and derivations; only a human path
  stages a decree, e.g. [the decision an agent records in a
  conversation](./tools.md#a-decision-no-document-states). Nothing enters the graph without
  provenance.
- An attribute staged without its own provenance takes the quote of the call that
  carries it.
- Deletes require a `reason`, which is recorded in the journal. A deleted node that
  something still names leaves a [tombstone](#tombstones).
- An upsert whose natural key matches a tombstone revives the node under its old id.
  What named the id names a live node again, and the reply says `revived`.
- `merge_entities` keeps one entity, absorbs the other, rewires every reference
  (requirement `entities`, `edges`, `transition.subject`, view `members`, `excluded`,
  `collapse`, the `parent` of the absorbed entity's children), unions aliases, mentions,
  attributes (the survivor's attribute stands on a name clash, journaled), `not_about`,
  `distinct_from` (minus the pair itself), and `limits` (the higher bump stands on a
  clash), and writes a redirect from the absorbed id to the survivor. Downstream consumers holding the old id
  follow the redirect. A merge that would make the survivor its own ancestor is rejected.
- `upsert_view` creates an authored diagram by kind and title. `update_view` edits
  its membership and presentation intent. `delete_view` requires a reason and
  never causes automatic recreation. See [view tools](./tools.md#view-tools).
- `place_anchor` rewrites one anchor's `doc` and `section` (and `quote` when given).
  An anchor whose quote does not locate in its new section stays stale, and its section
  reconciles. With `reevaluate`, the exact placed source remains pending in
  `local/run.yaml` until its owning section resolves, even when the replacement
  quote locates. Older flags that recorded only a requirement ID still load. A
  commit carries those flags forward once per existing source and clears them
  as each owning section resolves. `orphan_anchor` leaves the anchor stale. A
  [`place-anchors`](./goals/place-anchors.md) session stages both, and so does a
  [conversational edit](./tools.md#conversational-graph-edits). They commit like any
  changeset. The next derivation omits the decided proposals.
  Text that moved to the only section that can have it never reaches a session:
  [alignment](./alignment.md#what-applies-and-what-is-proposed) rewrites its anchors in the
  store and journals one `align` entry per build.
- `edit_doc_prose` rewrites one text run in one document section. It is never staged
  alone: the [dual-write tools](../frontends/acp.md#dual-write-tools) pair it with the
  graph mutation it carries, so the prose and the graph move in one changeset. At apply
  time the old text must still be present, or the pair skips with a report: a document
  edited underneath loses the edit, never its consistency. The applied edit re-parses
  the document and absorbs the new content hash and section hashes into the same
  commit, so the edit does not dirty the document it just reconciled. Any other anchor
  in the section whose quote stops locating goes stale the normal way; the safety
  net is ordinary dirty-section work. An `old_text` of empty inserts `new_text` after
  the section's last sentence, which is how a ratification proposal lands. The edit
  keeps the shape of the document:
  - Line endings stay. In a CRLF document the section locates the same way and the inserted
    text takes CRLF.
  - A removed sentence takes the space beside it along, and a paragraph or list item that held
    nothing else goes with its blank line.
  - In a document whose paragraphs wrap at a width, new text wraps at that width. Text that
    already holds a line break stays as given. The other lines of the paragraph stay as
    they are. A heading, a table, a quote, and a code block never wrap.
- `edit_fact` sets one field on one node (`statement`, `edges`, `transition`,
  `definition`, `stereotype`, `parent`, an attribute's `type` or `value`, a view's
  `members`). Paired with `edit_doc_prose` it
  is a dual write: the fact stays quoted,
  the quote pointing at the rewritten sentence. A graph-only edit requires explicit
  derived provenance (`from` and `reasoning`) or an explicit human `decision`.
  Model judgment is `derived`. Only a human decision becomes `decree`, with the
  decision recorded as its note. The journal records the prior value and source,
  and a `provenance-pending` change record opens [`ratify`](./goals/ratify.md). See [edit paths](./compilation.md#edit-paths).
- `retract_decree` undoes one decree. A node created by decree is deleted, journaled
  with the retraction as reason; quoted requirements that referenced a retracted entity
  re-point to its parent, and an entity that holds children dissolves as
  `dissolve_entity` would, the entry carrying the `dissolve_entity` mutation with the
  children moved ([retract](./goals/ratify.md#retract)). A field decreed over a quoted
  fact returns to the prior
  value and source recorded in the decree's journal entry. The open `ratify` goal closes
  with the record it stood on.
- `bump_limit` sets `limits.<limit>` on one entity or view to a value, recorded with
  decree provenance in the journal. See
  [per-node bumps](#per-node-bumps).

Graph mutations: The Graph store applies graph mutations to stable authored identities, their provenance, and references.

## Changesets

Mutations are not applied one by one. A [session](./sessions.md#staged-mutations) stages
mutations into a changeset, and `done` runs the batch gates. The changeset commits
atomically:

- every staged mutation is applied,
- [derived data](#derived-data) is recomputed,
- the [garbage collection sweep](#the-sweep) runs,
- limit counts are taken and compared to thresholds,
- [change records](#change-records) are written for the dirtiness the commit caused,
  and the records of resolved goals are cleared,
- the [journal entry](#journal) is written with its resolved and opened goals,
- the generation counter in `build.yaml` is bumped
  ([committed and local state](#committed-and-local-state)),
- the renderer rewrites `derived/diagrams/` ([rendering](./diagrams.md#rendering)).

Docsgen is not part of a commit: the requirements documents regenerate in the build tail
([a build](./compilation.md#a-build)).

A crash, disconnect, stopped session, or exhausted session preserves its changeset.
Only explicit completion commits it. Explicit abandonment discards staged content.

Sessions are not the only writers. A human save that dirties sections, alignment's
mechanical moves, a dual write, a decree, a ratification, a triage, an answer, and a check run each
commit through the same path and take a generation of their own. The
[journal kinds](#journal) name them.

While a mutation is staged, the same computation that derives goals at commit previews
the goals the mutation will open, and the tool reply says so
([bubbling](./reconciler.md#bubbling)). At commit the previews become goals with causes.

Commits serialize on `.lock`. At commit time the store reconciles staged creates against
nodes committed since the session's snapshot (a dual write, a decree, another session):
a staged create whose natural key matches an existing node becomes an update on that
node, with mentions unioned.

### Commit conflicts

Open changesets persist before accepted tool replies. Their runtime records live in
`local/open/<work-id>/`, never in committed graph files. The manifest identifies
the worker, client, conversation/session, host and PID where available, batch,
goals, opening generation, ownership epoch, heartbeat and expiry. What the batch
found when it opened is stored once. An event log retains accepted staging and
lifecycle changes. On native local
workspaces, a [compact lease](jazyk-folder.md#open-changeset-records) records
periodic heartbeats. Reads derive node locks from the current work and its
effective expiry. Expiry unlocks work without deleting it.

Staging a mutation on another live changeset's target succeeds with a warning.
The warning names the work and staged changes, and says that a later commit will
report merge conflicts if the other work commits first. No override or review
acknowledgment is required. Merely overlapping work opens no review goals.

Commits apply staged field patches to the current graph under the commit mutex.
Disjoint fields survive. The later writer wins overlapping fields. Creates use
natural keys and references follow redirects. Missing targets and invalid
references retain the integrity gates and return a repair message.

An overwrite of a field changed since the opening generation is reported with
node, field, prior value, prior generation and prior author. The journal retains
these details and `rebased_from`. An informational `concurrent-overwrite`
diagnostic makes the overwrite visible to humans. Other open work touching a
changed node receives a notice on its next reply and at `done`. Notices never
drop staged work. Goal claims are revalidated on the current candidate graph;
a previous resolution alone does not refuse a commit.

A goal about an area answers for the area as its batch found it. Another commit can add to
that area while the batch is open, and the session sees none of it. So the work lands, the
goal is resolved, and it opens again with the change that the other commit made. This holds
for the gate of a [diagram review](./goals/diagram-coverage.md#gate), for the counts of an
[abstraction](./goals/abstract-entity.md#gate) and of a [split view](./goals/split-view.md#gate),
and for the references that a [retrace](./goals/retrace.md#gate) looks for. A build of two
sessions once refused a finished diagram because the other session had added two entities to
its area.

### A document that changes while a batch is open

A batch commits what it read. Its gates judge the text it opened with, also when the
document on disk says something else by then.

- The commit does not read the documents again. It lands the facts and marks each section of
  the batch as read with the text the batch saw. What somebody wrote since is the next change
  of that section, so its goal opens again and names only the new lines.
- Another writer can have taken the newer text into the store before the commit. The
  section then keeps that text and gets no mark, because nobody read it. The facts of the
  batch still land. A quote that no longer locates is a stale anchor like any other.
- Each section counts for itself. Two batches can have sections of one document open, and the
  second commit takes in its own after the first.
- A [generate release](./control-plane.md#the-generate-release) that covered the batch when it
  opened covers its commit.

A commit once took over the text on disk. A sentence written while a session read its
section then counted as read, and the graph never learned of it. A build that runs for an
hour beside somebody who edits the documents loses sentences that way.

### The sections a commit takes in

Before a graph write lands, the store takes in the text that changed: the sections, the
facts that [moved](./alignment.md#what-applies-and-what-is-proposed) with them, and the facts
that went. A build takes in all of it when it starts. Every other write does it itself, in
one commit, and takes in a part:

- the sections it is about, i.e. the ones its goals read and its quotes come from,
- the ones that state a fact it changes or deletes, because what goes along with the fact
  depends on their text,
- and every changed section that exchanged text or a fact with one of these since the last
  commit, in the same document or in another one. E.g. the section a sentence moved to, the one
  that a [placement](./goals/place-anchors.md) asks about, and the old place of a renamed
  heading.

Some sections cannot stand without each other, so they come in together:

- a section with its code blocks and diagrams, because both hold the same text,
- a new section with the headings above it that the store does not have,
- a heading that is gone with the sections that stood under it.

A section stays out when the write only adds to one of its facts, e.g. a second source from
another page or a criterion, and when a finding names it. A write that is about no text takes
in none, e.g. a question, an answer in words, a triage, or a raised limit. A
[dual write](#mutations) takes in all of the document that it edits, because it stores the text
of the file.

The other sections keep the text, the mark, and the facts the store has of them, also in the
same document, and their placements stay as they are. So a record can hold one section as it
is now beside one as it was, and the document counts as changed until the last one came in. A
section in which only blank space changed has nothing to read, and comes in with the first one
of its document.

The text on disk is still what everybody sees: the board, `trace`, and the graph reads of a
conversation [align the documents in memory](./reconciler.md#goal-derivation). So the files that
change under `.jazyk/` belong to the work, and a commit of it can be read.

The rule holds for a batch of a conversation, a graph edit, a [dual write](#mutations), an edit
in an editor, [the answer of a person](./model/diagnostic.md#answers), and what
[`sync`](./trace.md#sync) records. It holds for a serving of the compiler alone while that one
keeps to [a part of the documents](../frontends/mcp.md#a-part-of-the-documents), or when it opens
goals by name. Opening such a batch writes nothing. The batch whose commit leaves nothing to read
takes in all the rest.

An agent was once asked for the graph of one page in a project with a backlog of 1,197
sections. Its commit had 1,139 files, among them the facts of other pages and the settled
findings of the whole project. Another one left a question with `sync`, and the question
deleted the facts of two other pages.

A commit once took in whole documents. Two agents each wrote down a few sentences they had
added to a long page. One commit also had 683 changed lines of sections that nobody had read,
and deleted 21 requirements of text that somebody else had removed. The other one had 1,024
such lines. Both agents took all of it for somebody else's files, and left their own facts out
of the repository.

## Validation gates

The store validates every mutation when it is staged. What a violation does depends on
who edits:

- A goal batch is gated. The mutation is rejected. Batches extract from documents
  without anyone watching, so the gates protect the graph from a weak extraction.
- A [conversational edit](./tools.md#conversational-graph-edits) is open. A mutation the
  graph can represent applies, and its consequences come back as
  [follow-ups](./follow-ups.md#edit-replies). It is rejected only when it is malformed,
  names no existing target, is stale, is ambiguous, or breaks an invariant the engine
  computes with ([what an edit refuses](./follow-ups.md#what-an-edit-refuses)).

The changeset carries its policy, so staging and committing agree. The same policy
holds for a write staged into an open batch: it is part of the batch, and gated.

A rejection names the violated rule and how to repair the call, because the caller is a
model that will retry. E.g.:

```
unknown id `ent:cart`; nearest existing: `ent:shopping-cart`; use it, or create the entity first
```

The gates of a batch:

- Every referenced id must exist in the graph or earlier in the same changeset.
  Resolution is lenient toward intent: an id missing its `ent:` prefix, a case or
  spacing variant of an existing id, or an entity named by its exact name or alias,
  resolves to the unique matching node. Only genuine absence or ambiguity is an error,
  and the error names the nearest candidates.
- Every `quote` must appear verbatim in its named section. Locating is
  whitespace-insensitive and forgives markdown escapes (a model often
  writes `` \` `` for a backtick inside JSON); the stored quote is the form that
  locates in the source, so provenance stays verbatim to the document. A section's
  heading is its title, not body text: a quote that is the heading is refused with a
  message saying so, since a Codex session read `### Chapter 1: Arrival` in the loaded
  section and quoted it. On an entity's mention the message adds that an entity no body
  sentence names is not minted from its heading: a local model spent six of its
  twenty-four rounds trying to mint a Warehouse system from the page heading by other
  routes, each refused, and ran out one requirement short.
- A quote that stands in another section of the document was copied right and placed wrong.
  The refusal names that section. The mention of an entity needs no second call: it is
  recorded where the sentence stands, and `advice` in the reply says so. A quote of a single
  word is no sentence, so it is refused. An agent once put
  two entities under the head of a page, with sentences from the section below it. The
  refusal asked it to copy the sentence verbatim, which it had done.
- An entity created with a `mention` enters with a sentence that names it: the quote
  carries a word of its name or of an alias (case, a plural ending, words under three
  letters, and `system` aside). A heading over the sentence can name it instead, when it
  says the whole name or a whole alias. E.g. "It is about 230 MB." under "The voice
  model" brings in the entity Voice model. The title of a page says what the page is
  about, so it names an entity for the text right under it alone. A quote that
  nothing of this names it for is refused as `mention-unnamed`; an entity the documents
  never name enters with `derived` provenance, or not at all. A local model minted a Shop «system» twice from "the system
  shall empty the Cart" on a page headed Shop, and 1 of 810 first mentions across the
  collected runs would have been refused, itself a concept the sentence never named.
- Each requirement source quote is a non-empty verbatim contiguous passage within
  one section, matched whitespace-insensitively. Consecutive sentences are allowed.
  Granularity concerns obligations, not sentence boundaries.
- In a [`reconcile-section`](./goals/reconcile-section.md) session, a mention or
  requirement source must cite the section being reconciled or its document. A quote
  from a document the prose merely links to is rejected (`wrong-document`): the fact is
  anchored by this document's own sentence, e.g. a link item's text. See
  [enumerations](./concepts/statements.md#enumerations).
- A derived provenance names at least one `from` node, every one of them live, and
  carries `reasoning`. A decree is rejected from a session.
- An entity name that looks like syntax rather than a concept (a file path, a CLI flag,
  a markdown term) is rejected unless the call carries an explaining `note`.
- `upsert_entity` with a name variant of an existing entity in the same scope is
  rejected toward reuse plus an alias, unless a `note` says how they differ or
  `parent` names the lookalike itself (a child concept declared as such). A variant
  is the same tokens (a plural counts as the same only for a grouping, since an area
  named `Orders` and the concept `Order` are two things; a grouping named
  `Departments` beside a stated `Department` is a twin), a name of two
  or more tokens contained in the other (`Order Service` beside `Order Service API`),
  or a shorter name that is one specific token of an existing name (`Billing` beside
  `Billing Handler`). A compound that extends an existing single name is a different
  concept and passes (`Employee Handbook` beside `Employee`).
  See [entity](./model/entity.md#what-is-an-entity).
- `stereotype` is free-form. No gate enumerates the allowed values; a stereotype is
  judgment recorded like any fact.
- `parent` must resolve to an existing entity, and the parent tree stays acyclic: an
  entity is never its own ancestor. Any such parent is accepted (invented structure
  carries derived provenance). No gate compares `parent` with committed `composition`
  edges: composition consistency is the `containment-mismatch` check, which asks that
  the part's `parent` and the whole be comparable (one contains the other, or they are
  the same node). See [containment](./model/entity.md#containment) and
  [checks](./compilation.md#checks).
- Attributes are named, unique by name within the entity, and each carries a provenance
  (or takes the call's quote).
- A requirement must reference at least one entity.
- `edges` are directional (`a` acts on `b`), `a` and `b` are distinct, and both are among
  the requirement's own `entities`. An entity taken off the list takes its edges along
  ([write tools](./tools.md#write-tools)). `type`, when given, is a
  [relationship type](./model/relationship.md#types). The optional `cardinality` is
  `*`, a nonnegative count, or a range such as `0..1`, `2..3`, or `1..*`.
- `transition.subject` must exist and be among the requirement's `entities`; `from` and
  `to` are non-empty state names. See [transition](./model/requirement.md#transition).
- A view's `kind` is from the [catalog](./model/view.md#kinds), its `title` is
  non-empty, and every id in `members`, `excluded`, and `collapse` exists. The member list may be
  empty. A nonempty member list follows the kind's row in the catalog: entities for structural kinds (`composite`
  exactly one), requirements for flow kinds, one entity for `state`, one entity plus
  requirements for `timing`. `query.parent` resolves to an entity. See
  [membership](./model/view.md#membership).
- `delete_entity` is rejected while any requirement references the entity or any entity
  names it as `parent`, as the changeset leaves them so far. The error lists them.
- Diagnostic `subjects` must exist. A `decision` diagnostic carries a `prompt`.
- `place_anchor` and `orphan_anchor` accept only the ids in the session's proposals, or
  in a conversation the ids with a pending placement. A `quote` passed to `place_anchor`
  must locate in the target section.
- `set_coverage` with state `non-normative` requires a `note`. A placeholder note
  (`<nil>`, `none`, `n/a`) counts as absent. Restaging coverage for a section supersedes
  the earlier staged mark: one coverage mark per section per changeset.
- `edit_fact` names an editable field. Ids, `created`, `updated`, `mentions`, and
  provenance itself are never edited directly.
- `bump_limit` names a limit from the [registry](#the-registry) that applies to the
  node's kind, with a positive value.

Batch-level gates run once more when the session calls `done`, per goal kind. In a
`place-anchors` session, every proposal that is still pending is decided
(`undecided-proposal`). In a
`reconcile-section` session, all quotes still locate, coverage claims only touch the
batch's target sections, every stale anchor in the batch is addressed (its quote locates
again, or a staged mutation re-records it under its natural key, revises it, or deletes
it), every dirty section carries a coverage mark (staged or already recorded; enforced
for the explicit `done` only, see [budgets](./sessions.md#budgets)), and a `covered`
claim is honest. For prose sections, a requirement or criterion sourced from the section
can support a `covered` claim. A section with nothing to extract is `non-normative` with a note,
never silently `covered`. This stops a session from dropping a rejected requirement and
claiming the section anyway, and from skimming past declarative prose without extracting
([declarative prose states obligations](./concepts/statements.md#declarative-prose-states-obligations)).
Every other kind's gate is on its page under `goals/`; `mark_goal_done` is validated
against the kind's gate and a false claim is rejected with the gate named
([resolving, failing, parking](./sessions.md#resolving-failing-parking)).

Validation gates: The Graph store checks graph mutations and goal outcomes at staging and commit through validation gates.

## Derived data

Derived data is recomputed on every commit and never written by a tool. It cannot drift
from the facts because it is a function of them.

- Relationships are a materialized view over requirement `edges`. On commit the store
  groups edges by unordered entity pair, one node `rel:<a>~<b>` per pair, and inside it
  by direction and type: each contribution `{a, b, type, cardinality?, requirements}`
  carries the requirements behind it. An edge without `type` contributes `dependency`. A
  contribution carries a `cardinality` when the contributing edges that state one agree.
  There is no write tool for relationships, so an arrow cannot exist without a statement
  behind it. See [recompute](./model/relationship.md#recompute).
- State machines derive from requirement `transition` fields. One node `sm:<entity-slug>`
  per entity any transition names as subject: `states` is the union of named states,
  `initial` is the one state no transition reaches (absent when there are none or
  several), and each transition carries its requirement. See
  [derivation](./model/state-machine.md#derivation).
  The [checks](./model/state-machine.md#checks) run on the derived machine at the end of
  the build.
- Query membership expands existing authored diagrams and supplies curation work.
  No default diagram definition is created, rewritten or removed by recomputation.
- A committed requirement adds its source as a mention on every entity it references
  (deduplicated). An entity reused by reference accumulates cross-document presence
  without an explicit `upsert_entity` call. These mentions are derived: an entity file
  omits them and a load adds them back ([node files](#node-files)), so a new
  requirement never rewrites the files of the entities it names.
- A derived mention leaves with what gave it:
  - An entity taken off a requirement loses the mention with it, unless the sentence names
    the entity by its name or an alias.
  - A requirement that is deleted, or that gives a source up, takes along the mentions of a
    sentence its document no longer holds. One that is all that holds its entity stays, so
    the [sweep](#the-sweep) decides about both together.
  - A requirement that quotes more of its section than before (e.g. the whole sentence
    instead of a part of it) takes the shorter quote along. The longer one holds it.
- Limit counts: requirements per entity, children per entity (the scope root's
  parentless entities counted under the same limit, the record written on
  `scope:<scope>`), members and rendered edges per view, participants per sequence
  view, instances per object view, states per state machine. A count that crosses its
  node's threshold writes a `threshold-crossed` record. See
  [the limits registry](#limits).
- The name index (name and alias → entity id) is rebuilt on load and after each commit.
  The [search tool](./tools.md#read-tools) queries it, and lookalike scoring across
  documents reads it.
- Derived indices are computed once per derivation and never stored. A commit, a
  [board derivation](./reconciler.md#goal-derivation), and the
  [checks](./compilation.md#checks) each build them from the facts at their start and
  pass them down: the document levels from the stamped roots, the requirement and
  entity document orders, parent to children, entity to the requirements naming it, the
  [levels](./concepts/levels.md#levels) with their members and flow views (a reference
  reaches the levels its ancestor chain passes through, so each edge and each
  requirement is visited once per level it reaches), the referrer index the
  [cone](./reconciler.md#cones) walk follows, and the name token index
  [lookalike scoring](./goals/dedupe-candidates.md) pairs by. An index is a function
  of the facts it reads, so what is derived through it is what the scan it replaces
  derives. The lookups a board derivation and the sweep repeat per goal or per entity
  (the requirements naming an entity, the instance types, a level's members) answer
  from indices built on first use within that derivation and dropped at its end.

Renderings under `derived/diagrams/` are derived too, one step further out: the renderer reads
the committed views and facts and writes `.puml` and `.svg`, and stores nothing back.

## What needs building

Work to do is never stored. Every derivation computes it from what is there: the
documents on disk, the committed graph, its decisions and sources, and the ledger. A
build that stops anywhere loses nothing, and the next one finds the same work again; a
merge, a clone, and a hand edit need no bookkeeping, because the next derivation looks
at the result. The [reconciler](./reconciler.md#goal-derivation) turns each finding into
a goal.

### Change records

A change record is one finding of that computation: which goal kind it feeds, its
subject, and the evidence, which becomes the goal's `change`. Findings without a
local commit cause are re-derived in memory. Open records caused by local commits
persist in `local/run.yaml`.

Each `threshold-crossed` record names one limit on its subject. The limit is part
of the record identity. Refreshing or clearing one crossing leaves the records
for the subject's other limits intact.

```yaml
kind: section-dirty
subject: docs/system.md#/platform
via: section
detail:
  doc: docs/system.md
  section: /platform
  addedLines:
  - The Platform reports its uptime every hour.
  removedLines: []
```

- `subject` is a node id, a full section reference `doc.md#/ref`, a pair `a~b`, or
  `scope:<scope>` (the scope root's `threshold-crossed` finding, see
  [fan-out](./reconciler.md#fan-out)). `via` names the reference or computation that
  carried it (`section`, `entities`, `members`, `parent`, `from`, `ledger`, and the rest
  of the closed list in [change records](./reconciler.md#change-records)).
- A goal's `cause` comes from the local change evidence or [journal](#journal) that made the finding true.
  The goal kind determines attribution.
  A `reconcile-section` goal that folds several edits uses the earliest contributing cause.
  After a clone or a merge, a finding about work done elsewhere has no known cause, and the goal is the same.

The kinds, what each is computed from, and the goal it feeds:

| kind | computed from | feeds |
|---|---|---|
| `section-dirty` | a section on disk whose hash differs from its `sources/` entry, that `sources/` lacks or marks with no coverage, or that a git merge listed in `local/merged.yaml` ([merging through git](./jazyk-folder.md#merging-through-git)) | `reconcile-section` |
| `section-removed` | a section in `sources/` that is gone from disk | the sweep |
| `anchor-stale` | a fact whose quote no longer locates in its section on disk | `reconcile-section` |
| `alignment-pending` | [alignment](./alignment.md) of `sources/` against disk proposing a move it cannot apply alone | `place-anchors` |
| `requirement-revised` | a candidate pair of requirements ([pairs](./reconciler.md#pairs)) with no `pairs/` decision whose statement hashes match both statements now | `rejudge-pair`, at most `pairs-per-requirement` open per requirement |
| `entity-changed` | an entity with no saved `reviews/` decision or a current fact hash that differs from the saved decision. The [review fingerprint](./goals/review-entity.md#created-when) includes the entity fields, direct children, authored mentions, attached requirements and their exact sources, and touching edges | `review-entity` |
| `instance-changed` | an instance whose own and type's fact hash differ from its `conformance/` decision | `conform-instance` |
| `edges-missing` | a requirement naming several entities with no `edges` and no `structure/` decision on its statement | `declare-edges` |
| `node-deleted`, `view-member-gone` | a view member, an exclusion, a collapse entry, an instance's type, a derived fact's `from`, an entity a requirement or a criterion names, or a diagnostic subject that names no live node | `retrace`, `rejudge-pair` for a surviving diagnostic subject |
| `prompt-unanswered` | a diagnostic with a prompt and no answer | `answer` |
| `provenance-pending` | a derived or decreed fact | `ratify` |
| `threshold-crossed` | a count over its node's limit ([limits](#limits)) | `split-view`, `abstract-entity` |
| `lookalike` | an entity pair over the score threshold with no `lookalikes/` decision at its current score | `dedupe-candidates` |
| `query-match` | a node an authored view's query matches that its `curation/` decision does not list | `curate-view` |
| `ledger-stale` | the [ledger](../consumers/gen.md#the-ledger) comparison: a requirement unbound, changed since it was bound, or its artifact gone; an entity whose facts differ from the ledger; a row whose derived status says action | `bind`, `generate`, `verify` |
| `reparent-flip` | the build's own journal replay of a child moved back between two parents | nothing directly: [flip detection](./reconciler.md#flip-detection) parks the goal |

What a session judged becomes a decision in the graph, so the finding stops: a
`rejudge-pair` resolved writes `pairs/<a~b>` with both statement hashes, a
`review-entity` writes `reviews/<entity>` with the entity's fact hash, a
`conform-instance` writes `conformance/<instance>`, a `declare-edges` judged not
structural writes `structure/<requirement>`, a `curate-view` resolved writes
`curation/<view>` with the nodes its query matches, a `dedupe-candidates` kept apart writes
`lookalikes/<a~b>` with its score. A human edit through a dual write or an accepted
ratification writes the entity's review the same way: the person reviewed it. A goal a
session marks failed becomes a `goal-failed` [diagnostic](./model/diagnostic.md) on its
target. The diagnostic blocks the matching goal while the failure stands. A person
can answer or resolve the diagnostic. Qualifying changes in evidence reopen the goal
under [parked and failed](./reconciler.md#parked-and-failed).

An accepted pair judgment writes the exact pair's verdict even if the pair
leaves the current ranking by commit time. Ranking changes only affect which
pairs are offered for review. A decision expires when either endpoint is
missing, redirected, or revised for review, or its statement hash no longer
matches.
A rebased review only writes a verdict when both endpoint statements still
match the review's snapshot.
A requirement merge leaves decisions between other requirements intact.
Decisions on the survivor remain valid when both endpoint statements still
match. A decision on the absorbed requirement is never retargeted to the
survivor. The resulting pair needs its own judgment if eligible.

Change records: The Graph store uses change records and durable judgments to represent what still needs building.

### A build's progress

What a build is doing (its batches, the goals it [parked](./reconciler.md#parked-and-failed),
its spend, its reopen counts) is not graph state. A local build keeps it in memory and in
two machine-local kinds of file.

`local/run.yaml` holds what this machine's commits and ended builds leave:

- the change records this machine's commits opened, each with its cause (generation and
  mutation), so `jazyk explain` and `ripple` can name it;
- the goals ended builds parked, and never the ones a build
  [stopped before](./reconciler.md#a-build-that-stops-early);
- the anchor moves [alignment](./alignment.md) proposed and a person has not placed yet;
- the exact requirement sources a `place_anchor` marked for reevaluation;
- the document set's resolved roots.

`local/runs/<run>.yaml` holds one running graph build's own progress (a `jazyk
compile`, a GUI build job), so two builds on one set never overwrite each other's
([concurrent work](./control-plane.md#concurrent-work)). `<run>` is the build's worker
id, the one its open `build` entry names. The file carries:

- `run`, `command` (e.g. `compile`), `pid`, `startedAt`, and `updatedAt`;
- `sessions` (the sessions the build started) and `tokens` (their spend);
- `inFlight`: each batch the build has a session open on, with its id, goals, executor,
  class, tier, and `startedAt`;
- `parked`: the goals this build parked so far, each with its `reason`.

The build rewrites its file whenever a session starts or ends and deletes it when it
ends; its parked goals then join `run.yaml`. A file whose build has no live open `build`
entry is stale and swept by the next reader. `jazyk status` and `GET /api/status` list
every running build from these files.

A record stays until its work resolves, so an interrupted `jazyk compile` resumes where
it stopped. A finding computed from the committed files is never written there: the
next load computes it again. The generation never falls below one a record in the file
names. A hosted build keeps the same in the host's database, so a build paused for a
deploy resumes where it stopped, and the host purges it when the build ends
([durable execution](./hosted-runtime.md#durable-execution)). Losing it costs nothing
but the order and the causes: the next derivation finds the same work.

Build progress records: Build progress records retain generation, run status, costs and active work across overlapping builds and resume.

## Journal

Every commit appends one journal file, `local/journal/g<generation>.yaml`. The journal is
the audit trail of this checkout and the ground truth of causality: it answers why the
graph looks the way it does and when each node changed, and
[`jazyk ripple`](../frontends/cli.md#jazyk-ripple) renders the cascade over it. It is
local: no committed file points into it.

```yaml
build: g413
kind: session
batch: [g:reconcile-section:docs/orders.md#/orders/holds, g:retrace:view:usecase/holds]
mutations:
  - {op: update_requirement, id: req:orders-6, statement: "...", transition: {...}}
  - {op: update_view, id: view:usecase/holds, remove_members: [req:orders-7]}
resolved_goals:
  - {goal: g:reconcile-section:docs/orders.md#/orders/holds, justification: "Hold expiry moved to 30 days; req:orders-6 revised, section covered."}
  - {goal: g:retrace:view:usecase/holds, justification: "Dropped the deleted member; the flow reads through."}
opened_goals:
  - {goal: g:rejudge-pair:req:orders-6~req:payment-9, cause: {generation: 413, mutation: 1, via: entities}}
rounds: 6
tokens: 9800
cachedTokens: 6100
model: claude-opus-5-5
```

`mutations` is how a node finds the commits that created and changed it, and how a goal
finds its cause: both lookups read entries newest first and stop at the first hit. An
update that left its node as it was carries `unchanged: true`, e.g. one that quotes the
sentence the requirement already has.

A changeset that [rebased](#commit-conflicts) onto commits it did not stage against
carries `rebased_from`: the generation it loaded.

The entry kinds:

- `session`: a goal batch's changeset. Carries `batch`, `mutations`, `rounds`, `tokens`
  (the tokens the endpoint billed for the turn, input and output of every round),
  and the model's `reasoning` where a mutation gave one. The entry commits inside the
  serving, before the turn's cost is known, so `tokens` is stamped afterwards by the
  build that measured it, split across the `session` entries that turn wrote (a
  `checks` or `settle-diagnostics` entry between them takes no share, so the parts sum
  to the spend). `cachedTokens` is the part of the input the endpoint served from its
  prompt cache, when it reported one ([budgets](./sessions.md#budgets)): stamped and
  split the same way, absent when the endpoint reported none. `model` names the model that did
  the work, when the agent says so
  ([what a session used](../frontends/acp.md#what-a-session-used)). A session an
  external agent drove ([compilation over MCP](../frontends/mcp.md#compilation-over-mcp))
  spends tokens the harness never sees, so its entry carries no `tokens` at all rather
  than claiming zero: reading `tokens: 0` on every session, a person would price a build
  at nothing. The agent can report its own bill instead:
  [`report_spend`](./tools.md#spend-tool) during the batch, or
  [`jazyk spend`](../frontends/cli.md#jazyk-spend) on the committed entry, sets `tokens`
  (and `cachedTokens`) to the agent's figure and marks it `tokensSource: agent`, so the
  cost report counts it apart from what the harness measured. An entry without
  `tokensSource` was measured by the harness. `rounds` counts the session's rounds, or
  an external agent's tool calls.
- `edit`: a human save that dirtied sections. Written at the start of a build when the
  parse finds changes, one mutation per dirtied or removed section, so the root of every
  ripple is itself a generation. Carries `dirtied`.
- `align`: alignment's mechanical moves and the proposals it left pending, once per build.
  The move of a whole section names the two sections, and the move of one sentence names its
  `anchor` too.
- `gc`: the [sweep](#the-sweep)'s deletions and dissolutions, when it did either.
- `inputs`: the marks the [sweep](#the-sweep) gave to opaque inputs, one mutation per file.
- `settle-diagnostics`: diagnostics the store resolved because their subjects are gone.
- `checks`: the deterministic checks' findings and the diagnostics they settled, once
  per check run, under a generation of its own ([checks](./compilation.md#checks)).
- `decree`: a human write with no prose behind it (`edit_fact` alone, a node added by
  decree, `bump_limit`, `retract_decree`). Carries `author`, `note`, and on a mutation
  written over a quoted value, the prior value and source.
- `dual-write`: a prose replacement and its graph mutation in one changeset.
- `ratify`: a ratification proposal accepted. The proposed sentence lands in the
  document, the fact's provenance flips to `quote` on that sentence, and the new hashes
  are absorbed like a dual write. The proposal's diagnostic resolves in the same entry.
- `triage`: a human triage state set on a diagnostic
  ([lifecycle and triage](./model/diagnostic.md#lifecycle-and-triage)).
- `answer`: a human answer recorded on a prompt ([answers](./model/diagnostic.md#answers)).
  When the chosen option carries an `edit`, the entry also carries the prose replacement
  and graph mutation, like a dual write.

A mutation that moves an entity's `parent` (`update_entity`, `remove_parent` included,
`edit_fact`, `group_entities`, `dissolve_entity`, the sweep's dissolve) records the prior
parent in its journal mutation, so the reparent flip replays from the journal alone
([flip detection](./reconciler.md#flip-detection)).

Every kind can carry `resolved_goals` (each with its one-line `justification`, and
`evidence` where the gate wanted some) and `opened_goals` (each with its `cause`:
generation, mutation index, and the edge or computation it traveled). The ripple DAG is
derivable, never stored: start at a generation, follow `opened_goals` to the generations
that resolved them, repeat; or walk backward from any node's `updated` marker to the
`edit` entry that started everything.

The journal is read as files, never indexed, and every reader bounds what it parses:

- A lookup that wants the latest entry reads newest first and stops at the first hit:
  the prior a decree recorded (`retract_decree` restores it), the last parent move of a
  child and the create of a parent that no longer exists (the
  [reparent flip](./reconciler.md#flip-detection) the commit records compares against
  them). An id is minted once, so the first create found is the only one.
- A build reads only the entries a session wrote (the generations between the
  session's start and its commit) to record the goals it resolved and the ones it
  opened, and the whole journal once at the build's tail for
  [flip detection](./reconciler.md#flip-detection), parsed once and shared by the
  cross-class and reparent replays.
- An entry that does not parse is skipped with one warning naming the file
  (`[jazyk] warning: journal entry ... skipped`), once per process. The journal is the
  trail, not the graph: a torn entry makes nothing read-only
  ([writes and unreadable files](#writes-and-unreadable-files)), but it is never
  silent, since a missing generation hides a cause from `jazyk ripple` and a spend from
  the cost report.

Journal: The Graph store keeps a local journal of committed changes, build evidence, and causal history.

## Garbage collection

Garbage collection has two halves. The sweep is mechanical: deterministic, at every
commit, never delegated to the model. The GC goals are judgment: restructuring work the
harness derives and a session resolves. Both are named `gc` on every surface.

### The sweep

The sweep runs behind every commit, whichever path committed: a session's `done`, a
decree, a dual write, a ratification, an answer, a triage, a check run. It runs under
the commit's lock, after the commit's own entry, and a build runs it once more after
alignment, since the `edit` and `align` entries are no changeset. What it did lands as
entries of its own (`gc` for deletions and dissolutions, `settle-diagnostics` for the
settles below, `inputs` for marks), each a generation; a sweep with nothing to do writes nothing. The
commit's reply lists the sweep's actions, so a serving or a frontend can say what a
commit swept. A build names the first twenty in its log and counts the others, which are in the
journal. Nothing waits for the next build: the graph is honest between builds. The sweep
of a commit that [takes in a part](#the-sections-a-commit-takes-in) covers the facts of the
sections it is about, and leaves the others to the commit that takes them in. A write about no
text, e.g. a question, sweeps none of them.

- The sweep removes disappeared source locations unless alignment still proposes them.
  It deletes a quoted requirement and its criteria when no source location remains.
  A quoted criterion whose own section disappears is also deleted when its text
  [went nowhere](./alignment.md#what-goes-along).
- A requirement whose `statement` changed marks its derived criteria revised
  (`criterion-revised`, via `requirement`): the evidence was written against the old
  text. An anchor named by a pending
  [alignment proposal](./alignment.md#what-applies-and-what-is-proposed) is exempt until
  the `place-anchors` session decides it.
- An entity mention is pruned when its section is gone or its quote no longer locates
  in it (a stale mention leaks statements the documents no longer make into later
  loaded sets). While the section waits for its own session the mention stays, because
  that session refreshes it. The commit that reads the section prunes what is left.
  Quoted attributes pointing at removed sections are pruned under the same condition as
  criteria.
- An entity with zero mentions, zero requirements, zero attributes, zero children, and no
  derived or decree provenance is deleted, with a tombstone redirect.
- A derived grouping (derived provenance, no mentions,
  [groupings](./concepts/levels.md#groupings)) with fewer than two children dissolves:
  its children reparent to its parent (parentless when the grouping was top-level), and
  the entity tombstones with a redirect to its parent, exactly as `dissolve_entity`
  would ([write tools](./tools.md#write-tools)). The dissolution is journaled as a
  sweep mutation in the `gc` entry. Below two children there is nothing to judge. An
  entity a document states holds children in role, not in provenance, and the rule
  never touches it. Nor does it touch an entity a [component
  mapping](./trace.md#components) or a link names.
- Behind a [conversational edit](./tools.md#conversational-graph-edits) that rule covers
  only a grouping that lost a child in the same commit. An agent can record an entity
  first and use it in its next call.
- A deleted requirement takes its edges and its transition with it: relationships and
  state machines recompute; authored queries re-match. An authored view keeps its
  member list, and a `view-member-gone` record opens [`retrace`](./goals/retrace.md) on
  it. A derived node whose `from` names the dead node gets a `node-deleted` record and a
  `retrace` of its own. Apart from the dissolve rule, the sweep never deletes derived
  or decreed nodes: their fate is judgment.
- Deleting a node settles the open judged diagnostics naming it as a subject: one whose
  subjects are all gone is resolved by the store, journaled; one with surviving subjects
  loses the `pairs/` decision it stood on, so the next derivation re-judges the finding. This runs on every
  deleting commit, session and sweep alike.
- Legacy `uncovered-section` and `incomplete-build` marker diagnostics resolve at
  every sweep, even when their sections still await processing. A session never
  adjudicates them. Unfinished work files no diagnostic: it is the open work the next
  derivation computes, and the verdict counts it
  ([convergence](./compilation.md#convergence)). The settle is journaled as
  `settle-diagnostics`.
- An opaque input without a mark gets one when it
  [leaves nothing to decide](./goals/reconcile-section.md#inputs-that-leave-nothing-to-decide).
  Its change record goes with that, and so does an earlier failure to reconcile it.

Deletion runs the edit paths in reverse: dead prose kills quotes, which kills quoted
facts, which opens `retrace` on the views and instances that referenced them; derived
data simply recomputes. See [edit paths](./compilation.md#edit-paths).

### Tombstones

A tombstone remembers a deleted entity, requirement, criterion, or view while something
still depends on it. It lets a reply say what a dangling reference used to be, and lets
the node come back under its id.

```yaml
# .jazyk/<set>/graph/tombstones/ent~contacts-resolver.yaml
id: ent:contacts-resolver
kind: entity
name: Contacts resolver
reason: merged into the store
sources:
  - doc: docs/contacts.md
    section: /contacts/merging
    quote: The Contacts resolver merges two entries that share an address.
```

- It holds the node's `kind`, its `name` (a requirement's or criterion's statement, a
  view's title), the `reason` of the deletion, and the `sources` it was quoted from.
- The rest of its [natural key](#mutations) is in `scope` and `parent` for an entity, in
  `requirement` for a criterion, and in `viewKind` for a view.
- `sources` are recorded for a [conversational edit](./tools.md#conversational-graph-edits)
  only. A deletion the compiler made is a judgment about the text, not a drift from it.
- The commit that deletes a node writes its tombstone when a requirement, a criterion, a
  view, a derived fact, a [link](./trace.md#links), or a component mapping still names the
  id, or a document still states one of its `sources`.
- The same commit, and every later one, drops a tombstone nothing names and no document
  states. So does a [`sync`](./trace.md#sync) that removes the last link or mapping that
  names the node. A dead source that a live fact quotes again counts as gone.
- A revived node drops its tombstone.
- An entity also keeps the redirect without a target that every release writes.

Tombstones open [`dangling-reference` and `doc-graph-drift`](./follow-ups.md#graph-integrity).

Sweep: The Graph store runs a deterministic sweep to prune obsolete graph facts and settle affected diagnostics.

### GC goals

The judgment half restructures: decoupling, splitting, combining. The kinds are
[`declare-edges`](./goals/declare-edges.md), [`dedupe-candidates`](./goals/dedupe-candidates.md),
[`curate-view`](./goals/curate-view.md), [`split-view`](./goals/split-view.md), and
[`abstract-entity`](./goals/abstract-entity.md). A GC goal becomes ready when the open or
parked compile work blocking its cone under [GC gating](./reconciler.md#gc-gating)
has settled. The build interleaves the classes in bursts
([compile and garbage collection](./compilation.md#compile-and-garbage-collection),
[readiness](./reconciler.md#readiness)). GC mutations are ordinary changesets: they open
compile goals like any other commit, and [flip detection](./reconciler.md#flip-detection)
bounds the alternation: a natural key flipping between the classes, or a child
reparented back and forth between the same two parents (the reparent flip, which
`group_entities`, `dissolve_entity`, and the sweep's dissolve can all cause).

## Limits

Limits make readability computed, not taste. They are built into the binary, in the
registry below, and are not project settings ([project settings](./project-settings.md)
carries none). Crossing a soft threshold opens an optional goal; crossing the hard one
makes the goal mandatory, and it counts in the build's
[backlog](./compilation.md#convergence) until the split, merge,
or abstraction happens ([escalation](./reconciler.md#escalation)). A limit goal is GC
work: it runs once its target's cone is quiet and sees final counts.

### The registry

| limit | soft | hard | goal |
|---|---|---|---|
| `requirements-per-entity` | 50 | 80 | `abstract-entity` |
| `children-per-entity` | 9 | 15 | `abstract-entity` (the fan-out variant) |
| `members-per-structural-view` | 20 | 30 | `split-view` |
| `edges-per-view` | 40 | 60 | `split-view` |
| `members-per-flow-view` | 12 | 20 | `split-view` |
| `participants-per-sequence-view` | 8 | 12 | `split-view` |
| `instances-per-object-view` | 15 | 25 | `split-view` |
| `states-per-state-machine` | 12 | 20 | `abstract-entity` (on the subject) |

`children-per-entity` counts one node's direct children, its
[level](./concepts/levels.md#levels). The scope root (the parentless entities of a
scope) counts under the same row, its record written on `scope:<scope>`
([the scope root](./concepts/levels.md#the-scope-root)). Crossing soft derives an
optional `abstract-entity` goal on the node or the scope with the fan-out change; hard
escalates it to mandatory; a count back under soft clears the record without a session
([fan-out](./reconciler.md#fan-out)). Minimum membership is not a limit row: a derived
grouping with fewer than two children dissolves in [the sweep](#the-sweep).
`members-per-structural-view` and `edges-per-view` bound every level view too, and an
over-limit level view renders with its largest subtrees auto-collapsed like any other
([level views](./diagrams.md#level-views)).

A new limit joins the table with both thresholds and the goal that resolves it. A state
machine over its cap opens `abstract-entity` on its subject, because the machine derives
from the subject's requirements. A violation never truncates a rendering silently: the
view renders meanwhile with collapse applied to the largest subtrees, marked as such
([over-limit views](./diagrams.md#over-limit-views)). The two counts differ on purpose:
the goal derives from the listed members, the store's truth, while the renderer judges
the members and edges it draws after collapse, so a well-collapsed view can render
cleanly while the goal stays open.

Structural limits: The graph store counts authored graph structures against the structural limit registry, records crossings and preserves per-node bumps.

### Per-node bumps

Dismissing a limit goal is a graph write, not goal state. `bump_limit` sets
`limits: {<limit>: n}` on the node, with decree provenance recorded in the journal
(`kind: decree`). The bump is the node's soft threshold; its hard threshold is `n` plus
the registry's distance between soft and hard, so escalation keeps its shape and a
dismissal never makes the goal mandatory at once. The goal derives only when the count
crosses the bump. E.g. `requirements-per-entity` bumped to 70 escalates at 100:

```yaml
ent:order:
  name: Order
  limits: {requirements-per-entity: 70}
```

### Budgets and thresholds

Session budgets (24 rounds, 8 per section, as batch sizing; the embedded agent's flat
stop of 512 model round-trips; 1024 mutations; 96000 characters of loaded context), the
build cap (8 × the distinct goals derived so far in the build + 64 sessions), the
document quality thresholds (6000 characters per section, 40 sections per document), and
the alignment thresholds (move 0.5, split 0.6), the alignment candidate cap
(`alignment-candidates`, three per anchor), and the telling words of a quote that
[moves without a question](./alignment.md#what-applies-and-what-is-proposed)
(`alignment-telling-words`, at least three) are registry constants too, not settings.
See [budgets](./sessions.md#budgets). So is the command timeout: one shell command (a
recorded build or test) runs 1800 seconds at most before the
harness kills it and records exit `124`; `JAZYK_COMMAND_TIMEOUT` overrides it per run
([runners](../consumers/gen.md#a-test-that-could-not-run-says-nothing)).

The criteria batch cap is one too: `CRITERIA_GOALS_PER_BATCH` is 4, the most
`derive-criteria` goals one batch packs ([batching](./reconciler.md#batching)).

The lookalike score's constants are registry constants too: `lookalike-token-weight`
0.75, `lookalike-document-weight` 0.25, `lookalike-threshold` 0.5, and
`lookalike-distinctive-holders` 3, the holder count under which a name token keeps its
full weight ([the lookalike score](./goals/dedupe-candidates.md#the-lookalike-score)).

The reopen cycle count is one too: `REOPEN_CYCLES` is 2, the times a goal may be
resolved and re-opened with the same `change` in one build before it parks
([parked and failed](./reconciler.md#parked-and-failed)).

The undo depth is one too: `UNDO_COMMITS` is 50, the latest conversational edits whose
previous nodes stay under `local/undo/` for [`revert`](./follow-ups.md#undo). So are the
[follow-up](./follow-ups.md) list sizes: `FOLLOW_UPS_IN_REPLY` is 8 and
`FOLLOW_UPS_PER_PAGE` is 20. `UNREAD_IN_REPLY` is 10, the sections left to
[compile](./trace.md#compiling-the-change) that a reply names. `BOARD_CHARS` is 100000, the
characters of the goals a whole board lists. `LONG_REPLY_CHARS` is 200000, the characters up to
which Claude Code shows [a long reply](../frontends/mcp.md#long-replies) whole. `OPENED_IN_REPLY` is 5, the opened goals a `done`
reply names one by one ([compilation over MCP](../frontends/mcp.md#compilation-over-mcp)).
A [small batch](../frontends/mcp.md#a-small-batch) holds at most
`SMALL_BATCH_SENTENCES` (40) new sentences, `SMALL_BATCH_SECTIONS` (12) sections, and
`SMALL_BATCH_CHARS` (24000) characters. `READ_ALONG_SENTENCES` is 5, the other unread sentences up
to which a change reads a section whole instead of
[a part of it](./goals/reconcile-section.md#a-part-of-a-section). `PROBLEMS_IN_REFUSAL` is 12, the
problems that a refused [`done`](./sessions.md#commit) names one by one.

So are the sizes of a [trace](./trace.md#trace-tool) reply: `TRACE_SECTIONS` and
`TRACE_FILES` are 20, `TRACE_MATCHES` is 8, the sections of one
[topic](./trace.md#topics), and `TRACE_REQUIREMENTS` is 5, the requirements one section
lists.
`HISTORY_COMMITS` is 40, how many commits of one file's history the
[candidates](./trace.md#candidates) read. `DIAGRAM_COMPONENT_PATHS` is 3, the source
paths a component view draws under one component.

The commit lock bounds are registry constants too: `STORE_LOCK_WAIT` is 30 seconds, the
longest a writer waits for `.lock` before failing `store-busy`, and `STORE_LOCK_HOLD` is
60 seconds, past which a commit holding the lock is reported
([concurrency](#concurrency)).

The sub-agent limits are registry constants too: `AGENT_MAX_DEPTH` is 3,
`AGENT_MAX_CHILDREN` is 4 running sub-agents per conversation, `AGENT_MAX_RUNNING` is
8 running sub-agents per agent process or engine, and `AGENT_WAIT_DEFAULT_MS` (60000)
and `AGENT_WAIT_MAX_MS` (300000) bound a wait for sub-agents
([limits](../frontends/subagents.md#limits)).

The constants of the [pairs](./reconciler.md#pairs) are of the same kind. `pairs-picked` is
3, the neighbors one requirement picks. `pair-score` is 40, the least score of a pair.
`pair-close-score` is 50, the score from which a pair
is mandatory. `pairs-per-requirement`
is 8, the most open `rejudge-pair` goals one requirement takes part in at once, the
rest waiting by score. They have no soft and hard
thresholds and no goal resolves them, so they are not rows of the table above.

## Concurrency

- Writers take `.lock`, an advisory lock the operating system releases when its holder
  exits, so a crashed writer never leaves a stale lock and a waiter never overrides a
  live one. One changeset commits at a time. The lock is held only while one commit
  applies. A waiter waits at most `STORE_LOCK_WAIT` (30 seconds), then the write fails
  with `store-busy`, which is retryable and changes nothing. A commit holding the lock
  past `STORE_LOCK_HOLD` (60 seconds) is reported on stderr.
- A store in an in-memory workspace (the [browser engine](../frontends/wasm.md), a
  hosted workspace) belongs to one thread, so its `.lock` is an in-memory marker that
  thread owns. Concurrent work there interleaves on that thread, and its commits are
  serial by construction. A nested acquire on
  that thread proceeds and leaves the marker to its holder; a marker no holder on the
  thread owns (a snapshot carried it in) is taken over at once. Releasing removes only
  the marker the releaser owns.
- A writer commits against the generation it loaded. Under the lock it re-reads the
  generation ([the generation](#the-generation)). A store-level write (a verdict, a
  status write, a sweep) refuses with `store-moved` when another writer landed first,
  so a store held in memory never overwrites commits it has not seen; the caller
  reloads and retries. A changeset instead rebases onto the newer generation, or
  reports a [commit conflict](#commit-conflicts).
- A write outside a changeset (a build's opening, the verdict, a build's run file) is a
  writer too: it takes the lock and is refused the same way (`store-unreadable`,
  `store-version`, `store-moved`). A refused write is reported on stderr with what it
  wrote and why. A refused verdict write also lands in the build report as `unsaved`:
  the verdict line names it and the build does not count as converged, because
  `local/build.yaml` still holds the previous verdict
  ([convergence](./compilation.md#convergence)).
- A writer puts down the commit marker `.committing` before its first file and removes
  it after `build.yaml`. A marker present while no writer holds `.lock` was left by a
  writer that stopped mid-commit; the next commit replaces it.
- Work is concurrent and claims nothing: any number of sessions, builds, and agents
  stage changesets against the same store, and the commit lock orders their commits.
  See [workers and open work](./control-plane.md#workers-and-open-work).
- Human paths (chat dual writes, decrees, triage, answers) commit under the same lock,
  between or during sessions. A session that staged against an older generation
  rebases onto them at commit ([commit conflicts](#commit-conflicts)).
- Readers (e.g. the [MCP server](../frontends/mcp.md)) do not lock. A read counts when
  no commit is in progress at its start and at its end (the marker is present and a
  writer holds `.lock`) and the generation counter held still across it. Otherwise the
  reader waits and retries. A store that never holds still for ten seconds loads
  read-only with `store-busy`, never as a mix of two commits.
- A store in an in-memory workspace is read and written by one thread, so a reader never
  meets a commit in progress there and a marker in it is always a leftover.

Graph commit protocol: The graph commit protocol stages changesets and publishes them under the store writer lock. It preserves reader consistency and reports conflicts when staged work rebases.

## Input processing decisions

`graph/decisions/inputs/` stores model-owned `asset` or `document` classifications.
These are committed decisions, keyed by the project-relative file path. Each has
`mode`, `sha256`, and `reason`. Unlike content judgments, the processing mode
survives byte changes. `sha256` records the bytes at classification and guards the
write. The input inventory's current byte hash reopens reconciliation when those
bytes change. The decision's old hash never makes current bytes look reconciled.
See [asset classification](parsing.md#asset-classification).

## Requirement source mutations

`upsert_requirement` unions source locations under the requirement natural key.
`add_requirement_source` attaches one validated quote to an existing requirement.
`remove_requirement_source` removes one exact source and deletes only a last-source
requirement. `merge_requirements` consolidates obligations and leaves a redirect.
The quote gate requires a non-empty verbatim contiguous passage within one section;
it does not count sentences. Every source participates independently in alignment,
stale-anchor checks, change records, and the sweep. A missing section removes only
its sources. Statement hashes exclude sources; review fact hashes include them.

## Authored diagram persistence

Only relationships, machines, query membership and indexes are computed at commit.
Views are authored graph nodes. Store version 7 upgrades version 6 at the next
writable opening. Untouched defaults are discarded. Curated views preserve IDs,
provenance and content. Older stores archive; newer stores remain read-only.
Diagram suppression decisions live in `graph/decisions/diagram-coverage/`.

## Obsolete requirement fields

Requirement files may carry an obsolete `facets` field. The loader ignores it.
The next save omits it. No store version changes for this removal. Store version
7 still upgrades only version 6; earlier stores retain the archive policy.

Cached findings from retired classification checks resolve during normal closing
reconciliation. No new findings are produced for those rules.
