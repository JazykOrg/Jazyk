# CLI

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

The CLI is the command line frontend over the [compiler](../compiler/compiler.md). It runs the
build, inspects the [graph store](../compiler/graph.md) and the
[goal board](../compiler/reconciler.md#goal-derivation), and hosts the other frontends.

Install through npm or a native archive as described in [distribution](distribution.md).

## Commands

### jazyk

Bare `jazyk` opens the launcher and waits for confirmation. When the last
target is available, the launcher highlights it under Recent. A remembered IDE
shows its agent, for example `Zed with Claude Code`. Enter opens the highlighted
target. `jazyk --setup` opens the menu without Recent and asks for the IDE agent
again.

Web contains Jazyk Web, which also opens with `jazyk web`. IDEs contains installed editors. Coding agents contains
installed agent CLIs and ACP clients such as Paseo. Rows show names only. One
line below the menu describes the highlighted action and the files it will configure. Moving the cursor updates that line. Earlier choices remain in
terminal scrollback; there is no selected-items panel.

Inside a project, the launcher prints the status first unless `--setup` is set.
`--setup` opens the choices without reading the graph. Run `jazyk status` for the
full project summary. Outside a project, a
native target initializes the current folder without compilation. Jazyk Web can
open without initialization. The home directory and filesystem root are refused
as initialization targets.

Preferences are local to the project and machine. `.jazyk/local/launcher.toml`
stores the last target and one agent choice per IDE. This file is git ignored.
It contains no credentials. The launcher does not write personal choices into
`.jazyk/jazyk.toml`. Recent is omitted if the remembered program is unavailable.
A failed setup is not remembered.

Every target also has a command. `jazyk code` aliases `jazyk vscode`.
`jazyk <target> --agent <name>` selects the agent for that IDE. Agent names are
`embedded` (Jazyk), or a detected agent supported by the IDE. Selecting an external
agent configures that agent directly, without wrapping it in Jazyk's ACP proxy.
Off a terminal, bare `jazyk` prints the catalog without starting a program or
asking questions; explicit IDE commands use their remembered agent or Jazyk.

### IDE agents

After selecting an IDE, the launcher asks for one agent. It remembers the answer
for that IDE. Jazyk Web uses its own agent chooser inside the web app.

- Jazyk installs the editor's thin LSP adapter and registers
  `jazyk acp --agent embedded` in the editor's ACP client. VS Code and Cursor also
  install ACP Client. `Jazyk: Open Chat` opens that panel; Jazyk is not a Copilot
  chat participant. The launcher does not ask for a model provider.
- A supported external agent installs the LSP adapter and configures Jazyk MCP in
  that agent's own project file. VS Code and Cursor install the agent's extension
  when one is available. The user opens that agent's normal IDE interface.

Editor [LSP settings](./lsp.md#editor-setup) and ACP registration are independent.
The bottom preview names both files when needed. `jazyk --setup` selects again;
`/agent` is not advertised as a way to switch a native external agent.

### Coding agents

Choosing an agent CLI configures its Jazyk MCP entry and runs it in the project.
It installs no IDE adapter. The managed files are:

- Claude Code: `.mcp.json`, with approval in `.claude/settings.local.json`.
- Codex: `.codex/config.toml`.
- Gemini CLI: `.gemini/settings.json`.
- OpenCode: `opencode.json`, or existing `opencode.jsonc`.
- Pi: `.pi/mcp.json`.
- Factory Droid: `.factory/mcp.json`.

Paseo is an ACP client in Coding agents, with no IDE-agent selection step. Choosing
it registers the built-in Jazyk provider under `agents.providers.jazyk` in
`$PASEO_HOME/config.json` (default `~/.paseo/config.json`). Its command is the
installed binary's absolute path followed by `acp --agent embedded`. Setup reloads
only that existing daemon with `paseo --home <home> reload`, then returns to the
terminal after verifying that server's provider list contains enabled Jazyk.
It does not invoke `paseo <project>`, open Desktop, or start a daemon.
For multiple local servers, `jazyk paseo --paseo-home PATH` selects a server
explicitly. The selected home is stored in `.jazyk/local/launcher.toml` and reused
on later starts. Selection precedence is the explicit flag, the saved project
preference, `PASEO_HOME`, then `~/.paseo`. A control server's inherited environment
does not override a saved GUI-server preference.
The user selects Jazyk in that server's provider picker. A daemon
that cannot be reached produces a clear reload error. No prompt is submitted and
no model inference starts. The launcher ignores and removes obsolete Paseo IDE
agent preferences after successful setup. Paseo configures no LSP adapter.

Setup preserves other entries and comments. Repeated setup is idempotent.
Missing programs and failed configuration writes exit nonzero and name the
problem. The launched CLI's exit code is the launcher's exit code.

CLI launcher: The CLI launcher presents entry points for Jazyk Web, installed IDEs, and coding agents and opens the selected target.

### jazyk setup

`jazyk setup [ide] [--list] [--remove NAMES]` checks, adds, and removes
[agent setup](./mcp.md#agent-setup). With an IDE (any launcher IDE name, e.g.
`idea`) it covers that IDE's rows, as in [IDE agents](#ide-agents); without one, every
installed IDE and every detected agent, as in [`jazyk init`](#jazyk-init).

In a git repository, setup also registers the `jazyk` merge driver in the repository's
git configuration (`merge.jazyk.driver` set to `jazyk merge-file %O %A %B %P`), which
`.jazyk/.gitattributes` names for set files. Every build registers it too when it is
missing. See [merging through git](../compiler/jazyk-folder.md#merging-through-git).

- Bare, on a terminal: the checklist, each row ticked when its setup is `installed`
  or `stale` and labeled with its state. When nothing is set up yet every row starts
  ticked. Enter applies the difference: a ticked row that is `missing` or `stale` is
  set up, an unticked row that is `installed` or `stale` is removed. The result is one
  line each for what was added and what was removed.
- `--list`: one line per row with its state and its file, nothing written. Off a
  terminal, bare `jazyk setup` does the same.
- `--remove NAMES`: remove the named rows without the checklist. Names are the
  [agent setup names](./mcp.md#agent-setup), `jazyk` for the Jazyk agent (with an
  IDE; `jazyk-vscode`, `jazyk-cursor`, `jazyk-zed`, `jazyk-jetbrains` without one),
  `agents-md`, `trust`, or `all` (every agent and Jazyk agent row; `agents-md` and
  `trust` are only removed by name).
- `jazyk setup agents-md`: create or refresh the
  [jazyk section of `AGENTS.md`](./agent-context.md#the-jazyk-section-of-agentsmd)
  and the `CLAUDE.md` and `GEMINI.md` imports. `--remove agents-md` deletes them.
  Set `[agents] block = false` first to keep them removed.
- `jazyk setup trust`: list the project's MCP servers and skills and record them as
  [trusted](./agent-context.md#trust). `--remove trust` revokes the trust.
- `--list` also prints an `agents-md` line (`installed`, `missing`, `stale`, or
  `off`) and a `trust` line (`trusted`, `untrusted`, `changed`, or `none`).

Removing an entry deletes the `jazyk` server (or the `Jazyk` agent) from its file and
leaves everything else in the file as it was. A file left holding nothing else is
deleted, and so is a folder inside the project that this leaves empty. The Claude Code approval in `.claude/settings.local.json` goes with its
entry. The Jazyk agent's registration is global, so removing it removes it from that
IDE for every project; the ACP Client extension stays installed. A guided step is
removed by hand: the line names where. Exit `0` when the command did what it asked,
`1` when a file could not be read or written, `2` on a usage error.

CLI project setup: CLI project setup initializes local configuration and manages the project and agent integrations selected by the user.

### jazyk init

`jazyk init [--mcp LIST] [--acp LIST] [--agent NAME]` initializes the current directory as a project root:

- Writes an empty project file, `.jazyk/jazyk.toml` with `version = 1` and no
  [document set](../compiler/document-sets.md), and the generated `.jazyk/.gitignore`.
  When the file already exists there, it warns and leaves it unchanged. When discovery
  resolved to a parent project before the file was written, the note says so: the
  nearest `jazyk.toml` wins, so the new file takes over from here down. It creates no
  starter documents; adding a document set chooses what compiles.
- Writes the [jazyk section of `AGENTS.md`](./agent-context.md#the-jazyk-section-of-agentsmd),
  creating the file when it is missing, and the `@AGENTS.md` import into an existing
  `CLAUDE.md` or `GEMINI.md`.
- Offers [agent setup](./mcp.md#agent-setup) for everything installed: the same
  checklist as [IDE agents](#ide-agents), across every installed IDE. One row per
  detected coding agent (jazyk's tools over MCP), then one row per installed IDE that
  can host the Jazyk agent (its [ACP registration](./acp.md#registration)). Every row
  starts ticked; a row whose setup writes a file outside the project asks before
  writing. `--mcp` takes a comma-separated list of agent setup names, `all` (every
  detected agent), or `none`; `--acp` takes IDE client names, `all` (every installed
  IDE that hosts the Jazyk agent), or `none`. Either flag skips the checklist for its
  half. A non-interactive stdin skips the checklist, so scripts never hang.
- Asks which [agent](./acp.md#agents) does the AI work: the `embedded` one, or a
  built-in external agent (`claude`, `codex`, `opencode`). The name lands
  in the project's `[acp] agent`; a built-in agent needs no profile. `--agent NAME`
  (or `none`) skips the prompt, and a non-interactive stdin keeps the default.
- For the embedded agent, asks which model. Jazyk asks the configured endpoint what
  it serves and lists that, so the choice is between models that exist rather than
  remembered names; a blank answer keeps the resolved one, and a typed name is taken
  as given. The answer lands in `[llm] model`. An unanswering endpoint is reported,
  not fatal. Inside an IDE the same choice is available per session through
  [session config options](./acp.md#choosing-a-model).

The server entry's writes all go through claimed batches (`begin_goals`, the binding,
generation, and verification rows); raw writes outside a batch are a second entry
running `jazyk mcp graph --write` ([write tools](../compiler/tools.md#write-tools)),
added by hand when graph surgery is wanted. A `--mcp`, `--agent`, or `--acp` value
that names nothing jazyk knows is a usage error before any file is written. A name in
`--mcp` or `--acp` that is known but not detected is set up anyway: naming it is the
consent. Exit `0`
when something was set up, `1` when nothing was written, `2` on a usage error.

### jazyk compile

`jazyk compile [path...]` runs one [build](../compiler/compilation.md#a-build) per
selected [document set](../compiler/document-sets.md#cli-and-lsp): the set `--set`
names, else every set claiming one of the paths, else every dirty set. A path no set
claims is a usage error. The
[reconciler](../compiler/reconciler.md) derives the goal board from the documents, the
graph, the ledger, and the [change records](../compiler/graph.md#change-records); the
scheduler [batches](../compiler/reconciler.md#batching) ready goals; and
[sessions](../compiler/sessions.md) resolve them until the board
[converges](../compiler/compilation.md#convergence). Sessions run as
[ACP worker sessions](./acp.md#worker-sessions) against the configured
[agent](../compiler/project-settings.md#acp), up to the profile's `max_sessions` at once
([concurrent work](../compiler/control-plane.md#concurrent-work)); the agent process
lives for the run. `--sessions N` runs
at most N sessions and stops with an honest verdict, so a project advances one
batch at a time and any moment can be copied for a
[snippet](../benchmark/benchmark.md#snippets-from-a-real-project). `--sessions 0`
derives the board and makes no LLM call. A value that is not a whole number is a usage
error, never an unlimited run.
[Executor overrides](../compiler/project-settings.md#executors) per goal kind or class
send some sessions to a different agent. `--agent NAME` runs every session on that
[agent profile](./acp.md#executors), e.g. `jazyk compile --agent claude`.

`--no-backlog` runs only the goals that read the documents. The build ends when the graph
holds their text, and leaves the [backlog](../compiler/compilation.md#convergence) to a later
build: the search for contradictions, the reviews, and the restructuring. The backlog of a
large project can need far more sessions than a change, so somebody can decide about it apart.
The board summary line names the option and counts only the goals that the build works
(`compile (no backlog): 12 goals ...`).

`--select <path>` runs a [selected build](../compiler/compilation.md#selected-builds):
only the goals in the selection run. The flag repeats. A path is a document or a
folder; `<path>:<first>-<last>` selects lines of a document (one-based, inclusive), and
`<path>#<section>` a section with the sections under it. `--select change` selects the
sections that [the change](../compiler/trace.md#the-change) touched, in every set.
E.g.: `jazyk compile --select docs/orders.md --select docs/billing.md:12-40`.
Selected paths choose the set like positional paths. A selected path that is not a
document of the set, an unknown section, a malformed range, or a change that touched no
section is a usage error. The board summary
line names the selection (`compile (selection): 4 goals ...`), and goals outside it
stay open.

Terminal output, in order:

- What the build goes on from: its agent, and what the graph holds already. The
  [generation](../compiler/graph.md#the-generation) counts the commits of this checkout, so it is
  0 in a fresh worktree of a compiled project, and nothing starts over there. A graph without a
  requirement or an entity says `graph: empty`. E.g.:

```
[build] agent: claude
[build] graph: 412 requirements, 96 entities, 185 of 193 sections read, local generation 0
```

- The board summary, once the documents are parsed and the board is derived: the
  goal count, the count per kind, and the blocked count. E.g.:

```
compile: 27 goals (12 reconcile-section, 9 rejudge-pair, 6 retrace), 3 blocked
```

- The live trace while sessions run (below).
- One `gc burst:` line as each [GC burst](../compiler/compilation.md#compile-and-garbage-collection)
  starts, naming the goal kind, the target, and the count against the
  [limit](../compiler/graph.md#limits) that opened it. E.g.:

```
gc burst: abstract-entity ent:order (54 > 50)
```

- The [feedback](../compiler/tools.md#feedback-tool) that the sessions of this build gave about
  jazyk, when they gave any: the file that keeps it, then one line each with the batch, the
  kind, the subject, and the start of the message. E.g.:

```
feedback about jazyk: 1 entry in /home/ana/.cache/jazyk/shop-1a2b3c4d/main/feedback.jsonl
  b413-2 confusing, update_criterion: The refusal names no field that is wrong.
```

- The verdict last, with its counts. `converged` when the graph reflects the documents
  and no mandatory goal failed; the backlog, blocked, and optional counts ride beside it.
  `incomplete` otherwise, with the counts of open, failed, blocked, and optional goals.
  Judgment and restructuring a bounded run left open are the
  [backlog](../compiler/compilation.md#convergence). A build that
  [stopped early](../compiler/reconciler.md#a-build-that-stops-early) says why in the same
  line, and a converged one that it left the backlog. E.g.:

```
converged, 12 backlog, 2 blocked, 1 optional advised
converged, 12 backlog (backlog left: the session limit of 1 (--sessions) ran out)
incomplete: 15 open (12 backlog), 1 failed, 2 blocked, 5 optional advised
incomplete: 15 open, 0 failed, 0 blocked, 0 optional advised (stopped early: the session limit of 1 (--sessions) ran out)
```

Live trace:

- Default: the session lifecycle lines (`batchStart`, `sessionStart`, `sessionDone`,
  `sessionFailed`), one line per session round showing the tool calls with condensed
  arguments, the condensed results, and the model's reasoning text, and one line per
  goal resolved (with its justification) or failed (with its reason). See
  [trace events](../compiler/sessions.md#trace-events). Endpoint trouble prints here
  too: admitted retries, rate-limit waits and capability errors are trace events,
  so every frontend sees them.
- `--verbose`: additionally prints every session's assembled
  [prompt](../compiler/sessions.md#the-prompt) (the goals block and the
  [loaded set](../compiler/context.md#the-loaded-set) as the model receives them),
  every `goal` event as it fires (opened with its cause, resolved with its
  justification: the cascade as it happens), the raw payloads, a line per model call
  for the request (messages, size) and its answer (elapsed, completion tokens), and the
  section each accepted call names.
- `--quiet`: prints the board summary, the `gc burst:` lines, and the verdict only.
- Every session of an external agent ends with a line that says
  [what it used](./acp.md#what-a-session-used), when the agent reports it: the model and the
  tokens.
- `--record`: writes a [graph snapshot](../compiler/sessions.md#snapshots) per batch to
  the log directory, for `jazyk replay extract`. Without it no snapshot is written.

Every build leaves a transcript: `compile`, `check`, `gen`, and `test` persist their
trace as one JSON-lines file under `<set-id>/trace/` in the
[log directory](../compiler/jazyk-folder.md#logs), the same format the
[GUI](./gui.md#jobs) writes and lists, so a CLI build shows up in the GUI's activity
panel. The metadata line carries `source: cli` and no job id. `--quiet` still
persists the transcript; only the terminal rendering is quiet. After the build,
[`jazyk ripple`](#jazyk-ripple) replays how every goal came to exist.

An immediately repeated `jazyk compile` prints `compile: 0 goals` and the verdict, and
makes no LLM call ([incremental builds](../compiler/compilation.md#incremental-builds)).

Exit codes:

- `0` on `converged`. The backlog, blocked, and optional counts do not change it.
- `1` on `incomplete`: a section the graph does not reflect yet, or a failed mandatory goal.
- `2` on a usage error (see [help](#help)).
- `3` when the build only ran out of its `--sessions` count. Nothing failed and nothing is
  parked, and the same command goes on from there. So a script that compiles in rounds can tell
  the end of a round from a build that could not go on.

With several sets, the first of `2`, `1`, and `3` that a set ended with is the code.

CLI compilation and release: CLI compilation and release commands build, check, or watch selected document sets, ask an attached agent to compile, and approve generation.

### jazyk check

Compile, then exit non-zero if open [diagnostics](../compiler/model.md#node-kinds) of
severity `error` exist, the findings of the [checks](../compiler/compilation.md#checks)
included. The CI gate. Exit `1` when the build ends `incomplete` or an open `error`
diagnostic remains after it, `0` otherwise.

#### Strict check

`jazyk follow-ups --strict [--base REF] [--json]` checks the
[change](../compiler/trace.md#the-change) instead. It runs no session, calls no model,
and writes nothing, so it is free. `jazyk check --strict` is another name for it. Plain
`jazyk check` compiles.

- It prints the errors and warnings among the [follow-ups](../compiler/follow-ups.md) of
  the change and exits `1` when there is one. It exits `0` otherwise.
- A follow-up that was open [before the
  change](../compiler/follow-ups.md#reading-follow-ups) does not count.
- `--base` names the branch or commit to compare with, e.g. the target branch of a
  review. A CI checkout needs the history back to it.
- It does not ask for a current graph. A project that compiles rarely can use it.
- A follow-up someone [dismissed](../compiler/follow-ups.md#dismissing) does not count.

### jazyk watch

Recompile on file change, using native file events (with a polling fallback when no
watcher is available). Event bursts debounce, and a fingerprint over the matched
documents decides whether a build actually runs, so editor temp files and the out
directory's own writes never trigger one. The same loop as `compile`: each change feeds
the [dirty set](../compiler/reconciler.md#dirty-set), so unchanged documents are not
revisited. See [incremental builds](../compiler/compilation.md#incremental-builds).

Terminal output per build is the board summary, then one line per goal, then the
verdict. A goal line says what opened (the kind, the target, the cause), what session
took it, and how it ended: resolved with its justification, failed with its reason, or
parked. `gc burst:` lines print as in `compile`. `--verbose` prints the full `compile`
trace instead. E.g.:

```
opened   g:reconcile-section:docs/orders.md#/orders/holds  (g87 via section-dirty)
taken    g:reconcile-section:docs/orders.md#/orders/holds  b87-1
resolved g:reconcile-section:docs/orders.md#/orders/holds  req:orders-6 revised (quote, statement, transition guard)
opened   g:rejudge-pair:req:orders-6~req:payment-9  (g88 via entities)
```

A build that ends `incomplete` (work left open, e.g. by a transient endpoint outage)
retries on its own with backoff (30s doubling to 5 minutes, reset by any file change)
instead of idling until the next edit. The verdict that decides it is the named set's
with `--set`, otherwise that of each set the watch compiles (the sets the paths claim,
or every set). [Parked goals](../compiler/reconciler.md#parked-and-failed) resume first. Unfinished
work is never silent, and watch is the loop that owns resuming it.

### jazyk monitor

`jazyk monitor [--json] [--once]` watches the same surfaces `watch` does but performs
nothing: on every state change it prints the ready goals on the
[board](../compiler/reconciler.md#readiness) and which MCP tool claims them, then goes
quiet until the next change. One block per notice; `--json` prints one JSON object per
line instead. Output is flushed per notice, so a pipe reads events as they happen.
Blocked goals print with their reason (an unanswered prompt, a ratification proposal, a
gated release), so the notice says what a human owes. The text notice lists at most
five ready goals and three blocked ones, the goals blocked on a human before the gated
ones, and counts the rest (`... and N more ready`, `... and N more blocked`); the JSON
notice carries every goal. In `manual` [mode](../compiler/control-plane.md#modes-and-releases)
changed text that nobody asked to have compiled is one line with its count
([below](#changed-text-nobody-asked-for)). E.g.:

```
jazyk: 3 goals ready, 1 blocked
  reconcile-section docs/template.md#/template/usage (section dirty, 1 stale anchor)
  reconcile-section docs/template.md#/template/install (section dirty)
  retrace view:usecase/holds (member req:orders-6 gone)
  blocked: answer diag:decision-2 (awaiting a human answer)
  → call goals on the jazyk MCP server, then begin_goals to claim a batch
```

This is the external agent's trigger, in two shapes:

- Stream: the agent runs `jazyk monitor` under its own process monitor (any harness
  facility that makes a background command's output lines into events) and acts on
  each notice through [MCP](./mcp.md#the-work-loop). The process runs until killed.
- One shot: `--once` blocks silently until the board holds a ready goal, prints that
  one notice, and exits 0. Built for "wake me when there is something to do": a
  background shell awaiting the exit, or a script chaining
  `jazyk monitor --once && <act>`.

`watch` is the same trigger wired to the internal loop instead; the notice an agent
reads is the goal batch the internal loop would run.

In `manual` mode the gated goals of the
[generate stage](../compiler/control-plane.md#the-generate-release) print
as "awaiting release" instead of prompting the agent to begin, and the notice fires
again when the release lands. `--once` waits for a goal that prompts,
so a click on the release is what makes it exit.

#### Changed text nobody asked for

An agent may [compile whenever it wants](../compiler/control-plane.md#compiling-needs-no-approval).
A monitor only decides what wakes it. In `manual` mode changed text wakes nobody until somebody
asks, with [`jazyk release compile`](#jazyk-release) or in the GUI:

- The notice counts the changed sections in one line and says that `begin_goals` takes them at
  any time.
- They do not end `--once`. While they wait, the
  [backlog](../compiler/compilation.md#convergence) prompts nobody and does not end it either,
  because it judges a graph that the text has yet to reach.

E.g.:

```
jazyk: 0 goals ready, 0 blocked
  3 changed sections to compile when you want (begin_goals takes them at any time)
```

`--json` carries the same count as `unasked`.

### jazyk release

`jazyk release [compile|generate] [--select <path>]` records a
[release](../compiler/control-plane.md#modes-and-releases) for the named stage (both when
unnamed) without running anything. The watchers wake,
whichever worker is attached does the work. This is the scriptable form of the GUI's
release button.

- `compile` asks an attached agent to read the changed text. It
  [approves nothing](../compiler/control-plane.md#compiling-needs-no-approval): `jazyk compile`
  and an agent's `begin_goals` need no release. Without an attached agent it only leaves the
  request on file.
- `generate` approves the pending work of the
  [generate stage](../compiler/control-plane.md#the-generate-release). An explicit `jazyk gen`
  is itself that release: a typed command is an approval. The stage covers
  [binding](../consumers/bind.md#when-binding-runs) too, and it journals any pending
  document edit before approving the generation, so an edit saved since the last build
  does not re-gate the release one command later. Decompilation releases through
  [`jazyk decompile`](#jazyk-decompile), never through `release`.

The output says what the release did: how many changed sections it asks for, how many gated
goals it approved, how many goals are ready now per stage (compile, bind, generate), and a
`next:` line naming the command that runs them. When nothing waited for a release, as always
in `auto` mode, a line says so. E.g.:

```
jazyk: released generate: 73 gated goal(s) approved; ready now: 63 compile, 0 bind, 0 generate
next: `jazyk compile` runs the compile goals (or an attached worker claims them)
```

`--select` asks for a part of the documents, written as for
[`jazyk compile`](#jazyk-compile). It goes with the `compile` stage alone.

Exit `0`; `2` when the stage is not `compile` or `generate`, or the selection names nothing.

### jazyk answer

`jazyk answer [diagnostic|goal] [--option N | --text "..."]` answers one prompted
diagnostic from the terminal: the scriptable form of the LSP code action, the GUI
questions panel, and chat's `answer_diagnostic`
([answers](../compiler/model/diagnostic.md#answers)). The argument is a diagnostic id
(`diag:ratification-pending-6`), a `ratify` goal (`g:ratify:ent:funds`, resolved to
its proposal), or an `answer` goal (`g:answer:diag:decision-2`).

- Without an argument: list what a person can answer one at a time, i.e. the questions, the
  [suggestions](../compiler/authority.md), and the invented choices. Each comes with its id,
  what it is about, and why it is asked. The last line counts the ratification proposals,
  which [`jazyk ratify`](#jazyk-ratify) lists. Exit `0`.
- Without `--set` the argument is looked up in every document set. A name that more than
  one set holds needs `--set`, exit `2`.
- Without `--option` or `--text`: print the question, why it is asked, its options
  numbered from 0, and whether freeform is accepted, then exit 1. Nothing is written.
  An option that edits a document shows the sentences that go with `-` and the ones that
  come with `+`. An option that starts a model session says so.
- `--option` and `--text` together, or an `--option` that is not a whole number, is a
  usage error.
- `--option N`: choose one option. An `edit` option applies as a dual write, with the
  fact changes its rewrite implies
  ([answers](../compiler/model/diagnostic.md#answers)), and resolves the diagnostic in
  one changeset, printing each fact it changed and each transition it left to review;
  on a ratification proposal it is the
  accept ([the human path](../compiler/goals/ratify.md#the-human-path)) and the fact's
  provenance flips to `quote`. The retract option of a ratification proposal is
  deterministic too, and so are both options of a
  [suggestion](../compiler/authority.md#suggestions). Any other option records `handling`
  and runs an [answer session](./acp.md#answer-sessions) in the foreground, printing its
  outcome.
- `--text "..."`: instructions for the agent, including on a ratification proposal.
  It records `handling` and runs the answer session. It never inserts the reply
  directly into a document. A reply to a
  [`question`](../compiler/trace.md#questions-in-sync) is only recorded: no session starts,
  and the next agent finds it in its [follow-ups](#jazyk-follow-ups).

E.g.:

```
$ jazyk answer g:ratify:ent:funds
diag:ratification-pending-6  ratification-pending on ent:funds
  Should docs/checkout.md state it? "Funds: Funds gathers ..."
  why: The gift card balance and the card payment are used together.
  0  Insert into docs/checkout.md /checkout
     + Funds gathers the gift card balance and the card payment of one order.
  1  Retract
  --text "..." tells an agent what to do instead (starts a model session)
$ jazyk answer g:ratify:ent:funds --option 0
jazyk: applied: the sentence landed in docs/checkout.md and the fact is quoted from it
$ jazyk answer diag:doc-suggestion-tbhj
diag:doc-suggestion-tbhj  doc-suggestion on docs/product.md#/shop/payments
  Change docs/product.md#/shop/payments this way?
  why: The section says 14 days, and the new section on refunds says 30.
  0  Change the text
     - A payment can be returned for 14 days.
     + [Refunds](#refunds) says how long a payment can be returned.
  1  Leave the document as it is
```

Exit codes: `0` when the answer landed (or the answer session handled it), `1` when
nothing was written (no reply given, an unknown or already answered diagnostic, a
refused retract with its reason, a failed answer session), `2` on a usage error.

### jazyk ratify

`jazyk ratify [document...] [--accept | --retract] [--set ID] [--json]` works the
[ratification proposals](../compiler/goals/ratify.md#by-document) by document.

- Without a document it prints one line per document with its open proposals, the longest
  list first.
- With documents it prints their proposals: the id, what each is about, the section, and
  the sentence. Nothing is written.
- `--accept` lands every sentence in its document and quotes the facts from them.
  `--retract` withdraws the facts instead. Either needs a document, since nobody reads a
  whole project as one draft. Both together are a usage error.
- A proposal that cannot land is printed with its reason and stays open. The others land.
- A proposal with no section to go to is listed last, with the
  [`jazyk answer`](#jazyk-answer) that answers it.
- `--json` prints one object. Without a document it is `{documents, unplaced?}`: each entry
  has `document`, `proposals`, and the number of `criteria`, `requirements`, and `entities`
  they cover, and `unplaced` lists the ids without a section. With documents each entry
  has `document` and `proposals`: `id`, `subjects`, `section`, `sentence`, the text it
  `replaces`, and `handling` when an answer session has it. With a decision each entry is
  the reply of [`answer_diagnostic`](../compiler/tools.md#chat-tools).

E.g.:

```
$ jazyk ratify
docs/orders.md     31 proposals (24 criteria, 5 requirements, 2 entities)
docs/checkout.md   4 proposals (4 criteria)
$ jazyk ratify docs/checkout.md
diag:ratification-pending-6  crit:funds-1  docs/checkout.md#/checkout
  A checkout with too little credit shows the missing amount.
...
$ jazyk ratify docs/checkout.md --accept
docs/checkout.md: 4 accepted
```

Exit codes: `0` when nothing was asked or every proposal of the named documents was
answered, `1` when one stayed open or a document has none, `2` on a usage error.

### jazyk status

`jazyk status [--set ID] [--json] [--costs]` reads only and takes no arguments. Its
last line names the project's [log directory](../compiler/jazyk-folder.md#logs).

Without `--set` it is the aggregate read over every
[document set](../compiler/document-sets.md#cli-and-lsp): one line per set, then one
indented `warning:` line per selection that matches no file. The
[meters](#meters) of the project follow. A set's line has its name, then:

- its [state](../compiler/document-sets.md#dirty-state-and-execution) (`clean`, `backlog`,
  `dirty`, or `empty`), the local generation, and the last verdict. `backlog` means that every
  section is read and only judgment or restructuring is left. Before the first build it
  says `not compiled` instead, and that a compile is optional. The
  [loop](./agent-workflows.md#the-loop) needs none. A fresh clone or worktree of a
  compiled project says `holds a graph, no build here yet`: the graph travels with git,
  and the record of a build is local.
- the board counts that are not zero: goals `to compile`, i.e. changed sections nobody
  read yet, other goals `ready`,
  goals `waiting` for other goals, goals `on request` that
  [`jazyk release generate`](#jazyk-release) or their own command starts, goals
  `for a person`, and the ones `parked` and `failed`.

A project without sets says so and names `jazyk sets add`. `--json` prints the
[sets summary](../compiler/document-sets.md#cli-and-lsp) instead, the same object
`jazyk sets list` prints, with the meters under `meters`. E.g.:

```
Documents: backlog, local generation 32, verdict converged; 11 ready, 31 on request (`jazyk release generate`), 2 for a person
Orders: not compiled (optional: `jazyk compile` starts model sessions); 12 to compile
  warning: No files match docs/orders/**/*.md
extraction: 96% (185 of 193 sections)
links: 41 current, 3 to review, 1 broken
backlog: 11 to judge, and 6 optional
waits on a person: 12 proposals in 3 documents, 2 questions
follow-ups: 1 error, 4 warnings, 9 info (`jazyk follow-ups --all`)
```

A set whose store is newer than this Jazyk is one line with its `store-newer` refusal
instead (its state is `store-newer` in the sets summary, with the refusal in `error`),
and `jazyk status` exits with 1 ([store version](../compiler/graph.md#store-version)).
With `--set` on such a set it prints that line alone and exits with 1.

With `--set` it summarizes that set's `store.yaml` and `local/build.yaml` (see
[storage layout](../compiler/graph.md#storage-layout)) and the board. Outside a project
(no `jazyk.toml` above the working directory) it says so on stderr and reads the ad hoc
store at the working directory. The lines, in order:

- the store `version` and the local generation. It counts the commits of this checkout, so a
  fresh worktree of a compiled project starts at 0 with the whole graph,
- the last verdict with its counts,
- one `running:` line per build running on the set, from its
  [run file](../compiler/graph.md#a-builds-progress): its command, the sessions it
  started, its batches in flight, and the goals it parked so far,
- the board counts: open goals by class (compile, GC), blocked, parked,
  failed, optional advised, and the pairs waiting under the degree cap when any do
  ([pairs](../compiler/reconciler.md#pairs)). The board is derived from disk the same
  way `compile` derives it, so on a tree with pending edits `status` shows the goals
  the next build will run,
- the [meters](#meters) of the set,
- the [interaction coverage](../consumers/gen.md#coverage-as-a-graph-query) count of
  entities with no interaction evidence,
- open diagnostics by severity, ratification proposals excluded,
- the medium warning, when the ledger's medium and the recorded run commands disagree
  ([the medium](../consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated)),
- the shape line: the entity count per depth of the containment tree (the
  [scope root](../compiler/concepts/levels.md#the-scope-root) at depth 0, its
  parentless entities at depth 1, and so on), then the fan-out histogram: how many
  nodes with children (the scope root included) hold how many direct children, in
  bands against the `children-per-entity` limit
  ([limits](../compiler/graph.md#limits)): at or under soft, over soft and at or
  under hard, over hard. A node over hard is what the `level-shape` check
  ([checks](../compiler/compilation.md#checks)) reports and what a mandatory
  `abstract-entity` goal on the board line is open for,
- the last build's cost (`costs`: sessions, tokens, the share per goal kind, and the model that
  used the most tokens when the agent names it). A session whose agent
  [reports no tokens](./acp.md#what-a-session-used) is unmeasured. The line counts these apart,
  and says `tokens unknown` when no session has a figure, never 0,
- the [unattached remainder](../consumers/gen.md#the-unattached-remainder): generated
  mass no requirement claims, summed over the ledger, with the worst entity's ratio,
- the [unclaimed report](../consumers/bind.md#the-unclaimed-report): deliverable
  files no binding names,
- `next:` lines, one per owed action, naming the command that moves the board: the
  first build when none has run and there is no graph, the goals blocked on a human with the `answer`
  command for the first of them, the ready goals with the command that runs them
  (`compile` for graph goals, `gen` and `test` for ledger goals), the gated goals of the
  generate stage with the `release` that approves them, the failed goals with the `explain` that
  shows the reason. With nothing owed the line says the graph reflects the docs, or
  points at `explain` when open goals all wait on something.

E.g.:

```
store: version 7, local generation 413
verdict: converged, 2 blocked, 1 optional advised
board: 0 open (0 compile, 0 gc), 2 blocked, 0 parked, 0 failed, 1 optional
extraction: 96% (185 of 193 sections)
links: 41 current, 3 to review, 1 broken
waits on a person: 12 proposals in 3 documents, 2 questions
follow-ups: 1 error, 4 warnings, 9 info (`jazyk follow-ups --all`)
entities with no interaction evidence: 3
diagnostics: 1 error, 4 warnings
shape: 3 / 11 / 42 nodes per depth; fan-out 2-9: 12, 10-15: 2, over 15: 0
cost: 41 sessions (2 unmeasured), 310k tokens (78% reconcile-section), claude-opus-5-5
unattached: 3 file(s), 120 line(s) (worst cart at 0.32)
unclaimed: 3 file(s) no binding names (`jazyk decompile` drafts docs for them)
  - src/cart.rs
  - src/coupon.rs
  - src/tax.rs
next: 2 goal(s) wait on a human: `jazyk answer g:ratify:ent:funds` lists the options
```

`--json` prints one JSON object with the same fields (`root`, `out`, `version`,
`generation`, `verdict`, `board` with its counts including `ready`, `gated`, and `unread`,
`coverage`, `meters`, `entitiesWithoutInteractionEvidence`, `diagnostics`, `medium`, `shape`,
`cost`, `unattached`, `unclaimed`,
`next`) for scripts. Exit `0`.

#### Meters

The meters say how far each part of the project is, without starting work:

- `extraction`: the share of sections the graph reflects
  ([coverage](../compiler/compilation.md#coverage)).
- `links`: the [trace](../compiler/trace.md) links that are current, those to review,
  those broken because they name something gone, and those on a suggestion nobody
  answered. A link is to review when its text changed. One whose code alone changed asks
  nobody for anything and counts as current ([status](../compiler/trace.md#status)). A
  ledger row counts as a link, unless a link repeats it or its sentence is gone with
  nothing left to do ([existing bindings](../compiler/trace.md#existing-bindings)). Left
  out while the project has none.
- `backlog`: the open goals of the compiler beside the text, by what is left to do: to judge
  ([background](../compiler/follow-ups.md#background)) and to restructure. The optional ones
  come last and are not in these counts, e.g. advice at a soft limit. The set's line counts
  the ones that can start under `ready`. Left out when empty.
- `waits on a person`: the ratification proposals with the number of documents they
  target ([`jazyk ratify`](#jazyk-ratify)), the open questions, and the text
  [suggestions](../compiler/authority.md) for a person's documents
  ([`jazyk answer`](#jazyk-answer)). Left out when empty.
- `follow-ups`: the open [follow-ups](../compiler/follow-ups.md) of the whole project by
  severity, whichever change opened them. Left out when there are none.

The counts are the ones `jazyk follow-ups`, `jazyk trace`, and an agent's replies carry.
In JSON a count of zero stays:

```json
{
  "extraction": {"percent": 96, "covered": 185, "total": 193},
  "links": {"current": 41, "review": 3, "broken": 1, "suggested": 0},
  "backlog": {"judgment": 11, "restructuring": 0, "optional": 6},
  "person": {"proposals": 12, "documents": 3, "questions": 2, "suggestions": 0},
  "followUps": {"error": 1, "warning": 4, "info": 9}
}
```

`jazyk status --costs` prints the cost report instead of the status lines: what the
whole journal spent, so a change to a contract or a skill can be judged on cost as well
as on quality. It reads the [journal](../compiler/graph.md#journal) and the graph and
nothing else: no board, no LLM call, no write. The journal spans every build since the
store began (an [archive](../compiler/graph.md#store-version) starts it over), so the
report covers every build, where `costs` in `build.yaml` covers the last one.

- A `session` entry's `tokens` is its measured spend: the tokens the endpoint billed,
  input and output of every round ([budgets](../compiler/sessions.md#budgets)), so the
  per goal, per requirement, and per criterion figures are costs, not output alone. The
  spend splits evenly across the goals the entry resolved (the goals of its `batch`
  when it resolved none).
- `cost`: the journal's generation range, the session entries (measured, and
  agent-reported when any entry carries `tokensSource: agent`, see
  [spend](#jazyk-spend), and unmeasured), the tokens of both, and, when any entry
  carries `cachedTokens`, the
  cached input tokens with their share of the spend
  ([budgets](../compiler/sessions.md#budgets)). An entry without `cachedTokens`
  contributes no cached tokens: older entries and endpoints that report no cache read
  count as 0 cached, never as unmeasured.
- `by kind`: per goal kind, the goals resolved, their tokens, their cached tokens,
  tokens per measured goal, and the goals whose session was unmeasured. Heaviest kind
  first.
- `by document`: per document, the goals that target it, their tokens, their cached
  tokens, and the unmeasured goals. A goal's document is its target's:
  - a section reference or a document path names it,
  - a node's is the document its quote sits in: an entity without a quote of its own
    takes its first mention's, a criterion without one takes its requirement's, a
    merged node takes its survivor's,
  - a pair's share splits evenly across its two sides, and the goal counts under each
    side's document,
  - a target with no document (a view, a scope, a derived node, a node since deleted)
    lands under `(no document)`.
- `by model`: per model that an entry names, the session entries, their tokens, and their
  cached tokens. It prints only when some entry names a model.
- `per requirement` and `per criterion`: the measured tokens divided by the
  requirements and the criteria in the graph now.

A `session` entry without `tokens` (an external agent drove it, see the
[journal](../compiler/graph.md#journal)) is unmeasured: it counts toward the sessions,
the goals, and the `unmeasured` columns, never as zero tokens. The per goal, per
requirement, and per criterion figures cover measured spend only, and a journal with no
measured session says its spend is unknown instead of printing them.

E.g.:

```
cost: g1..g43, 38 sessions (36 measured, 2 unmeasured), 164210 tokens, 61204 cached (37%)
by kind:               goals   tokens   cached  per goal  unmeasured
  reconcile-section       31    61204    24910      2040           1
  derive-criteria         16    45611    18102      2851           0
  review-entity           19    27830     9877      1546           0
by document:           goals   tokens   cached  unmeasured
  docs/orders.md          14    21870     8104           0
  docs/payment.md         11    18342     7011           1
  (no document)            3     1904        0           0
per requirement: 1954 tokens (84 requirements)
per criterion: 1253 tokens (131 criteria)
```

The `cached` figure and its share print only when some entry carries `cachedTokens`;
a journal without one prints the line and the tables as before, without the cached
column.

A `session` entry the agent priced itself (`tokensSource: agent`) counts in the tokens
like a measured one, and apart from it in the session counts: the line reads
`38 sessions (35 measured, 1 agent-reported, 2 unmeasured)`, the agent-reported count
printed only when there is one.

`--costs --json` prints one JSON object with the same content: `first`, `last`,
`sessions`, `measured`, `reported` (the agent-reported sessions), `unmeasured`,
`tokens`, `cached` (the cached input tokens
over the measured sessions, `0` when none reported any), `by_kind` and `by_document`
(each a list of `{name, goals, tokens, cached, unmeasured}`, heaviest first), `by_model`
(a list of `{name, sessions, tokens, cached}`, heaviest first),
`requirements`, `criteria`, `per_requirement`, `per_criterion`. A figure no session
measured is `null` (and `-` in the text), never `0`. Exit `0`.

CLI status and spend: CLI status and spend commands report set readiness, run activity, and recorded usage and can add an external session’s unstamped usage.

### jazyk version

`jazyk version [--json]` prints this build's [version](./distribution.md#versions), its
commit, the [store version](../compiler/graph.md#store-version) it reads and writes,
and the [editor protocol](./protocol.md). `jazyk --version` (or `-V`) prints the
version line alone, e.g. `jazyk 0.2.2+31.ge0fff82`. Both read nothing from the project
and exit with 0. E.g.:

```
jazyk 0.2.2+31.ge0fff82 (unreleased, 31 commits after 0.2.2)
commit e0fff82d8252b0357681ea22f20bf0f50894448c
store version 5
protocol 2
```

A release prints `jazyk 0.2.2` on the first line. `--json` prints one object:
`version`, `release` (the last release), `released`, `commitsAfter` (`null` when
unknown), `commit` (empty when unknown), `store`, and `protocol`.

### jazyk spend

`jazyk spend <generation> <tokens> [--cached N]` records what an external agent's
session billed on its journal entry after the fact. A session an external agent drove
over MCP carries no `tokens` unless the agent called
[`report_spend`](../compiler/tools.md#spend-tool) during the batch; a driver that learns
its usage only after the run (Codex prints per-turn usage in its JSON output) stamps it
here.

- `<generation>`: the `session` entry to stamp, `g42` or `42`.
- `<tokens>`: the tokens the agent's endpoint billed for that session, input and output
  of every round. A whole number above zero.
- `--cached N`: the input tokens among them the endpoint served from its prompt cache.
  At most `<tokens>`.

The entry takes `tokens`, `cachedTokens` when given, and `tokensSource: agent`
([journal](../compiler/graph.md#journal)), so `jazyk status --costs` counts the session
as agent-reported, apart from measured spend. The command refuses an entry that already
carries a figure, measured or reported, and says what it carries: a stamp never
overwrites what the harness measured, and a driver that reports twice is told so. It
refuses a generation that is not a `session` entry, and one the journal does not hold.
It reads the one journal file and writes it back: no board, no LLM call, no other write.

E.g.:

```
$ jazyk spend g42 18400 --cached 9100
g42: 18400 tokens, 9100 cached, reported by the agent
```

Exit codes: `0`; `1` when the entry is missing, is not a session, or already carries a
figure; `2` on a bad argument.

### jazyk preview

`jazyk preview [goal|target|batch]` renders the next session's prompt exactly as the
model would receive it: the agent contract, the active skills, the project block, the
goals block for the batch, the loaded set with its handles, and the worker protocol line
(see [the prompt](../compiler/sessions.md#the-prompt)). With a goal id, it renders the
batch that goal would join; with a target (a node id, a section reference, a document
path, whose goals sit on its sections), the batch of the first ready goal on that
target; with a batch id (`b<generation>-<n>`, as the
[board](../compiler/reconciler.md#batching) lists them), that batch's prompt; without
an argument, the batch the scheduler would claim next. The prompt is the one the next
session receives, batch id included: the protocol line names the id the board minted
for that batch, the same id `begin_goals` accepts, and the project block carries the
control plane's mode, never a constant. A goal that is not ready yet renders all the
same, with a `not ready:` line and the readiness reason above the prompt, so its
session can be inspected before its tier arrives; since the scheduler has not formed
its batch, the protocol line carries a placeholder id (`b<generation>-?`) and the
`not ready:` line says so. The rendering is deterministic, so what `preview` prints is
what the session will spend; it makes no LLM call and writes nothing. The
[GUI](./gui.md) shows the same pane before a release in `manual` mode
([preview](../compiler/sessions.md#preview)).

`ratify` and `answer` goals have no session; for those `preview` prints what the human
owes instead of a prompt, closing with the `jazyk answer` command that lists the
options.

Exit codes: `0` when a prompt was rendered, `1` when nothing rendered (an empty board,
an unknown goal, a target with no goal, a blocked-on-human goal); the reason prints.

### jazyk explain

`jazyk explain [goal|target]` is a rendering over derivable state: the board, the
change records, and the graph. It makes no LLM call and writes nothing.

- For a goal: the change record that produced it (kind, subject, `via`, the detail),
  its cause (generation, mutation, the edge or computation), its class and whether it
  is mandatory, its [readiness](../compiler/reconciler.md#readiness) (the tier, ready
  or the reason it waits, rendered as a sentence), what blocks it, its hints, and for
  a [parked](../compiler/reconciler.md#parked-and-failed) goal a `parked:` line with
  the reason the build parked it (e.g. `parked: left open after 4 attempts in
  session b12-3`). E.g.:

```
g:retrace:view:usecase/holds  retrace, compile, mandatory, open
  change: view-member-gone req:orders-6 (deleted in g409, reason: duplicate)
  cause:  g409 mutation 2 via members
  ready:  tier 2; waits for g:reconcile-section:docs/orders.md#/orders/holds, which it reads
  hints:  load view:usecase/holds; skill flow-views
```

- For a pair waiting under the degree cap ([pairs](../compiler/reconciler.md#pairs)),
  named by its goal id or its target: that it waits, its score, which side holds
  `pairs-per-requirement` open pairs, and the records it stands on. `preview` on such
  a pair prints the same line and no prompt, since no session runs for it yet.
- For a target (a node id, a section reference, a document path): the cone of goals a
  change to it would open, walking the stored references and the computed derivations
  from it, each with the kind, the target, and the edge it is reached through, plus
  the [derived data](../compiler/graph.md#derived-data) a commit would recompute. E.g.:

```
ent:order: a change here opens
  review-entity ent:order              via entity-changed
  conform-instance ent:order-4711      via instantiation
  retrace view:usecase/holds           via members
  retrace view:sequence/holds          via members
  recomputed at commit: rel:order~order-item, sm:order, view:class/commerce
```

- Without an argument: the whole board, one line per goal (id, class, mandatory or
  optional, state, readiness), ready goals first, then waiting, blocked, parked,
  failed.

Exit codes: `0`; `1` when the goal or target is unknown.

### jazyk trace

`jazyk trace [path...] [--query TEXT] [--suggest] [--base REF] [--json]` prints what
links documents and code ([trace tool](../compiler/trace.md#trace-tool)). A document or
section shows the files and tests that implement it. A source file or folder shows the
sections it is for. Without a path it shows the current
[change](../compiler/trace.md#the-change). It calls no model and writes nothing.

```
$ jazyk trace src/calendar/reminder.go
change against origin/main: 1 section, 0 source files

src/calendar/reminder.go
  part of ent:calendar
  docs/calendar.md#/calendar/reminders  intent-changed  lnk:calendar-reminders-1f0c2a9b

ent:calendar (Calendar)  src/calendar/**
  stated in docs/architecture.md#/calendar

follow-ups: 1 warning
  warning  f:intent-changed:lnk:calendar-reminders-1f0c2a9b
           docs/calendar.md#/calendar/reminders changed and its code did not: src/calendar/reminder.go
           “Reminders fire ten minutes before the event starts.”
           → change the code to match and link it again, or confirm this id when it already does what the text says
```

A test stands with its last result: `pass` with the day when Jazyk ran it, `reported pass`
when an agent said so ([links](../compiler/trace.md#links)). A ledger row stands as `bound`
before its requirement ([existing bindings](../compiler/trace.md#existing-bindings)).

A component with open follow-ups shows how many it has and the command that lists them. They
can be older than the change. Then the list of the change says `none from this change`.

A follow-up with a `call` prints it as a command after `$`
([what a follow-up is](../compiler/follow-ups.md#what-a-follow-up-is)). Below the list
stand the command that links code, when an item without a command asks for a link, and the
one that dismisses an item. The commands [`sync`](#jazyk-sync) and
[`follow-ups`](#jazyk-follow-ups) print the same way.

Paths are read from the folder the command runs in. Exit `0`, or `2` when a path names
nothing.

### jazyk sync

`jazyk sync` records links and reports what the change left open
([sync](../compiler/trace.md#sync)). Without options it only reports.

- `--link INTENT=FILE[,FILE...]`: link a section, a document, a requirement, or a waiting
  [suggestion](../compiler/authority.md#working-against-a-suggestion) to files. They join
  what the link already names. Repeatable. A test file is recorded as a test, and `FILE::NAME` as one test in it. A
  name that holds a comma goes into `--input`.
- `--component COMPONENT=GLOB[,GLOB...]`: map a component to source paths. The component is
  an entity, or the design section that describes it. Repeatable.
- `--confirm change|ID|SECTION|FILE`: confirm the links whose text and code the change both
  edited or whose text only moved, or one link, section, or follow-up, or every link of a
  file ([confirming](../compiler/trace.md#confirming)). Repeatable.
- `--unlink ID[=FILE,...]`: remove a link or a mapping, or only the named files, tests, or
  paths of it. Repeatable.
- `--ask INTENT=QUESTION`: leave a question about a section for a person
  ([questions in sync](../compiler/trace.md#questions-in-sync)). Repeatable.
- `--propose SECTION=TEXT`: suggest a text for a section of a document a person owns
  ([suggestions](../compiler/authority.md#suggestions)). It would be added at the end of the
  section. A text that replaces another goes into `--input`. Repeatable.
- `--authored SECTION`: name a section you wrote in a document a person owns
  ([edits by hand](../compiler/authority.md#edits-by-hand)). Repeatable.
- `--input FILE`: the tool's arguments as YAML or JSON, for quotes, test results,
  suggestions, and requirements. `-` reads standard input. It combines with the options
  above. It takes all that the options take, so a script needs one call.
- `--dry-run`: report what would be recorded and write nothing.
- `--base REF`, `--json`.

```
$ jazyk sync --link 'docs/calendar.md#reminders=src/calendar/reminder.go' --confirm change
recorded in .jazyk/, commit it with your change: 1 link, 1 confirmed
confirmed: docs/calendar.md#/calendar/attendees
new in ent:calendar: src/calendar/snooze.go
change against origin/main: 2 sections, 5 source files
follow-ups: 1 warning, 2 info
  ...
```

An input file with a quote, a named test and its result, a component, and a suggested text:

```yaml
links:
  - intent: docs/calendar.md#/calendar/attendees
    quote: The editor expands each group into its members.
    files: [src/calendar/attendees.go]
    tests:
      - {path: src/calendar/attendees_test.go, name: TestExpandGroups, result: pass}
components:
  - component: docs/architecture.md#/architecture/calendar
    paths: [src/calendar/]
suggestions:
  - section: docs/calendar.md#/calendar/reminders
    old_text: Reminders fire ten minutes before the event starts.
    text: Reminders fire fifteen minutes before the event starts.
    reason: The new default.
confirm: change
```

The last lines name the sections of the change that the graph has not read
([compiling the change](../compiler/trace.md#compiling-the-change)), and both ways to read
them. An agent does it itself, with the tool or with [`jazyk call`](#jazyk-call). E.g.:

```
not in the graph yet: docs/calendar.md#/calendar/reminders, docs/calendar.md#/calendar/attendees
  an agent reads them itself: jazyk call begin_goals '{"select":["change"]}', or begin_goals on the jazyk MCP server
  jazyk compile --select change starts a model session that does
```

Exit `0`. Exit `1` when an item was rejected; the valid ones are recorded. A usage error
is `2`.

### jazyk follow-ups

`jazyk follow-ups [path] [--all] [--kind KIND[,KIND...]] [--severity LEVEL] [--strict]
[--base REF] [--json]` lists what the change left open
([reading follow-ups](../compiler/follow-ups.md#reading-follow-ups)). `--all` lists the
whole project's. A path lists the ones about that document, file, or folder. Answers of a
person that wait for an agent follow the list, wherever they stand. Questions and proposals
that wait for a person get a line of their own. So does what the compiler has left, e.g.
`left for the compiler, no part of this change: 2 sections to extract, 1 outdated fact`
([background](../compiler/follow-ups.md#background)), and what the change itself left unread, as
in [`jazyk sync`](#jazyk-sync). Exit `0` whatever it finds.
With `--strict` it is the gate of a change ([strict check](#strict-check)). A list that a
severity narrows says how many milder ones it left out, e.g. `follow-ups: only 3 milder
ones` when nothing else is open.

### jazyk dismiss

`jazyk dismiss <follow-up> --reason TEXT` accepts one follow-up as it is, until what it
is about changes, or closes an answer somebody acted on
([dismissing](../compiler/follow-ups.md#dismissing)). `--undo`
withdraws the decision and needs no reason. Exit `2` when no open follow-up has the id.

```
$ jazyk dismiss f:unmapped-code:tools --reason "Scripts for developers, no part of the product."
dismissed: f:unmapped-code:tools
recorded in .jazyk/, commit it with your change
left in the change: nothing
```

### jazyk revert

`jazyk revert <generation>` restores the nodes one conversational graph edit changed and
prints the follow-ups that leaves ([undo](../compiler/follow-ups.md#undo)). `g42` and
`42` name the same generation. A project with several sets needs `--set`. Exit `1` when
the generation kept no copy.

### jazyk call

`jazyk call TOOL [JSON] [--input FILE] [--work ID] [--json]` calls one tool of the
[MCP server](./mcp.md) and prints its reply. It is for an agent in a folder that no server
serves, e.g. one that works in several worktrees. Agents without it once started a server from
scripts of their own and spoke its protocol by hand, twelve times in one session.

- The tools are those of `jazyk mcp all`, and they do what they do there. `jazyk call --list`
  names them, and `jazyk call TOOL --list` shows one with its arguments.
- The arguments are JSON, or YAML in a file that `--input` names. `-` reads standard input.
- A batch stays open between two calls. The reply of `begin_goals` ends with its `--work ID`,
  and each later call on the batch names it. The first characters of the ID are enough while
  they fit one batch alone.
- `jazyk call begin_goals --work ID` prints the opening of the batch again. A second `done`
  on a committed batch prints the answer of the first one.
- `--work` goes on with a batch that `jazyk call` opened. One of another client is
  [adopted](./mcp.md#recoverable-changesets) with `adopt_open_work` once its lease ran out.
- Text of several lines follows the other fields of a reply as it is, under the name of its
  field, e.g. `instructions`. `--json` prints the whole reply as JSON.
- Exit `0`. Exit `1` when the tool refused the call. A usage error is `2`.

An agent compiles its own change with two calls:

```
$ jazyk call begin_goals '{"select": ["change"]}'
{
  "batch": "b41-1",
  "goals": [{"id": "g:reconcile-section:docs/orders.md#/orders/holds", ...}],
  "workId": "w-797d336e0b58369be5021eb80d513836"
}

instructions:
(the text of the change, and what to write down)

this batch stays open: name it in every later call, e.g.
  jazyk call done --work w-797d336e --input -
$ jazyk call done --work w-797d336e --input - <<'JSON'
{"edits": [...], "goals": [...]}
JSON
```

### jazyk ripple

`jazyk ripple [target|generation|doc] [--back]` prints the ripple DAG rooted at a
change: every generation the root led to, the goals each generation opened and the
sessions that resolved them, each with its cause and its one-line justification. It is
a rendering over the [journal](../compiler/graph.md#journal); nothing is stored for it.
Without a root it walks the last build: the cascade rooted at the generation the build
opened with, the whole-build report.
Bare `jazyk ripple` also reports the number of entities with no
[interaction evidence](../consumers/gen.md#coverage-as-a-graph-query) in the current
graph for the selected set.

- For a target (a node id): the last cascade that touched it, from the human edit at
  its root through the generations that followed. A cascade is rooted at an entry that
  carries goals (a session, an edit, a decree); an entry that only records a check run
  names the node without explaining it, so it is skipped when choosing the root. Rooting
  there printed one line and no chain for a requirement a whole build had worked on.
- For a generation (`g87`, or `87`): the full tree forward from it. Rooted at the
  generation a build opened with, this is the whole-build report: the causality DAG,
  the cost totals (sessions, tokens, per goal kind), and the parked and failed goals
  with their reasons (`parked: <goal> (<reason>)`, `failed: <goal> (<reason>)`). A
  generation doubles as the whole-build report this way.
- For a document path: the cascade rooted at the last `edit` entry that dirtied it.
- `--back`: causes instead of consequences. From the root, walk backward through the
  `updated` markers and the recorded causes to the human edit that started everything.

The trace a one-sentence edit leaves (`orders.md`: "held orders expire after 21 days"
becomes "30 days"):

```
edit g87 docs/orders.md#/orders/holds (human)
└─ reconcile-section docs/orders.md#/orders/holds g88: req:orders-6 revised (quote, statement, transition guard)
   │  recomputed at commit: sm:order (held→expired guard), view:sequence/holds
   ├─ rejudge-pair req:orders-6~req:payment-9 g89: consistent
   └─ bind req:orders-6 g90: row stale (requirement-changed), test rewritten, no file implements 30 days → unimplemented
      └─ generate ent:order g91: files rewritten
         └─ verify req:orders-6 g92: pass
gc: no goals derived
converged: 4 sessions, 2 recomputes, 29k tokens
```

A session that resolved one goal prints as one line, as above. A batch that resolved
several prints a header naming the kinds and the count, then one line per goal with its
target and its justification, indented under it:

```
├─ rejudge-pair ×8 g44
│    req:expenses-10~req:expenses-11: consistent, one states the deadline and the other the handoff
│    req:expenses-11~req:expenses-17: consistent, different steps of the same claim
```

Joining eight goals and their justifications into one line, as this once did, put the
whole batch past the width of any terminal.

Every line is a journal entry; every indent is a goal with its cause and justification
on record. The `recomputed at commit` line is
[derived data](../compiler/graph.md#derived-data) following the requirement without a
session. Parked and failed goals print after the tree with their reasons; a build with
none says so.

Exit codes: `0`; `1` when the root is unknown (no journal entry touched the target, no
such generation, no `edit` entry for the document) or the journal is empty.

CLI graph inspection: CLI graph inspection exposes planned session context, graph search, and committed causal history.

### jazyk context

`jazyk context <target> [--depth N] [--expand HANDLE...]` prints what the
[`load`](../compiler/context.md#tools) tool renders for a target: the target in full,
its edges, each neighbor as a stub, and the [status block](../compiler/context.md#rendering)
of the resulting [loaded set](../compiler/context.md#the-loaded-set) with its
[handles](../compiler/context.md#policy). This is the debug window into the loaded set:
what this command prints is exactly what a session sees after `load({target, depth})`,
under the same context budget (a registry constant, see
[the limits registry](../compiler/graph.md#limits)). `--expand` follows the named handles before
printing, as `expand` would.

`<target>` is any node id (entity, requirement, view) or a section reference. E.g.:

```
jazyk context ent:shopping-cart --depth 2
jazyk context view:class/commerce --expand h:view:class/commerce:members
```

### jazyk query

`jazyk query <text> [--json]` runs the [search tool](../compiler/tools.md#read-tools)
and prints the matches, one `id (name): definition` line each; `--json` prints one
`{"id", "name", "definition"}` object per line instead. Exit `0` when something
matched, `1` when nothing did (the text form says so on stderr).

### jazyk gen

`jazyk gen [entity...]` runs the built-in [generation](../consumers/gen.md) worker over
the ledger goals: [`bind`](../compiler/goals/bind.md), [`generate`](../compiler/goals/generate.md),
and [`verify`](../compiler/goals/verify.md) sit on the same board at tier 4. `bind`,
`generate`, and [`derive-criteria`](../compiler/goals/derive-criteria.md) are gated by the generate
[release](../compiler/control-plane.md#the-generate-release), and `jazyk gen` is that
release. `verify` is not release-gated (verification writes nothing into the
deliverable). It writes the criteria its entities still lack, then runs `generate` goals
without an exhaustive binding phase first:
each entity's source and tests develop together in one bounded session. The coding
agent chooses their order and reuses existing bindings. Implementation is written into the
[deliverable](../compiler/project-settings.md#generation), within the set's `source`, and recorded as a
manifest in the [ledger](../consumers/gen.md#the-ledger). With no arguments it covers
every entity that has at least one requirement, leaf entities first, grouped by
component where containment gives one, skipping entities whose facts are unchanged
(`--force` regenerates everything). Dense entities generate in parts. The layout and run commands are the generator's choices, derived from the documents.
The [medium](../consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated)
is decided once per deliverable, before the first session. For a buildable medium,
the run invokes [the build](../consumers/gen.md#the-build) after generation completes.
It reports what it produced or why the build failed. Incomplete or stopped generation
skips the final artifact build. A choice the documents do not settle is
recorded as an `invented-choice` diagnostic graded by the scope of the invention.
`jazyk codegen` and `jazyk testgen` print a pointer to `jazyk gen` and exit `2`
without running anything.

CLI generation and verification: CLI generation and verification commands run the selected deliverable’s ledger work and report its implementation and verification status.

### jazyk test

`jazyk test [target...]` runs [verification](../consumers/gen.md#runners): the
[`verify`](../compiler/goals/verify.md) goals. With no arguments it processes every
runnable ledger row; entity ids select their requirements' rows; requirement ids select
rows directly. Legacy `programmatic` tests run their recorded command and pass on
exit 0. A `programmatic` test that references a saved task uses the result of its
uniquely matched JUnit case from a complete collection. Skipped, missing, ambiguous,
or uncollected cases remain unverified. `llm` rows run the in-process harness,
judging the criteria against the requirement's `statement`. `--kind programmatic|llm`
filters; `--force` also reruns `verified` rows;
`--list` prints the derived status table (one row per requirement: id, `statement`,
status, and for a row that is not `verified` the reason and the repair the ledger
names, e.g. `stale-test  the test file changed  rerun: jazyk test req:orders-6`)
without running; `--audit` rebuilds the ledger from the artifact markers. Exit
0 when every targeted row is `verified`, 1 otherwise. A requirement that a
[link settles](../compiler/trace.md#what-a-link-settles) has no recorded test to run.
`--list --force` shows it as `linked`.

### jazyk decompile

`jazyk decompile [path...]` runs [decompilation](../consumers/decompile.md): draft
documents describing what the code under the named scopes does (default: the whole
[unclaimed report](../consumers/bind.md#the-unclaimed-report)). The command records
the decompile release for its scopes; with an agent attached and preferred by the
[dispatch](../compiler/control-plane.md#dispatch) preference, the agent's watcher does
the drafting, otherwise the built-in worker runs each scope as one draft session with
read-only file tools over the deliverable. Drafts land in the docs tree carrying
`unratified` diagnostics until edited ([ratification](../consumers/decompile.md#ratification)).
Decompilation is not a board goal and has no auto mode; this command and the GUI's
decompile action are the only triggers.

### jazyk docsgen

`jazyk docsgen` renders the documentation pages into `<out>/derived/docsgen/` on demand, without
compiling: the per-entity requirements documents (each entity's definition, its
requirements with their quotes, its relationships, and the rendered images of its
relevant views), the [entity cards](../consumers/docsgen.md#entity-cards) under
`entities/`, the [level pages](../consumers/docsgen.md#level-pages) under `levels/`,
and the [diagram pages](../consumers/docsgen.md#diagram-pages) under
`diagrams/<kind>/`, every image linked relatively into `<out>/derived/diagrams/`
([output layout](../compiler/diagrams.md#output-layout)). The summary line counts every
page written, all four kinds together. The [diagrams](../compiler/diagrams.md#rendering)
render with it, skipped for unchanged `.puml` content, so every image link resolves.
The same render runs after every committed changeset. See
[documentation generation](../consumers/docsgen.md#the-requirements-document).

### jazyk viewer

`jazyk viewer [--out FILE]` renders the graph into one self-contained HTML file
(default `<out>/derived/graph.html`). An `--out` value ending in `.html` names the
report file. Other values select the store output directory. See [viewer](./viewer.md).

### jazyk gui

`jazyk web` is an alias for `jazyk gui` and accepts the same options.

`jazyk gui [--port N] [--no-open] [--watch] [--gui-url URL] [--no-token] [--dev]` starts the
[GUI](./gui.md)'s server: the JSON API, the event stream, and the language server over
WebSocket, then opens the editor page at [jazyk.dev](../site.md#the-editor) with the
port and the token in the address, so the page connects to this server
([connecting to a local jazyk](./gui.md#connecting-to-a-local-jazyk)). The binary
carries no page. `--no-open` prints the address instead of opening the browser.
`--gui-url URL` (or `JAZYK_GUI_URL`) opens another copy of the page (a dev server, a
fork) and admits that origin. `--watch` starts in the automatic
[compile mode](./gui.md#workflow-modes) (default:
changes queue and compiling is an explicit click). Binds `127.0.0.1` only.

### jazyk mcp graph

Start the [MCP server](./mcp.md) on stdio. Read tools by default; `--write` adds the
[write tools](../compiler/tools.md#write-tools). `jazyk mcp <toolsets>` serves the
other [toolsets](./mcp.md#toolsets): `compile` claims goal batches
([compilation over MCP](./mcp.md#compilation-over-mcp)), `generate`, `verify`,
`decompile`, `benchmark`, `chat`, and the dedicated task toolset `runtime`.
`all` is `compile,generate,verify,decompile,chat`,
the entry `jazyk init` writes. A chat serving lists a core catalog and adds a
workflow's tools when its skill is read; `--all-tools` lists every tool at once
([skill-gated tools](./agent-workflows.md#skill-gated-tools)).

### jazyk acp

`jazyk acp` starts the [IDE-facing ACP proxy](./acp.md#the-ide-proxy) on stdio. An
IDE spawns it as its "Jazyk" agent; it drives the configured downstream agent and
adds jazyk in between: tool injection, doc edit delegation, slash commands, build
status. Outside a jazyk project it is a transparent passthrough. Not meant to be run
by hand.

`jazyk acp install --ide <client>` registers Jazyk with an ACP client:
`zed`, `jetbrains`, `vscode`, `cursor`, `neovim`, `emacs`, `obsidian`, `acpx`, `marimo` (see
[registration](./acp.md#registration)). The editor may also be given positionally
(`jazyk acp install zed`). For a client whose config jazyk writes, the entry is
merged in place, leaving comments and other agents alone; for the rest, the snippet
to paste is printed. Exit `0` when the entry was written, was already current, or the
snippet was printed, `1` when a file could not be written.

### jazyk agent

`jazyk agent` starts the [embedded ACP agent](./acp.md#the-embedded-agent) on stdio:
a generic agent over the configured [LLM endpoint](../compiler/project-settings.md#llm)
with no jazyk knowledge. Jazyk spawns it when the `embedded` profile is selected. Not
meant to be run by hand.

### jazyk lsp

`jazyk lsp [--stdio]` starts the [language server](./lsp.md) on stdio. It serves the
last committed graph and its rendered diagrams, and a rebuild refreshes it. It writes
only through its explicit [commands](./lsp.md#commands): answering a diagnostic,
editing a document set, and `jazyk.compile`, which builds one set with the LLM
settings this command resolved. `--stdio` is accepted and changes nothing: LSP clients append it
to name the transport (the VS Code client library does), and a server that refused it
would crash on every start.

### jazyk merge-file

`jazyk merge-file <base> <ours> <theirs> <path>` is the git merge driver for set files,
run by git, not by hand. It merges one committed file of a set field by field and
writes the result over `<ours>`, exiting zero, or leaves conflict markers and exits
non-zero when the file does not parse. The rules are in
[merging through git](../compiler/jazyk-folder.md#merging-through-git).

### jazyk replay

`jazyk replay [file|dir...]` runs [replays](../benchmark/replays.md): cases whose tool
calls are scripted, graded against the harness without a model. It prints one line
per step and per check and exits non-zero on any mismatch. With no argument it runs
the replays under `docs/benchmark/replays/`. `jazyk replay extract <trace.jsonl>
<label>` writes a replay for one session of a trace to stdout, the recorded outcomes
as its expectations, for the author to trim and correct.

### jazyk benchmark

Grade whether the configured [agent](../compiler/project-settings.md#acp) and model
can drive jazyk's [sessions](../compiler/sessions.md). See
[benchmark](../benchmark/benchmark.md); cases per goal kind are deferred there. Results
land in `<set-id>/benchmark/results.yaml` in the
[log directory](../compiler/jazyk-folder.md#logs), per-case transcripts under
`<set-id>/benchmark/trace/`. `jazyk benchmark [case...]` grades
[a subset](../benchmark/benchmark.md#running-a-subset) for iterating on one failure.
`jazyk benchmark --project <dir> --goal <goal-id>` runs one goal's session from a
copy of a real project, prints the outcome and the transcript path, and touches
nothing ([snippets](../benchmark/benchmark.md#snippets-from-a-real-project));
`--force` runs the goal even when the board holds it blocked.

## Common options

- `--agent NAME`: the [ACP agent profile](../compiler/project-settings.md#acp) to use.
- `--llm-base-url URL`: the LLM endpoint (used by the embedded agent).
- `--model M`: the model to use (used by the embedded agent).
- `--api-key K`: sent as a bearer token (used by the embedded agent).
- `--out DIR`: the out directory (default `.jazyk/<set-id>/`). It requires `--set` and
  never names project metadata or another set's store.

## Help

- `jazyk --help` (or `-h`, or `jazyk help`) prints the top-level usage: one line per
  command, in four groups in this order, plus the common options. The groups put what
  a person types most at the top and what programs spawn at the bottom:
  - Start here: `init`, `setup`, `gui`, `sets`, `status`, `compile`, `benchmark`, and
    one line naming the [launcher's](#jazyk) choices, each a command.
  - Actions on the project: `sync`, `check`, `watch`, `gen`, `test`, `decompile`,
    `docsgen`, `release`, `answer`, `dismiss`, `revert`, `spend`, `replay`, and the task
    commands `tasks`, `runs`, `run`, `run-status`, `run-log`, `run-cancel`.
  - Inspect: `trace`, `follow-ups`, `preview`, `explain`, `ripple`, `context`, `query`,
    `viewer`.
  - Run by IDEs and agents, not by hand: `call`, `mcp`, `acp`, `lsp`, `agent`, `monitor`.
- `jazyk <command> --help` prints that command's usage: its arguments, the options it
  honors (only those), and its exit codes where they carry meaning. `jazyk help <command>`
  is equivalent.
- Help prints to stdout and exits `0`. Bare `jazyk` is the [launcher](#jazyk), never
  the help; an unknown command (with or without `--help`, or after `help`) prints one
  line naming it and pointing at `jazyk --help`, and exits `2`.
- The options a command honors are exactly the ones its help lists. An option a
  command does not honor, an option jazyk does not define, an option missing its value,
  a value that is not a whole number where one is required (`--sessions`, `--depth`,
  `--port`, `--option`), or more positional arguments than the command takes is a
  usage error: one line naming the problem and the help to read, on stderr, exit `2`.
  Nothing runs and nothing is written. A misspelled option is never taken for a
  document path, and a bad `--sessions` value is never taken for an unlimited run.

## Project discovery

The CLI walks up from the working directory to the nearest `jazyk.toml` and treats that
directory as the project root. A [redirect](../compiler/project-settings.md#redirect)
found above the working directory is a boundary, not a capture: discovery stops there
and the command runs ad hoc at the working directory. Paths never skip discovery: the
paths `jazyk compile` takes select the document sets that claim them, and `check` and
`watch` take no paths. Each set's state lives in `<root>/.jazyk/<set-id>/`.

## Project task commands

`jazyk tasks` lists task definitions and runtime availability. `jazyk runs` includes
the recent run history. `jazyk run <task-id>` submits a finite task and returns its
durable run ID. `jazyk run-status <run-id>`, `jazyk run-log <run-id>`, and
`jazyk run-cancel <run-id>` inspect, read, and cancel it. They print JSON and follow
the [help](#help) rules: `--help` prints their usage, and a missing id, an extra
argument, or an unknown option is a usage error with exit `2`. These commands use local
Docker without a Cloud account. See [Task execution](../compiler/task-runtime.md).
