# Control plane

A project opens all [document sets](./document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

The [goal board](./reconciler.md#goal-derivation) says what work exists. The control
plane says whether anyone may act on it and who is acting. It is one file plus two
directories in the out directory, so every consumer (the internal loop, the GUI, an
agent over MCP, `jazyk monitor`) reads the same intent the same way the board is the
same everywhere. Without it, each frontend invents its own policy in process memory and
workers fight.

A service can run projects through the isolated [hosted runtime](./hosted-runtime.md).
The service owns project scheduling and snapshot persistence.

## Modes and releases

`control.yaml` holds the workflow policy and the standing approvals:

- `compile` and `generate`: `auto` or `manual` (the default). Defaults come from the
  project's [`[workflow]`](./project-settings.md#workflow) section; the file records
  runtime changes (a GUI toggle, a CLI flag) and survives restarts.
- A `control.yaml` that does not parse reads as the project defaults with no
  releases, and it is never overwritten: the next write (a release, a mode change)
  first moves it aside to `control.yaml.bad`, replacing an older one, and warns naming
  both files, so the human's text survives for repair.
- `released.compile`: a map of document to the content hash approved for
  reconciliation. `released.sections`: the same for a part of a document, a map of a section
  reference to the hash of its text. `released.generate`: the graph generation number approved for
  generation and [binding](../consumers/bind.md). `released.decompile`: the list of
  scopes approved for [decompilation](../consumers/decompile.md#triggering).

The document hash inventory follows the parser's
[format handlers](./parsing.md#format-handlers) and includes matched opaque inputs.
Files that cannot be read carry an unreadable marker instead of a content hash,
so a release cannot make their stored content current.

In `auto` mode nothing is gated. In `manual` mode a change still updates the board
(dirty sets are hashing, no model runs), but its goals carry `blocked {on: release}`
until a release approves them:

- A `place-anchors` or `reconcile-section` goal is blocked until `released.compile`
  maps its document to the document's current content hash, or `released.sections` maps its
  section to the current hash. Editing after a release
  re-gates exactly that document. A batch that opened before the edit still commits,
  because the release covers the text
  [it read](./graph.md#a-document-that-changes-while-a-batch-is-open). A dual write
  carries the release with it: when
  `released.compile` maps the document to its hash before the write, the write maps
  it to the hash after, since the commit absorbed the new text and nothing in it
  waits to be read.
- A `generate` goal is blocked until `released.generate` equals the graph's current
  generation. At generation zero, the control file must also record an explicit
  generation release in `released.generate_zero_approved`. A missing marker or a
  legacy zero alone leaves manual work gated. A commit moves the generation, so new graph facts gate new generation
  work until the next release. The generate release of a person first syncs the documents on
  disk into the store, writing the pending `edit` entry a build would write, and approves
  the generation that results, so the approval covers the state the human sees. A
  release once approved generation 31 while four deleted documents waited to be
  journaled; the next serving wrote the entry, the store moved to 32, and every bind
  goal re-gated one command after its release. In a conversation `release_work` approves the
  graph as it stands and takes in no document, because what the agent does next
  [writes only what it is about](./graph.md#the-documents-a-commit-takes-in).
- A `bind` goal gates with generation: it writes test files into the deliverable, so
  the same `released.generate` opens it
  ([binding](../consumers/bind.md#when-binding-runs)).
- A `derive-criteria` goal gates with generation too. Criteria are the evidence tests
  encode, so they are written when a project generates or binds, not after every edit.
  Criteria the documents state still enter through extraction, without a release. A batch
  of these goals commits under the release of the generation it opened with.
- A commit that finishes only criteria and ledger goals (`derive-criteria`, `bind`,
  `generate`, `verify`) carries the release with it: when `released.generate` equals the
  generation before the commit, the commit sets it to the generation after. The approval
  covers the requested work, so one batch of it never gates the next. The commit of a
  build's closing [checks](./compilation.md#checks) carries it the same way: it files
  findings and changes no fact. Any other commit, a synced document edit included,
  gates new generation work until the next release.
- Decompile drafts stay outside the board and are gated until `released.decompile`
  names their scope. `jazyk decompile` and the GUI's decompile action record it; a
  submitted draft covering a scope consumes it
  ([decompilation](../consumers/decompile.md#triggering)).
- `rejudge-pair`, `review-entity`, `retrace`, `conform-instance`, and `verify` goals
  are never gated: judgment is the second half of a reconciliation already approved,
  and verification only exists for recorded generation work. GC goals are never gated
  either: they follow from approved content, and the prose they propose goes through
  ratification. The fix-fail-reverify loop stays self-driving.
- `ratify` and `answer` goals wait on a human in every mode; a release does not touch
  them.

A compile release can cover a part of the set, with a
[selection](./compilation.md#selected-builds): `jazyk release compile --select <path>`, the
`select` of `release_work`, and every `jazyk compile --select`. It approves the text of that
part as it stands, and the placements its documents wait for. It adds to what is approved
already, and everything else keeps waiting. A request to read one changed section once
approved all 1,197 of a project. The reply of `release_work` counts the sections it covers.

A release records the approval: `jazyk release [compile|generate]` from the CLI, the
compile and generate actions in the [GUI](../frontends/gui.md#workflow-modes), or an
explicit `jazyk compile` or `jazyk gen` (a typed command is an approval; `manual`
means nothing acts unprompted, not that prompts need a second prompt). The approval
covers an explicit chat request too. A writable native or hosted chat uses
`release_work` for the requested stage and document set. It records the current
release without changing workflow modes. The agent only calls it for work the user
requested, never to act on unrelated pending goals. Binding commits can advance
the graph; the same requested workflow can release its generation phase again.
Ratification, diagnostic answers, publishing credentials, and external publication
keep their separate authorization rules. Switching a mode to `auto` is a standing
approval of all future work, so only a human makes it (the GUI toggle, a CLI flag,
`/config` typed in chat, or the project file); `update_project_settings` refuses
`auto` from a model ([project tools](../frontends/acp.md#project-tools)).

A typed command approval covers the command's own work: its sessions carry the run's build token, and a release
gate never refuses a session holding one, only real readiness does; `jazyk gen` also
stamps the release again after its bind phase. An erp run bound all 34 requirements and
then every generate session read "awaiting release" against a release stamped before
the bindings committed. Every watcher
wakes on it: the control file is a watched surface of
[`await_changes`](../frontends/mcp.md#the-work-loop) and `jazyk monitor`, so the
release a user clicks is the trigger an attached agent acts on. In `manual` mode the
GUI shows the next batch's prompt before the release
([preview](./sessions.md#preview)), so the approval is of what the model will see.

Gated work is visible everywhere but actionable nowhere: the board renders the block
with the release that would lift it, `begin_goals` refuses a blocked goal with an
`awaiting-release` error naming that release, and the notices `monitor` prints say
"awaiting release" instead of prompting the agent to begin. A gated extraction goal
counts in the [verdict](./compilation.md#convergence) as `open`: its section is unread, so
the graph has not converged. Every other blocked goal counts as `blocked`. None of them
holds a [cone](./reconciler.md#cones).

Control Plane: The Control Plane records workflow policy and releases and tells engine workers and frontends what work is authorized and active.

## Workers and open work

Nothing claims work. Any number of workers (the internal loop, an MCP agent, a chat
conversation, a sub-agent, a second `jazyk compile`) may open the same goals at once.
Commits serialize publication. Later commits merge fields and report overwrites
([commit conflicts](./graph.md#commit-conflicts)).

- `workers/<id>.yaml`: one file per attached worker session. `kind` (`internal`,
  `gui`, `agent`), `client` (the MCP client name when there is one), `pid`,
  `startedAt`, and `heartbeatAt`. A worker refreshes its heartbeat while alive; a file
  whose heartbeat is older than 90 seconds is stale and swept on the next board
  derivation. Registration happens at MCP
  `initialize` for the lifecycle servings, at job start in the GUI, and for the
  lifetime of a `jazyk compile`/`gen`/`test` run.
- `open/<work-id>/`: persisted graph changesets, retained on expiry.
- `open/<task>~<worker>.yaml`: short-lived ledger and build visibility entries.
  They carry no staged mutations and may be swept on expiry.
- The registry is information, never a lock. The board reports `openBy` per goal (the
  workers with it open) so an agent can choose other work and avoid paying twice for
  the same goal. Nothing filters or refuses on it.
- Opening work (`begin_goals`, `begin_binding`, `begin_generation`, an internal
  session) builds a scoped package: the goals, the prompt, the loaded context, and
  write tools limited to those goals. It takes nothing from anyone. Releases still
  gate it ([modes and releases](#modes-and-releases)): a release is an approval, not
  a lock.
- The store's commit lock (`local/.lock`) serializes graph changeset publication
  ([concurrency](./graph.md#concurrency)). Native `local/.open.lock` separately
  serializes persisted open-work receipt checks and updates.

## Concurrent work

Work runs concurrently. A build keeps up to `max_sessions` sessions of one
[executor](#executors) running at once (default 1 for a local endpoint, so a laptop
model still works one batch at a time by resource choice). Readiness keeps its order:
a build opens a higher [tier](./reconciler.md#readiness) only after every lower-tier
batch it opened has committed or ended ([scheduling](./reconciler.md#scheduling)).
Two builds may run at once on one set: they share the board, race on commits, and
each keeps its own run file. Each records its own spend in `local/build.yaml`, and the
shared totals are their sum ([storage layout](./graph.md#storage-layout)). An external consumer over MCP works the same way:
`begin_goals` opens a batch, `done` commits it
([compilation over MCP](../frontends/mcp.md#compilation-over-mcp)).

## Executors

Who runs a session is the executor: an [ACP agent profile](../frontends/acp.md#agents).
One global profile serves every kind, with overrides per goal kind or per goal class in
the project's [`[executors]`](./project-settings.md#executors) table, so extraction can
run cheap while GC judgment runs on the strongest model available. E.g.:

```toml
[acp]
agent = "embedded"

[executors]
gc = "claude"
reconcile-section = "embedded"
```

Resolution for one goal kind, first match wins: the `--agent` flag, `JAZYK_ACP_AGENT`,
the project then global `[executors].<kind>`, the project then global
`[executors].<class>`, and the [ACP agent fallback](./project-settings.md#acp).
The scheduler resolves the executor per kind before it batches. Goals whose kinds
resolve to different executors never share a batch
([batching](./reconciler.md#batching)), so every batch has exactly one executor. The
resolved profile is recorded on the session's trace and its worker file, and per-kind
cost accounting in `build.yaml` (`costs.by_kind`, `costs.by_class`) is what makes the
choice informed.

## Dispatch

`worker` in `control.yaml` (`internal`, `agent`, or `any`, default `any`) resolves
who acts on a release from the GUI:

- `agent`: the GUI records the release and stops; the attached agent's watcher does
  the work. No agent registered means the GUI says so and offers the internal run.
- `internal`: the GUI runs its own job.
- `any`: prefer a live registered agent, fall back to internal. Commits make the race
  harmless either way.

## Deployment suspension

The [embedded runtime](./agent-runtime.md#deployment-and-stop) checkpoints accepted
work before deployment handoff. Suspension is nonterminal and distinct from Stop.
The host fences old owners at dispatch and save boundaries. Automatic reclaim
retains job identity, budgets, input receipts and the event cursor.

## Persisted open work

Open work has a stable ID independent of batch and worker IDs. The native local
[registry](jazyk-folder.md#open-changeset-records) stores the manifest, full event
log and compact heartbeat lease under `local/open/<work-id>/`.
Hosted work uses the host record store. Browser work uses its in-memory workspace;
process-exit survival requires host persistence. Every accepted mutation is saved
before the tool replies. TTL and heartbeat values belong in `limits.rs`.

Live work derives informational soft locks on its staged targets. Heartbeats stop
when execution detaches. Expired records remain inspectable, unlocked and available
for explicit adoption or discard. Adoption changes the owner epoch atomically and
records both identities. Active foreign work cannot be discarded. Resume requires
the current owner's receipt. Discovery never refreshes expiry.

Persisted Open Work: Persisted Open Work keeps staged graph changes under a stable work ID and restores them only under their fenced owner.
