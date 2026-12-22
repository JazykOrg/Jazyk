# Browser Backend

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

The compiler library builds for `wasm32-unknown-unknown`. It uses the same graph,
reconciler, board, goals, tools, and [MCP serving](./mcp.md) as the native engine.
The portable engine and its JavaScript bridge source remain in this repository.
The complete jazyk.dev application, persistence adapters, model-source chooser,
fixtures, and PWA build live in the separate
[Jazyk Cloud browser application](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md).

The engine has no dependency on that private application. A compatible host supplies
files, persistence, events, and model responses. The [protocol version](./protocol.md)
is independent of compiler and application releases.

## One API, two transports

The [GUI](./gui.md) API is one implementation with two ways in.

- `crate::webapi` holds the values: `status_value`, `board_value`, `preview_value`,
  `explain_value`, `ripple_value`, `views_value`, `view_value`, `tree_value`,
  `card_value`, `page_value`, and the [product](#the-product)'s
  `deliverable_value`, `deliverable_file`, `deliverable_baseline`, `matrix_value`,
  `matrix_export`, `gen_pending_value`, `gen_package_value`, `verify_pending_value`,
  `docsgen_value`, `out_list`, and `out_file`, and [the Inbox](#the-inbox)'s
  `inbox_value`, `questions_value`, `triage_value`, and `answer_value`, the
  [links and follow-ups](#links-and-follow-ups), and the
  [workflow modes](#workflow-modes-in-a-tab)' `watch_value` and `watch_write`. Each takes a
  [store](../compiler/graph.md) (or a project and an out directory) and answers a
  JSON value, or a refusal with its status and reason. Nothing in it knows about a
  transport.
- `crate::gui` is the native transport: axum handlers, each a thin wrapper that loads
  the store off the async runtime and calls one of those functions.
- `crate::webapi::dispatch` is the browser transport: one `request(method, path,
  body)` that routes the same method and the same path to the same functions and
  answers the same JSON.

The browser request envelope is `{ status, body }`. Hosts translate a native HTTP
response or a WASM module response into that shape. Engine endpoints do not depend
on the application transport adapter.

A route the browser backend does not serve answers `501` naming what it is, so the
app degrades one panel at a time instead of failing whole.

`GET /api/project` carries `backend: "wasm"` when the browser is serving, which is
how the app knows to hide what a tab cannot do.

## The seams

Three modules carry everything the two targets do not share. Each mirrors the
`std` surface the crate actually uses, with the same signatures and the same
`io::Result`, so a call site reads the same on both targets.

- `crate::vfs` is the filesystem. Natively it delegates to `std::fs`. In a tab it is
  an in-memory tree, one per module instance. `Path::exists`, `is_dir`, and `is_file`
  are inherent methods and cannot be intercepted, so they travel as
  `VPathExt::vexists`, `vis_dir`, and `vis_file`.
- `crate::sys` is the process and the clock: `run_shell`, `process_id`, `now_unix`,
  `now_millis`, `sleep`. A tab has no shell, so `run_shell` answers an error naming
  what is missing rather than pretending a command failed. `sleep` does nothing: the
  single thread the backend runs on is the one the page draws with.
- `crate::runner` is what runs a goal batch as a session. See
  [sessions](#sessions).

Modules that need a process, a socket, a terminal, or file watching are gated off the
wasm build in `src/lib.rs`, including `acp`, `cli`, `gui`, `lsp`, `viewer`,
`benchmark`, `jsonrpc`, `launcher`, and `replay`. The answer engine is shared.

### Filesystem

Virtual workspace paths use `/` on every host. The isolated native tree uses
`/project` as a logical root, including on Windows. It has no drive letter.
Native joins are normalized before lookup and snapshot names use `/`. Confinement
checks require this root and reject traversal outside it and drive-qualified paths.

The tree holds paths and bytes. A directory is implied by any file under it, so a
project seeded as a flat list of files needs no directory records. The host fills it
before the backend boots:

- `reset()` empties the tree. The host calls it before seeding another project, so
  a second demo opened in the tab does not inherit the first one's files.
- `seed_file(path, bytes)` writes one file.
- `boot(root)` adopts the seeded tree and returns the resolved project. A tree
  without `jazyk.toml` boots with defaults so setup can save its configuration.
- `list_files()` answers every path, and `read_file(path)` one file's bytes, for a
  host that wants to persist or download what the session produced.
- `enable_fs_sink()` posts every later mutation to the page (below).

The tree lives as long as the tab. The page keeps the project beyond it: every
mutation is posted to the page, which writes it to
[a folder on disk](#a-folder-on-disk) or to [browser storage](#browser-storage),
depending on where the project came from.

The tree changes only through the backend's own calls, so it keeps a change count,
raised by every write, removal, rename, copy, seed, and reset. Reads of an unchanged
tree reuse their last answer:

- Loading a set's store returns a copy of the last load of that out directory while
  the count holds still.
- Computing a set's [board](../compiler/reconciler.md#goal-derivation) returns a
  copy of the last board for the same out directory and resolved project settings
  while the count holds still. A board that lists open batches is never reused: a
  worker's entry ages out with time, not with a write.

A page that opens a large project asks for the board several times over one
unchanged tree (the sets, the project, the status, the documents). Each is derived
once. The native engine reads a real file system that other processes change, so it
never reuses a load.

## The product

A project that carries its product carries it into the tab: the
[deliverable](../consumers/gen.md#the-deliverable) folder, the
[ledger](../consumers/gen.md#the-ledger) under `.jazyk/<set-id>/gen/`, the criteria
files, and generated pages under `.jazyk/<set-id>/derived/docsgen/` are files in
that tree. Every read of the product is served from them, through the same
`crate::webapi` functions the server answers with, so the [Product](./gui.md#product)
lens shows in a tab what it shows on a machine:

- `GET /api/deliverable`: the product files with the entities, requirements, and tests
  the ledger binds to each, and the recorded medium and build (the Files tree, the
  product form).
- `GET /api/deliverable/file`: one file's text with its resolved
  [sites](../consumers/gen.md#traceability), the code lenses of the product file
  viewer. `GET /api/deliverable/baseline` answers the file as it stood before the
  last generation, when the project carries that snapshot.
- `GET /api/product/overview`: the product as the [overview](./gui.md#overview)
  shows it, a written product's parts in reading order, a built product's artifacts,
  or a program's README and run commands.
- `GET /api/deliverable/raw`: one product file's bytes, a built artifact the overview
  renders or downloads. The tab's envelope carries JSON, so the body is
  `{ "path", "size", "contentType", "base64" }`, the bytes base64-encoded, and the
  page decodes it into the same bytes the server sends.
- `GET /api/project/raw`: one project file's bytes, text or not, for a preview, in
  the same `{ "path", "size", "contentType", "base64" }` body as
  `GET /api/deliverable/raw`.
- `GET /api/verify/matrix`: the trace matrix, every requirement with its
  [derived status](../consumers/gen.md#status-is-derived-never-stored), and the Tests
  page built from it. The status is derived from the ledger and the files in the
  tree, the same way it is derived from the files on disk. `?format=csv` and
  `?format=md` answer the export as text, and the page saves it as a file.
- `GET /api/verify/pending`, `GET /api/gen/pending`, `GET /api/gen/package/{entity}`:
  what verification and generation owe, and the package a generation session would
  receive.
- The [unclaimed report](../consumers/bind.md#the-unclaimed-report) (the Not
  described page), through `GET /api/workers`.
- `GET /api/docsgen/{slug}`, `GET /api/out/list`, and `GET /api/out/file`: the
  generated pages and any other file under the out directory. The tab's envelope
  carries JSON, so `/api/out/file` answers a text file's text and refuses a binary
  file (a `.png`) with `501`.

Every path is confined the way the server confines it: a path that leaves the
deliverable or the out directory is `400`, a missing file is `404`.

What the product needs a shell for does not run: see
[what a tab does not do](#what-a-tab-does-not-do).

## The Inbox

The [Inbox](./gui.md#inbox) works in a tab. Its reads and writes are the server's
own, from `crate::webapi::inbox`:

- `GET /api/inbox`: the rollup. The top bar's count, the navigator's section
  counts, and the Inbox's lists all read it.
- `GET /api/questions`: the standing questions.
- `POST /api/diagnostics/{id}/triage`: Seen, Won't fix, Hide, and Undo, committed
  through the store as a `triage` entry.
- `POST /api/questions/{id}/answer`: an answer, through `crate::answer`, the engine
  every frontend calls ([answers](../compiler/model/diagnostic.md#answers)).

What an answer does in a tab:

- An `edit` option applies and resolves in the reply, the way it does on a machine:
  the dual write lands in the tree and the question leaves the list. A ratification
  proposal's `Accept` and `Retract` are the same.
- An `answer` option or a freeform reply records the text with
  `answer.status: handling`. A tab runs nothing in the background, so no
  [answer session](./acp.md#answer-sessions) starts on the reply. The reply says
  so. The recorded answer is build work: the card says `Queued for the next build`
  with a `Build now` action, and the [action button](./gui.md#the-action-button)
  counts it (`Build · 1 answer` when nothing else waits). With `compile: auto` the
  page starts that build itself ([workflow modes in a tab](#workflow-modes-in-a-tab)).
- The next build runs it. Before its first goal batch, a build in a tab runs one
  answer session per `handling` answer, on the page's model, the way
  [sessions](#sessions) run: the `chat` serving, the prompt carrying the
  diagnostic, the question, the reply, and the subjects. The status moves to
  `handled` when the session ends, or `failed` with the error in `answer.error`.
  The build's reply lists them under `answers`, and each session's events reach the
  trace under the label `answer <diagnostic>`, in the build thread. The prose edits
  a session makes are dual writes: an open editor takes them in place and marks
  them "changed by your answer" ([editor](./gui.md#editor)).
- A build needs a model, so without one the answer waits with `handling`.
- A reply to a [`question`](../compiler/trace.md#questions-in-sync) is only recorded. No
  build acts on it.
- A [chat](#chat) answers the same way a native chat session does: the agent
  records a reply relayed in conversation with `answer_diagnostic` and acts on it
  in the same turn ([questions in chat](./acp.md#questions-in-chat)).

## Links and follow-ups

The [links](../compiler/trace.md) between documents and code and their
[follow-ups](../compiler/follow-ups.md) work in a tab. The page calls the
[same routes](./gui.md#links-and-follow-ups) as on a machine, from
`crate::webapi::links`. The [chat](#chat) lists the
[loop tools](../compiler/tools.md#loop-tools). A `reader`-tier conversation lists
`trace` and `follow_ups` alone.

- A tab has no git. The change is what differs from the last `sync`
  ([without git](../compiler/trace.md#without-git)), and `base` is refused.
- Candidates are ranked without history, by names and headings.
- The result of a linked test is what the agent reported. A tab runs no test.

## Workflow modes in a tab

The [workflow modes](./gui.md#workflow-modes) are control-plane state in a tab too:
`local/control.yaml` in the tab's out directory, read and written through
`crate::control`, which compiles for both targets. `GET /api/watch` and
`PUT /api/watch` answer from `crate::webapi::workers`, the server's own
`watch_value` and `watch_write`, and a mode set in the tab is kept with the project
like any other file.

- Settings shows the Build switch: Build on save or Build on request. A tab runs no
  generation, so it has no Generate switch.
- `compile: manual` (the default): a build runs on a click on the action button.
- `compile: auto`: the page starts a build a moment after a document save and after
  a recorded answer. Saves and answers in quick succession start one build. A
  trigger that arrives while a build runs waits, and the next build starts when
  that one ends. Without a model that builds nothing starts, and the work waits for
  the action button.
- An applied `edit` option starts nothing: its dual write leaves no section to
  reread.

## Sessions

The browser uses the shared [GDK runtime](../compiler/agent-runtime.md). Its
in-process runner opens the same MCP serving and goal batch as native execution.
The gates, staged changeset and atomic commit are shared. What landed is read from
the journal, never inferred from the model's final text.

Session execution is asynchronous. The worker serializes project operations while
model replies, Stop and accepted steering remain deliverable independently. A
model-driven request returns through an async WASM entry point. Deterministic reads
retain their existing API values and routes. A build in a tab runs one session at a
time, whatever the profile's `max_sessions` says
([scheduling](../compiler/reconciler.md#scheduling)).

## The model

The page owns inference, authentication and model loading. Browser boot uses the
same 65536-token output allowance as native workers, including reasoning. The
selected provider or local model can impose a lower supported ceiling. The engine supplies a
native-tool request and awaits the host's response. JavaScript promises can resume
on the worker. The model bridge does not block that worker with `Atomics.wait`.

The host preserves native tool calls, reasoning and usage in the completed
response. UI deltas may stream separately. The engine receives complete native
messages for history and checkpointing. Models without verified native tool calling
are unavailable for tool-driven work. There is no text tool fallback.

Browser storage and effects use the same logical checkpoint contract as other
hosts. Reload restores complete saved state or reports interruption. An uncertain
external effect is never silently replayed. Closing a tab does not create a
background compilation service.

## The trace

The native server streams [trace events](../compiler/sessions.md#trace-events) over
SSE. The browser backend posts each event to the page as the asynchronous build
emits it. Model replies, cancellation and accepted inputs can reach a suspended
operation. Project requests stay serialized. Events travel from inside
the running build, and the page pushes it through the same path a streamed event
takes. The workbench renders a browser build exactly as it renders a server one,
and the page's console carries the same events one line each.

The page can show answer and reasoning deltas while the harness awaits a complete
validated model response. Tool arguments stay in the native tool-call channel.

## Chat

The [chat column](./gui.md#chat) works in a tab, on the model the page chose. There
is no agent process to spawn, so a conversation runs the way a goal batch does in
[sessions](#sessions): the generic loop, a serving, and the page's model, in one
module.

- `POST /api/chat/sessions` opens a conversation in the worker. It holds an
  `McpServer` in `chat` mode (ephemeral, like the serving a native chat session
  gets), the running history, and the numbered updates. The serving lives as long as
  the conversation, so the loaded set carries from one prompt to the next. A
  `reader`-tier model ([model sources](#model-sources)) gets the `graph` serving
  instead: the read tools alone (`search`, `load`, `expand`, `read_section`,
  `get_entity`, `get_view`, `diagnostics`), workflow skill readers, and the shared
  main policy with explicit read-only capabilities. Workflow procedures are
  deferred to skills. The model is not offered mutation tools. The page passes the tier when it
  opens the conversation (`{"tier": "reader"}` in the body).
- `POST /api/chat/sessions/{id}/prompt` runs one turn: `crate::harness::run_loop_with_instructions`
  with the serving's tools and a dispatch closure that calls `tools/call` on it,
  against the page's model through [the bridge](#the-model). The first turn opens
  with the serving's instructions, so the model knows which project it is in and
  which tools move the prose. A prompt sent while a turn runs is answered `409` by
  the page, since the worker is inside the turn and runs one at a time.
- The loop runs as a conversation: a prose reply after tool calls is the answer and
  ends the turn. The finish nudge a worker session gets
  ([the embedded agent](./acp.md#the-embedded-agent)) would hold the answer back and
  ask for a one-line summary in its place. The other nudges (an announced action, an
  empty reply, a cut call) still apply.
- The request answers when the turn ends. Until then the worker posts each event to
  the page as it happens, in the shape the native [event stream](./gui.md#events)
  carries: `chat.update` (a message, a tool call, its result, the end of the turn),
  `chat.sessions` (a conversation starts or stops running), and `store.generation`
  when a tool call commits. The page hands them to the handler the stream drives, so
  the pane renders a tab's conversation exactly as it renders a server's.
- `GET /api/chat/sessions` and `GET /api/chat/sessions/{id}` answer the native
  shapes.
- A conversation can start [sub-agents](./subagents.md) with the agent tools. A
  `reader`-tier conversation cannot. Each sub-agent is a conversation of the worker
  with its own `chat` serving and the tree fields (`parentId`, `rootId`, `depth`,
  `task`, `write`). It runs as an asynchronous task on the worker's one thread,
  interleaved with its parent and its siblings. They mostly await the page's model,
  so they progress together, and their commits are serial by construction. The
  parent's prompt request answers once the parent's turn ends, which is after every
  sub-agent it started has reported. Until then the sub-agents' updates reach the
  page as `chat.update` events under their own session ids, beside `chat.sessions`
  and the [`agents`](./gui.md#agents) event. `GET /api/agent-tree` lists the
  conversations. A sub-agent conversation takes a prompt of its own only while no
  turn runs, like any conversation. Its result reaches the parent as an input with
  `source: {agentId}` ([prompting a sub-agent](./subagents.md#prompting-a-sub-agent)).
  A parent whose turn is running takes it as steering. An idle parent's history
  records it for its next turn. Deleting a conversation deletes its sub-agent
  conversations and their descendants.
- `POST /api/chat/sessions/{id}/cancel` is answered by the page, since the worker is
  inside the turn. The browser bridge records cancellation and rejects pending
  model promises. A late reply is discarded, and the turn stops as `cancelled`.

What the serving does in a tab:

- The same [gates](../compiler/graph.md#validation-gates), the same staged
  changesets, the same [dual writes](./acp.md#dual-write-tools). A chat edit to a
  document lands in the tree. With a [folder](#a-folder-on-disk) open it follows the
  folder's mode: applied in writing mode, held in read-only mode. In a stored project
  it is stored like any edit ([browser storage](#browser-storage)).
- The binding, generation, and verification lifecycles are not served: each needs a
  shell. The compilation lifecycle stays. Fewer tools is also a shorter prompt, since
  native tool schemas still contribute to the model context.
- No [slash commands](./acp.md#slash-commands): the catalog lives in `acp`, which is
  gated off the wasm build. The list answers empty, and a prompt that starts with
  `/` reaches the model as text.
- A conversational turn does not start a build automatically. A person can use
  the Build button or ask a writable conversation to run `compile_document_sets`.
  The reader serving exposes no compile tool.
- No permission requests: the loop never asks.
- The running conversation lives in the worker. The host can save and restore
  its history through the [conversation recovery routes](#steering-and-conversation-recovery).
  Restoring a running turn marks it interrupted.

The model:

- The descriptor says `agent: embedded` in a tab whether or not a model is ready;
  `model` says whether it is. While it is not `in-page`, the pane says the chat needs
  the model and shows the [model sources](#model-sources) chooser with its load
  button, the one the action button's popover shows.
- A turn the model fails ends with the model's error in the transcript, never a hang.
  A small context window is the usual cause: the conversation, the instructions, and
  the tool schemas travel on every call, and on the browser's built-in model they may
  not fit at all. The error line then says the conversation does not fit the model's
  context and names the remedy: a new conversation, or a source with a larger window.
  A rate limit or a spent quota (`429`, `rate limit`, `quota`) is told apart from that:
  its line says to wait or choose another source, since a new conversation would not
  help.

## A prior measured run

This run predates the GDK runtime and native tool requirement.

On an Apple laptop with Hermes-3-Llama-3.2-3B on WebGPU, one `reconcile-section`
session over the demo project: 15451 tokens in, prefill about 85 seconds, decode
about 4 tokens a second, 1023 tokens out and cut by the cap. The model answered
with the text codec's JSON object rather than a tool call, the session ended with
nothing committed, and the reconciler retried the batch, then parked the goal. The
gates held and nothing landed. A model of this size shows the machinery; the
[benchmark](../benchmark/benchmark.md) says what a model needs to do the work.

## Diagrams

The compiler's SVG and PNG converters stay native. Its PlantUML emission, lifting,
collapse, over-limit handling and renderer preparation run on both targets.
`GET /api/views/{id}` always carries the current PlantUML. It reuses a seeded SVG
only when its adjacent PlantUML exactly matches current emission.

When no matching SVG exists, `renderSource` carries prepared PlantUML and element
link pairs. An editor can convert it through `plantuml-little-web` and
`graphviz-anywhere-web` in a bounded worker. The editor restores those links on
rendered elements, retains the document set on navigation, and sanitizes the SVG.
This draws newly authored and edited diagrams without a model or a native server.
The compiler does not persist the browser's SVG or rasterize PNG files.

## What a tab does not do

- No [generation](../consumers/gen.md), [binding](../consumers/bind.md),
  verification, or [decompilation](../consumers/decompile.md) runs: each shells out to the deliverable's build and test commands, or
  runs a session with command tools, and `crate::sys::run_shell` has no shell. The
  jobs answer `501`, and the pages hide the actions that would start them (build,
  check, audit, document), as they hide any action a missing
  [capability](./gui.md#backends-and-capabilities) asks for. The product the project
  carries still reads: see [the product](#the-product).
- No [LSP](./lsp.md), no [ACP](./acp.md), no external [executors](./acp.md#agents):
  all three need a process or a socket. [Chat](#chat) runs the loop in the worker
  instead of an agent.
- No binding, generation, or verification in chat, and no slash commands. See
  [chat](#chat).
- No compiler conversion to `.svg` or `.png`. Editors can render supplied
  PlantUML in a browser worker. See [diagrams](#diagrams).
- No file watching. The only way onto the machine is a folder the person opened or
  saved to, or a download.
- No [benchmark](../benchmark/benchmark.md).

## Building

Build the engine library from `bootstrap/`:

```sh
cargo build --target wasm32-unknown-unknown --lib --release --locked
```

The toolchain needs the `wasm32-unknown-unknown` target. A host generates JavaScript
bindings with a `wasm-bindgen-cli` version matching the crate's locked `wasm-bindgen`
version. The engine checkout includes embedded compiler payloads under `docs/`.
The application consumes a pinned engine revision and owns its bundling and output.
See the [application build](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#building).

## Serving

The model bridge uses promises and request identities. It does not require
`SharedArrayBuffer` or `Atomics.wait`. A synchronous `request` export remains for
deterministic operations and refuses model-driven routes. `request_async` awaits
model-driven execution and returns the same response envelope.

Hosts serialize project operations while delivering model replies, cancellation
and accepted inputs independently. A late model response cannot satisfy another
request. Offline caching, browser feature policy and deployment belong to the
[browser application](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#serving).

## Browser application specification

These host and presentation sections moved to Jazyk Cloud. Existing anchors link
to their canonical application specifications.

- <a id="a-folder-on-disk"></a>[A folder on disk](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#a-folder-on-disk).
- <a id="browser-storage"></a>[Browser storage](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#browser-storage).
- <a id="a-project-in-the-browser"></a>[A project in the browser](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#a-project-in-the-browser).
- <a id="an-edited-demo"></a>[An edited demo](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#an-edited-demo).
- <a id="when-a-folder-cannot-be-written"></a>[When a folder cannot be written](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#when-a-folder-cannot-be-written).
- <a id="model-sources"></a>[Model sources](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#model-sources).
- <a id="the-demo"></a>[The demo](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#the-demo).
- <a id="keeping-the-demos-current"></a>[Keeping the demos current](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#keeping-the-demos-current).
- <a id="offline"></a>[Offline](https://github.com/JazykOrg/jazyk-cloud/blob/master/docs/editor/browser.md#offline).

## Document-set chat actions

A project chat lists all document sets. A writer can preview and save their
selections and call `compile_document_sets`, which the `compile` skill lists
([skill-gated tools](./agent-workflows.md#skill-gated-tools)). Reader sessions keep
read-only tools.
The compile action accepts explicit set IDs or all dirty sets.

## Stopping builds

The page sends cancellation for the selected running job and rejects an
outstanding model promise. The compiler checks cancellation before
another request or tool call. Late model replies are ignored. Completed session
commits remain; staged work and provisional display are discarded. The job ends
`cancelled`. An explicit Build resets the flag and derives remaining work from saved
documents. Stop suppresses automatic follow-up builds until an explicit Build.

## Steering and conversation recovery

`POST /api/jobs` accepts an optional `conversationId` and numeric `jobId`. An owned
job records `{"sessionUpdate":"workflow","jobId":42}` in that conversation.
The editor supplies the job identity before starting the worker and retains the
association in its job snapshot. Inputs enter the owning conversation's mailbox.
Worker batches consume them at the same safe boundaries as conversational turns.
They preserve the current batch's tool scope and gates. Admission stays open
between batches. A delivery event means the text entered the active worker's
history. A request arriving after the last worker stays undelivered for recovery.

A running conversation accepts ordered text inputs without a second model loop.
The page bounds each input and sends it to the worker through an independent message.
The worker drains it before model requests, between tool calls, and before turn
completion. A completed tool keeps its real result. Unstarted stale calls receive
skipped results before the follow-up enters history. Delivery is emitted only
after history insertion. Stop cancels pending work and does not start another turn.

Input messages include the target `sessionId` and stable `messageId`. The page
retains ordered inputs and publishes one at a time. Worker admission acknowledges
queueing, not insertion into model history. An input rejected because admission
has closed stays queued on the page. Changing projects clears the worker's input queue.
Model replies, cancellation and input messages bypass the project operation queue.

`GET /api/chat/history` exports `{version: 1, book}`. `PUT /api/chat/history`
restores that envelope while no conversation is running. A restored running
conversation becomes interrupted. The page stores this history under its project
identity and retains accepted in-flight messages until the next snapshot. A
refresh never automatically reruns an uncertain write. Model credentials are not
part of the history.


### Current chat instructions

The embedded loop assembles the current chat contract into its system message for each turn. Persistent history stores human text and actual model/tool exchanges, not repeated serving contracts. Hosted reopening and browser refresh use the same contract. Recognized legacy generated prefixes are removed only when recorded human text proves the remainder. Compiler packages from completed or cancelled earlier turns stay as evidence and do not authorize a new batch. See [conversational harness context](../compiler/sessions.md#conversational-harness-context).

## Additional model wire formats

The engine includes a Responses request alongside its Chat Completions request
under `_jazykResponsesRequest`. Hosts select the configured transport and remove
internal fields before submission. A Responses host returns the complete Responses
object. The engine parses and validates it through the shared GDK. Streaming hosts
forward answer deltas as `content` and provider summary deltas as
`reasoning_summary`. The final object remains authoritative for tool execution.
An older endpoint host can keep using Chat Completions.

## Symlink entries

The in-memory filesystem distinguishes regular file bytes from a symlink's relative
target. `seed_symlink` restores a link entry; `read_link` inspects it without following
it. Reads and canonical paths resolve links with cycle detection. Removing a link
removes only the link. Text writes cannot edit assets through links. Snapshots and
browser persistence retain entry types, including dangling links, without a manifest
file. The worker emits a `symlink` filesystem event with the path and target.

A browser folder connection retains a symlink write as a pending change when its
folder API cannot create native links. It must not replace the link with a copy.
Native connections write actual filesystem symlinks. Standalone delivery and task
exports resolve allowed asset links into regular file bytes.

An in-process runner validates the `begin_goals` reply before model execution. A refused claim returns its actual error without a model call. The tool catalog is read after a successful claim or recovery restore, so it matches the active batch.

## Open work persistence

Staged graph changesets persist in the engine's in-memory workspace before tool
success. Timers heartbeat attached work. Ending a turn stops its heartbeat without
removing staging. Expired work remains available for explicit adoption or discard.
Tab-close and process-crash survival require the application's persistence adapter;
an in-memory engine alone does not promise disk durability. Open-work events
refresh Board and worker visibility without advancing graph generation.
