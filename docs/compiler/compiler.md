# Compiler

A project opens all [document sets](./document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

The compiler maintains a persistent [semantic graph](./model.md) that mirrors the
project's documentation. Compiling means reconciling: bring the graph in line with the
documents, surface ambiguity and contradictions as [diagnostics](./model/diagnostic.md),
draw every [view](./model/view.md) as a [diagram](./diagrams.md), and leave everything
queryable for downstream consumers.

The graph is the build artifact. It is edited in place, never regenerated. Entities,
requirements, views, and diagnostics keep their identity across builds, so everything
downstream (generated code, tests, tickets, triage, pictures) stays bound. See
[identity](./concepts/identity.md). Nothing enters the graph without
[provenance](./model.md#provenance).

Compilation is a goal board. The harness derives goals from the documents and the graph,
and one agent resolves them in sessions, one goal batch at a time. A build is converged
when the graph reflects the documents and no mandatory goal failed. Judgment and
restructuring left open are its [backlog](./compilation.md#convergence). The build
reports diagnostics alongside the
verdict. A rebuild with no changes derives zero goals and makes zero LLM calls.

## Division of labor

The design splits work strictly between deterministic code and the model.

The harness owns everything that must never be wrong:

- [parsing](./parsing.md) and [alignment](./alignment.md) (section diffing and anchor
  relocation),
- identity: ids minted once, natural keys, redirects on merge, and the
  [graph store](./graph.md) with its [validation gates](./graph.md#validation-gates),
- dirtiness: the [dirty set](./reconciler.md#dirty-set) and the
  [change records](./graph.md#change-records) every derivation computes from the
  documents, the graph, its decisions, and its sources,
- [goal derivation](./reconciler.md#goal-derivation),
  [readiness](./reconciler.md#readiness), and [batching](./reconciler.md#batching):
  what work exists, in what order, in which session,
- [derived data](./graph.md#derived-data): relationships, state machines,
- the [loaded set](./context.md#the-loaded-set): what the model sees, under a budget,
- [budgets](./sessions.md#budgets) and causality (the [journal](./graph.md#journal),
  the cause on every goal),
- [rendering](./diagrams.md#rendering) and
  [garbage collection](./graph.md#garbage-collection).

The model owns everything that requires judgment:

- extraction: statements, entities, edges, transitions, and attributes from a section,
- same-vs-different: whether a concept already exists in the graph (search before
  create), and merging when it does,
- severity of a finding, and the wording of definitions and statements,
- abstraction: splitting an entity into a parent and children, splitting a view into
  sub-views,
- view curation: what a flow view or a structural view includes,
- justifications: why a goal is done or why it cannot be, and marking sections covered
  or non-normative.

## Components

Eight components make the compiler. Five are the compiler proper. The trace works beside
a build and needs none. The control plane and the ACP bridge are shared with every
frontend.

### The store

The [graph store](./graph.md) is the persistent home of the graph: one YAML file per
node under `graph/<kind>/`, the decisions under `graph/decisions/`, section trees and
coverage under `sources/`, `store.yaml`, and the local journal. It commits
[changesets](./graph.md#changesets) atomically behind the validation gates, recomputes
[derived data](./graph.md#derived-data) on every commit, journals every generation, and
runs the deterministic sweep half of [garbage collection](./graph.md#garbage-collection).
It stores no work: goal derivation computes it
([what needs building](./graph.md#what-needs-building)). The store carries a
[version](./graph.md#store-version) in `store.yaml`. An out directory of another
version is upgraded in place when it is the one previous version, refused read-only
when it is newer than the binary, and otherwise archived under `.jazyk/local/archive/`
with the build starting from the empty graph. See
[store version](./graph.md#store-version).

### The goal board

The board is the set of goals derived from disk: the documents, the graph, its
decisions and sources, and the ledger. It is never stored. Any process computes the same board, an
interrupted build resumes anywhere, and a no-op rebuild derives an empty board. A goal
carries its kind, its class (`compile` or `gc`), whether it is mandatory, its target, the
change that is its evidence and its identity, the cause that opened it, its state, and
hints. Compile goals bring the graph in line with the documents
([`reconcile-section`](./goals/reconcile-section.md),
[`review-entity`](./goals/review-entity.md), [`retrace`](./goals/retrace.md), and the
rest). GC goals restructure it ([`split-view`](./goals/split-view.md),
[`abstract-entity`](./goals/abstract-entity.md),
[`dedupe-candidates`](./goals/dedupe-candidates.md), and the rest). See
[goal derivation](./reconciler.md#goal-derivation) and
[compile and garbage collection](./compilation.md#compile-and-garbage-collection).

### The scheduler

The scheduler picks the next batch: the earliest ready [tier](./reconciler.md#readiness),
the newest evidence first, open goals grouped by [locality](./reconciler.md#batching) (one document, one entity
neighborhood, one view), filled until the context budget says stop. A GC goal is ready
when the open or parked compile work that blocks its cone under
[GC gating](./reconciler.md#gc-gating) has settled. A build reads, judges, tidies, and draws in
[steps](./reconciler.md#scheduling). The sessions of a step run concurrently,
synchronized only by their commits ([concurrent work](./control-plane.md#concurrent-work)). Hard thresholds
[escalate](./reconciler.md#escalation) optional goals to mandatory. A goal that four
sessions left open [parks](./reconciler.md#parked-and-failed). An exhausted budget
[stops the build](./reconciler.md#a-build-that-stops-early); the next build derives the
same work.
[Flip detection](./reconciler.md#flip-detection) parks oscillation for a human.

### The serving

The serving exposes the same [tool registry](./tools.md) to every session. Hosted and
browser sessions call it in process. Native [ACP worker sessions](../frontends/acp.md#worker-sessions)
receive an injected MCP serving. Jazyk defaults to stdio for its built-in ACP agent,
which does not advertise HTTP capability. Standalone agents can connect to `jazyk mcp`
over stdio. The serving
maintains the [loaded set](./context.md#the-loaded-set) and renders its status into
every round, stages mutations and validates them as staged
([staged mutations](./sessions.md#staged-mutations)), previews the goals a mutation will
open ([bubbling](./reconciler.md#bubbling)), holds the
[repeated-call guard](./sessions.md#repeated-calls), and runs the batch gates at `done`
([commit](./sessions.md#commit)). The [goal tools](./tools.md#goal-tools) are how a
session resolves or fails a goal; the serving checks each claim against the kind's gate.
[Read tools](./tools.md#read-tools) are the public query surface (`jazyk mcp graph`).
[Write tools](./tools.md#write-tools) mutate the graph and are used by sessions, or by an
external agent given `--write`.

### The renderer

The [renderer](./diagrams.md) evaluates every view on each commit and regenerates
changed output. One [emitter](./diagrams.md#the-emitters) per view kind computes
PlantUML from the store snapshot and the view. Outputs are
`<out>/derived/diagrams/<kind>/<slug>.puml` and `.svg`, with `.png` on request.
Diagrams project graph facts. The default renderer uses `plantuml-little` and
`resvg` in process. On native targets, `JAZYK_PLANTUML` selects the official native
PlantUML binary. See [the renderer](./diagrams.md#the-renderer).

### The trace

The [trace](./trace.md) links intent to code: a section or a sentence to the files and
tests that implement it, and a component to the source paths it owns. An agent records it
through `sync` while it works. Its state is computed from the documents, the links, and
the files on disk, with no session and no model. What does not line up is a
[follow-up](./follow-ups.md), next to what an edit broke in the graph.

### The control plane

The [control plane](./control-plane.md) decides what starts by itself, what waits for an
approval, and who is acting. Anybody may compile at any time. Generation waits for a release in
`manual` mode ([modes and releases](./control-plane.md#modes-and-releases)). Modes, releases, and the
worker registry are files in the out directory, so every frontend reads the same
policy. Builds, sessions, and agents can open the same work concurrently.
Commits serialize publication. Later commits replay against the current graph,
preserve disjoint fields, and report overwrites
([workers and open work](./control-plane.md#workers-and-open-work)).

### The ACP bridge

Native unscoped builds run worker sessions over the
[ACP bridge](../frontends/acp.md#worker-sessions). Jazyk is the ACP client of the
configured external agent or [embedded agent](../frontends/acp.md#the-embedded-agent).
Browser and scoped-workspace builds use the [embedded runtime](./agent-runtime.md)
in process. The executor is chosen per goal kind or per goal class through
[`[executors]`](./project-settings.md#executors), so extraction can run on a cheap model
while GC judgment runs on the strongest one available. An external agent can also drive
compilation itself by claiming goal batches over
[MCP](../frontends/mcp.md#compilation-over-mcp), with the same semantics as
`jazyk compile`.

## Build lifecycle

One build, from `jazyk compile` to the verdict:

open the store → parse → align → dirty set → derive the board → sessions and commits,
re-deriving after each → checks → verdict

- Open the store and register the build. Upgrade the immediately preceding store version
  in place. Open newer versions read-only. Archive older versions and start with an empty
  graph. The first build reconciles against an empty graph.
- Parse every document into its section tree ([parsing](./parsing.md)), align the trees
  across all documents ([alignment](./alignment.md)), and compute the
  [dirty set](./reconciler.md#dirty-set). A human save that dirtied sections journals an
  `edit` entry. Text that moved to the only section that can have it moves its anchors
  mechanically and journals an `align` entry. Other moves with candidates become
  proposals for [`place-anchors`](./goals/place-anchors.md). An anchor with no candidate
  follows the stale-source rules.
- Derive the board. `jazyk compile` prints the summary first:
  `compile: N goals (k kind, ...), b blocked`. An empty board skips straight to the
  checks.
- Loop while a goal is ready: the scheduler takes a batch, the harness assembles the
  [prompt](./sessions.md#the-prompt) (agent contract, skills, project block, goals block,
  loaded set), the session runs over ACP, and `done` runs the batch gates. The changeset
  commits: mutations applied, derived data recomputed, diagrams rendered, journal entry
  written with its resolved and opened goals, the resolved goals' decisions written. The
  board re-derives. Goals a commit opened join the running session when they fit its locality
  and budget, or wait for a later one.
- When everything is read and judged, the ready GC goals run in a burst
  (`gc burst: <kind> <target> (<count> > <limit>)`). A GC commit can reopen compile
  goals; the loop runs compile for that cone and comes back, bounded by flip detection
  and budgets.
- When no goal is ready, the deterministic [checks](./compilation.md#checks) run,
  [docsgen](../consumers/docsgen.md) renders, and the
  [verdict](./compilation.md#convergence) closes the build: `converged` with its
  `backlog`, `blocked` and `optional` counts, or `incomplete` with open, failed, blocked,
  and optional counts. A build that exhausts its budget leaves the remaining goals open;
  the next build derives the same work.

[Compilation](./compilation.md#a-build) states the sequence in full, with the
[edit paths](./compilation.md#edit-paths) that feed it and the
[incremental](./compilation.md#incremental-builds) behavior that makes a no-op rebuild
free.

## Outputs

Everything lives in the set's out directory (`.jazyk/<set-id>/`), except logs. Every
file is listed in [the .jazyk folder](./jazyk-folder.md).

- Committed, at the top of the set directory:
  - `graph/`: the semantic graph, the primary output, one file per node
    ([node files](./graph.md#node-files)): `entities/`, `requirements/`, `criteria/`,
    `views/`, `diagnostics/`, `redirects/`, and `decisions/`, the judgments made on
    purpose so no later build asks again.
  - `sources/`: section trees and coverage per document, as the graph last reflected
    them.
  - `store.yaml`: the store `version`.
  - `gen/`: generation and verification metadata: the
    [ledger](../consumers/gen.md#the-ledger), the criteria files for llm tests, and the
    [trace](./trace.md#links): links and component mappings. The
    deliverable itself lives outside the out directory
    ([generation settings](./project-settings.md#generation)).
- `local/`: this checkout's machine state. `build.yaml` (the generation, the verdict
  with its counts, costs per goal kind and class, the document content hashes),
  `journal/` (one entry per generation, the audit trail of every change and the ground
  truth behind `jazyk ripple`), `control.yaml`, `workers/`, `leases/` (the control
  plane), and the locks.
- `derived/`: rebuilt from the committed files. The derived graph kinds
  (`graph/relationships/`, `graph/state-machines/`),
  `diagrams/` (one `.puml` and one `.svg` per view under `<kind>/<slug>`, `.png`
  beside them on request, see [output layout](./diagrams.md#output-layout)), and
  `docsgen/` (one requirements document per entity, see
  [documentation generation](../consumers/docsgen.md#the-requirements-document)).
- Logs, outside the project ([logs](./jazyk-folder.md#logs)): session transcripts, the
  ACP session store, `report_feedback` entries, replay snapshots.

A repository commits the top level of the set directory, the current state of the graph
and nothing about how it got there, and ignores `local/` and `derived/`
([committed and local state](./graph.md#committed-and-local-state)). Work to do is
computed by every derivation, never stored ([what needs building](./graph.md#what-needs-building)).

`jazyk check` exits non-zero when open diagnostics of severity `error` exist. See
[CLI](../frontends/cli.md#jazyk-check).
