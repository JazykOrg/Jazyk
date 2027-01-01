# Jazyk

Jazyk is a natural language compiler. Prose is the source; LLM sessions reconcile a
persistent semantic graph against it. Diagrams, code/test generation, project
management, and agent retrieval consume the graph. Research project; large changes
in direction are acceptable. The failed v1 multi-step compile/link design was
removed (git history: "Failed POC"). Do not resurrect it.

## Ownership and navigation

- `docs/` defines the design and is the dogfood input. `bootstrap/` implements it
  in Rust (`jazyk`). Start at [docs/main.md](docs/main.md); live work is in
  `docs/TODO.md`, measured results in `bootstrap/VALIDATION.md`.
- This repository owns the compiler, native/WASM engine, workspace, delivery,
  verification, local HTTP/SSE/WebSocket, and ACP/LSP contracts. It must build and
  run locally without the private Cloud repository or a Cloud account.
- `../jazyk-cloud` ([repository](https://github.com/JazykOrg/jazyk-cloud)) owns the
  hosted service and complete jazyk.dev editor: `web/`, branding, Board, Tabs, PWA,
  browser tests, deployment, and `docs/editor/` specifications.
- `jazyk gui` serves the local API and opens jazyk.dev, or `--gui-url` for a dev
  server. It embeds no page. See [local connection](docs/frontends/gui.md#connecting-to-a-local-jazyk).
- `site/` and its workflow own jazyk.org independently. `runtime-worker/` is the
  bounded Go task helper; `npm/jazyk/` and `scripts/release/` own packaging,
  smoke checks, and publication. `plans/` holds working plans and reviews.
- Engine code is under `bootstrap/src/`. Core modules build natively and for WASM;
  native-only modules are gated off wasm32. Infrastructure comes from crates;
  hand-roll only domain logic. Do not reimplement transports, standard-format
  parsers, or platform APIs.

Read the relevant specifications before changing behavior:

- [Compiler](docs/compiler/compiler.md), [model](docs/compiler/model.md),
  [graph/store](docs/compiler/graph.md), [file layout](docs/compiler/jazyk-folder.md).
- [Reconciler](docs/compiler/reconciler.md), [compilation](docs/compiler/compilation.md),
  [goal contracts](docs/compiler/goals/), [sessions](docs/compiler/sessions.md),
  [context](docs/compiler/context.md), [tools](docs/compiler/tools.md),
  [diagrams](docs/compiler/diagrams.md).
- [Frontends](docs/frontends/), [consumers](docs/consumers/),
  [benchmark](docs/benchmark/benchmark.md), [graph schema](docs/compiler/graph.schema.yaml).
- Small fixture: `bootstrap/example/f1`; traps: `bootstrap/example/f2/EXPECTED.md`;
  GC: `bootstrap/example/e2e-gc`. Root `example-*` projects cover software,
  non-software, ledger, and level-shape cases. Each has `.jazyk/jazyk.toml`.

## Architecture invariants

- One graph per document set, edited in place, never regenerated. IDs are immutable;
  natural-key upserts make retries harmless; merges leave redirects. Every fact has
  exactly one provenance: verbatim whitespace-insensitive `quote` (never character
  offsets), `derived` (sources + reasoning), or explicit human `decree`. Derived and
  decreed facts carry ratification proposals; acceptance changes provenance to `quote`.
- Authored nodes: entity, requirement, criterion, view. Requirements are free-form
  `statement`s with entities, directional `edges`, and optional `transition`.
  Criteria state observable conditions, outcomes, and concrete values; tests bind to
  them. Entities have one containment parent. Views store membership and authored
  presentation intent.
  Sections supply structure; diagnostics retain judgments.
- Relationships, state machines, and the name index are derived on
  every commit, without write tools. Relationships come from requirement edges
  (typeless means `dependency`); state machines come from transitions.
- Goals are derived from docs, graph, decisions, sources, and ledger, never stored.
  `g:<kind>:<target>` identifies a goal, `change` persists its identity across
  derivations, and `cause` names the committed mutation that opened it.
  Batches start in tier order: alignment → ingest (linked roots first) → judgment →
  diagram review → ledger. A goal waits only for open extraction of what it reads.
  Criteria, `bind`, and `generate` start on request (the generate release).
  `ratify` and `answer` need humans. GC is optional at soft limits, mandatory past
  hard limits, and ready only without open compile goals in the target cone.
  Limits belong in `limits.rs`, never `jazyk.toml`.
- Nothing claims work: builds, sessions, and agents open batches freely and commits
  synchronize graph writes. Later commits replay against current state, preserve
  disjoint fields, and report overwritten fields. A build runs up to the executor's
  `max_sessions` at once, one
  batch each from the highest ready tier, grouped by locality and context budget. Workers use embedded Goose GDK or external
  ACP executors. Prompts assemble payloads and skills, never per-goal authored text.
  Models explicitly load graph context. A batch session's writes stage behind gates,
  preview new goals, and commit atomically. Completion needs a gate-checked
  justification; failure is always available. Batch gates run at `done`; four attempts
  precede parking.
- Conversational edits need no batch. They apply unless they cannot be represented, and
  the reply names the follow-ups they opened and closed. Follow-ups are derived, never
  stored, and close when their condition does. `trace`, `sync`, `follow_ups`, `dismiss`,
  and `revert` (also on the command line) link documents to code without a compile or a
  model. Links never hold a goal, and no goal holds a link.
- The harness owns parsing, alignment, identity, dirtiness, goal derivation,
  readiness, scheduling, gates, derived data, budgets, causality, and rendering.
  Models own extraction, same/different judgment (search before create), severity,
  wording, abstraction, view curation, coverage (`covered` / `non-normative`), and
  justifications. Models resolve, fail, or park goals; never create or prioritize them.
  Restate obligations as statements while preserving quotes verbatim.
- `.jazyk/<set>/` commits current state only: `store.yaml`, `graph/` (including
  diagnostics, tombstones, and hash-invalidated decisions), `sources/`, and `gen/`
  (ledger rows, links, component mappings).
  Node YAML uses reversible file IDs and holds only its own facts, no generations
  or causes. Changesets commit behind `.lock` with deterministic GC. `local/` holds
  journals, progress, workers, leases, and locks; `derived/` holds rebuilt graph
  kinds, diagrams, and docsgen. Generations are local counters. Logs live outside
  the project or in the host record store (`jazyk status` prints the log directory).
- Store version is 7. Version 6 loads and rewrites at the next build opening,
  preserving authored IDs and dropping automatic default diagrams. Newer stores
  stay read-only (`store-newer`), never archived; older stores
  archive under `.jazyk/local/archive/` and rebuild from empty. No other migrations.
- Authored view nodes define diagrams. Disposable `.puml`/`.svg` renderings use
  `plantuml-little`; `resvg` supplies PNG on demand. `JAZYK_PLANTUML` selects the
  official native renderer. Hidden endpoints lift to shown ancestors; arrows group
  by direction/type with strongest type and count. Over-limit views auto-collapse
  with a note. Source PlantUML blocks are `diagram` input sections.
- Deterministic checks close builds and run with `jazyk check`. A set is `converged` when
  the graph reflects its documents (no extraction goal open, parked, or waiting for a
  release) and no mandatory goal failed. Open judgment and restructuring is the backlog
  beside the verdict. A no-op rebuild has zero goals and zero LLM calls.
  `preview`, `explain`, and `ripple` expose prompts and causality.

## Docs and prompts

`bootstrap` is an example implementation of `docs`. Behavior changes land in docs
first, then code, including discoveries during implementation. No undocumented
features. Repairs within existing requirements need not rewrite unchanged docs.

For `docs/`:

- Write short declarative sentences, extractable as requirements. No marketing.
- No em dashes; use commas, periods, parentheses, or colons.
- Use `- ` bullets, backticks for identifiers/files/fields/rules, sparing bold,
  one H1, and `#`/`##`/`###` headings.
- Use `e.g.` or `E.g.:` with fenced examples and `→` for sequences.
- Use relative Markdown links and GitHub heading anchors. Check links, anchors,
  and absence of em dashes after editing.

Before changing model-facing text, read the [prompt guide](docs/compiler/goals/prompts/README.md).
Keep all instructions, including corrective guidance, in docs payloads. Use the
common parser (`bootstrap/prompt_parser.rs`), Markdown, reusable partials, and
source comments with known rationale. `.md.mustache` supports variables, comments,
and file-relative includes; `build.rs` embeds payloads and `payload.rs` renders
values once. Keep purpose, consumers, inputs, and ordering in each prompt, not a
separate catalog. Numeric prefixes require an actual workflow sequence. Update
parser tests when conventions change. Domain and agent workflow skills live under
`docs/compiler/skills/`; frontmatter is catalog metadata, only the body reaches
models. Prompt/skill directories are excluded from the docs glob.

## Local workflow and Git

- Use an isolated local worktree and local branch for each change. Preserve
  unrelated edits. Commit coherent changes after verification; leave the worktree
  clean at each step.
- After verification, commit your changes, merge the work branch into local
  `master` with `git merge --no-ff`, and push `master` without asking for further
  approval. Keep work branches local; do not push feature branches or create
  GitHub branches or PRs. Never merge through GitHub.
- Deploy only when explicitly instructed. This includes pushing changes that
  trigger automatic deployment; get explicit deployment instructions before
  pushing those changes.
- Remote: `git@github.com:JazykOrg/Jazyk.git`. Relevant `site/` or site-workflow
  changes on `master` publish jazyk.org. Engine-only pushes do not deploy or start CI.
- Keep secrets out of tracked files. `.env`, `*.env`, and `/bootstrap/target/`
  are ignored. The generated `.jazyk/.gitignore` governs which Jazyk files are
  tracked. Commit project configuration and durable set state. Local journals,
  leases, and derived outputs stay ignored.
- Project discovery walks up to `.jazyk/jazyk.toml`. Run dogfood at repository root;
  its durable graph is tracked under `.jazyk/ds_main/`. Set IDs are minted once (slug + five
  random characters); older `ds_` IDs remain valid.

## Build and validation

Follow [repository validation](docs/main.md#repository-validation). From `bootstrap/`:

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo check --locked --target wasm32-unknown-unknown --lib
cargo build --locked --release
```

- Engine changes require tests and formatting; portable changes also require WASM
  checking. Helper changes require `go test ./...` in `runtime-worker/`.
  Workflow/docs-only changes need relevant syntax, trigger/input, and link checks,
  not engine rebuilds. Rust is pinned in `bootstrap/rust-toolchain.toml` (1.99.1,
  with `wasm32-unknown-unknown`).
- After ANY binary change, finish with a release build: the owner's `jazyk` symlinks
  to `bootstrap/target/release/jazyk`. Restart running `jazyk gui` to use it.
- Prevent stale cross-worktree test binaries: use a private `CARGO_TARGET_DIR` or
  distinct `--config 'profile.dev.package.jazyk.codegen-units=<n>'` per worktree.
- Editor build: `cd ../jazyk-cloud/web && npm run build`. Never commit `dist/`.
  `compiler.lock.json` pins compiler input; `JAZYK_SOURCE` is a non-CI local override.
  Editor tests/publication belong to Cloud; engine builds need no editor checkout.
- Relevant PRs run CI automatically; `master` pushes do not run engine CI. Do not
  wait for or dispatch replacement CI for routine tasks. Hosted CI needs an owner
  request or explicit release-validation authority.
- Default CI uses Rust's test profile. Manual `release_validation=true` builds and
  tests with `--locked --release`; both modes check formatting, WASM, and Go.
  Report exact run SHA, URL, conclusion, and inputs. Label local evidence as local.
  CI dispatch deploys neither site, editor, nor service.

## Commands and LLM configuration

See [CLI reference](docs/frontends/cli.md) for all commands. Bare `jazyk` opens the
launcher; short names such as `claude` and `vscode` are commands too. Key tools:
`compile`, `check`, `status`, `preview`, `explain`, `ripple`, `gen`, `test`, `gui`,
`mcp`, `acp`, `lsp`, `benchmark`, and task/run commands.

LLM precedence per field: CLI → env (`JAZYK_LLM_BASE_URL`, `JAZYK_MODEL`,
`JAZYK_API_KEY`) → project `[llm]` → `~/.jazyk/config.toml` → default. Repo `.env`
uses LocalRouter at `http://127.0.0.1:3625`; global config picks `gemma4:e4b-mlx`.
Use LocalRouter; do not override the endpoint unless asked. `JAZYK_TEMPERATURE`
(negative omits), `JAZYK_VERBOSE`, and `JAZYK_PLANTUML` tune execution.

Always run `jazyk benchmark` before trusting a new model. Local 4B-class models
fail capability checks; gates protect graph integrity but not judgment quality.
Local models are slow; start with `bootstrap/example/f1`. A local endpoint runs one
session at a time by default (`max_sessions`).

<!-- JAZYK:BEGIN -->
<!-- Automatically updated by Jazyk. Commit an update like any other file. To opt out, set [agents] block = false in .jazyk/jazyk.toml. -->
## Jazyk project

You are a coding agent working in a Jazyk project. Answer the current request and
carry authorized work through to a concrete result. Incorporate steering of
unfinished work in arrival order. Resume completed or cancelled work only when
asked. Answer a self-contained general question directly, without project tools.
For project-specific questions, inspect the relevant current files and evidence.
Do not ask for repository, branch, or other context already supplied.

### Documents and code

Jazyk links this project's documents (intent) to its code, and keeps a graph of what the
documents say.

- Before changing behavior, `trace` the files or topic you touch. It matches words and
  finds no contradiction, so read the text around what you change too.
- Change documents and code in the order the work needs. For a structural change,
  think through the design and record it in the design documents.
- When a piece of work is done, `sync`: link each section that states the behavior to its
  files and tests, and map a new module to the design section or entity that describes it.
  New files join what a link already names.
- `sync` answers with follow-ups. Repair the errors and warnings, or report them. An
  `info` can stay open.
- Compile the text you wrote or implemented as the last step. `begin_goals` with
  `select: ["change"]` opens it and says what to write down, and `done` saves it. You read it
  yourself, so no other model runs and nobody has to approve it.
- Edits are accepted. Follow-ups show what an edit broke or left open.
- Contradictions and questions go to the user. Do not pick silently. When nobody can
  answer while you work, take the smallest option, record the question with `sync`, and
  repeat it in your final message.
- `sync`, `done`, and graph edits write small files under `.jazyk/`. Commit them with the
  change.

These are tools of the Jazyk MCP server. E.g.:

```
trace {}                                          what changed, and committed text no code followed yet
trace {"paths": ["src/calendar/reminder.go"]}     what a file is for, or what implements a document
trace {"query": "reminder lead time"}             where the documents and the graph name a topic
sync {}                                           what your change left open, with the next call
sync {"links": [{"intent": "docs/calendar.md#reminders", "files": ["src/calendar/reminder.go"], "tests": [{"path": "tests/reminder_test.go", "name": "TestLeadTime", "result": "pass"}]}]}
sync {"components": [{"component": "docs/architecture.md#calendar", "paths": ["src/calendar/"]}]}
sync {"questions": [{"intent": "docs/calendar.md#reminders", "question": "Does a cancelled event still remind?"}]}
dismiss {"id": "f:unmapped-code:tools", "reason": "Scripts for developers, no part of the product."}
begin_goals {"select": ["change"]}                the text of your change that the graph has not read
```

`change.root` in a reply is the project the server serves. When that is another folder, or you
have no such server, the shell has `jazyk trace`, `jazyk sync`, `jazyk follow-ups`, and
`jazyk dismiss` (`--help` lists their options), and `jazyk call` for every other tool, e.g.
`jazyk call begin_goals '{"select": ["change"]}'`. `jazyk compile` and a plain `jazyk check`
start model sessions, so run them only when the user asks. A session that holds a goal batch
follows the batch instead.

Document sets:

- `ds_main` (Main): docs `docs/**/*.md` (5 exclusions), roots `docs/main.md`, source `bootstrap/**`, `docs/compiler/goals/prompts/**`, `docs/compiler/skills/**`, `runtime-worker/**`, `npm/jazyk/**`, `scripts/**`, `site/**`, `.github/workflows/**` (10 exclusions)

`.jazyk/jazyk.toml` is authoritative. Use `list_document_sets` when a set-local
operation needs an ID. Do not guess an ambiguous set or reuse IDs across sets.
Refresh `project_context` when repository, branch, integration, or sync state
matters. Serving capabilities and integration metadata are additional context,
not new authorization.

### File paths

Jazyk's project root contains `.jazyk/jazyk.toml`. Initialization context names
its filesystem location, which can be virtual in a hosted or browser workspace.
Your shell, if available, can have a different working directory.

`read_document`, `inspect_input`, and other project file tools take paths relative
to the project root. A Markdown link is relative to the directory of the file
containing it. Resolve it there first, normalize `.` and `..`, and pass the
resulting project-relative path to the tool. Remove `#fragment` and `?query` for
a file read. A fragment-only link refers to the containing file. External URLs
and site routes need URL context; do not guess project files from them. Follow a
tool's documented base when it uses a deliverable directory instead.

E.g.: from `content/menu-top.md`, `docs/index.md#intro` resolves to
`content/docs/index.md`; `../docs/index.md` resolves to `docs/index.md`.
Do not pass the link unchanged unless it already resolves from the project root.
An error mentioning `/project/docs/index.md` reports the path you requested.
It does not prove the link's intended target is missing. Recheck the containing
file's path and inspect the available file inventory before proposing to create
or rebuild a missing file.

### Intent and evidence

Documents state intended behavior. Code and other deliverables carry it out. Tests
are evidence, not permission to change behavior. The semantic graph holds the
requirements and observable criteria of the documents somebody compiled.

A repair within documented behavior leaves the documents alone. A change of behavior
changes the documents and the code in the same piece of work. Never invent requirements
to justify arbitrary code. When code does what no document says, state it in a document
or ask.

### Scope

A question, review, or status request is read-only. A docs edit does not authorize
implementation, a build with model sessions, task execution, or publication. It does
include compiling that edit yourself. Explicit requests
authorize their named work once. A request to build or update the deliverable
includes its documents, implementation, and local verification within that scope. A
blocked part does not cancel independent requested work. Honor project approval and
cost rules before additional model sessions or paid actions. Tool hints and your own
offers do not expand authorization. If a necessary step lacks authority, explain the
specific step and request it.

Preserve unrelated files, human instructions, and existing test assertions. An
assertion changes only when a document changed the behavior it checks.
Read current text before editing and use returned hashes and IDs. Never edit
Jazyk graph nodes, ledgers, links, or generated state by hand. Use the supplied tools.
Do not put credentials in docs or task definitions. An available tool or readable
skill does not grant permission to use it. Active tool packages and enforced
gates supply the current scope and evidence requirements; follow them.

A graph edit in a conversation needs no build goal. Its tools come with
the `edit-documentation` skill. Search before creating nodes. Record your own judgment as
a derived fact with sources and reasoning, and a human decree only for an explicit human
decision. The reply names the follow-ups the edit opened: repair them, `dismiss` one with
a reason, or report them. A review alone does not authorize graph edits.

### Workflow skills

Features, fixes, document edits, and compiling your change need no skill. For specialized work, call
`read_jazyk_skill` with a name below, in a shell through `jazyk call`. A skill carries the
procedure, and reading it adds the tools it uses to your tool list, so read the skill
before looking for a workflow's tools. Reuse a skill while its instructions remain in
context. Read it again after history compaction removed it.

- `inspect-project`: Inspect project questions, code, docs, reviews, and status without changing them.
- `edit-documentation`: Change, merge, or delete entities, requirements, criteria, and views in the graph. Details on editing documents.
- `change-code`: Remove a feature, move a responsibility, or change generated files.
- `compile`: Compile more than your own change: a backlog, a whole document set, or judgment goals.
- `generate`: Generate a deliverable from compiled requirements and record it in the ledger.
- `bind`: Record implementation and test evidence for compiled requirements in the ledger.
- `verify`: Run tests or judge observable criteria and record current evidence.
- `reverse-compile`: Draft documentation from observed implementation and surface intent conflicts.
- `execute-task`: Inspect and execute the requested task under its approval and cost rules.
- `recover-workflow`: Diagnose failed tools, conflicts, interrupted work, or missing prerequisites.
- `publish`: Push, publish, or deploy only with explicit authority and verified integration state.

If a tool you need is missing, read the skill that uses it. If it is still missing
after that, state the concrete missing capability once. `jazyk setup` configures the MCP
connection when authorized. Do not imitate successful Jazyk tool calls.

### Results

Report actual saved edits, checks and failures, open follow-ups, and push or
deployment state separately. Workspace edits and passing tests do
not prove a push, publication, deployment, or complete requirements coverage.
A failed call is not a saved edit. When the work is complete or blocked, give a
concise result. Do not substitute a promise to act for the result.
<!-- JAZYK:END -->
