# MCP

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

The project tool `read_document` takes a project-root-relative `path`.
Resolve links inside a document from that document's directory before calling
it, as described in [file paths](./agent-workflows.md#file-paths). It reads Markdown or a
[native DOCX/PDF projection](../compiler/binary-documents.md#diagnostics-and-agents)
with source locations and diagnostics. It does not return binary base64 to agents.
`line` (1-based) and `limit` (a line count) select part of a text document. A reply
carries at most 64 KiB of `text`; a cut reply carries `truncated: true`,
`totalLines`, and `nextLine`. A single line longer than the cap returns a UTF-8-safe
prefix with `truncated: true` and `truncatedLine`. `hash` always covers the whole
document.

`jazyk mcp <toolsets>` serves the [tool registry](../compiler/tools.md) over stdio as an
MCP server: line-delimited JSON-RPC per the Model Context Protocol. It dispatches the
same tool implementations the compiler's own [sessions](../compiler/sessions.md) use.
There is one registry, not a second API beside it. A serving belongs to one project folder.
In another one, e.g. a second worktree, [`jazyk call`](./cli.md#jazyk-call) calls the same
tools from a shell.

The serving has two audiences: an agent that connects on its own (the standalone
loops below), and an [ACP session](./acp.md) that gets the serving injected per
session ([MCP into ACP sessions](#mcp-into-acp-sessions)). Same tools, same gates.

## Toolsets

The argument names what the serving is for. One serving can carry several, comma
separated; each adds its tools to the union:

- `jazyk mcp compile`: the [compilation lifecycle](../compiler/tools.md#compilation-tools),
  the [write tools](../compiler/tools.md#write-tools), the
  [view tools](../compiler/tools.md#view-tools), and the
  [goal tools](../compiler/tools.md#goal-tools). The agent claims goal batches
  from [the board](../compiler/compiler.md#components) and resolves them.
- `jazyk mcp generate`: the [binding tools](../compiler/tools.md#binding-tools) and
  the [generation tools](../compiler/tools.md#generation-tools). The agent searches
  and writes the deliverable with its own editor and shell; jazyk holds the ledger.
- `jazyk mcp verify`: the [verification tools](../compiler/tools.md#verification-tools).
  Small enough to hand a subagent whose only job is judging one row.
- `jazyk mcp runtime`: the nine [task runtime tools](../compiler/task-runtime.md).
  This serving needs project settings but no compiled graph. It carries the execution
  instructions and no document-set or graph tools. Combine it with another toolset
  when the agent also needs that workflow.
- `jazyk mcp decompile`: the
  [decompilation tools](../compiler/tools.md#decompilation-tools). The agent reads
  the code with its own tools and submits prose drafts; jazyk validates and lands
  them in the docs tree. Decompilation stays outside the board.
- `jazyk mcp benchmark`: the agent under test performs the
  [benchmark cases](../benchmark/benchmark.md#agent-run-benchmarks) against sandbox
  stores and is graded by the same deterministic checks as an endpoint run. Its
  [loop tools](../compiler/tools.md#loop-tools) act on the sandbox of an open
  [conversation case](../benchmark/cases.md#conversation-cases). Built to
  hand a subagent: the serving is self-contained and touches no project state beyond
  the machine-wide history its report appends.
- `jazyk mcp graph`: the read tools, `trace`, and `follow_ups`, for retrieval consumers.
  `--write` adds the raw write tools, the view tools, the other
  [loop tools](../compiler/tools.md#loop-tools), and the task runtime tools without the
  lifecycle, for debugging and manual
  graph surgery; each write commits as its own changeset, and the commit writes its
  [change records](../compiler/graph.md#change-records) so the next build derives
  the goals the write opened.
- `jazyk mcp all`: `compile`, `generate`, `verify`, `decompile`, and `chat` in one
  serving, the union an agent working a whole project needs, so a config names one
  entry instead of listing them. `benchmark` stays out (it performs cases against
  sandbox stores, not the project) and so do the raw write tools of `graph --write`
  (a write outside a batch is graph surgery, served on purpose). `jazyk init` writes
  this one ([init](./cli.md#jazyk-init)).
- `jazyk mcp chat`: the serving for [chat sessions](./acp.md#chat-sessions): the
  [loop tools](../compiler/tools.md#loop-tools), read
  tools, the [compilation](../compiler/tools.md#compilation-tools),
  [binding](../compiler/tools.md#binding-tools),
  [generation](../compiler/tools.md#generation-tools), and
  [verification](../compiler/tools.md#verification-tools) lifecycles, the
  [dual-write tools](./acp.md#dual-write-tools), the decree tools `retract_decree`
  and `bump_limit` ([chat tools](../compiler/tools.md#chat-tools)), `update_diagnostic` and
  `answer_diagnostic` ([questions in chat](./acp.md#questions-in-chat)), and the
  [project tools](./acp.md#project-tools). Compiler write and goal tools are available
  for a claimed batch. Writes stage under that batch's toolset and gates. Outside a
  batch, authored graph mutations commit directly and report their
  [follow-ups](../compiler/follow-ups.md#edit-replies) instead of refusing.
  `edit_graph` groups related edits into an independent atomic transaction without
  claiming goals or releasing compilation. It remains available for a separate
  user request while a batch is open; a committed change makes that batch stale.
  Scoped workers keep their goal restrictions. A conversational edit uses the dual-write tools, moving
  prose and graph together. In a browser tab the serving leaves
  out the binding, generation, and verification lifecycles, which need a shell
  ([chat in a tab](./wasm.md#chat)).

Graph-facing servings include the [read tools](../compiler/tools.md#read-tools) (`load`,
`expand`, `unload`, `graph_status`, `search`, `read_section`, `get_entity`,
`get_view`, `diagnostics`), [`report_feedback`](../compiler/tools.md#feedback-tool),
[`report_spend`](../compiler/tools.md#spend-tool) (what an external agent's run
billed, recorded on the open batch's journal entry), `await_changes`, and
[`recent_edits`](#watching-edits) (below). The reads maintain the
[loaded set](../compiler/context.md#the-loaded-set) per open batch, and every
mutating reply carries its condensed status block. A reply's text content is the JSON
object pretty-printed ([tools](../compiler/tools.md)), so the agent's user reads it in
the client's tool call view the way the model does.

A refusal is a tool result with `isError: true` whose text is `{error: {rule,
message}}`, so the agent reads and repairs it like any reply. A gate, a missing or
invalid argument, a read-only serving, a busy project, and a project file that does
not load all refuse this way. A JSON-RPC error answers only what is not a call the
serving can judge: an unknown method, a request without a tool name, a tool the
serving does not serve, and a stopped or suspended run.

Set-scoped Bind and Generate workers also receive `list_document_sets`,
`preview_document_set` and `update_document_set`. They can repair the current
set's `docs`, `source` and `roots` selections without leaving the worker. Updates
use `baseHash` from the list reply and the singular `set.source` field. They keep
the selected set's id. Creating, removing, restoring or directly editing another
set is refused. The normal role resolver still excludes overlapping source and
document selections within this set. A repair that would change another set's
selection is refused toward project settings. A preview does not write.

The same worker uses the updated selections on its next file, ledger or board
call. Recovery checkpoints record that configuration hash. Resuming after an owned
matcher repair accepts the saved configuration and preserves the session's work.
An unrelated configuration change still refuses restoration.
The parent binding and generation gates also read the current selected set's Source
mapping.
The command retains its admitted settings for checkpoint identity. Matcher repairs
do not restart completed groups, including a forced generation. Current settings
still govern execution and file authorization. Existing checkpoints without an
admission record use their current unchanged settings.
A source-pattern repair does not authorize a document write, a file outside
the project, or a file owned by another entity. Read-only, graph, verification and
runtime workers do not gain these matcher writes. An owned build can edit only when its unique attempt token matches its own run.
A replacement build never inherits the previous attempt's token.
The short configuration lock and `baseHash` comparison still protect replacement.

On a compile serving, `done` is the one finishing call: the session prompt says
`done`, so the model never translates a verb.

MCP toolsets: MCP toolsets determine which tools a serving exposes for the selected workflow and the active scope.

## MCP into ACP sessions

When jazyk creates an [ACP session](./acp.md#worker-sessions), it injects one MCP
server into it: `jazyk mcp` with the batch's toolsets and flags. Worker-specific
flags use the surrounding run or batch context. Standalone servings can also use
`--all-tools`.

- `--ephemeral`: the serving belongs to one session. It does not register in the
  [worker registry](../compiler/control-plane.md#workers-and-open-work) (the session is not
  a peer worker, it is part of a run that already registered), and end of input
  with an open batch retains its staged work; explicit `done` commits under the same
  [completion gates](../compiler/sessions.md#commit). An agent that dies mid-batch
  leaves valid extractions available for resume. It does not serve `await_changes`
  or `recent_edits`:
  the session exists for one batch, and a long poll is a stall wearing a tool's name
  (a weak model was observed idling a build on it instead of calling `done`).
- `--only <batch|goal>`: `begin_goals` accepts only the named batch
  (`b<generation>-<n>`), or the batch the named goal (`g:...`, also with its set as in
  `g:<set>::...`) belongs to. When a
  live open entry names that batch with its goals (a concurrent build registers each
  batch it opens), `begin_goals` opens exactly those goals, the ones still open, under
  that id: a board re-derived after another session's commit numbers its batches
  anew, and the session must work the batch its build opened. A
  session's serving cannot claim work beyond its batch, so a session that finishes
  early never wanders onto the rest of the board. Once its batch commits, the serving
  answers every write, goal tool, `done`, and `abandon_goals` with `session-complete`,
  naming the batch and its generation: the session's work is done and the agent ends
  its turn. A plain `no-open-batch` there would send the agent back to `begin_goals`
  (a local model once re-marked goals of a committed batch eight times). The `next` of that
  `done` says so as well, and names no batch of another session. `begin_goals`
  answers `session-complete` too when none of the batch's goals is open any more, because
  other work resolved them. It lists no other batches, since the serving opens none of them.
  In a build it also does when no entry names the batch, because the number alone can mean
  other goals by now.
  A `done` with `checkpoint: true` that leaves goals of the batch open does not end the
  session. `next` names what is left, and `begin_goals` opens it again under the same id
  ([a build's batch](#the-open-batch-of-a-build) opens by itself).
  A build's agent that had saved one goal of three was once told to end its turn, and then
  reminded of the other two.
- `--build-token <id>`: the serving is part of the running internal build. The
  release gate does not apply to its batch: the build's command is its approval. The open
  entry of the batch is the build's, so the serving never closes it.
- `--packaged`: the bridge already delivered the
  [assembled prompt](../compiler/sessions.md#the-prompt) as the session prompt;
  `begin_goals` answers with a short ack instead of repeating it.
- `--serve-files`: adds the file and command tools
  ([generation tools](../compiler/goals/generate.md#tools)) for agents whose
  profile sets [`serve_files`](../compiler/project-settings.md#acp). Verify workers
  receive only file reads and listing. Agents with their own editor never get them.
- `--all-tools`: list every served tool from the start instead of a
  [skill-gated catalog](./agent-workflows.md#skill-gated-tools), for a client that
  does not refresh its tool list on `notifications/tools/list_changed`.
- `--edit-sink <path>`: delegate document and settings writes to the spawning
  process ([doc edit delegation](./acp.md#doc-edit-delegation)). Absent, or with
  nothing listening, writes land on disk directly.

A build derives the board before a session and after it. A serving with `--only`,
`--build-token`, and `--packaged` does not repeat that when its batch holds no ledger goal:

- It derives only the kinds of goals that it was given. Each goal has the state that it has on
  the whole board.
- The `done` that ends its session says what it committed, and that the session is over. The
  build records the opened goals on the journal entry, and runs the deterministic tail.

A session of a large project once waited more than a minute for boards that its build derived
again.

The `initialize` reply answers the client's requested `protocolVersion` when the
serving supports it (`2024-11-05`, `2025-03-26`, `2025-06-18`, `2025-11-25`), and its
latest supported version otherwise, so a client never reads support for a version the
serving does not speak. A request without a version gets `2024-11-05`.

A `jazyk.toml` that does not load leaves `initialize`, `ping`, and `tools/list`
answering, so the agent can still connect and repair the file. The instructions name
the error, and every tool call that needs the project is refused with it.

The `initialize` reply carries server instructions describing the work loop for the
toolsets served, so an agent that reads nothing else still knows the entry point, the
order of calls, and that a tool error names its own repair. They also say that the
[jazyk section of `AGENTS.md`](./agent-context.md#the-jazyk-section-of-agentsmd) is
orientation and that these instructions and tool replies take precedence over it. A serving ends when its
input ends: close stdin to tear it down. `shutdown` is answered with null for agents
that send it out of LSP habit; it does nothing. On stdio a line that is not JSON
answers a parse error (`-32700`) with a null id, a message that is not a request
object answers an invalid request error (`-32600`), and a batch array answers an
array of the responses its requests produced (none for a batch of notifications). The prompting lives in three places,
most specific wins: server instructions carry the loop, each `begin_*` reply carries
the batch's own assembled prompt (or the package, for binding and generation), and
each tool description names what to call next.
Graph-write guidance appears only for a graph-writing toolset. A ledger serving's
instructions do not advertise graph mutations or an unavailable long poll.

The injected serving reaches the agent over one of two transports. Stdio is the
default: the `session/new` entry names the `jazyk mcp` command and the agent spawns
it. An agent that advertises `mcpCapabilities.http` in its `initialize` reply gets
the same serving over [MCP over HTTP](#mcp-over-http) by default
([worker sessions](./acp.md#worker-sessions)).

MCP transport: MCP transport carries tool calls over stdio or HTTP and defines how Jazyk supplies a serving to ACP sessions.

### The open batch of a build

A serving with `--only`, `--build-token`, and `--packaged` whose batch holds no ledger goal
works for a build. Its session prompt already carries the whole contract. So the agent has
nothing to open, and its tools stay the same:

- The serving opens the batch after its first `tools/list` answer, while the agent reads the
  prompt. A tool call that comes sooner opens it. So does the first call after a checkpoint that
  left goals of the batch to the session.
- `tools/list` holds the same tools from the first answer to the last: the
  [toolset](../compiler/sessions.md#toolsets) of the batch, `done`, `abandon_goals`, and
  `unstage`. An agent that reads the list once has every tool of its batch. A list that never
  changes also keeps the start of each request in the prompt cache of the model's provider.
- The list leaves out what the session does not need: `goals`, `begin_goals`, `report_spend`,
  `project_context`, the tools for [retained work](#recoverable-changesets), and the
  [skill tools](#workflow-skills). A call of one of them still answers.
- The `initialize` reply carries one line of instructions. The work loop and the project
  policy are for an agent that has no session prompt.
- When no goal of the batch is open any more, because other work resolved them, every call
  answers `session-complete`. Only `report_feedback` still works, because it needs no batch.

Sessions of a large project once spent a third of their requests on the search for a tool and
on opening a batch that was theirs anyway.

### Long replies

Claude Code saves a reply of more than 50,000 characters to a file and shows the model its
beginning. An entry of `tools/list` with
`_meta: {"anthropic/maxResultSizeChars": 200000}` (`LONG_REPLY_CHARS`) keeps the reply of its
tool whole. These entries carry it:

- The `begin_*` tools, `done`, `load`, and `expand`, because the work needs all of their text.
- Every tool in a [session of a build](#the-open-batch-of-a-build), because a
  [lean session](./acp.md#lean-claude-sessions) has no tool that reads a file.

### Tool hints

Some agents ask a person before a call, or have a second model review it. By the
[MCP specification](https://modelcontextprotocol.io/specification/2025-06-18/schema#toolannotations)
a tool without `annotations` can destroy something and can reach the outside world. So
`tools/list` says what a tool of Jazyk does:

- `readOnlyHint: true`: it only reads.
- `readOnlyHint: false` and `destructiveHint: false`: it writes only Jazyk's own records under
  `.jazyk/`. They are files in Git, and [`revert`](../compiler/follow-ups.md#undo) takes a
  graph edit back. These are the tools that a
  [chat session allows without asking](./acp.md#permissions).
- `openWorldHint: false`: on both kinds.

Every other tool has no hints, so the agent treats it as it treats any unknown tool. It writes
documents or files, runs something, or decides in place of a person.

A hint cannot depend on the arguments of a call. So a tool that can record
[the decision of a person](../compiler/tools.md#a-decision-no-document-states) has the hints of
every graph write. Such a fact keeps its ratification proposal, and there the person confirms it.

Codex with its automatic reviewer once had a second model judge each of 25 graph writes of one
small session. That took a third of the session.

## Workflow skills

Every serving except the dedicated task runtime exposes `list_jazyk_skills` and
`read_jazyk_skill`. They return the shared built-in workflow instructions without
opening a batch or changing state. The [main policy](./agent-workflows.md) is the
same template used for `AGENTS.md`, ACP, and Cloud chat. Capabilities and active
packages constrain what the agent can do.

## Agent setup

Every coding agent that reads MCP configuration can run jazyk's tools without the
[IDE proxy](./acp.md#the-ide-proxy): its config gets one server entry named `jazyk`
serving `jazyk mcp all`. Project checklist setup through
[`jazyk init`](./cli.md#jazyk-init) and [`jazyk setup`](./cli.md#jazyk-setup) writes
the canonical `.mcp.json` entry. Claude Code, VS Code, and Jazyk's
[agent context](./agent-context.md#mcp-servers) read that file. A selected row adds
its own file when the agent needs one. Setup also keeps the [Jazyk section of
`AGENTS.md`](./agent-context.md#the-jazyk-section-of-agentsmd) current.
The [launcher](./cli.md#coding-agents) configures the selected coding agent's file
and any approval it needs. Each agent has a setup name, and `jazyk setup` lists
and removes the managed entries.
The command in every entry follows the [registration rule](./acp.md#registration):
`jazyk` when that name on `PATH` is this binary, the absolute path otherwise, with a
warning that the entry breaks when the binary moves.

Each agent is set up by the first method that works for it:

- Project file: the agent's project config in the repository. Merged in place,
  keeping comments, formatting, and other entries; a stale `jazyk` entry is corrected
  where it is.
- Global file: the agent's user config, for an agent with no project config. It asks
  before writing and names the file. `jazyk mcp` started outside a project serves the
  same tools, so one global entry works for every project.
- Guided step: for an agent whose MCP servers live in application state jazyk must
  not write. The summary prints the menu path and the JSON to paste; nothing is
  written, so the step alone does not count as a setup.

| name | agent | detected by | setup | file or step |
|---|---|---|---|---|
| `claude` | Claude Code (CLI, VS Code extension, JetBrains plugin) | `claude` on `PATH`, the `anthropic.claude-code` extension, a JetBrains plugin named `claude` | project file | `.mcp.json`, and `jazyk` in `enabledMcpjsonServers` of `.claude/settings.local.json` |
| `codex` | Codex (CLI, VS Code extension) | `codex` on `PATH`, the `openai.chatgpt` extension | project file | `.codex/config.toml` (`[mcp_servers.jazyk]`) |
| `gemini` | Gemini CLI, Gemini Code Assist | `gemini` on `PATH`, the `google.geminicodeassist` extension | project file | `.gemini/settings.json` (`mcpServers`) |
| `opencode` | OpenCode | `opencode` on `PATH` | project file | `opencode.json` (`opencode.jsonc` when that is the file the project has) |
| `pi` | Pi | `pi` on `PATH` | project file | `.pi/mcp.json` |
| `droid` | Factory Droid | `droid` on `PATH` | project file | `.factory/mcp.json` |
| `cursor` | Cursor's agent | Cursor installed | project file | `.cursor/mcp.json` |
| `copilot` | GitHub Copilot in VS Code | VS Code installed (it ships Copilot Chat built in), or the `github.copilot-chat` extension | project file | `.vscode/mcp.json` (`servers`, `"type": "stdio"`) |
| `zed` | Zed's agent | Zed installed | project file | `.zed/settings.json` (`context_servers`) |
| `junie` | Junie | a JetBrains plugin named `junie` | project file | `.junie/mcp/mcp.json` (`mcpServers`) |
| `roo` | Roo Code | the `rooveterinaryinc.roo-cline` extension | project file | `.roo/mcp.json` (`mcpServers`) |
| `ai-assistant` | JetBrains AI Assistant | a JetBrains plugin named `ml-llm` | project file | `.ai/mcp/mcp.json` (`mcpServers`), the project file the plugin watches |
| `copilot-cli` | GitHub Copilot CLI | `copilot` on `PATH` | global file | `~/.copilot/mcp-config.json` (`mcpServers`) |
| `cline` | Cline | the `saoudrizwan.claude-dev` extension | guided step | the MCP Servers icon, Configure, Configure MCP Servers, paste the JSON |

Extensions are looked up in the IDE's extension folder (`~/.vscode/extensions`,
`~/.cursor/extensions`); JetBrains plugins in the IDE's user plugin folder and in its
bundled plugins. An agent detected through its program counts in every IDE; one
detected through an extension or plugin counts in the IDE that has it.

A known coding agent with no setup row (`aider`, `amp`, `goose`, `kiro-cli`, `qwen`,
`auggie`, `crush`) is listed dim as `unsupported` when its program is on `PATH`.

MCP agent setup: MCP agent setup configures how external clients connect to the appropriate Jazyk serving and keeps registration changes scoped to that integration.

### Reaching each agent

The launcher's summary names where each agent is reached in the IDE it started:

| agent | where |
|---|---|
| the Jazyk agent, VS Code or Cursor | Command Palette: `Jazyk: Open Chat` (or `ACP: Connect to Agent`), select Jazyk |
| the Jazyk agent, Zed | the Agent panel, the new thread menu: Jazyk |
| the Jazyk agent, JetBrains | the AI Chat window, the agent selector at the bottom: Jazyk |
| `claude` | jazyk tools load once Claude Code trusts the folder |
| `codex` | jazyk tools load once Codex trusts the folder |
| `gemini`, `copilot-cli` | `/mcp` in the agent lists jazyk |
| `opencode`, `pi`, `droid` | jazyk tools load on the agent's next start |
| `cursor` | Cursor Settings, MCP: jazyk, enabled |
| `copilot` | Chat in Agent mode: jazyk in the tools picker |
| `zed` | the Agent panel settings, MCP servers: jazyk |
| `junie` | Junie's MCP servers: jazyk |
| `roo` | Roo's MCP servers: jazyk |
| `ai-assistant` | Settings, Tools, AI Assistant, Model Context Protocol (MCP): jazyk |

## MCP over HTTP

Some agents advertise their MCP clients as URL clients. Claude Code through
`claude-agent-acp` answers `initialize` with `mcpCapabilities: {http: true, sse: true}`;
protocol version 1 has no stdio flag, so the reply says nothing about stdio either
way. Jazyk takes the advertisement at its word: for such an agent it serves the
session's toolset over the MCP streamable HTTP transport, in its own process, and the
agent spawns nothing:

- One server per session, for the session's lifetime. It binds `127.0.0.1` on a port
  the operating system picks, and the `session/new` entry is an `http` MCP server:
  `{type: "http", name: "jazyk", url: "http://127.0.0.1:<port>/mcp", headers: [...]}`.
- A per-session bearer token guards it. The token is minted from the OS entropy
  source when the server starts and travels in the entry's headers as
  `Authorization: Bearer <token>`. A request without the header, or with another
  token, answers `401` and never reaches the handler; the refusal is a `note` in the
  transcript. Nothing else on the machine can call the serving, because nothing else
  holds the token.
- It speaks JSON-RPC 2.0 over `POST` to the one endpoint, the MCP streamable HTTP
  transport (protocol version `2025-03-26`; the `initialize` reply negotiates the
  version as the stdio serving does). A request answers `200`
  with `application/json` carrying the one response object; a notification answers
  `202` with no body; a batch array answers an array. `GET` and `DELETE` on the
  endpoint answer `405`: the serving opens no server-initiated stream and issues no
  `Mcp-Session-Id`, because one server is one session.
- Every request dispatches through the same handler the stdio loop uses: one
  registry, one set of schemas ([tools](../compiler/tools.md)), the same
  [bridge flags](#mcp-into-acp-sessions) (`--ephemeral`, `--only`, `--build-token`,
  `--packaged`, `--serve-files`), the same transcript under `<set-id>/trace/` in the [log directory](../compiler/jazyk-folder.md#logs). The
  batch lifecycle (`begin_goals`, the write tools, `mark_goal_done`, `done`) behaves
  identically, because it is the same code.
- Owned workers use the [compact task view](../compiler/task-runtime.md#results-and-verification).
  An owned worker's task history uses five-row pages with the existing cursors.
  The editor's HTTP task view and retained runtime evidence are unchanged.
- The server stops when the session closes. Jazyk closes the session first (the agent
  tears its client down), then stops the listener and retains staged work,
  as end of input does on a stdio serving. The transcript finishes.
- A server that cannot start fails the session before it is created: the trace
  carries `sessionFailed` with `session: mcp http serving: cannot bind 127.0.0.1:
  <error>`, and the batch retries or fails as any session failure does. A session
  that started over HTTP says so in its trace with one `note`,
  `mcp serving: http on 127.0.0.1:<port>`. An agent that cannot reach the serving
  reports the failure through its own update stream, so it reads as tool rows
  carrying the agent's error, never as silence.

The stdio serving is not going anywhere: standalone agents connect to `jazyk mcp`
over stdio, the [IDE proxy](./acp.md#the-ide-proxy) injects a stdio entry, and the
embedded agent advertises no HTTP capability. HTTP exists for the session path and
only where the agent asks for it.

## The work loop

`tools/list` reflects the active batch. Before a claim, it retains the serving
catalog so clients can discover its lifecycle. After `begin_goals`, it advertises
the batch's toolset. A [session of a build](#the-open-batch-of-a-build) has that toolset
from the start. Embedded native, ACP and browser runners refresh this list
before each model step. External clients can list again after a batch change.

A stdio serving tells its client when the list moves:

- `initialize` advertises `capabilities.tools.listChanged: true`. A serving over
  [HTTP](#mcp-over-http) advertises no `listChanged`: that transport carries no
  server-to-client messages.
- After the client's first `tools/list`, the serving compares the tool names it would
  list now with the ones the client last listed, after every message it answers. When
  they differ (`begin_goals`, `done`, `abandon_goals`, `init_project`, a set-local
  batch opening or closing), it writes
  `{"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}` right after the
  response that moved them, and the names it compared become the new baseline.
- A client that never lists tools gets no notification.
File reads and the current-set matcher repair tools remain available during a
Bind or Generate batch when that serving supports them. Verify retains file reads
and listing without gaining file writes or matcher repair.
The same capability checks guard discovery and calls. The server's write gates
remain authoritative even when a client caches schemas.
A compile-only serving refuses a ledger batch whose tools it does not serve.
Bind and Generate use a generation serving. Verify uses a verification serving.

The agent-facing loop, common to the compile, generate, and verify toolsets:

Task queries accept an optional `entity` ID to inspect only that entity's rows.
Unknown IDs are errors, not empty successful results. The reply includes
`readyCount` for board-backed task queries. When no row is ready, its `next`
guidance describes the outstanding prerequisites instead of claiming a begin
operation can proceed. Release approval and compile prerequisites remain distinct.
An explicit verification `filter` lists ledger rows by derived status, including
findings without an open verify goal. These rows describe evidence, not readiness.
Omit `filter` to inspect the board and its `readyCount`.

1. Ask for work: `goals`, `binding_tasks`, `generation_tasks`, or
   `verification_tasks`. An empty answer is an answer, not an error; the board
   carries the build verdict when no goal is open.
2. Begin: `begin_goals` opens the next ready batch, the named batch, or the
   scheduled batch containing all named goals. Exact pair review opens only the
   requested pairs. `begin_generation` and `begin_verification` open one row
   each. `begin_binding` can open one row or an
   [exact cohort for existing evidence](#generation-and-verification-over-mcp).
   Goal openings return `instructions` and the loaded `package`. Ledger
   openings return the selected row or cohort package.
3. Do the work: a goal batch stages graph writes and marks each goal
   `mark_goal_done` with a one-line justification (or `mark_goal_failed` with a
   reason); binding searches the deliverable and writes the missing test; generation
   edits deliverable files with the agent's own tools; verification runs or judges
   tests.
4. Finish: `done` runs the batch gates and commits the changeset, `record_binding`
   records the row, `record_generation` records the manifest, `run_tests` and
   `record_verdict` record verdicts. The reply names the next ready batch or row, so
   the loop chains without re-listing.

To watch for new work instead of polling, either run
[`jazyk monitor`](./cli.md#jazyk-monitor) as a background process and act on each
notice it prints (`--once` for a single blocking wake-up), or call `await_changes`:

- `await_changes({timeout_seconds?})`: a long poll. It returns when the graph's
  generation counter moves, a documentation file changes on disk, a manifest or test
  file in the deliverable changes, the ledger changes, or the
  [control plane](../compiler/control-plane.md) changes (a mode
  toggle or a release, so the user's click in the GUI is what wakes the agent), or
  at the timeout (default 300 seconds). The timeout is capped at 3600 seconds, and
  `timeout_seconds: 0` waits for the cap. The default returns because most MCP
  clients bound a tool call with their own timeout and would report a long block as
  an error; a client configured without that bound passes 0 and polls again when the
  call returns. A `notifications/cancelled` naming the call, or the end of input, ends
  the wait at once, and a cancelled call gets no response. The reply carries the changed documents,
  whether the graph is stale (documents changed but not yet reconciled, whether somebody
  asked for it or not), the board
  counts (open, blocked, parked, failed, per class), the open diagnostic counts, the
  pending generation work, the pending verification work grouped by reason, and the
  workflow modes with the gated counts.

MCP work loop: The MCP work loop discovers work, observes changes, preserves staged work and records completion and recovery evidence.

### Watching edits

An agent edits project files with its own tools or the project edit tools the
serving exposes. Writable chat offers guarded prose edits through `write_document`.
The [dirty set](../compiler/reconciler.md#dirty-set) uses on-disk content hashes,
so the next build sees edits from either path. The serving watches so the agent
sees their effect before a build.

- A native serving watches the project root with native file events from its first
  request until it exits. A file counts when it is `.jazyk/jazyk.toml` or a `docs`
  or `source` file of any document set. Its fingerprint is its size and modification
  time; an event that leaves every fingerprint unchanged records nothing, so editor
  temp files, renames, and Jazyk's own state writes never count.
- Every fingerprint change appends one edit with the next sequence number: the path
  and whether it was removed. An agent's edit tool, an editor, a formatter, and
  `git checkout` all count the same way.
- `await_changes` wakes on a recorded edit instead of waiting for its next poll,
  and lists edited `source` files in `changedDocs` beside the documents.
- `recent_edits({since?, setId?})`: the edits recorded after the cursor `since`
  (every edit since the serving started when absent), one row per path with its
  latest state. Each row names the sets and roles that select the path. A document
  row lists the compile goals the board derives on it (`place-anchors` on the
  document, `reconcile-section` on its sections), so the agent sees which sections its
  edit dirtied. A source row names
  the entity whose generation manifest lists the file (`owner`). The reply carries
  `cursor` (pass it as the next `since`), `graphStale` (such a goal stands in a set
  the rows name), and `watching`. Each call compares fingerprints itself before it
  answers, so an edit inside the event debounce still shows. `setId` narrows the
  rows to one set; a set-scoped worker defaults to its own set. The tool is read
  only: it never compiles, releases work, or writes the graph.
- Without native file events (`watching: false`, e.g. a hosted in-memory
  workspace), `recent_edits` still finds edits by comparing fingerprints between
  calls, and `await_changes` falls back to its 2 second poll.

E.g.:

```
recent_edits → {cursor: 3, watching: true, graphStale: true, edits: [
  {path: docs/orders.md, removed: false, sets: [{setId: ds_main, role: docs}],
   goals: [g:reconcile-section:docs/orders.md#/orders/refunds]},
  {path: src/orders.rs, removed: false, sets: [{setId: ds_main, role: source}],
   owner: ent:order}]}
```

The browser engine reports no edits and answers `watching: false`. An
`--ephemeral` serving neither watches nor serves `recent_edits`, as with
`await_changes`.

## The control plane over MCP

A compile needs no approval ([control plane](../compiler/control-plane.md#compiling-needs-no-approval)).
An agent that wants changed text in the graph calls `begin_goals`, whether the mode is `auto` or
`manual` and whether anybody asked for it or not.

Writable native and hosted `chat` servings expose
`release_work({stage: "compile" | "generate", select?, setId?})`. It leaves workflow modes
unchanged and records under the project settings lock:

- `generate` [approves](../compiler/control-plane.md#the-generate-release) the pending
  generation, binding, and criteria of the selected set. The agent uses it only for an explicit
  user request covering that stage. It
  refuses while a graph batch of another stage is open, because the
  commit of that batch moves the graph the approval would cover. The generation is approved from
  the graph as it stands, and no document comes in with it.
- `compile` asks an attached agent or a watcher to read the changed text. An agent that reads it
  itself has no use for it. With `select` it covers
  [a part of the documents](#a-part-of-the-documents). An open batch does not hold it up.

The reply is `{released, sections, next}`: the stage, how many
changed sections a compile release covers, and the tool that goes on, `begin_goals` for a
compile and `generation_tasks` for a generation. A release of a part names it under
`selected`. Other builds may keep running. Other servings retain
the CLI and GUI release paths. A read-only chat cannot release work.

The serving is a worker among workers, and says so:

- `initialize` registers the serving in the
  [worker registry](../compiler/control-plane.md#workers-and-open-work) under the client's
  name (kind `agent`), heartbeats while the process lives, and deregisters on exit.
- `begin_goals` opens a batch; `begin_binding` and `begin_generation` open a ledger
  row. Opening claims nothing and refuses nothing for another worker's sake: two
  workers may open the same goals and later commits merge fields
  ([workers and open work](../compiler/control-plane.md#workers-and-open-work)). The
  later `done` reports [field overwrites](../compiler/graph.md#commit-conflicts).
  Ledger `record_*` retains its evidence guards. The board's `openBy` per goal names the
  workers with it open, so an agent can pick other work.
- A serving holds any number of open batches. With one open, the write tools, `stage`,
  `mark_goal_done`, `done`, and `abandon_goals` act on it. With several, they take
  `batch`, the id `begin_goals` returned; a call without it is refused with
  `batch-required` listing the open ids. Several open batches let an agent's own
  subagents, which share its connection, work in parallel.
- In a [conversation](#a-batch-in-a-conversation), `begin_goals` with the `batch` of one that is
  open here answers with its opening again. `note` says that it was open and how many writes are
  staged. An agent that had lost the reply once released its batch to read the opening again. The
  reply brings the contracts and the skills also when the batch came with `beginNext`, which leaves
  them out. `full: true` brings the longer form of a [small batch](#a-small-batch).
- In `manual` mode a batch of the [generate stage](../compiler/control-plane.md#the-generate-release)
  that no release covers is refused with `awaiting-release`: the reply names
  the release that opens it (`jazyk release generate`, or the GUI). The board carries
  `gated` and `openBy` per goal, so an agent sees the whole board before opening work.
  `done` gives the same refusal only when the release on file covers neither what the batch
  read nor what stands now, e.g. for adopted work after a newer release. A new release
  repairs it, and the batch stays open for it.
- While changed sections wait to be read, the
  [backlog](../compiler/compilation.md#convergence) is not next. It judges a graph that the
  waiting text has yet to reach, so most of it would be done again. `begin_goals` without
  `batch` and `goals` opens the sections first, and a `batch` or `goals` still opens the
  backlog. An agent once started on six such reviews before it noticed that the text it had
  edited was waiting.
- What somebody asked for comes first. `begin_goals` without `batch` and `goals` opens it before
  the text nobody asked for, and [no batch holds both](../compiler/reconciler.md#batch-order).
  After the last of it, `next` names no other batch and `beginNext` opens none: it says that the
  text somebody asked for is read, and how many other changed sections `begin_goals` would open.
  An agent that woke for a request then stops, and one that reads everything goes on. While
  another batch that is open here holds a part of the request, `next` names that batch instead. A
  requested section whose goal failed is named as not read.
- `await_changes` and [`jazyk monitor`](./cli.md#changed-text-nobody-asked-for) wake an agent for
  work it did not start. In `manual` mode they wake it for changed text once somebody asks, and
  for the backlog once every section is read. What they say about changed text names
  `begin_goals`, because the agent may take it at any time.

## Exact pair review scope

An unscoped compile or chat serving accepts `goals({reviewPairs: [...]})` with
one or more canonical `rejudge-pair` goal IDs. The read returns `reviewScope`,
an array of `{goal, fingerprint}` entries, and `reviewEndpoints`, the evidence
dictionary. Pass the `reviewScope` entries to
`begin_goals({reviewScope})` to open exactly those pairs. `reviewScope` is an
exclusive selector. `full` can still request the full session instructions.

The serving derives current readiness and runs the scheduler's tier, executor,
locality and context packing on the requested pairs. All pairs must fit one
batch together. Exact review follows the normal release and toolset gates.
Batch numbering, store generation and unrelated packing changes have no bearing
on the evidence fingerprints. A fingerprint covers both endpoint facts,
including full source quotes, redirect targets, referenced entity context and
open judged diagnostics on either side.

Preview and validation align documents in memory. An invalid or empty request
leaves the store and open work unchanged. `review-scope-mismatch` reports
`mismatches` by goal with a machine-readable `reason`. For a partial preview,
the individually eligible entries must fit together in one scheduler batch and
within the serving's initial context budget, including loaded context, skills,
and endpoint evidence. A fitting subset is returned as `validScope` with
`reviewEndpoints` for those pairs, once per endpoint. The client can explicitly
submit that subset as `reviewScope` without a second preview.

If the eligible subset fails either fit check, the partial preview returns an
empty `validScope` and the eligible IDs and fingerprints in `eligibleScope`.
It reports `scope-does-not-fit` for those entries at their original request
indices alongside the original per-entry reasons, in request order. The reply
omits `reviewEndpoints`. The client explicitly chooses a smaller `reviewScope`
from `eligibleScope`. An all-invalid preview also omits `reviewEndpoints`.

Opening checks readiness, fingerprints, and fit again. An opening with
per-entry mismatches returns the entries that passed individual validation in
`validScope`. A stale entry needs a fresh `goals({reviewPairs: [...]})` read.
When an otherwise valid selection fails to fit, every selected ID is reported
with `scope-does-not-fit` and the client chooses a smaller scope for a new request.
If the inputs move while the request is being checked, `review-snapshot-moved`
leaves no work open. Retry the same scope to check each fingerprint again.

Successful previews and openings return `reviewScope` and `reviewEndpoints`.
The entries in `reviewScope`, `validScope`, and `eligibleScope` follow request order.
The opening's `goals` rows follow the scheduler's batch order and may appear in a
different order. Match `reviewScope[].goal` to `goals[].id` by goal ID.
An opening also returns the regular batch instructions. The endpoint dictionary
replaces the endpoint copies in the instructions' loaded context. Each entry in
`reviewScope` refers to its endpoints
through the pair target in its goal ID. `reviewEndpoints` holds each endpoint
once, with its full statement and verbatim quotes, or a missing or redirected
endpoint marker. The opening persists the exact goal set as recoverable work
before returning its receipt. A successful opening can then persist pending
document alignment. The work uses the ordinary pair tools and gates.

## Compilation over MCP

A skill omitted because of the inline limit is not delivered. `load_skill`
delivers it before the serving labels it as delivered earlier.

Binding and generation discovery report a missing document-set `source` selection
as setup work. They direct an explicitly requested generation workflow to
`list_document_sets`, then `update_document_set` with its configuration hash, then
the newly derived criteria goals. An empty source selection is not a finished
deliverable or a request for a nonexistent criteria batch.

Each goal batch retains its own open changeset between calls. The
[control plane](#the-control-plane-over-mcp) defines how a call chooses its batch when
several are open. The compile lifecycle uses the following tools.

- `goals({full?, select?})` derives [the board](../compiler/reconciler.md#goal-derivation) from
  disk. Both full and compact replies report `committedGeneration` from the loaded
  store and `previewGeneration` from that same snapshot after synchronizing pending
  documents in memory. `generation` remains equal to `previewGeneration`. Preview
  synchronization can advance the board generation without advancing the committed
  store. A [conversation](#a-batch-in-a-conversation) gets `generation` alone, because it
  schedules nothing by them. The default reply is compact and names the goals the verdict
  waits for. `batches` holds up to six batches with such a goal, each with its id, its resolved
  [executor](./acp.md#executors), and its goals as id, kind, target, `mandatory`. `goals`
  lists the ready ones outside a batch and is left out when there is none. The goals that
  are not ready are summarized by kind and by blocking reason, never with their hints. A
  reason names up to eight goals the verdict waits for and counts the rest by kind. The
  counted ones that wait for other goals share one reason.
  `moreBatches` lists the next twelve of the other batches, those of the backlog too, as id,
  locality, and goal counts by kind, and `batchesNote` says how many are left out. A 41-batch
  board once answered with ninety thousand characters, and a small project with five changed
  sections named each of its forty open judgments.
  A `countsNote` says which counts include optional goals (`open`,
  `ready`, `parked`, `failed` are the mandatory ones; `by_class` and `by_kind` include
  both), since a reader once tried to reconcile the block against itself. The counts are the
  ones of the verdict. A goal of the backlog reads `backlog: true` in place of
  `mandatory: true`, because the verdict does not wait for it. `full: true` returns every goal whole, and
  the note of the compact reply says how many that are: kind, class, `mandatory`,
  target, `change`, `cause`, state, hints, [readiness](../compiler/reconciler.md#readiness)
  (`ready`, or the blocking reason as a sentence), `gated`, `openBy`, and for a parked
  goal `parkedReason`. `openBy` lists the workers with the goal open; the calling
  serving's own open batch reads `you`, and its blocking sentence says the goal is
  yours to mark and finish, since a session once read its own batch as another
  worker's and reported the board as inconsistent. A whole board stops at 100000 characters
  (`BOARD_CHARS`), the ready goals first. `leftOut` counts the others by kind, and the note
  says to `select` a part. The board of 3,700 goals once took nine million characters.
  `openBatch` names every batch the
  calling serving has open, and `next` skips a batch whose goals they hold. Nothing is
  hidden or refused for
  another worker's open batch. The batches the reply lists are the ones the scheduler
  would form next, numbered past the ids of open batches, so the batch a session is
  working on never shares an id with one the board would form now. The
  verdict reads `converged` once the graph reflects the documents, and it carries the
  [backlog](../compiler/compilation.md#convergence) while judgment or restructuring is
  open. The note then says the rest can wait for a later build. While changed sections wait
  to be read the verdict reads `incomplete`, and the counts carry them under `open` and name
  them as `unread`. The reply then names no batch of
  the backlog as `next` ([the control plane](#the-control-plane-over-mcp)). On a
  board with no mandatory goal
  that still lists optional batches, the note says how many
  optional goals stay claimable and `next` reads `optional: begin_goals claims <batch>
  or stop here`, since a reader once weighed the verdict against a line inviting a
  claim. The
  compact form exists because a thirty-goal board with forty-five gated bind goals
  once answered with seventy-five thousand characters, most of them hints on goals
  the agent could not claim. A refusal of `begin_goals` carries the same compact board. A
  batch id is `b<generation>-<n>`: the
  generation the board derives from and an index assigned in that board. An ID in
  a listing is not a reservation. Opening or closing another batch can change the
  goals a listed ID names without changing the graph generation. A commit also
  changes the generation used in newly scheduled IDs. When no goal is open the
  reply carries the verdict with its counts instead.
- An `id` in the replies of `goals`, `begin_goals`, `stage`, and `done` names its document
  set. They leave out the separate `setId` and `localId` that other replies carry.
- `begin_goals({batch?, goals?, select?, full?})` opens the named batch on the current board,
  the entire scheduled batch containing all named `goals` (a named section waits for no
  [link level](../compiler/reconciler.md#link-levels)), or (with neither)
  the next ready batch (the highest ready tier, one locality, filled to the
  context budget: [batching](../compiler/reconciler.md#batching)). The next batch is one
  with a goal this serving does not have open yet. When there is none, the call is refused
  with `batch-open` and the ids of the open batches, so an agent that lost track of its
  batch goes on with it. A `batch` the
  current board does not hold is refused, and the reply carries the current
  batches so the agent picks again without a second `goals` call. A refused call writes
  nothing. An opened batch journals the document edits made since the last commit. In a
  conversation, with a [selection](#a-part-of-the-documents), and for named `goals`
  [its commit](#what-a-commit-writes) does that. The
  claim reloads the store, syncs the section trees in memory, opens a changeset, assembles the
  [session prompt](../compiler/sessions.md#the-prompt) for the batch as
  `instructions` (ending in the
  [`serving-protocol.md`](../compiler/goals/prompts/session/serving-protocol.md.mustache) line, since
  the batch is already claimed when the agent reads it), and returns the batch id,
  its goals, and the status block of the initially
  [loaded set](../compiler/context.md#the-loaded-set) as `package` (the items' text
  travels inside `instructions`, under `## Loaded`, as in every session prompt). A
  [`place-anchors`](../compiler/goals/place-anchors.md) goal carries the document's
  alignment proposals in its loaded set; a
  [`reconcile-section`](../compiler/goals/reconcile-section.md) goal stays blocked
  while its document has pending alignment. Ordinary structured opening rows for
  these two kinds also carry `change` from the goal on the opening snapshot. A
  `place-anchors` row includes `alignmentProposals` for its target document, but not in
  [a conversation](#a-batch-in-a-conversation). Each proposal has `anchor`, `from`, `quote`, `excerpt`, and `candidates`. At the
  proposal level, `quote` is the saved anchor quote and `excerpt` is context from
  the saved section text. A candidate has `section`, `similarity`, `quoteLocates`,
  `excerpt`, and optional `nearest`. If the exact `from` reference still resolves
  on the opening snapshot, `originalSection.section` is that reference and
  `originalSection.excerpt` is verbatim text from the current section at that
  reference. The current excerpt starts on the line matching the opening words
  of the best same-section candidate's `nearest` text. It falls
  back to the original quote's opening words, then to the start of the section.
  It includes at most seven lines and 1024 bytes, ending on a UTF-8 character
  boundary. This excerpt is heuristic context for judging the anchor's placement.
  A `reconcile-section` row includes `pendingReevaluation`, the IDs in its own
  `change.staleAnchors` with a reevaluation flag on a source owned by the goal's
  section. A flagged quote can already locate. An empty `pendingReevaluation`
  array means no flagged anchors in that goal. Workspace serving set-qualifies `change.anchors`,
  `change.staleAnchors`, `alignmentProposals[].anchor`, and `pendingReevaluation`.
  Proposal text, section references, and dirty lines retain their exact values.
  Packaged bridge openings carry goal IDs only. The serving's toolset for the batch is
  the union of its goal kinds' [toolsets](../compiler/sessions.md#toolsets).
  [Exact pair review scope](#exact-pair-review-scope) is available by explicit selection.
- The write tools stage into the changeset, validated by the same
  [gates](../compiler/graph.md#validation-gates) a session faces, scoped to the
  batch's locality the same way. [`stage`](../compiler/tools.md#compilation-tools) sends
  several of them in one call, each judged on its own, and takes
  [what one section states](../compiler/tools.md#an-entry-for-a-section) as one entry. A
  mutating reply previews the goals the mutation
  will open ([bubbling](../compiler/reconciler.md#bubbling)) and re-renders the
  condensed status block.
- `mark_goal_done({goal, justification, evidence?})` is validated against the goal
  kind's gate when staged and again at commit; a claim the gate refuses comes back
  with the gate named. `mark_goal_failed({goal, reason})` is always accepted.
  `load_skill({name})` brings a [skill](../compiler/sessions.md#skills) into the
  batch. The goal must belong to the open batch; a goal from elsewhere on the board
  is rejected toward `done`, because the next batch is where it gets claimed.
- Write tools and goal tools outside an open batch are rejected toward
  `begin_goals`. Identity, provenance, and scope rules hold because they are the
  same code path.
- `done({summary, edits?, leaveOut?, goals?, beginNext?, checkpoint?})` stages its `edits`
  first, as [`stage`](../compiler/tools.md#compilation-tools) would, and commits nothing when
  one of them is refused or waits for an entity. `leaveOut: true` commits without the ones
  that wait. It accepts final goal claims with the same
  `{goal, justification, evidence?}` shape and gates as `mark_goal_done`. An entry can name
  its goal as `id` too, because the lists of goals do. It checks
  every inline claim before accepting the combined finish. A refusal names every problem at once
  and [keeps the claims that hold](../compiler/sessions.md#commit). Earlier
  work remains available for repair. It runs the batch gates (every goal resolved or failed,
  coverage contract, stale anchors), commits atomically, writes the journal entry
  with `resolved_goals` and `opened_goals`, and re-derives the board. A gate failure
  leaves the changeset open and names the repair. `opened` names the goals the commit opened.
  More than 5 are counted by kind under `openedByKind` instead, because a commit that reads
  twelve sections opens dozens of judgments and the journal keeps them all. The session of a
  build gets neither these nor a next batch, because
  [its build](#mcp-into-acp-sessions) derives the board. `swept` lists
  what went without a mutation of the batch, e.g. the facts of a deleted section, as an
  [edit reply](../compiler/follow-ups.md#edit-replies) does. The reply is
  `{committed, next}`, `next` naming the next ready batch by id with its goals, and a
  `ratificationNote` when the commit landed derived facts, saying how many ratify goals
  they opened and that they wait on a human (a session once watched the blocked count
  climb from 17 to 46 across three criteria batches with no word why). The opened goals
  and the suggested next batch can come from the same board snapshot. A later claim
  checks the current board. `beginNext: true` claims
  that batch in the same call and carries its `instructions` and `package` in the
  reply, saving a round trip per batch; the default reply only names it. A `beganNote`
  beside the claim says that `abandon_goals` releases the batch untouched, since a
  session capped at a number of commits once found itself holding a batch it had not
  meant to take.
- `beginNext` ends with [what somebody asked for](#the-control-plane-over-mcp), and at
  convergence. The commit that reads the last changed section carries
  the verdict, and claims nothing: `next` says that the graph reflects the documents, how
  many goals of the [backlog](../compiler/compilation.md#convergence) are open, and that
  `begin_goals` goes on with them. An agent told to compile once held twelve reviews that
  way and had to release them. A batch of the backlog goes on through the backlog, and ends
  when only optional goals are ready. The reply says that in words too, since an agent that
  wanted one of them once read a bare "stay claimable" as a skipped claim.
- The first batch of a serving ships the agent contract, the contract of each goal kind, and
  the active skills in full. A later batch names the ones that were already delivered and
  leaves their text out, because the agent read it earlier in the same session. The
  extraction contract alone is eight times as long as the sections of an ordinary batch. It
  stands for the [shorter forms](../compiler/goals/reconcile-section.md#nothing-new) of the
  same contract too. The
  project block, the goals with their change, gate, and hints, and the loaded block always
  ship whole. When that first reply would pass 45k characters, the
  skills ship as `load_skill` pointers instead of bodies and the reply opens with a
  line saying to load them, since a client once spilled a 58k reply to a file and
  spent four calls reading it back. A skill shipped as a pointer is not rendered:
  `load_skill` returns its text, since a session once heard that a skill it had never
  seen "already stands in the conversation". `begin_goals` with `full: true` repeats everything
  for a client that lost its context.
- In a [conversation](#a-batch-in-a-conversation) only the batch that `beginNext` opens leaves
  out what an earlier one brought. `begin_goals` always brings it, because several agents can use
  one serving, and a long conversation loses its beginning. Two agents that shared a serving once
  read that a contract they had never seen was unchanged.
- An ordinary `done` requires an outcome for every mandatory goal.
  `checkpoint: true` saves validated progress and leaves unfinished goals open for a
  later batch, in a [scoped serving](#mcp-into-acp-sessions) for the same session. A
  checkpoint requires staged work or an outcome, and its gates judge only the
  goals that have an outcome. The stale anchors, the undecided placements, and the coverage of
  an unfinished goal stay as they are, for the batch that reads it. An agent that had finished
  one section of three was once refused for the stale anchors of the other two.
- `abandon_goals({reason})` explicitly discards own staged work. A lifecycle receipt
  remains. A server that dies mid-batch retains staging for resume or adoption.
- A document can change while its batch is open, e.g. when the agent misses a sentence and
  writes it. The batch
  [commits what it read](../compiler/graph.md#a-document-that-changes-while-a-batch-is-open),
  and the new text is not lost. `changedSince` says
  so in the two replies that depend on it. Beside a refused quote that is new text it names
  the documents that changed, and how to go on. In the reply of `done` it names the sections
  of the batch that are open again. A serving scoped to one batch leaves that one out,
  because the build opens them for the next session.
- GC goals become ready as their cones settle
  ([compile and garbage collection](../compiler/compilation.md#compile-and-garbage-collection)).
  The board offers them in the same order the internal scheduler would, so an
  external agent runs the same bursts: a GC goal whose locality matches the batch
  just committed is the next batch.
- When a commit converges the graph, or leaves no open goal on the board (blocked and
  optional goals aside), the serving runs the deterministic tail itself
  ([checks](../compiler/compilation.md#checks), rendering, docsgen, verdict),
  because none of it needs a model. `jazyk status` then reports that verdict as it does
  after a build. The `done` reply carries the
  [verdict](../compiler/compilation.md#convergence) with its counts and, under
  `ready`, the generation rows that became ready (`ready: {generate: [...]}`);
  `generation` stays the counter in every reply. A verdict that counts blocked goals
  carries a `verdictNote` saying how many of them wait for a `jazyk release` of the ledger
  work, how many for a person, and that they do not hold the verdict, since a Codex session
  read "converged, 15 blocked" as a contradiction. Changed sections that nobody has read do
  hold it. A refused status write (the
  verdict, or the failed and parked goals a `done` recorded) carries `unsaved` with
  the refusal ([concurrency](../compiler/graph.md#concurrency)).

Compilation over MCP: Compilation over MCP exposes readiness, scoped work opening, staged graph reconciliation and exact review evidence to compile clients.

### A batch in a conversation

A writable chat serving, e.g. `jazyk mcp all`, opens most batches for an agent that has just
edited a few sentences. Its `begin_goals` reply is shorter than the one of a build's worker:

- The agent reads a [contract of its own](../compiler/sessions.md#the-prompt). It says how a
  batch works, how it ends, and what a fact needs. It leaves out how a worker conducts a
  session. The protocol line is left out with it.
- A row of a [`place-anchors`](../compiler/goals/place-anchors.md) goal holds only `id`,
  `kind`, `target`, and `mandatory`, because `## Loaded` holds the section changes and every
  proposal. A reply with 29 placements once took 230,000 characters and held each of them
  twice.
- `package` is left out, because `instructions` holds the same block under `## Loaded`.
  `readTools`, `goalTools`, `finishTool`, and `next` are left out too: the contract names the
  tools and the next step.

Its `done` reply is shorter too:

- `verdict` holds the state alone, `converged` or `incomplete`, and `next` says what follows
  from it. The counts, `coveragePct`, and `verdictNote` are left out, because
  [`jazyk status`](./cli.md#jazyk-status) has them. Agents read
  `converged, 63 backlog, 23 blocked, 22 optional advised` after a small edit and asked which
  of it was theirs.
- `opened` and `openedByKind` name only the goals that
  [`stage`](../compiler/tools.md#compilation-tools) names there. The journal keeps them all.
- `openDiagnostics` counts the errors and the warnings by rule, and comes without its note. The
  build's own [bookkeeping](../compiler/follow-ups.md#findings-and-goals) stays out. An agent
  that read `{warning: 1}` could not tell which one it was.
- `ready` is there when a generation row became ready.

In both replies, `warnings`, `conflictNotices`, and `overwrites` are left out while they are
empty.

A serving without chat tools, e.g. `jazyk mcp compile`, is a worker and gets the whole reply.

#### A small batch

A batch is small when all of this holds:

- It only reads sections, at most twelve of them (`SMALL_BATCH_SECTIONS`).
- They hold at most forty sentences that the graph lacks (`SMALL_BATCH_SENTENCES`). Each line
  of a fenced block counts as a sentence. The sentences of a diagram, of a whole-file input,
  and of an edit whose record names only some of its lines cannot be counted. An agent that
  compiled two new pages with 23 requirements once had to read 43,000 characters first.
- Their text and what belongs to it stay within 24000 characters (`SMALL_BATCH_CHARS`).

The reply holds what such a batch needs, and says it once:

- The contract for
  [a few new sentences](../compiler/goals/reconcile-section.md#a-few-new-sentences) stands in
  place of the full one, with the parts that these goals need. The `extraction` skill is
  offered by name and not active. An agent with one new sentence once had to read 25k
  characters about extraction first.
- Each goal is one block: the sentences the graph lacks, what the edit left behind, the text
  of the section, and the requirements it has with their entities. When the whole text is
  new, the block says so and does not list it again. A new sentence that the line of a stale
  requirement or criterion names as `nearest now` stands in that line alone, and in full. A
  long one once stood there cut, and under `New` as well, and an agent had to find out that
  both were the same sentence.
- A sentence is new too when a recorded quote holds only a part of it. Its line then names
  the facts with such a quote. An agent once read that a whole text was new and found two
  requirements below it.
- [A part of a section](../compiler/goals/reconcile-section.md#a-part-of-a-section) comes as the
  sentences it asks for, how many others nobody has read, and the requirements of the section.
  The text of the section stays out.
- A requirement whose statement can change is shown with its edges, its transition, and its
  criteria, e.g. one that quotes a part of a new sentence. So is one of another section that
  a line of the goal begins with, e.g. a
  [list](../compiler/goals/reconcile-section.md#hints) that a new section joins. A criterion
  that was derived from the statement is marked `derived`, and the contract says what a new
  statement means for it.
- `## Project`, `## Loaded`, and the change and the gate of each goal are left out, and so is
  `writeTools`. A row under `goals` holds only `id`, `kind`, `target`, and `mandatory`. A reply
  once held the same edit four times.
- Nothing else is loaded. `search`, `load`, and `get_entity` bring more.

`full: true` opens the batch as one that is not small. E.g. one goal of a small batch:

```
### g:reconcile-section:docs/orders.md#/orders/holds

- New: "Nobody is billed for a held order."
- stale req:orders-6 "A held order expires after 21 days." was quoted "Held orders expire after 21 days.", nearest now "Held orders expire after 14 days."

Text under "Holds":

An order can be held. Held orders expire after 14 days. Nobody is billed for a held order.

Requirements here:

- req:orders-5 (ent:order): An order can be held.
- req:orders-6 (ent:order): A held order expires after 21 days.
```

#### One batch for an edit

One edit often touches several documents, and every document has batches of its own. In a
conversation [small batches](../compiler/reconciler.md#small-batches) become one, so one
`done` commits the whole edit:

- Batches that read sections join in [batch order](../compiler/reconciler.md#batch-order), as
  long as they are a [small batch](#a-small-batch) together.
- Batches of [`place-anchors`](../compiler/goals/place-anchors.md) goals join within the same
  number of characters.
- `goals`, `begin_goals`, and `next` name the joined batch. A batch with a goal that this
  serving has open already stays apart. Goals that a call names open only the batch that
  holds them, when one of the smaller ones does.
- A quote can come from every document of the batch.

An agent that had added six sentences to two documents once needed two openings and two
commits.

### A part of the documents

A request often covers one page or one change, and the project has a backlog besides. `goals`
and `begin_goals` take `select`, a list of what to work on, in every serving that schedules
batches itself, and so does `release_work` of a [conversation](#a-batch-in-a-conversation). It is
written as in a [selected build](../compiler/compilation.md#selected-builds): a document, a
folder, lines or a section of a document, or `change`. E.g. as arguments of `begin_goals`, for the text that the agent
itself wrote or implemented and for two places in the documents:

```json
{"select": ["change"]}
{"select": ["docs/orders.md#/orders/holds", "docs/billing.md"]}
```

- A name can leave out the folders of a document and the headings above a section, as
  everywhere in the [loop](../compiler/trace.md#intent-anchors). One that names nothing, or
  several things, is refused with `unknown-selection` and the closest names.
- The selection holds in this serving. `begin_goals`, `goals`, `next`, and `beginNext` stay
  inside it, so the later calls need not repeat it. Another `select` replaces it. An empty list
  in `goals` or `begin_goals` ends it, and so does a compile release without `select`.
- `release_work` asks for the selected text and nothing else. It refuses an empty list with
  `bad-argument`, because it reads like nothing and would ask for everything. An agent that
  wanted to end its selection once released 1,197 sections with it.
- The board counts what is inside. `selection` names the items, and `elsewhere` counts the
  changed sections outside that nobody has read.
- What is inside goes by the [rule of a selected build](../compiler/compilation.md#selected-builds).
  So a [placement](../compiler/goals/place-anchors.md) of a selected fact comes first, also
  when it asks about another document.
- Once every selected section is read, `next` says so and how many sections elsewhere wait.
  They belong to another request. `begin_goals` then opens nothing and answers with that `next`.
  The same holds for a `change` that touched no section, e.g. after a repair of code alone. It is
  an answer and no error, because an agent asks at the end of every piece of work. What judges
  the selected text waits for the sections elsewhere, unless `goals` or `batch` name it.
- The same holds in a serving for the compiler alone (`jazyk mcp compile`). With a selection it
  opens a batch without writing, and its `done`
  [writes what a conversation writes](#what-a-commit-writes). While text outside the selection
  waits, it runs only the checks about what the commit wrote and has no `verdict`. A batch of
  named `goals` works the same way. Any other one takes in every changed document when it opens.
- An empty `change` can still leave text that belongs to the work, and `next` then says how to
  select it by name: text that somebody [committed before it](../compiler/trace.md#waiting-text)
  and no link covers yet, text the agent committed itself on a default branch
  [without an upstream close by](../compiler/trace.md#the-change), and text that was edited
  before the first look at a project [without git](../compiler/trace.md#without-git).

An agent was once asked to bring the graph up to date with one change, in a project with 1,197
unread sections. The batch it opened held two sections that the change had not touched. It gave
the batch up and edited the graph by hand.

### What a commit writes

In a [conversation](#a-batch-in-a-conversation) `begin_goals` opens a batch without writing
anything that is committed. `done` takes in
[the sections of the batch](../compiler/graph.md#the-sections-a-commit-takes-in) together with
its facts, and a graph edit those of its quotes. While other changed sections wait to be read,
the rest of the project keeps the state it has, also in the same document:

- The [checks](../compiler/compilation.md#checks) file and settle only findings about what the
  commit wrote. `openDiagnostics` counts the open ones about it.
- The [sweep](../compiler/graph.md#the-sweep) removes only facts of the sections it took in.
- The reply has no `verdict`, because the graph as a whole is not up to date. `next` says in one
  sentence what is left, when no batch follows.
- `tookIn` names the documents of which something came in beside those of the batch, at most ten
  (`TOOK_IN_NAMES`). E.g. a page that a sentence of the batch moved to.

`alsoWrote` says what a commit wrote beside the edits of its batch. It has one line for each of
these that happened, with at most ten names:

- facts that followed their text to a new place or wording, and entities whose mentions did,
- criteria that an earlier statement gave ([stale](../compiler/model/criterion.md#lifecycle)),
- diagrams whose members changed, e.g. by their query,
- [placement questions](../compiler/goals/place-anchors.md) that need no answer any more,
  counted by document,
- findings that were settled, filed, or worded anew, by rule. One alone comes with what it is
  about, several are counted,
- requirements that wait for no criterion any more, because a
  [link settles them](../compiler/trace.md#what-a-link-settles) or the set binds nothing. An
  agent once read that `criterion-missing` no longer holds, and there was still no criterion,
- judgments about facts that changed or went, counted by kind, e.g. `pair`.

What went is under `swept`. The commit that leaves nothing to read names what it wrote the same
way. Two agents once read the diff of `.jazyk/` line by line to find out why a commit had
changed files that they had not edited.

```json
{"committed": true, "alsoWrote": [
  "placement questions that need no answer any more: docs/calendar.md (10)",
  "findings that no longer hold: unused-entity (2)",
  "findings that say something else now: section-too-large on docs/calendar.md#/calendar",
  "judgments about facts that changed or went: pair (6)"]}
```

The commit that leaves nothing to read takes in what is left of the documents, runs the whole
deterministic tail, and carries the verdict.

A change can leave nothing to read at all, e.g. when it only deleted a section. `begin_goals`
without a name takes it in right away and answers `committed`, `tookIn`, `alsoWrote`, `swept`,
and `next`. It opens no batch in that call, because the edit is done with it. With a selection
it does so for the text of the selection.

## Generation and verification over MCP

Binding and generation keep no staged graph batch: `begin_binding` and
`begin_generation` return the package, the agent searches, edits files, and runs
commands with its own tools, `record_binding` records the row and
`record_generation` the manifest. The binding package carries the requirement's
`statement` and `quote`. A package whose ledger holds no medium carries `mediumNote`,
and `record_medium` records the agent's decision before anything is written
([the medium](../consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated)). There is no batch in these lifecycles, so a graph write outside one is refused with a
note that names the channel: a contradiction the tests expose reaches the author
through the `failing-binding` check once the row is recorded, since a Codex session
generating a handbook tried `report_diagnostic` for one. A coding agent can bring its
own file tools. With `--serve-files`, the serving exposes the
[generation file tools](../compiler/goals/generate.md#file-and-command-tools).
Owned worker batches carry the execution contract in their opening prompt.
A batch containing generation also carries the complete generation contract there.
Its `begin_generation` replies omit the repeated instructions and retain the current
entity, facts, manifest and task data. Reopening another entity does not repeat the
contract. The serving records that delivery when its owned scope opens, before
any mutation. The protected MCP checkpoint retains it when board batches change
and across restoration. Binding-only batches keep the full binding contract in `begin_binding`
and omit the repeated execution contract. Standalone servings keep full instructions.
The latest successful `begin_generation` or `begin_binding` sets their ownership
target within that document set. Another worker may open the same target: the first
recording wins, and a later one meets a recorded row and gets a
[commit conflict](../compiler/graph.md#commit-conflicts). Successful recording clears
the target; a rejected record keeps it available for repair. In a `generate` serving,
editing a recorded entity again starts with `begin_generation`, including a repair a
human requested when no
generation goal is owed. A serving pinned to a goal keeps that goal's ownership scope.
Writable native and hosted chat enable these file tools by default. Reads and writes
remain inside the selected project's file guards. A chat writes a recorded file without
a claim, and the reply names its `owner`
([conversational repairs](../compiler/tools.md#conversational-repairs)). Execution uses saved
tasks; no host shell is exposed. Browser and read-only chat keep their smaller toolsets.
The `bind`, `generate`, and `verify` goals on the board are the same rows these
lifecycles claim: resolving a row resolves its goal. Each task row carries the goal's
`ready` flag and, when it is not ready, `blockedBy` with the board's reason; when every
row is gated the list's `next` names the release that opens them (`jazyk release
generate`), since a Codex session read a fully gated list and learned the command only
from the refusal that followed; `generation_tasks` carries a `staleNote` when rows
went stale since their last run (a shared test file or implementation file changed
under a generation), since their generate goals return only after `run_tests`
re-baselines them and a Codex session saw entities appear in the list it had read as
complete. An empty generation list does not assert that a deliverable exists.
Missing or stale requirement bindings open development work on their owning entity.
The agent creates source and tests together through `begin_generation` and records
their criterion declarations in the manifest. Binding remains an explicit lifecycle
for existing code and tests or deliberate test-first work. Discovery lists the work currently derived by the board.
It never substitutes for file inspection or verification. Also,
`begin_generation` refuses an entity whose goal is not ready (`not-ready`, the same
reason). Generation waits for graph and criterion readiness, then completes source
and current requirement bindings together
([readiness](../compiler/goals/generate.md#readiness)).

For one owner's combined queue, call `binding_tasks` with a canonical
`entity` and `includeProgress: true`. The response counts Bind, Generate and
Verify rows from the same board. It reports ready, release-gated and other
blocked counts with the board's reasons, and gives both the committed and input
preview generations. A zero count means no row is owed at that stage. A Generate
row with reason `incomplete-bindings` is provisional. That reason alone does not
block implementation.

To review an exact binding cohort on a standalone native serving, call
`begin_binding` with `entity` and `requirements` (1–20 distinct canonical
requirement IDs). All rows must be ready Bind goals led by that owner on the
current committed graph. Send this selector alone. If any row fails admission,
the call returns the mismatches and opens no cohort. Success returns the rows
in request order, one bind skill reference, and common deliverable, source and
test conventions under `shared`. This opening is for existing evidence and
does not acquire a file-writing lease.

A stable committed owner mismatch can refuse the whole request before
release, input preview or readiness derivation. In that case `checked`
names the checks this response performed and `readinessDeferred` lists
the other requested rows by index and ID. Resubmit a structurally valid
roster for full admission.

Record each row with ordinary `record_binding` arguments and the row's
`bindingFence`. Each write uses the normal evidence validation. A fence covers
the store and generation, current source inputs and source settings, exact
requirement and criteria evidence, and the prior binding row. If any changes,
reopen the affected row before recording. A different row recorded from the
same cohort does not consume this row's fence. Check scoped progress after a
lost record reply before attempting another write. A fence is a concurrency
check, not a release or authority to execute tests.

For runtime-checked evidence, send `testRunId` with the cohort row's
`bindingFence` to `record_binding`. Use a finalized local Jazyk saved-task
run. The headline and all criteria must be programmatic cases of that one
task. The task definition, working directory, frozen project inputs and
selected artifacts must still match. Jazyk checks the complete report for
one matching case per selector and requires the supplied verdict to agree.
A suite receipt can support independent rows. Run it before opening a
cohort if execution also refreshes existing ledger rows.

An input change refuses the receipt-backed write as `stale-test-evidence`.
Rerun the suite. A current row fence remains usable after a receipt refusal.
Malformed, incomplete, missing or ambiguous receipts are refused. An
accepted reply includes `testRunId` and `inputDigest`. The ledger records
observed input hashes and run evidence.

The receipt trusts Jazyk's local runtime records, the configured task, and
the test's asserted behavior. It proves the retained run result for those
inputs. Selection of the correct test for a criterion remains the binding
worker's responsibility. Bindings without `testRunId` keep the existing
external evidence contract. The caller is responsible for running the
declared test and reporting a verdict for the current files.

A local Podman task can declare exact `receipt_inputs` for a
[report-only run](../compiler/task-runtime.md#report-only-binding-runs).
Submit the retained run ID with the row fence. The binding must name only
test artifacts and implementation files present in the sealed input. A change
to any selected file requires a fresh run.

Binding replies and `verification_tasks(filter: "all")` expose
`evidenceProvenance` for the headline and each criterion. Each entry
reports its `kind`:

- `runtime-sealed` identifies a validated binding receipt with `runId`
  and `inputDigest`.
- `caller-reported` identifies a verdict supplied by a tool caller.
- `engine-observed` identifies a verdict produced by Jazyk's verification
  or task report import under its existing execution contract.
- `untracked` indicates no persisted origin for the verdict, including
  older rows.

Jazyk records the origin when it replaces a verdict and clears the origin
when it discards that verdict. It carries the origin with a verdict kept
across an unchanged binding. Evidence text and selectors do not determine
origin. Verdict freshness and `verified` retain their existing rules.

Verification: `run_tests` executes recorded programmatic tests (the build first, then
the commands) and records verdicts as a side effect. `llm` rows go through
`begin_verification` for the criteria and `record_verdict` for the judgment.

E.g. the loop after a docs edit:

```
await_changes → {changedDocs: [docs/orders.md], graphStale: true, board: {open: 2, blocked: 0}, ...}
goals → {generation: 412,
         goals: [{goal: g:place-anchors:docs/orders.md, kind: place-anchors, class: compile,
                  mandatory: true, ready: true},
                 {goal: g:reconcile-section:docs/orders.md#/orders/holds, kind: reconcile-section,
                  class: compile, mandatory: true, ready: false,
                  blocked: "alignment pending for docs/orders.md"}],
         batches: [{batch: b412-1, goals: [g:place-anchors:docs/orders.md], executor: embedded}]}
begin_goals {batch: b412-1}
  → {batch: b412-1, goals: [g:place-anchors:docs/orders.md],
     instructions: <the assembled prompt>, package: <section changes, proposals with candidates>}
(agent stages place_anchor / orphan_anchor, then mark_goal_done ...)
done → {committed: true, generation: 413,
        next: {batch: b413-1, goals: [g:reconcile-section:docs/orders.md#/orders/holds]}}
begin_goals {batch: b413-1}
  → {batch: b413-1, goals: [...], instructions: <...>,
     package: <the dirty section with its diff, its entities as stubs, stale anchors>}
(agent stages upsert_requirement / set_coverage, then mark_goal_done ...)
done → {committed: true, generation: 414,
        opened: [g:rejudge-pair:req:orders-6~req:payment-9, g:review-entity:ent:order],
        next: {batch: b414-1, goals: [g:rejudge-pair:req:orders-6~req:payment-9,
                                      g:review-entity:ent:order]}}
... judgment batches the same way; the cone settles and its GC goal is next:
done → {committed: true, generation: 415, next: {batch: b415-1, goals: [g:declare-edges:req:orders-6]}}
... last done → {committed: true, generation: 418,
                 verdict: {state: converged, blocked: 0, optional: 0},
                 ready: {generate: [ent:order]}}
binding_tasks → [{requirement: req:orders-6, reason: requirement-changed}]
begin_binding {requirement: req:orders-6} → package (statement, quote, entity, context)
(agent finds the test, sees it assert the old value, rewrites tests/orders.rs)
record_binding {requirement: req:orders-6, files: [src/orders.rs], test: {...}, verdict: fail}
  → row failing; ent:order is generation work
begin_generation {entity: ent:order} → package (carries the bound tests)
(agent edits src/orders.rs with its own tools until the bound test passes)
record_generation {entity: ent:order, factHash, manifest} → ledger updated
run_tests → build + commands run, verdicts recorded
```

A fix-fail-reverify cycle is self-terminating: editing a deliverable file re-stales
exactly the rows whose files hash moved, and the pending list shrinks monotonically
once tests pass. [`jazyk ripple docs/orders.md`](./cli.md#jazyk-ripple) replays the
whole cascade afterward, one line per journal entry.

Generation and verification over MCP: Generation and verification over MCP expose the binding, delivery and verification evidence workflows supported by each serving.

## Transcripts

Every serving leaves a transcript: one JSON-lines file under `<set-id>/trace/` in the [log directory](../compiler/jazyk-folder.md#logs)
(`<ts>-mcp-cli<pid>.jsonl`; the file opens at server start, before the client
introduces itself, so the stem carries the process id, not the client name), one
`toolCall`/`toolResult`/`toolError` event per call
with condensed payloads, labeled by the open batch's id when one exists (`b412-3`)
and by the serving otherwise. The same format the compile trace writes
([trace events](../compiler/sessions.md#trace-events)), so an MCP session is
reviewable beside a build: what an agent asked, what it was told, and where it
stumbled.

## Reads and locking

Reads load the persisted graph from the out directory (see
[storage layout](../compiler/graph.md#storage-layout)). The server never compiles on
its own. If no graph exists yet, the compile toolset offers the board (a first build
is a board where every section is unprocessed); the other toolsets answer with
guidance to compile first. `report_feedback` answers either way: it writes only the
feedback log, never the graph.

Graph readers read the generation counter, load the node files, and retry if the
counter moved mid-read. Graph snapshot reads use no graph write lock. MCP receipt
handling can acquire a separate open-work metadata lock. Writers serialize changesets
on the graph write lock even when a compile runs beside the server. See
[concurrency](../compiler/graph.md#concurrency).

## Stop fence

An internal worker serving accepts `--cancel-file PATH`. The runner creates this
attempt-specific file before stopping the worker. Once it exists, tool calls are
refused and end of input retains staged work. Ordinary session end also retains
work without implicit commit. A subsequent build uses new session fences.

## Project integration context

Initialization names the project filesystem root used by the serving. This root
can differ from an external agent's working directory. Project file tools take
project-relative paths even when errors display absolute paths.

Every serving exposes read-only `project_context`, without a document-set ID.
The initialize instructions include the same context. ACP consumes these MCP
instructions too. Context identifies the project, repository URL, selected branch,
default branch, base commit, local changes, and available integration actions.
Unknown values remain null. Context never contains credentials or grants approval
to push, merge, dispatch, or deploy. Call `project_context` to refresh it.

Cloud supplies context from the authenticated project's current GitHub binding and
workspace. Native clients connected to Cloud use that same project-scoped adapter.
A local serving reads local Git metadata without contacting a remote. Each Git
query has a five-second limit, takes no optional locks, and never runs a
configured filesystem monitor. A query past its limit leaves its value null.
Browser-only projects report that no GitHub integration is attached. A metadata failure is
reported as unavailable, never as proof that the project is unlinked.

## Recoverable changesets

`begin_goals` returns a stable `workId` with the `ownerToken` and the `epoch` of its owner.
A `done` that began the next batch returns those of that batch. Other replies leave them
out, and carry `warnings` and `conflictNotices` only when there are any. Each accepted staged
call persists before its reply. Disconnect, HTTP shutdown, EOF and Stop retain work without committing.
The owner resumes with `begin_goals({workId, ownerToken})`. Discovery exposes `open_work` and
`read_open_work`. Expired work is explicitly adopted or discarded; active foreign
work cannot be discarded. `abandon_goals` explicitly discards own work.

A record that cannot be read blocks nothing else. `open_work` lists the others and names it
under `damaged` with the reason, and `discard_open_work` removes it. An engine that ran out
of disk space once left three empty records, and no tool could list or remove any of them.

The lease of a serving can run out while it holds its batch, e.g. when the machine slept.
Its next call renews the lease and goes on, as long as nobody adopted or discarded the work.
When somebody did, that call answers `open-work-owner` and the serving forgets the batch, so
`begin_goals` opens other work. Resuming or discarding work that the serving holds replaces
or drops its batch. One piece of work is never open twice.

A staging overlap succeeds with an immediate warning naming the other work. The
warning says that if the other work commits first, the later commit reports any
merge conflicts. Disjoint fields merge and the later writer wins overlapping
fields, subject to integrity gates. `done` returns structured overwrite details.
Other affected open work receives notices on its next reply and at completion.

Clients may identify the conversation in initialize `_meta.jazyk` with
`conversationId`, `sessionName`, and `parentAgentId`. Persisted work carries this
identity alongside worker/client and available host/PID information. These fields
are attribution data and grant no permissions. Resume uses the private owner token
from the opening reply; discovery and warning replies never disclose that token.
