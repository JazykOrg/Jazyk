# LSP

[Binary documents](../compiler/binary-documents.md#diagnostics-and-agents) use
read-only text projections for ranges. `jazyk/document` accepts `uri` and returns
original bytes, projection, and located diagnostics for a custom editor.

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

`jazyk lsp` starts the language server over stdio, with Content-Length framed JSON-RPC.

The server is thin. It reads the [graph store](../compiler/graph.md) and
the rendered [diagrams](../compiler/diagrams.md#output-layout) and maps graph nodes to
editor positions. It shares the deterministic document-link check with the compiler.
Hovers, diagnostics, and every other request read only and never call the LLM. Its
writes are explicit, human-initiated [commands](#commands): answering a
[diagnostic prompt](../compiler/model/diagnostic.md#prompts), editing a document set,
starting a compile, and writing the [last-build projection](#commands) of a document.

Native document links use standard file URLs. Drive letters, Unicode, spaces and
URI delimiters round-trip through the URL library. A non-file URI does not name
a local document. Windows verbatim path prefixes and drive-letter URLs identify
the same project files.

## Editor setup

The launcher configures the language server separately from the ACP chat agent.
An ACP registration does not connect the language server.

- VS Code and Cursor use the extension in `bootstrap/editors/vscode/`.
- Zed uses the [Zed extension](../../bootstrap/editors/zed/README.md). It attaches to Markdown
  without replacing Zed's grammar. `jazyk zed` enables `jazyk` in the project's
  `.zed/settings.json` and records the executable under `lsp.jazyk.binary`.
  Other Markdown servers and settings remain intact. The extension is opt-in.
- The JetBrains choices use one [JetBrains plugin](../../bootstrap/editors/jetbrains/README.md), with
  the free LSP4IJ client. This includes IntelliJ IDEA, PhpStorm, WebStorm,
  PyCharm, GoLand, RustRover, CLion, Rider, and RubyMine. The plugin attaches to
  Markdown only in a Jazyk project. Each launcher records the executable in
  `.jazyk/local/ide.json`. ACP settings remain separate.

Adapters depend on an installed `jazyk` binary. They contain no compiler or LSP
runtime. The launcher downloads adapters from a versioned GitHub editor release,
verifies their SHA-256 checksums, and caches them outside the project. Marketplace
publication is optional. Source checkouts can use built local artifacts.

VS Code and Cursor record `jazyk.server.path` in their user settings. On macOS
these are `~/Library/Application Support/Code/User/settings.json` and
`~/Library/Application Support/Cursor/User/settings.json`. Linux uses
`~/.config/<Code|Cursor>/User/settings.json`; Windows uses
`%APPDATA%/<Code|Cursor>/User/settings.json`.

Zed uses the supported Install Dev Extension action for a downloaded source
adapter before public gallery publication. The launcher prepares the directory
and prints the action and path. It does not write Zed's private extension state.
JetBrains installs the adapter through a GitHub-hosted custom plugin repository
and its native plugin installer, including LSP4IJ. A running IDE needs a restart.
Missing release assets or failed downloads are errors, with an actionable path.
An installed adapter is setup evidence. A successful LSP initialize exchange and
document diagnostics are connection evidence.

Editor adapters launch the existing native server. They never compile documents or
call a model on their own; only the explicit `jazyk.compile` command starts a build. Diagnostics, hover, definitions, references, completion and quick
fixes use standard LSP. Client support determines diagram images, code lenses,
and server-driven navigation. Freeform diagnostic answers remain available through
the CLI and ACP chat.

## Capabilities

- Diagnostics: open [diagnostics](../compiler/model.md#node-kinds) are published inline,
  anchored by locating each `quote` in the open document (see
  [shared fields](../compiler/model.md#shared-fields)). Quotes survive unrelated edits, so
  anchors stay put while typing. Findings of the
  [checks](../compiler/compilation.md#checks) publish the same way when their subject
  carries a quote: a `contradiction` diagnostic sits on the sentence that supports its subject.
- Missing document links are checked against the current editor text and project
  files, even before compilation. The shared `broken-link` check highlights each
  link with UTF-16 ranges and names the missing target. Saved targets and file
  watcher notifications refresh open documents without requiring a graph change.
  A stored suppression for that source-target pair remains respected. A link to a
  heading that does not exist shows as the
  [follow-up](../compiler/trace.md#links-between-documents) of the same name.
- Diagnostic ranges use the shared [location resolver](../compiler/model/diagnostic.md#locations).
  Every located quote in the document is published once per finding and range.
- A finding about a whole section (e.g. `suspicious-non-normative`) is published on
  the section's heading text,
  never across its body. A section without a heading (the text before a
  document's first heading, a document with none) anchors on its first sentence: the
  text up to the first `.`, `!`, or `?` that ends a word in its first paragraph, or
  that paragraph's first line when no sentence ends in it. A `diagram` section anchors on its opening fence line. The
  anchor is located in the current text, so it follows edits above it. E.g.:

  ```markdown
  ## Payments                       ← suspicious-non-normative lands here
  A payment is captured when its order ships.
  ```
- A finding about an entity (an entity subject, e.g. a parked `review-entity` goal)
  is published on the entity's defining mention only, the sentence
  [go to definition](#capabilities) lands on, never on every sentence that names
  the entity. When that sentence no longer locates in the current text, the finding
  sits on its section's heading. Other documents that mention the entity show
  nothing for it.
  Prompt code actions use those same ranges, including related context.
  Related document locations identify the affected context without inventing a quote.
- Recorded implementation sites and programmatic test names also expose traceability
  in source files. Each located anchor shows a clickable requirement code lens.
  Hovering its line shows the requirement card, its acceptance criteria, and each
  criterion's recorded test link and verdict. Go to definition opens the original
  requirement quote, or its generated requirement heading when no quote is available.
  Shared lines expose every attached requirement. Anchors relocate against the open
  editor buffer. Lost anchors and requirements removed from the graph show no lens.
  Project-wide servers read every document set's ledger and qualify requirement IDs.
  The VS Code adapter attaches to source files as well as Markdown. Other language
  servers keep providing their language features.
- [Follow-ups](../compiler/follow-ups.md) about the open file are published beside the
  diagnostics: errors and warnings of the whole project, and infos of the
  [change](../compiler/trace.md#the-change). In a document one sits on the sentence it
  quotes, otherwise on its section's heading. In a source file it sits on the line it
  quotes, otherwise on the first line. The message is its `note` and its `do`, the code
  is its `kind`. A follow-up that is a stored diagnostic, e.g. a suggestion, is published
  once, as the diagnostic.
- [Links](../compiler/trace.md#links) show on both sides:
  - In a document, a code lens on the linked heading or sentence names the files, e.g.
    `⇄ reminders.py, test_reminders.py`, and the link's status when it is not
    `current`. A click opens the first file. Hovering a linked heading or sentence lists
    the files, the tests with their last results, and the
    [component](../compiler/trace.md#components). On an entity's name these follow the
    entity's card.
  - In a source file, a code lens on the first line names each section the file
    implements, e.g. `implements docs/calendar.md › Reminders`, and the component that
    owns the file, e.g. `part of Calendar`. A click opens the document at that place.
    A requirement only the [ledger](../compiler/trace.md#existing-bindings) binds counts
    like a link here. Three of them get a lens, and hovering the first line lists all.
  - Go to implementation answers the files and tests of the links that stand at the
    position: the sentence there, on a heading everything of its section, otherwise the
    section or the nearest linked one above it. On a requirement's quote the files and
    tests of its ledger row come first.
- Go to definition: entity → its defining mention.
- References: entity → all mentions across documents.
- Hover on an entity: the [card](../consumers/docsgen.md#entity-cards) in short,
  read from the same model docsgen renders. In order: the name with its stereotype and
  the `definition`; `Sits in`, the breadcrumb as text; the image of the view the
  entity is used in (the structural level view of the parent's level, the scope root's
  for a parentless entity), embedded as a markdown image whose source is the `file://`
  URI of the rendered `.svg` at `<out>/derived/diagrams/<kind>/<slug>.svg`
  ([output layout](../compiler/diagrams.md#output-layout)), captioned with the view id;
  under it, when the entity has children, a link with the child count. It opens the
  authored inside view's [diagram page](../consumers/docsgen.md#diagram-pages) when
  present and the entity's containment level page otherwise. The hover embeds at
  most one image. A [component](../compiler/trace.md#components) that owns code names its
  source paths on one line. Then one line links the card, the requirements document with its
  requirement count, and the parent's level page when the entity has a parent. A derived or decreed entity's last line
  says so and names the pending proposal. Blocks are separated by blank lines, so every
  markdown renderer keeps them apart. Editors render markdown images in hovers. E.g.:

  ```markdown
  **Funds** «component» · Funds gathers the balances and methods a customer spends at Checkout.

  Sits in: Public › Checkout › **Funds**

  ![view:class/checkout](file:///home/ana/shop/.jazyk/ds_main/derived/diagrams/class/checkout.svg)

  Inside: [view:class/funds](file:///home/ana/shop/.jazyk/ds_main/derived/docsgen/diagrams/class/funds.md) (3 children)

  [card](file:///.../derived/docsgen/entities/funds.md) · [requirements (0)](file:///.../derived/docsgen/funds.md) · [level: Checkout](file:///.../derived/docsgen/levels/checkout.md)
  ```

  The image is the build output the last commit rendered; the hover never renders a
  view itself. When the `.svg` is missing (the renderer failed on its `.puml`), the
  caption stands alone, linked to the view's diagram page and marked `not rendered`;
  nothing is invented. When the ledger holds a row for one of the entity's requirements
  ([the ledger](../consumers/gen.md#the-ledger)), the hover appends a verification
  summary over those rows (verified over total, failing and stale counts); a project
  that never generated shows no such line. The links are plain `file://` URIs so any client navigates; the VS
  Code extension opens the walk's pages (cards, diagram pages, level pages) in the
  markdown preview beside the document, and leaves the requirements document link as a
  file link so it lands on the heading's line.
- Go to type definition on an entity: the entity's card at
  `<out>/derived/docsgen/entities/<slug>.md`, at line 0. Definition stays the defining mention
  in the prose; the type definition is the walk. From the card the reader clicks
  through levels and diagrams in the editor's markdown preview, every link relative
  under the out directory.
- Hover inside a requirement's located quote: the requirement card, three parts, each part
  linked. The hover range is the located quote, so the whole statement highlights.
  - The requirement: the ID, `statement`, [status word](../consumers/gen.md#status-words),
    located source links, and acceptance criteria. The card links each recorded
    criterion test and shows its verdict. A link opens the requirement's heading
    in its entity's requirements document at `<out>/derived/docsgen/<slug>.md`. When a flow view lists the requirement as a member, the
    image of the smallest such view sits above the card by the same rule as for
    entities, so the step shows in its flow.
  - The code: the requirement's implementing
    [sites](../consumers/gen.md#traceability), each linking to its file at the line the
    site relocates to, marked when the site moved or was lost. A manifest file that
    carries no site links to the file itself.
  - The test: the kind and label, a link to the artifact at the line the test name sits
    on, the derived [status](../consumers/gen.md#status-is-derived-never-stored) and its
    reason with the last run time and the run command, and the evidence tail from the
    last verdict.
  - Links are absolute `file://` URIs with an `#L<line>` fragment, so any client
    navigates; image sources are `file://` URIs too. The requirement link also carries
    `?req=<id>`, and so does the test link when the artifact is an `llm` test's
    criteria (metadata under the out directory, not part of the product). A client that
    reads the parameter (the [GUI](./gui.md#editor)) opens the requirement itself; a
    client that ignores it still lands on the file.
  - Without a ledger row the code and test parts show the files and tests of the
    [link that settles](../compiler/trace.md#what-a-link-settles) the requirement, each
    test with its last result. Without a link either, they read as not generated.
    Nothing is invented: the card shows what the ledger and the links record, never a
    guess at which file implements what.
- Code actions on a follow-up: `intent-changed` and `code-changed` offer "The code still
  matches", which [confirms](../compiler/trace.md#confirming) the link, every link of the
  edited file, or the bound requirements the follow-up speaks for. `review-intent` offers
  "Reviewed", which dismisses it. Both are a person's click.
- Code actions: a published diagnostic that carries a
  [prompt](../compiler/model/diagnostic.md#prompts) offers its options as code
  actions on the anchored range, so the question sits inline in the file where the
  finding is. An `edit` option is a quick fix ("Apply: `<label>`"); an `answer`
  option is "Answer: `<label>`". Both run `jazyk.answerDiagnostic` on the server:
  - An `edit` option applies as a [dual write](./acp.md#dual-write-tools) on disk and
    resolves the diagnostic immediately; the republish removes it from the editor.
    Editors reload externally changed files as they do for any tool.
  - An `answer` option records the reply and hands it to an
    [answer session](./acp.md#answer-sessions); the diagnostic republishes as
    resolved when that session lands.
  - A [ratification proposal](../compiler/model/diagnostic.md#ratification-proposals)
    (`ratification-pending`) offers its `edit` option as the quick fix that inserts the
    proposed sentence: applying it is the dual write that flips the fact's provenance
    to `quote`; its "retract" answer retracts the fact. A `decision` prompt offers its
    options the same way.
  - Freeform replies need a text input, which base LSP does not define; clients with
    an input surface (the [GUI](./gui.md#questions), the VS Code extension's
    `Jazyk: answer` command) send `jazyk.answerDiagnostic` with `text` instead of an
    option index. Base clients still get every option.
- Completion: entity names and aliases, from the name index (see
  [derived data](../compiler/graph.md#derived-data)).
- Code lens: every requirement sourced in the open document shows one lens above its
  located quote: the requirement id and its
  [status word](../consumers/gen.md#status-words). The attachment is visible without
  hovering. A lens is emitted only where the quote locates, so a broken quote never
  shows a misplaced lens. Clicking runs `jazyk.openRequirement` (declared under
  `executeCommandProvider`); the server answers with a `window/showDocument` request
  that opens the requirement's heading in its entity's requirements document at
  `<out>/derived/docsgen/<slug>.md` (see [documentation generation](../consumers/docsgen.md)).
  Navigation is server-driven, so any LSP client gets it without client-side commands.
- Document links: every whole-word occurrence of an entity name or alias in an open
  document links to that entity's requirements document at `<out>/derived/docsgen/<slug>.md`
  (see [documentation generation](../consumers/docsgen.md)). A reader clicks any mention
  of a concept and lands on its assembled requirements. Links are emitted only when the
  target file exists.
- Inlay hints: at the end of each located requirement quote in the open document, one
  hint with the requirement's [status word](../consumers/gen.md#status-words), e.g.
  `· verified`. Its tooltip names the requirement id, the derived status, and its
  reason. A hint is emitted only where the quote locates, the code lens rule, and only
  inside the requested range. A project that never generated shows no `not built`
  hint: every sentence would carry it. Questions and `linked` requirements still show.
- Semantic tokens (`full`): every whole-word, case-insensitive occurrence of an entity
  name or alias, the same occurrences completion offers, is one token, so themes color
  entity mentions. The legend has one token type, `type`, and one modifier,
  `jazykEntity`. The longest name wins where occurrences overlap. Unlike document
  links, a token needs no requirements document. Document links stay the navigation.
- Document highlight: inside a requirement's located quote, the whole quote highlights,
  with the located quotes of the requirement's criteria in the same document.
- Document symbols: the stored [section tree](../compiler/model/section.md) of the open
  document, as nested symbols named by their headings. Fenced blocks and the text
  before the first heading are not symbols. Each symbol's `detail` gives the number of
  requirements sourced in the section and its read state from
  [coverage](../compiler/model/section.md#coverage): `read` (`covered`),
  `not normative` (`non-normative`), or `not read yet` (`unprocessed`, or no mark).
  E.g. `3 requirements · read`. Ranges come from the current text: a section that
  still parses at the same reference takes its current lines, otherwise its stored
  ones.
- Workspace symbols: entities, matched by name or alias, and requirements, matched by
  `statement` or id, across all document sets. The match is a case-insensitive
  substring of the query; an empty query matches everything. An entity is located at
  its defining mention, a requirement at its quote. At most 200 symbols answer.
- Changed since last build: on the heading line of each section of the open document
  whose current text hashes differently from its stored section (the comparison the
  [dirty set](../compiler/reconciler.md#dirty-set) makes), one code lens
  `Changed since last build`. A section new since the last build counts as changed.
  The text before the first heading lenses on its first line. Clicking runs
  `jazyk.showLastBuild` (see [commands](#commands)).

## Commands

The server declares these commands under `executeCommandProvider`. Each runs only
when a client sends `workspace/executeCommand`, never as a side effect of another
request.

- `jazyk.openRequirement`: open a requirement's heading in its requirements document
  (see the code lens under [capabilities](#capabilities)).
- `jazyk.showLastBuild`: write the document as the last build stored it to
  `<out>/derived/last-build/<doc path>` and answer with a `window/showDocument` request that
  opens it. The text is the stored sections'
  [raw](../compiler/model/section.md#fields) joined in document order
  ([reconstruction](../compiler/parsing.md#reconstruction)). `<out>` is the out
  directory of the document set that holds the document. The file is a projection:
  local, rewritten on every call, safe to delete. The command never touches the graph.
  A client with a diff view compares the two files.
- `jazyk.answerDiagnostic`: answer a [diagnostic prompt](../compiler/model/diagnostic.md#prompts)
  with an option index or `text` (see the code actions under [capabilities](#capabilities)).
- `jazyk.openLink`: open one side of a [link](../compiler/trace.md#links),
  `{link, side: code | intent}` (see the code lenses under [capabilities](#capabilities)).
  With a [component's](../compiler/trace.md#components) id it opens the section that
  describes the component, or its entity's defining mention.
- `jazyk.confirmLink`: [confirm](../compiler/trace.md#confirming) one link, every link of
  a source file, or what one follow-up speaks for, `{link}`. The reply is the reply of
  [`sync`](../compiler/trace.md#sync).
- `jazyk.dismissFollowUp`: [dismiss](../compiler/follow-ups.md#dismissing) one follow-up,
  `{id, reason}`. Without a `reason` only `review-intent` is accepted, as `reviewed`.
- `jazyk.documentSets`: the project's [document sets](../compiler/document-sets.md) and
  their summaries, the reply of `jazyk sets list`.
- `jazyk.previewDocumentSet`: preview one set's configuration edit (resolved paths,
  overlaps, affected sets) without writing.
- `jazyk.saveDocumentSet`: apply that edit to `.jazyk/jazyk.toml`, with the same
  expected-revision check as the GUI.
- `jazyk.compile`: start a [build](../compiler/compilation.md#a-build) of one set,
  named by `setId`; a project with exactly one set may omit it. In a project with
  several sets a call without `setId` is refused with a message to choose a document
  set, and nothing starts. The reply names the started set and returns at once:
  - Inside the [GUI server](./gui.md) (the editor's `/lsp` WebSocket), the build is a
    GUI [job](./gui.md#jobs), queued, cancellable, and visible like any other.
  - Over stdio, the server runs it with the LLM settings
    `jazyk lsp` resolved from its flags, the environment, and the configuration. A
    second call while it runs is refused. On `exit` the server cancels it and waits
    for it to stop at a boundary, so no build is cut off mid-commit.

## Rebuilds and refresh

The server compiles only when a person runs the [`jazyk.compile`](#commands) command;
otherwise builds run when the owner triggers them elsewhere (`jazyk compile`,
`jazyk watch`, the GUI, or `/compile` in an IDE chat). What the LSP knows about
pending goals reaches the IDE's chat surface through the
[proxy](./acp.md#lsp-and-the-proxy), not through the LSP itself. Refresh is
event-driven when clients send `workspace/didChangeWatchedFiles` for each set's
`local/build.yaml` generation marker or for `.jazyk/jazyk.toml`. VS Code and Cursor
also watch legacy flat `status.yaml` and `build.yaml` markers. The server compares
the generation counters and configuration hash on each request. It reloads the
graph only when they change and republishes diagnostics for open documents (see
[concurrency](../compiler/graph.md#concurrency)). The stdio server also compares
these markers every two seconds as a fallback. Hover images are read from disk
at hover time. A view's file path is stable across builds, so a rebuilt diagram
appears at the next hover without a reload.

Links and follow-ups come from the documents, the source files, and git. The server reads
them on a thread of its own, so typing never waits for them. It reads them again after a
save, a watched file change, a commit, and a command, and while the editor is in use. It
rests at least ten times as long as the last read took. They describe the saved files,
not an open buffer, and appear when the first read ends. After such a read, and after a
reload of the graph, a client that supports it is asked to fetch its code lenses and
inlay hints again.

## Build activity in the log

The server tails build activity into its log channel (stderr, which editors surface as
the extension's output panel):

- when the store lock is taken or released, one line marks the build starting or
  ending,
- when the generation counter moves, one line per committed mutation, read from the
  [journal](../compiler/graph.md#journal): the entry kind (a session's goal batch, or a
  store-level kind such as `edit`, `gc`, `decree`), the operation, and the node id;
  then one line per goal the entry resolved (with its justification) or opened (with
  its cause).

The log is a mirror of the journal, so watching the output panel during a build shows
the same additions, updates, deletions, and goal movements the audit trail records.

## Requirement source locations

Diagnostic locations, navigation, and traceability include every source location
of a requirement. Multi-sentence quotes use their full located range.

## Multiple anchors of one obligation

A requirement hover highlights the source under the cursor, including a later
anchor in the same document. Its card lists every source link. Definition requests
from recorded product sites return all live source ranges. Redirected requirement
ids in older ledger rows resolve to the surviving requirement. Opening a requirement
skips missing source quotes when choosing a navigation fallback. Offline viewer
cards display every attached source.

## Opening agent chat

The VS Code extension contributes `Jazyk: Open Chat`. It activates ACP Client and
connects to the registered Jazyk agent and opens its chat panel. If ACP Client is missing, it offers its extension page
and names `jazyk setup vscode` (or `jazyk setup cursor`) as the setup command.
This command is available even when the language server cannot start.
