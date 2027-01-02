# ACP

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

Jazyk speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP) and
sits between ACP clients and ACP agents. An ACP client is an editor or IDE (Zed,
JetBrains, or jazyk's own [GUI](./gui.md)). An ACP agent is a coding agent (OpenCode,
Claude Code through `claude-agent-acp`, Codex through `codex-acp`, or jazyk's
[embedded agent](#the-embedded-agent)).

Native compilation, [binding](../consumers/bind.md), [generation](../consumers/gen.md),
verification judgment, and ACP chat use sessions with a configured agent. The
`[acp]` profile or an [executor](#executors) override selects the agent.
Browser and scoped-workspace workflows run the
[embedded agent runtime](../compiler/agent-runtime.md) in process.
[MCP](./mcp.md) supplies session tools and serves agents that connect directly.

## Roles

Jazyk takes both protocol roles, depending on the direction:

- Client of the downstream agent. For native automated work and ACP chat in the GUI,
  jazyk spawns the configured agent as a subprocess and drives it. It creates
  sessions, sends prompts, and consumes the update stream. ACP agents cannot create
  sessions or send prompts, so the automated path must own the client side.
- Agent toward the IDE. `jazyk acp` is a stdio process an IDE spawns like any other
  ACP agent. It proxies to the downstream agent and adds jazyk on the way through:
  tool injection, doc edit translation, build status. See [the IDE proxy](#the-ide-proxy).

An ACP build process holds one connection per downstream agent it drives, with
several sessions open on it: worker sessions up to the profile's `max_sessions`,
chat and follow sessions beside them. Nothing arbitrates between processes: a CLI run
beside a GUI works the same board, and commits synchronize them
([concurrent work](../compiler/control-plane.md#concurrent-work)).

## Agents

The downstream agent is a named profile in the [`[acp]` settings](../compiler/project-settings.md#acp).
The default profile is `embedded`. Agent choice is configuration only; nothing in
jazyk is specific to any agent.

A profile names a command, arguments, extra environment, and whether jazyk must serve
file tools to it (`serve_files`, for agents that bring no editor of their own).

Some profiles are built in, so naming them is enough (`[acp] agent = "claude"`):

| name | agent | command |
|---|---|---|
| `embedded` | jazyk's [embedded agent](#the-embedded-agent) | `jazyk agent` |
| `claude` | Claude Code | `npx --yes @agentclientprotocol/claude-agent-acp@0.99.0`, with `CLAUDECODE` cleared |
| `codex` | Codex | `npx --yes @agentclientprotocol/codex-acp@2.4.0` |
| `opencode` | OpenCode | `opencode acp` |

The adapters are pinned to the versions whose steering contract the host knows
([steering](#steering-adapter-compatibility)). An `[acp.agents.<name>]` table with a `command` in
the project or the global config shadows the built-in profile of the same name. A
table without `command` (e.g. one that sets only `max_sessions`) keeps the built-in
launch ([ACP settings](../compiler/project-settings.md#acp)). A
shadowed built-in is easy to forget (an old adapter, a forced model the account no
longer serves), so [`jazyk init`](./cli.md#jazyk-init)
and `jazyk acp` at startup (on standard error, into the IDE's agent log) name the file
whose table shadows it.

### Switching agents

The Jazyk proxy owns a stable client conversation ID. The model picker selects
its chat provider and model through standard ACP session configuration. Choices
include `setup` (shown as `[Configure]`), `cloud` (Jazyk Cloud), available ACP agents
such as `claude` and `codex`, and configured endpoint models. Actual model IDs
reported by an ACP agent appear as `<agent>/<model>`. Names are never invented.

Selecting a choice changes the current conversation. `/agent NAME` remains an
alias for selecting that agent in the current conversation. `/model CHOICE` uses
the same picker choices. Neither command changes shared compiler configuration
or the default agent of other conversations. An active turn must finish or be
cancelled before switching. Failed switching preserves the previous route.

The proxy opens a new downstream session when crossing providers. It carries the
most recent 65,536 characters of completed transcript as clearly marked context on
the next human turn, without
replaying old prompts as new work. Switching and model discovery make no inference
request. Requests and notifications remain scoped to their originating backend;
late updates from a replaced session are ignored. Permission and filesystem
requests retain the client's existing approval path.

Chat provider setup is separate from compiler `[llm]` defaults. A fresh chat with
no explicitly configured chat provider selects `[Configure]`. It does not expose the
compiler's Ollama or LocalRouter models as chat choices. This choice only supports
provider configuration and picker changes; it cannot run project commands or
forward work to a model.

Cloud is always a picker choice. Its first human message opens browser sign-in
when no valid Cloud grant exists. Discovery and picker changes never open a
browser. Endpoint credentials are entered in the browser setup form, never chat.
Cloud and endpoint credentials coexist in the private machine chat-provider file.
An authentication rejection explains which provider needs setup, offers the setup
flow and does not describe a 401 as a transient error.

ACP chat provider setup: ACP chat provider setup configures the native chat provider and selects conversation-specific routes without starting inference.

### Claude Code

Claude Code runs as an ACP agent through the `claude-agent-acp` adapter. The
built-in `claude` profile is equivalent to:

```toml
[acp.agents.claude]
command = "npx"
args = ["--yes", "@agentclientprotocol/claude-agent-acp@0.99.0"]

[acp.agents.claude.env]
CLAUDECODE = ""
CLAUDE_CODE_THINKING_DISPLAY = "summarized"
MCP_TOOL_TIMEOUT = "1800000"
```

What the adapter does that a session must account for:

- The built-in profile requests summarized thinking for ACP clients. When the
  adapter emits a thought chunk, jazyk forwards it to the client. To omit summaries,
  use a custom `claude` launch profile as above with
  `CLAUDE_CODE_THINKING_DISPLAY = "omitted"`. Keep `CLAUDECODE` empty in that profile.
- Claude Code refuses to start inside another Claude Code session. Every process a
  Claude Code session spawns carries `CLAUDECODE=1`, jazyk included when an agent
  drives it, and the adapter's Claude Code inherits it. The refusal reaches jazyk as
  `session/new` answering `Query closed before response received`; the reason is
  on the adapter's stderr (`Claude Code cannot be launched inside another Claude
  Code session`), which the session failure quotes. The profile clears the
  variable, which is what Claude Code itself says to do. A profile written by hand
  takes `env` as a subtable, as above; an inline table on the `env` key is not read.
- Claude Code ends a tool call over HTTP after 60 seconds. `MCP_TOOL_TIMEOUT` raises
  that to 30 minutes, in milliseconds, which is the longest that one recorded
  [command](../compiler/graph.md#budgets-and-thresholds) runs. The wait for a slow commit of
  a large project ends with its answer then.
- Its `initialize` reply advertises `mcpCapabilities: {http: true, sse: true}`, so
  worker sessions on this profile get the serving over
  [MCP over HTTP](./mcp.md#mcp-over-http). With the variable cleared the adapter
  creates sessions over either transport; `JAZYK_ACP_MCP=stdio` pins the other.
- It asks the client for permission before every tool call, jazyk's tools included,
  unless its permission mode bypasses that. Worker sessions answer by rule, and chat sessions do
  so for jazyk's own bookkeeping
  ([permissions](#permissions)), so no Claude Code flag or setting is needed for
  jazyk tools to run. The adapter reads the user's Claude Code settings (`user`,
  `project`, `local` sources), so a rule there applies too.
- It needs a logged-in Claude Code on the machine (the adapter's auth method is the
  terminal login). `CLAUDE_CODE_EXECUTABLE` in the profile's `env` points it at a
  specific `claude` binary.
- The host advertises `fs.readTextFile` and `fs.writeTextFile` and answers both
  against the project root, and the adapter routes Claude Code's Read and Write through
  them. The routing is not consistent: a novel's bind run saw five of its reads and one
  of its writes fail inside the adapter with `No such tool available: Read` while the
  others succeeded, and the model recovered through Find and the jazyk tools. This is
  the adapter's, not a missing capability; dropping the advertisement would break
  [doc edit delegation](#doc-edit-delegation), and `serve_files` is for agents with no
  editor of their own.

ACP agent profiles: Named ACP profiles define launch commands, environment, file-tool availability and launch precedence.

### Lean Claude sessions

A Claude Code session starts with the tools, the MCP servers, and the instructions of a
coding agent. A batch of graph goals needs none of them, and every request of the session
carries them. So jazyk asks the adapter for less when a session works such a batch, and
when it answers one question without tools. The options travel in
`_meta.claudeCode.options` of `session/new`:

- `tools: []`: no tool of Claude Code. The batch's tools are jazyk's own.
- `strictMcpConfig: true`: no MCP server beside the one that the session lists.
- `promptSuggestions: false`: no request for a suggestion after the turn.
- `env`:
  - `CLAUDE_CODE_DISABLE_CLAUDE_MDS = "1"`: no `CLAUDE.md`. Those files instruct a coding
    agent, and the session prompt says what the batch needs.
  - `CLAUDE_CODE_DISABLE_AUTO_MEMORY = "1"`: no memory of other sessions.
  - `CLAUDE_CODE_PROMPT_CACHE_TTL = "5m"`: a worker session never rests for five minutes, and
    the cache that lasts an hour costs more to write.

A variable that the profile's `env` sets keeps the profile's value. The user's login, model,
and settings stay as they are. Jazyk knows the adapter by the name in its `initialize`
reply, so a profile of any name that starts it gets lean sessions.

A session that binds, generates, or verifies gets the whole coding agent, because it reads
and writes files. So does a [chat session](#chat-sessions) and an
[answer session](#answer-sessions).

## Executors

The `[acp]` profile is the executor for every session unless an override names
another. The [`[executors]` settings](../compiler/project-settings.md#executors) map
a goal kind or a goal class to a profile, so extraction can run on a cheap agent
while GC judgment runs on the strongest one available. E.g.:

```toml
[acp]
agent = "embedded"

[executors]
gc = "claude"                    # every GC goal kind
reconcile-section = "embedded"   # one compile goal kind
```

Resolution per goal kind, first match wins: the `--agent` flag, `JAZYK_ACP_AGENT`,
`[executors].<kind>`, `[executors].<class>` (`compile` or `gc`), `[acp] agent`, the
built-in default (`embedded`). The flag and the variable name one agent for the whole
run and outrank the table, so a one-off run on another agent needs no settings edit.
The [control plane](../compiler/control-plane.md#executors) owns the resolution. The
rules it obeys:

- A [goal batch](../compiler/reconciler.md#batching) resolves to one executor. The
  scheduler resolves the executor per kind before it batches and never groups goals
  whose kinds resolve to different profiles into one batch, so a worker session is
  created against exactly one agent.
- A GC goal whose cone settles joins the running session only when its executor is
  the session's agent. Otherwise it waits for its own session, which the scheduler
  creates later.
- Chat sessions, answer sessions, and follow sessions use the `[acp]` agent. The
  overrides apply to goal work only.
- Per-kind and per-class token costs land in `build.yaml` (`costs.by_kind`,
  `costs.by_class`), so the choice is informed by what each kind spends. The resolved
  executor is recorded on the session's trace (`batchStart`, `sessionStart`) and on
  the worker record the control plane writes for the session.

## The embedded agent

`jazyk agent` exposes the shared [GDK runtime](../compiler/agent-runtime.md) over
ACP stdio. It uses the configured model, the MCP servers supplied by the client,
and, outside worker sessions, the project's and the user's
[agent context](./agent-context.md). It does not import the Goose application
facade.

- `initialize` advertises the supported ACP and MCP capabilities. It does not
  advertise MCP over HTTP, so jazyk's own sessions keep the stdio serving, but
  `session/new` accepts HTTP entries.
- `session/new` connects to the supplied MCP servers, stdio or streamable HTTP,
  through the maintained Rust SDK. A session whose `_meta.jazyk.purpose` is not
  `worker` also reads the session `cwd`'s
  [instructions](./agent-context.md#instructions),
  [MCP servers](./agent-context.md#mcp-servers), and
  [skills](./agent-context.md#skills). Server instructions, then project
  instructions, then the skill list enter the session before the first human
  prompt. A worker session reads none of them.
- `session/prompt` executes the GDK operation pipeline with native tool calling.
  Tool results, reasoning, usage and call identities remain structured. Worker
  turns stop after a successful `done` commit. Conversational turns retain their
  reply. Failed tool calls remain visible and cannot bypass compiler gates.
- Session configuration retains the existing model selector and stable option ID.
- `session/cancel` stops new inference and tool dispatch. Already dispatched
  effects retain their actual result or an explicit uncertain outcome.
- `session/close` releases the session and closes its MCP clients. The serving's
  existing finish and discard rules remain authoritative.

Provider errors end the prompt with a refusal and an actionable message. They do
not close the ACP connection or unrelated sessions. Panics are contained at the
host boundary. There is no text tool codec or automatic native-tool downgrade.
Injected MCP servers must expose unique tool names within one session. Session
creation refuses an ambiguous name among client-supplied servers before any tool
can execute. A discovered server that collides, fails to start, or is untrusted is
skipped with a warning instead.

The generic [agent prompt](../compiler/goals/prompts/runtime/embedded-agent.md) remains a
Jazyk payload. MCP supplies the domain prompt and tools. IDE-mediated edits still
pass through the existing proxy and workspace contract.

The generic payload guides conversational and worker turns. The agent prefers
guarded replacements when editing existing files through file tools. Each accepted
write preserves unrelated existing content, including when cancellation follows it.
An existing complete file is never replaced with a prefix intending to append the
rest later. A complete rewrite includes the whole file in one call. Append is
limited to append-oriented artifacts or new output that cannot fit one call.
These file-tool instructions do not change generation's
[buffered FILE replies](../consumers/gen.md#dense-entities-generate-in-parts).

ACP embedded agent: The embedded ACP agent adapts the shared runtime to the ACP session lifecycle, MCP connections, model selection and ACP child-turn updates.

### Choosing a model

The protocol carries the choice: an agent may return `configOptions` from
`session/new`, and the client sets one with `session/set_config_option`. A select
option in the `model` category is what an IDE renders as a model picker.

The IDE proxy offers the unified [chat choices](#switching-agents). Endpoint models
come from that explicitly configured chat endpoint's `/models` listing, with the
configured model as fallback. ACP agent models appear after selecting that agent,
using the actual model IDs it reports. Discovery sends no prompts. Other options,
including permission modes, remain owned by the current downstream agent.

The standalone embedded agent exposes only its endpoint models. Worker sessions
use compiler LLM settings; human chat uses machine chat-provider credentials.
Changing the human chat choice never edits `jazyk.toml`.

### Sub-agent updates

A chat session of the embedded agent offers the [agent tools](./subagents.md#agent-tools).
A worker session does not. Each sub-agent turn runs on its own thread with its own
connections to the session's MCP servers, so it gets its own serving. The sub-agent
lives inside the agent process and has no ACP session of its own. Its traffic
travels on the parent's session:

- Every `session/update` of a sub-agent is sent on the root session with
  `_meta.jazyk.agent`: `{id, parentId, depth, title, task, write}`. `id` is the
  sub-agent's id in the agent process. `parentId` is the root session's id or a
  parent sub-agent's id. A turn its parent started ends inside the parent's turn,
  so its updates arrive while the root session's prompt is active. A turn a person
  started ([prompting a sub-agent](./subagents.md#prompting-a-sub-agent)) can run
  while the root session has no prompt, and its updates arrive between prompts. A
  client reads the root session's updates between prompts too.
- A turn starts with a `user_message_chunk` carrying the turn's prompt and
  `_meta.jazyk.agent.turn: "started"`.
- A turn ends with a `usage_update` carrying `_meta.jazyk.agent.turnEnd`:
  `{stop, result: {status, text}}`. `stop` is `end_turn`, `cancelled`,
  `max_turn_requests`, or `error`.
- A result delivered to a parent is a `user_message_chunk` with
  `_meta.jazyk.input` carrying `source: {agentId}`, like any
  [delivered input](#steering-active-turns). A result delivered to an idle parent
  is sent between prompts. When the parent is a sub-agent, the update also carries
  the parent's `_meta.jazyk.agent`.

The client talks to a sub-agent through `_session/steering` on the root session,
with `_meta.jazyk.agentId` naming the sub-agent:

- Text steers the running sub-agent turn and answers `injected`.
- Text to an idle sub-agent starts its next turn and answers
  `{"outcome": "started", "turn": "<id>#<n>"}`. A [limit](./subagents.md#limits)
  answers an error that names it.
- `_meta.jazyk.cancelAgent: true` stops the sub-agent and its descendants.
- `_meta.jazyk.deleteAgent: true` stops the sub-agent and its descendants and
  removes them from the tree.

Cancelling or closing the root session stops every running sub-agent of its tree.

The [GUI](./gui.md#agents) shows each sub-agent as a chat session with its tree
fields and routes the session's inputs and stop through these requests.

### Claude transcript forwarding

The IDE proxy opts in to the flattened Claude sub-agent transcript on each
downstream `session/new` for the `claude` profile. It fills
`_meta.claudeCode.options.forwardSubagentText` with `true` when the option is
absent. Explicit values and other Claude options pass through. The Claude adapter
also honors its own negotiated transcript capabilities and can emit tagged live
updates independently of the session option.

The proxy reads `_meta.claudeCode.parentToolUseId` on Claude text, thought, tool,
and plan transcript updates. A valid marker identifies a child by
`<root-session-id>/claude/<parent-tool-use-id>`. The proxy adds the child ID and
proxied root `parentId` under `_meta.jazyk.agent` and keeps the adapter's metadata.
The root ID groups flattened transcripts. The adapter marker does not describe a
child's depth, title, task, or write scope. Child text stays in the update record
and is excluded from the root answer used for conversation continuation.

Only the native embedded launch accepts Jazyk child targets. The proxy rejects a
`_session/steering` request with `_meta.jazyk.agentId` on external backends before
recording a user message or sending the request downstream. Embedded child input
uses the embedded child transcript. `cancelAgent` and `deleteAgent` require a
nonempty string `agentId`. Root steering keeps its existing protocol.

## Sessions

Three session kinds, all the same protocol:

- Worker sessions: created by jazyk for one [goal batch](../compiler/reconciler.md#batching).
  One [session](../compiler/sessions.md) per batch, so the session keeps a fresh,
  focused context and a retry starts clean. Worker sessions run up to the
  profile's `max_sessions` at once, and commits synchronize them
  ([concurrent work](../compiler/control-plane.md#concurrent-work)).
- Chat sessions: created by a user in the [GUI chat pane](./gui.md#chat) or from an
  IDE through the proxy. The agent gets the `chat` toolset: the read tools, the
  compilation, binding, generation, and verification lifecycles, the
  [dual-write tools](#dual-write-tools), `update_diagnostic`, `answer_diagnostic`,
  and the [project tools](#project-tools). Compiler writes require an open goal batch.
  A chat session of the embedded agent can also start
  [sub-agents](./subagents.md), which appear as chat sessions with a parent
  ([sub-agent updates](#sub-agent-updates)). An external agent uses its own
  sub-agents.
- Follow sessions: read-only mirrors of worker sessions, so a person can watch
  automated work as it happens. In the GUI they appear in the chat pane beside chat
  sessions. Toward IDEs they are served through [session list mirroring](#mirroring-into-ides).

### Session store

A conversation about a project is part of that project's working state, so it is kept
with it: one JSON-lines file per chat session under `<set-id>/sessions/` in the project's
[log directory](../compiler/jazyk-folder.md#logs), a metadata line
first (id, cwd, agent, start) and then one record per thing said. Both frontends write
it, so a conversation started in an IDE and one started in the GUI pane are the same
kind of object in the same place.

Most agents keep sessions globally under their own home directory, keyed by the
working directory (`~/.claude/projects/<munged cwd>/`, `~/.codex/sessions/`, a SQLite
table with a directory column). Jazyk keeps them per project too, in the project's own
log directory beside its traces and feedback, never in the repository: a conversation
is private to whoever had it, and it would conflict at every merge.

What the store serves:

- `session/list` answers with the recorded conversations, newest first, each with the
  first line of its opening prompt as `title` and its last activity as `updatedAt`.
  A client renders that as a history row; without the timestamp the row cannot be
  placed in time. The [mirrored runs](#mirroring-into-ides) follow the conversations
  in the same list.
- A conversation is named the moment it has a first prompt: jazyk pushes
  `session_info_update` with the title rather than making the client wait for the
  next listing.
- `session/load` replays the conversation as `user_message_chunk` and the agent's own
  recorded updates, then answers, because the response is the protocol's
  end-of-replay signal.
- The proxy restores its stable conversation ID and recorded chat selection. It
  creates a fresh downstream session, replays the store to the client, and carries
  completed conversation context on the next human prompt. It never forwards the
  proxy's ID as an agent's native session ID. A missing transcript still loads,
  with a note saying it starts fresh.
- After any load, the proxy re-advertises the [slash commands](#slash-commands) and
  the store keeps appending to the same conversation file, so a reopened session
  behaves like the one it continues.

ACP conversation replay and steering: ACP conversation replay and steering identify, list, reload and append client transcripts and negotiate ACP steering delivery.

## Worker sessions

The automated path. For each goal batch the runner:

1. Resolves the batch's [executor](#executors) and creates a session on that agent
   whose `mcpServers` list one entry: `jazyk mcp` with the batch's toolsets and the
   spawning flags (`--only <batch>`, `--packaged`, `--ephemeral`, `--build-token`;
   see [MCP into sessions](./mcp.md#mcp-into-acp-sessions)). The batch id
   (`b<generation>-<n>`) names the session, its registry entry, and its trace label. The
   toolset is the union of what the batch's goal kinds need
   ([toolsets](../compiler/sessions.md#toolsets)).
   The entry's transport follows the agent's `initialize` reply, decided once per
   agent when its host starts:
   - Stdio is the default: the entry names the command and the agent spawns it.
   - HTTP when the reply advertises `mcpCapabilities.http`: jazyk starts one
     [MCP over HTTP](./mcp.md#mcp-over-http) server for the session (loopback, a
     random port, a per-session bearer token in the entry's headers) and lists it as
     an `http` server. The server stops when the session closes.
   - Protocol version 1 has no stdio flag (the transport is mandatory on paper), so
     an agent that advertises HTTP is taken at its word. `JAZYK_ACP_MCP` pins the
     choice for a run (`stdio` or `http`;
     [environment tuning](../compiler/project-settings.md#environment-tuning)).
2. Prompts with the batch's contract itself: the
   [assembled session prompt](../compiler/sessions.md#the-prompt) (the agent
   contract, the active skills, the project block, the goals block, the
   [loaded set](../compiler/context.md#the-loaded-set), and the protocol line
   naming the batch) travels as the session prompt (a prompt is what a model reads
   best). A batch of graph goals is
   [open from the start](./mcp.md#the-open-batch-of-a-build). A session with a
   ledger batch opens it, and `begin_goals` answers with a short ack (`--packaged`).
   Binding and generation packages ride the `begin_*` reply instead. The prompt
   source is the same assembly either way; only the channel differs.
   [`jazyk preview`](../compiler/sessions.md#preview) prints exactly the text this
   step sends.
3. Reminds once when the prompt ends in prose: an agent that answers without tool
   calls ends its prompt by design, so when the prompt ends, the batch has not
   committed, and the watchdog did not fire, the runner sends one follow-up prompt in
   the same session ("the goals are not resolved; continue with tool calls, finish
   with `done`"). It names the goals that are still open. A goal that the session resolved
   and that opened again is the next session's. So is an optional goal that the commit of the
   session left open. The journal says what the session resolved, so
   the runner derives the board only for a goal that is missing there. The agent stays generic;
   the client owns the reminder. One reminder per batch; a second prose ending is a failed session.
4. Consumes the update stream and translates it into
   [trace events](../compiler/sessions.md#trace-events): message and thought chunks
   become model text, `tool_call` and `tool_call_update` become tool rows, usage
   updates accumulate into [the token count](#what-a-session-used), and `mark_goal_done` and
   `mark_goal_failed` calls become `goal` events carrying the justification or the
   reason. The trace, the transcript, and the GUI panels do not care which agent ran
   the session. So a tool row shows the tool, the arguments, and the reply as Jazyk has them,
   e.g. `upsert_entity` for `mcp__jazyk__upsert_entity` of Claude Code and for
   `mcp.jazyk.upsert_entity` of Codex. The row of a call that begins with an empty input waits
   for the whole input, because Claude Code streams it: every call of a Claude session once
   stood as `{}` in the trace.
5. Closes the session and waits for teardown. A successful `done` commits the
   changeset. Session close or cancellation retains accepted staged mutations for
   [explicit recovery](./mcp.md#recoverable-changesets).
6. Reads success from the store, never from the agent's word: the commit happened
   inside the MCP serving under its own gates, so the runner attributes the journal
   entries between the session's start and end generations to the batch, and every
   goal in the batch must have been resolved (`mark_goal_done` accepted at commit)
   or failed with a reason. A goal the session neither resolved nor failed parks
   ([resolving, failing, parking](../compiler/sessions.md#resolving-failing-parking)).
   A session whose batch did not land is a failed session, whatever the agent said.
   A retry is a fresh session; its claim on the same batch is re-entrant, so its own
   earlier attempt never blocks it.

A session that goes silent is cancelled after an idle timeout (`JAZYK_ACP_IDLE_TIMEOUT`,
default 1800 seconds). Cancellation follows the protocol: pending permission requests
are answered `cancelled`, then `session/cancel` goes out. The stop fence releases the
live attachment and retains staged work. A lost agent's heartbeat expires so retained
work can be recovered. The same timeout bounds the calls the host waits on
synchronously: an agent that does not answer `initialize`, `session/new`, or
`session/close` within it fails that call with a message naming the wait, instead of
holding the build. The session's own task on the host waits for the `session/close`
answer under the same timeout and then drops the session, so a wedged agent holds no
session on the host after the caller has moved on.

A host process that dies would otherwise take every later session with it: session
creation and prompts fail with `acp host is gone`. The runner treats that as the
host's death, not the batch's: the cached host is dropped, the next session (a batch
retry included) spawns a fresh one, and only a spawn that fails again fails its batch.
An agent that answers `session/new` with an error takes the host driver with it (the
client library treats the error as fatal to the connection), so the session's failure
carries the agent's error and the last lines of the agent's stderr:
`session: acp host for claude ended while creating a session: <the error>; agent
stderr: <its last lines>`. A driver that ends during a prompt (an agent refusing on
its usage limit does this) fails that prompt the same way, `acp host for codex ended
during the prompt: <the error>`, so the session's failure names the limit and the
[breaker](../compiler/reconciler.md#escalation) trips at once; only a host that
vanished without a word reads `acp host dropped the prompt` (a novel run once parked
158 goals behind that line while the agent had said "You've hit your usage
limit"). The host keeps those lines for exactly this: an agent's
refusal is usually explained only there.

ACP worker sessions: ACP worker sessions configure and run goal workers through the ACP bridge with scoped prompts, transport and outcome recovery.

### What a session used

An agent can say what a turn used in its answer to `session/prompt`. Jazyk reads:

- `usage`: the tokens of the whole turn. `totalTokens` is what the session spent, and
  `cachedReadTokens` is the part of it that came from the prompt cache. Without a total,
  the spend is the sum of `inputTokens`, `outputTokens`, `cachedReadTokens`, and
  `cachedWriteTokens`.
- `_meta.quota.model_usage`: one row per model, with `model` and `token_count`. The row
  with the most tokens names the model that did the work. An agent can show a name for its
  model that says less, e.g. `default`.

The answer counts the same requests as the usage updates of its turn, so it replaces them.
A turn whose answer carries no `usage` keeps the sum of its updates, which is how the
embedded agent reports.

The trace closes the session with one `note`, e.g. `claude-opus-5-5, 438k tokens, 360k of
them cached`. The [journal entry](../compiler/graph.md#journal) keeps the tokens and the model.
When an agent reports neither way, the tokens of its session are unknown. Jazyk counts the
session then and writes no number for it, because 0 would say that it was free.

## Chat sessions

A chat session is an open conversation with the agent about the project. The injected
`chat` serving carries the read tools, the compilation, binding, generation, and
verification lifecycles, the [dual-write tools](#dual-write-tools),
`update_diagnostic`, `answer_diagnostic`, and the [project tools](#project-tools),
and compiler write tools guarded by an open goal batch. Conversational edits use
the dual-write tools. Explicit compilation resolves the scheduled batches with
their write tools, goal gates, and atomic commit.

### Dual-write tools

A fact with quote provenance lives in the prose; the graph carries its compiled form
and the verbatim quote. A chat edit must move both or neither. The four tools are the
chat form of the [edit paths](../compiler/compilation.md#edit-paths):

- `revise_requirement({id, new_text, statement?, entities?, edges?, transition?, section?,
  quote?, reason?})` replaces the selected sentence and source quote in one atomic
  changeset. The other fields given replace the stored ones
  ([chat tools](../compiler/tools.md#chat-tools)). A requirement with multiple sources needs
  a `section` (`doc#section`). Give the exact `quote` when that section has several sources.
  Other locations stay attached. The commit updates the stored document hash. Downstream goals
  (`review-entity`, `bind`) derive from the graph change.
- `add_requirement({doc, section, after_quote?, text, statement, entities})`:
  inserts `text` into the section (after the located `after_quote`, or at the
  section's end) and creates the requirement with `text` as its quote, one changeset.
  The entities must exist; search before naming them.
- `retract_requirement({id, reason, section?, quote?})` removes the selected
  sentence and source in one changeset. A requirement with multiple sources needs
  a `section` (`doc#section`). Give the exact `quote` when that section has several sources.
  Other locations stay attached. Removing the last source from a quoted requirement deletes the
  requirement. The deletion writes its
  [change records](../compiler/graph.md#change-records), so a referencing view or
  instance gets a `retrace` goal on the next build.
- `edit_fact({id, field, value, note?, source?, provenance?, decision?})`: any authored field on any node (an
  entity's `definition` or `parent`, an attribute value, a requirement's `edges`, a
  view's members). When the fact is quote-provenanced, the agent proposes the
  sentence rewrite in conversation, the person accepts it, and the call carries the
  accepted sentence as `note`: the serving locates the quote and commits the prose
  replacement with the graph mutation as one dual write. A requirement with
  several sources requires `source: {doc, section, quote}`. The rewrite replaces
  that exact source and preserves every other location. Without an accepted
  sentence, or when the fact is `derived` or `decree`, the edit lands graph-only
  with explicit derived `provenance` or an explicit human `decision`. A model's
  inference never implicitly becomes a human decree. A
  [ratification proposal](../compiler/model/diagnostic.md#ratification-proposals)
  follows. The compiler never rewrites a source document without an accepted
  sentence.
- The prose edit surfaces to the ACP client as a file write plus a diff on the tool
  call, so an IDE shows it in the buffer and the review UI. See
  [doc edit delegation](#doc-edit-delegation) and [edit effects](#edit-effects).
- Every dual write journals a `dual-write` entry, every decree a `decree` entry
  ([journal](../compiler/graph.md#journal)), so `jazyk ripple` roots the cascade at
  the chat edit.
- Direct authored graph writes are available in writable chat without a compiler
  batch or release. `edit_graph` groups related edits in one independent atomic
  transaction. Compiler workers retain their goal scope. See
  [conversational graph edits](../compiler/tools.md#conversational-graph-edits).

### Edit effects

Every chat tool reply that commits a change carries `effects`: what the call
changed, in one structured record. The dual-write tools, `edit_fact`, and
`write_document` carry it.

- `files`: one entry per changed hunk, `{path, abs, kind, line, created, oldText,
  newText}`. `kind` is `doc`, `config`, `source`, or `test`. `line` is the 1-based
  line the hunk starts at in the new text. `oldText` and `newText` hold only the
  changed lines, so the model's context stays small.
- `graph`: one entry per node that differs after the commit, `{op, kind, id,
  title}`. `op` is `added`, `updated`, or `removed`. An added node carries `node`, its
  fields. An updated node carries `changes`, one `{field, before, after}` per changed
  field. A removed node is its title: only a requirement also carries
  `node: {sources}`, the sentences it was quoted from. Derived relationships and state
  machines are included, so an edge change also names the link it moved. Authored
  views appear when they change.
- More than 40 graph entries are cut; `truncated` counts the rest.

A reply that commits graph changes also carries `followUps`, what the edit broke or left
open ([edit replies](../compiler/follow-ups.md#edit-replies)).

E.g.:

```json
{"committed": true, "effects": {
  "files": [{"path": "docs/orders.md", "kind": "doc", "line": 12,
             "oldText": "Orders ship in two days.\n", "newText": "Orders ship in one day.\n"}],
  "graph": [{"op": "updated", "kind": "requirement", "id": "req:orders-ship-1a2b",
             "title": "Orders ship in one day.",
             "changes": [{"field": "statement", "before": "Orders ship in two days.",
                          "after": "Orders ship in one day."}]}]}}
```

Every ACP surface decorates a completed tool call update whose output carries
`effects`: the embedded agent, the [IDE proxy](#the-ide-proxy) (for any agent's
call to a jazyk tool), the GUI chat, and the browser tab. The decoration uses
standard tool call fields, so any client renders it:

- `kind` is `edit`.
- `content` holds one `diff` block per file (`path` absolute, `oldText` omitted for
  a new file): the whole file before and after, rebuilt from the file as it stands
  when the hunk still sits at its line, the changed lines alone otherwise. Then one
  text block with the graph changes as markdown,
  one line per node (`**+ New requirement** `req:…`: statement`, then one line per
  changed field, `before → after`).
- `locations` lists each file with its 0-based line, so a client that follows the
  agent opens the change.
- `_meta.jazyk.effects` holds the record itself. A client that reads it renders
  its own forms (the jazyk.dev editor); one that does not loses nothing.

### Project tools

Setup and configuration are chat tools too, routed through the same edit delegation:

- `init_project`: scaffold `jazyk.toml` and the starter layout, what
  [`jazyk init`](./cli.md#jazyk-init) writes. Offered only where there is nothing to
  scaffold onto: a serving whose directory already holds a `jazyk.toml` does not list
  the tool at all, because the answer could only ever be a refusal. The serving's
  instructions state which case it is in, so the agent knows whether it is talking
  about a project or about an empty directory without calling anything.
- `update_project_settings({settings, baseHash})`: edits to `jazyk.toml`, rendered
  as minimal edits, never a whole-file rewrite. `settings` maps a dotted key to a
  string value. The editable keys are `workflow.compile`, `workflow.generate`,
  `workflow.worker`, and `gen.worker`, with the values
  [project settings](../compiler/project-settings.md) allows. The agent, executor,
  and model settings are not editable here, so a chat cannot repoint the agent
  command or the model endpoint. `auto` for `workflow.compile` starts compile sessions
  without anybody asking, and `auto` for `workflow.generate` lets generation run with no
  release, so it needs a human: the tool
  refuses it (`needs-human`) and the message names the human paths (the GUI's
  workflow toggle, `/config workflow.compile auto` typed in chat, or `[workflow]` in
  `jazyk.toml`). No tool call asks a human mid-call, so a model cannot carry that
  approval. `manual` stays editable: it only starts less. Document-set selections use the
  document-set tools.
  `baseHash` is the configuration hash `list_document_sets` returns. A stale hash is
  refused, and so is any edit while a build runs or another project operation holds
  the project lock. The reply carries the new hash. An uninitialized directory has
  no settings to edit, so this tool is offered only in a project.

### Questions in chat

Chat surfaces the project's standing questions. An eligible prompted diagnostic
opens a human-blocked [`answer`](../compiler/goals/answer.md#created-when) goal.
A ratification proposal has its own [`ratify`](../compiler/goals/ratify.md) goal.
The build's verdict counts these goals while they are blocked. A person supplies
the answer. An `answer` goal whose underlying condition lapses leaves the board
without an answer.

- On session start, when open prompted diagnostics exist, jazyk sends one summary
  message into the session (count and the top questions with their options), so
  opening a project with existing errors and warnings re-surfaces them without any
  request. `/questions` lists them again at any time.
- A person answers in plain chat ("apply the first option on diag:contradiction-2",
  or a freeform reply). The session's agent records it with `answer_diagnostic`:
  - an `edit` option applies deterministically inside the serving (dual write,
    diagnostic resolved) before the tool returns; no model judgment touches it. A
    ratification proposal's `edit` option is this path: the proposed sentence lands
    in the document and the fact's provenance flips to `quote` in the same
    changeset, which journals a `ratify` entry and resolves the `ratify` goal.
  - an `answer` option or freeform text is recorded on the node, and the tool's
    reply hands the handling contract to the same agent: act on the reply with the
    session's tools, then `resolve_diagnostic` (or `update_diagnostic` to refine the
    question and leave it open). The commit journals an `answer` entry.
- The agent can also author and edit questions: `report_diagnostic` accepts a
  `prompt` (the `decision` rule is the shape for a design choice the documents leave
  open), and `update_diagnostic` sets a new one on an existing finding. A question the
  agent sharpens in chat is the same question the LSP shows inline in the file.

### Answer sessions

Non-edit replies need model handling. A native reply uses one focused standalone
answer session when it has neither a chat handler nor
[accepted input to a named active conversation](../compiler/model/diagnostic.md#answers-during-a-conversation).
The standalone session has the same shape as a worker session with the `chat` serving
injected. Its prompt carries the diagnostic, the loaded set for its subjects, the
question and the human's reply. The handler acts on the reply and resolves or
re-prompts the diagnostic. Recording the reply sets `answer.status` to `handling`.
The standalone session records `handled` or `failed` when it lands. Every frontend
reads its progress from the store. Recording a human reply resolves the `answer` goal.
A browser tab runs the handling session in its next build
([the Inbox in a tab](./wasm.md#the-inbox)). A reply to a
[`question`](../compiler/trace.md#questions-in-sync) starts no session.

### Slash commands

Chat sessions advertise commands through `available_commands_update`. ACP has no
invoke method for commands; they arrive as prompt text. Jazyk matches the prefix
before the prompt reaches the agent: a matched command runs the real work (the same
path as the CLI command of that name) and streams its progress into the open prompt,
then ends it. Unmatched prompts go to the agent as conversation.

A build command streams the work at full fidelity, not just its boundaries:

- Batch and session boundaries, and jazyk's own narration (the board summary line,
  `gc burst:` lines, the verdict with its counts), are message text. Narration is
  not thinking, so it never renders as a thought.
- The worker's reasoning (`modelText` trace events) flows as `agent_thought_chunk`,
  so the minutes inside a session are visible thinking, not silence.
- Each graph tool call flows as `tool_call` titled by the decision, not the tool
  name: `add entity store`, `coverage /tiny covered`. When the result settles what
  happened, the completed `tool_call_update` retitles the row (`added entity
  ent:store` against `updated entity ent:store`) and carries the output; a failed
  call carries the violated rule. The raw arguments ride as the row's input. Ids are
  namespaced per session (`jazyk:<label>:<n>`), so a chat session's own calls never
  collide with the build's in the client's tool-call table.
- A `mark_goal_done` call flows as a row titled by the goal (`resolved
  g:reconcile-section:docs/orders.md#/orders/holds`) with the justification as its
  output; `mark_goal_failed` the same, titled `failed`, with the reason. A
  `settle_pairs` call is one row titled by its count (`settled 6 pairs`) with the
  per-entry results as its output; the `goal` events behind it stay one per pair.
- The lifecycle calls (`begin_goals`, `done`) get no row: the person asked for the
  build, so its machinery is not news. What the `done` call says lands where it
  belongs: the closing line carries the model's own summary of what it did.

A command exists when a person needs an answer jazyk can give exactly, and no model
should be improvising it: what this project is set to, what state the build is in,
what setup remains. The catalog:

| Command | What it does |
| --- | --- |
| `/login` | Open browser sign-in and the Cloud provider chooser for native Jazyk chat. |
| `/setup` | Open browser endpoint setup for native Jazyk chat. |
| `/help` | What jazyk is, and every command in this session with one line each. |
| `/init` | Set the project up: scaffold what is missing, then state what is still unanswered (agent, model) and the command that answers it. |
| `/config` | The project's settings and where each came from. With arguments (`/config llm.model qwen3`), a minimal edit to `jazyk.toml`. |
| `/model` | In the IDE proxy, selects a chat choice for the current conversation. In the GUI, configures the compiler model. |
| `/agent` | In the IDE proxy, switches the current conversation using the same [chat choices](#switching-agents). In the GUI, records the default agent in `jazyk.toml`. |
| `/status` | The last build: verdict with its counts, graph size, open findings, board counts. |
| `/board` | The goal board as `jazyk compile` would derive it now: open goals by class and kind, the batches the scheduler would form, blocked goals with their reasons, parked and failed goals. The verdict when the board is empty. |
| `/preview` | The next session's prompt, exactly as the model would receive it. With a goal or target (`/preview ent:order`), the batch that goal would join. What [`jazyk preview`](../compiler/sessions.md#preview) prints. |
| `/explain` | Why a goal exists, or what a change to a target would open. With a goal, its change record, cause, readiness, and hints; with a target, the cone of goals a change there would open. What [`jazyk explain`](./cli.md#jazyk-explain) prints. |
| `/ripple` | Walk a change's cascade through the journal: the generations it led to, the goals each opened, the sessions that resolved them. `--back` walks upstream to the edit that started it. What [`jazyk ripple`](./cli.md#jazyk-ripple) prints. |
| `/questions` | The [standing questions](#questions-in-chat) on open findings. |
| `/compile` | Reconcile the graph with the documents: run the board to convergence. |
| `/generate` | Develop source and tests together, then record and check the deliverable. |
| `/verify` | Run verification over the ledger. |
| `/release` | Ask an attached agent to compile, and approve generation, in manual mode. |

The catalog is one list, served identically by the IDE proxy and the
[GUI pane](./gui.md): a command means the same thing in both, and neither invents its
own. What differs is only how the work is started, because the GUI already has a job
queue and the proxy does not.

The graph commands (`/status`, `/board`, `/preview`, `/explain`, `/ripple`,
`/questions`, `/compile`, `/generate`, `/verify`, `/release`) address one
[document set](../compiler/document-sets.md), like the CLI. A project with exactly
one set uses it. In a project with several sets, `/compile` compiles every dirty set,
like bare `jazyk compile`, and the other graph commands refuse with a message to
choose a document set and name the CLI command that takes `--set`. A command never
runs on the project's shared `.jazyk/` directory.

The list follows the directory. A session outside a project advertises `/help`, `/init`, `/login` and `/setup`: no build command has anything to build yet, and offering
the rest when every one answers "not a jazyk project" reads as breakage.

Jazyk's names win over the downstream agent's. An agent that advertises its own
`/init` is shadowed inside a jazyk project, which is the intended trade: in a jazyk
session, `/init` is the project's own setup.

ACP chat commands and updates: ACP chat commands and updates advertise and dispatch proxy commands and encode committed edits, build traces and outcomes in ACP client updates.

## Plans

Build progress is an ACP plan. The runner publishes one plan entry per goal batch,
keyed by the batch id and titled by the batch's locality and goal kinds ("reconcile
docs/cli.md (3 sections)", "rejudge req:order-3 ~ req:cart-2", "abstract ent:order",
"generate ent:order", "verify req:order-3"), and flips each entry `pending` →
`in_progress` → `completed` as the build advances. The pending entries are the
batches the scheduler projects from the current board; every commit re-derives the
board, and the plan is republished whole with the projection re-formed, per the
protocol's replace semantics. A blocked goal appears as its own pending entry
carrying the reason ("blocked: awaiting answer on diag:contradiction-2"), so a plan
that ends with blocked entries is the same statement the verdict makes. The GUI
renders the plan as a live checklist; an IDE that triggered the build through
`/compile` sees the same plan inside its prompt.

## Permissions

Two policies, chosen per session kind:

- Worker sessions answer permission requests by rule: reads and jazyk tool calls are
  allowed, anything touching files outside the project or the deliverable is
  rejected. Automated work never blocks on a human.
- Chat sessions forward permission requests to the user: the GUI shows them in the
  pane, the proxy passes them through to the IDE. An unanswered request cancels with
  the prompt.

A chat session answers one kind of request itself: a call of a Jazyk tool that only reads the
project or writes Jazyk's own records under `.jazyk/`. Linking, compiling a change, and correcting
the graph are the agent's bookkeeping. Every write passes the
[gates](../compiler/graph.md#validation-gates) and is a file in git. An agent whose every graph
write asks the user first leaves the graph alone.

- Allowed without asking: the [read tools](../compiler/tools.md#read-tools), the
  [loop tools](../compiler/tools.md#loop-tools), the goal tools (`goals`, `begin_goals`, `stage`,
  `done`, and the rest of a batch), the graph write tools, the tools that begin and record ledger
  work (generation, binding, and verification), the workflow skills, and `report_feedback`.
- Forwarded as before: tools that write documents or project files, start builds, run tests or
  tasks, answer in place of a person, release work, take over or discard somebody's
  [open work](../compiler/tools.md#open-work-tools), or change settings.
- Forwarded too, whatever the tool: a call that records the decision of a person. Its arguments
  carry `decision`, e.g. in an entry of `edit_graph`. Such a fact is a
  [decree](../compiler/model.md#provenance), which no compile changes, so the person confirms it.
  A graph write whose request shows no arguments is forwarded as well, because it could hold one.
- Forwarded as well: a call that names no known Jazyk tool, and a tool of any other server, also
  when its name looks alike. The server's name decides, and the proxy
  [injects](#the-ide-proxy) that server itself.
- The answer picks the option that allows the call once. A request without such an option is
  forwarded.

An agent that decides by itself when to ask, e.g. Codex, gets the same rule as
[hints on the tools](./mcp.md#tool-hints). A hint does not see the arguments, so such an agent
records a decision without asking, and the ratification proposal is the confirmation.

## The IDE proxy

`jazyk acp` is the process an IDE registers as its "Jazyk" agent. Upstream it serves
the protocol on stdio; downstream it drives the configured agent. In between:

- `initialize` passes through, recording the IDE's capabilities (file system support
  decides whether [doc edit delegation](#doc-edit-delegation) is available).
- `session/new` gains the injected `jazyk mcp chat` entry in `mcpServers` before it
  reaches the agent. A client-supplied server named `jazyk` (an IDE that forwards its
  own MCP servers, e.g. a Zed `context_servers` entry from
  [agent setup](./mcp.md#agent-setup)) is dropped first, so the session carries one
  jazyk serving: the proxy's own, scoped to the session. The injected server keeps the
  name `jazyk`, the name every agent setup entry uses, so an agent that merges session
  servers over its configured ones by name replaces its configured entry with it.
- Updates pass through verbatim. Jazyk decorates where it has something to add, and
  its own additions use namespaced tool call ids so they never collide with the
  agent's.
- Slash commands are intercepted as in the GUI: `/compile` runs the build through
  worker sessions (each on its resolved [executor](#executors)) and streams
  synthetic tool calls and the [plan](#plans) into the open IDE prompt.
- Outside a jazyk project (no `jazyk.toml` above the session's `cwd`), the proxy is a
  transparent passthrough plus `/help`, `/init`, `/login` and `/setup`. `/init` scaffolds a project and
  the proxy adopts it immediately: the commands it runs itself work in the open
  session, and because a session's tools are injected when it is created, the agent's
  own jazyk tools arrive with the next session. The reply says so. The IDE's global
  agent entry works everywhere; jazyk lights up only where a project exists.

ACP IDE proxy: The ACP IDE proxy bridges editor clients and configured agents, forwarding updates and delegating session-scoped Jazyk operations and file edits.

### Doc edit delegation

When a chat tool edits a document or `jazyk.toml`, the write should land where the
user is looking: the IDE's unsaved buffer, not just the disk. The injected MCP serving
is told to delegate edits (`--edit-sink`); each edit travels to the proxy, which
issues the file write upstream and attaches the diff to a tool call update. When the
IDE lacks file system support, or nothing listens on the sink, the serving writes the
disk directly. The graph commit is the same either way. An edit the IDE refuses, or
does not answer in time, fails the tool call: the serving never writes the disk behind
an IDE that may still apply or has declined the edit, and a dual write commits nothing.

The edit transport uses local Unix-domain sockets on macOS and Linux, and the
`uds_windows` crate on Windows. Windows requires Windows 10 version 1803 or newer.
The message and acknowledgement remain JSON lines on both platforms. The platform
adapter does not change the fallback to a direct disk write.

### Mirroring into IDEs

An agent cannot hand its client a new session, so background work cannot open a
window in the IDE. What the protocol does allow:

- The proxy advertises `loadSession` and session listing, and lists worker runs as
  read-only sessions titled by their batch ("reconcile docs/cli.md"). An IDE with a
  session picker attaches through the standard `session/load`, which replays the full
  history (tool calls included) and then streams the live tail. A prompt typed into a
  mirrored run is answered by the proxy with a note that the session is a read-only
  mirror; it is never forwarded to the agent, which has no such session.
- `_jazyk/session_list_changed` is a custom notification (underscore-namespaced, so
  clients that do not know it ignore it, per the protocol's extensibility rules)
  telling a capable client to refresh its session list. The GUI honors it; plain IDEs
  lose nothing.
- Background builds additionally push the [plan](#plans) and a session info update
  into the most recently active jazyk session, and only that one. Rendering of
  updates outside a prompt varies by IDE; the GUI always renders them.

### LSP and the proxy

The [LSP](./lsp.md) stays read-only and never compiles. What it knows (stale
documents, open diagnostics, open goals) reaches the IDE's chat surface through the
proxy instead: on session start and on every
[control plane](../compiler/control-plane.md) or board change, the proxy refreshes
the advertised commands and the pending-work plan. The board derives from files (the
documents, the graph, its decisions and sources) and the worker registry are files, so the proxy computes
them the way every other frontend does, no new channel.

## Registration

Every ACP client spawns its agent as a child process over stdio, so a registration is
always the same three facts: a name, a command, and its arguments.
`jazyk acp install --ide <client>` writes them where that client keeps them, and
[`jazyk init`](./cli.md#jazyk-init) offers the same step.

Clients register agents globally, not per project (Zed and JetBrains both, by
design). Per-project behavior comes from the protocol instead: every session names
its `cwd`, and the proxy resolves the project from there, so one global entry serves
every project and stays inert outside them.

The clients jazyk writes config for:

- `zed`: `~/.config/zed/settings.json`, under `agent_servers`. A custom agent states
  its kind: `"type": "custom"` alongside `command` and `args`.
- `jetbrains`: `~/.jetbrains/acp.json`, under `agent_servers`, with `command` and
  `args` and no kind.
- `vscode`: the user `settings.json`, under `acp.agents`, read by the ACP Client
  extension (`formulahendry.acp-client`; VS Code hosts no agent of its own).
- `cursor`: Cursor's user `settings.json`, under `acp.agents`, read by the same ACP
  Client extension installed from Open VSX (Cursor hosts no ACP agent of its own).

- For Paseo, `jazyk acp install --ide paseo` registers the Jazyk provider in the
  selected Paseo home using the current binary's absolute path. It reloads the
  existing daemon and verifies that the provider is enabled. The
  [`jazyk paseo` command](#paseo-client-setup) also accepts an explicit home.

Jazyk prints setup snippets for `neovim`, `emacs`, `obsidian`, and `marimo`.

The Zed, JetBrains, VS Code, and Cursor entries follow two rules.

- The command is the name the user runs, `jazyk`, whenever that name resolves to this
  same binary on `PATH`; the absolute path only when it does not. A registration
  written as a path into a build directory breaks on the next rebuild or move.
- These files are kept by hand. The merge is a splice at the entry's own position, so
  comments, trailing commas, formatting, and every other agent survive it. A rerun
  that would change nothing writes nothing; a stale `Jazyk` entry is corrected in
  place rather than duplicated.

ACP registration: ACP registration installs or documents client entries for the Jazyk ACP command and preserves existing client configuration.

## Protocol versions

The internals are modeled on protocol version 2 even while the wire speaks version 1:

- Tools reach agents only through injected MCP servers. Jazyk never relies on the
  protocol's file system or terminal methods toward agents; version 2 removes them.
- Progress is consumed from the update stream, not from the pending `session/prompt`
  response.
- Tool calls are treated as upserts by id, and unknown enum values are tolerated.

The wire version is negotiated per connection in `initialize`, in both roles. Today's
agents and IDEs answer version 1; version 2 engages per peer as peers ship it. The
one version 1 convenience in use is the upstream file write in
[doc edit delegation](#doc-edit-delegation), which degrades to a direct disk write.

## Configuration

The `[acp]` section of `jazyk.toml`, the global `~/.jazyk/config.toml`, the
`JAZYK_ACP_AGENT` environment variable, and the `--agent` flag resolve per field like
the [LLM settings](../compiler/project-settings.md#llm) do. The `[executors]`
section overrides the profile per goal kind or class ([executors](#executors)). See
[project settings](../compiler/project-settings.md#acp).

## Finite task execution

The native IDE proxy injects the shared task tools into its chat serving. Tasks
can run before graph compilation. Each session owns a separate cancellation fence.
`session/cancel` persists stop intent for its child runs before forwarding the
notification to the downstream agent. A later prompt does not revive cancelled runs.
Independent runs and other sessions remain separate. Remote observers carry the
same ownership and finish importing eligible products after the client disconnects.


## Steering active turns

Writable chat sessions accept `_session/steering` with text content blocks. The embedded agent advertises `_meta.steering.supported` and `idleBehavior: promptRequired`. Accepted inputs wait in a queue independent of the history lock. An idle session returns `promptRequired` without consuming input. Worker sessions keep their goal completion contract. Chat sessions are identified by `session/new` metadata `jazyk.purpose: chat`.

The loop checks input before model calls, after complete responses, between tools, and before completion. It pairs skipped native calls before inserting queued user messages. Started tools retain their real results. Delivery means insertion into history. It does not mean the model completed the request.


### Steering adapter compatibility

The host enables live steering when `supported` is true and the handshake advertises `idleBehavior: promptRequired`. It also accepts the exact adapter identities `@agentclientprotocol/codex-acp` version `2.4.0` and `@agentclientprotocol/claude-agent-acp` version `0.99.0`. Their pinned contracts support the host-owned fallback. Other versions queue a normal next turn. Names alone do not enable steering.

Pinned references: [Codex steering](https://github.com/agentclientprotocol/codex-acp/blob/v2.4.0/docs/steering.md) and [Claude adapter](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.99.0/src/acp-agent.ts). A transport timeout records unknown delivery and never automatically resends. The embedded adapter advertises `inputDeliveryEvents: true`. Its acknowledgement accepts the input; its later delivery event confirms history insertion. Pinned external adapters acknowledge insertion with `outcome: injected`.

## Multi-source dual writes

Dual-write tools identify the specific source being edited. Preserve other locations.
An ambiguous multi-source edit requires a location choice before changing prose.

## Native chat sign-in

The built-in Jazyk chat can initialize and create a session without a model
endpoint or Cloud authorization. Discovery does not probe an unconfigured model.
An unconfigured message replies with `/login` for Jazyk Cloud or `/setup` for an
OpenAI-compatible endpoint, without sending the message to a model.

These commands open the existing local Jazyk Web connection and its agent chooser
in a browser. `/login` asks the user to sign in and choose Cloud; `/setup` asks for
an endpoint and model there. No API key is entered in chat. This setup connection
saves the selected source and separate Cloud and endpoint credentials in
`~/.jazyk/chat-provider.json`, with owner-only permissions. It never changes shared project configuration. Cloud
credentials are inference-only grants with an expiry, not browser session cookies.
The next message in the existing IDE chat uses the saved provider. Expired Cloud
grants open browser sign-in on the next message. Explicit chat CLI or environment
endpoint configuration continues to work without Cloud sign-in. Project and global compiler endpoints do not opt chat into inference.

## Paseo client setup

`jazyk paseo` registers the built-in Jazyk ACP provider and reloads the existing
Paseo daemon for the configured local home. It returns without starting Paseo
Desktop or another daemon. The launcher lists Paseo under Coding agents. The
provider is selected in the existing Paseo client.

## Chat configuration commands

`[Configure]` is the first chat choice. Its reply lists Cloud sign-in state,
installed coding agents and saved OpenAI-compatible endpoints without credentials.
`/jazyk` shows this status from any model. `/jazyk login`, `/jazyk logout`,
`/jazyk openai add NAME` and `/jazyk openai remove NAME` manage machine chat settings.
Named endpoints coexist. Adding an endpoint opens browser setup; secrets never enter chat.
Setup helpers have an independent process group and remain available for one hour,
including after saving, so the setup browser stays connected.
Credential changes publish standard ACP `config_option_update` notifications to all
open conversations, including conversations in other proxy processes.

## Browser setup handoff

Chat replies include the setup URL. Endpoint setup opens a hosted form that collects the endpoint name, URL, model
and key. It submits by browser navigation to a one-use local callback, with no
localhost fetch. The callback nonce grants no access to the project API. `/jazyk openai add` needs no argument.
Cloud sign-in opens the hosted `/account/cli-login` page with a SHA-256 challenge. The
native helper retains the proof and exchanges it after browser authorization.
The browser never fetches a loopback API during Cloud sign-in. A signed-out user
signs in and returns to the pending authorization page. A signed-in user can
authorize immediately. The page confirms completion without running a model.
