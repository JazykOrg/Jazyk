# Generation

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

Generation makes the semantic graph into the end product and the tests that hold it to
its spec, in one workflow. It reads the graph through the
[loaded set](../compiler/context.md#the-loaded-set) and the
[read tools](../compiler/tools.md#read-tools), never the raw source files. The graph, not
the prose, is the spec. Local assets named by quoted facts are generation inputs.
The worker receives their paths and digests with the graph.

The end product is called the deliverable. It is usually code, but the workflow does not
assume software: a book, a schematic, a course. Whatever the requirements describe,
generation produces it. Tests tie the requirements to the deliverable. A generation
session develops implementation and tests together. The model chooses their order,
reuses current bindings, writes missing tests, and checks the resulting implementation.
It does not need a separate binding pass or a failing execution before writing source.
[Binding](./bind.md) remains available to inspect and test an existing deliverable.

Generation is goal work on the board: a `generate` goal per entity whose facts differ
from the ledger, ready once the sections it rests on are extracted, resolved
when `record_generation` lands ([the generate goal](../compiler/goals/generate.md)).
Anything the deliverable needs that the documents do not state is an ambiguity; generation
chooses, records the choice, and raises it ([invented choices](#invented-choices)).

Generated-file listings use document-relative paths with `/` separators on every
native platform.

## The deliverable

The deliverable is the project directory itself: the generated product lands beside
`.jazyk/`, and the default docs glob keeps `docs/` as source. The selected document
set's `source` patterns say which of its files generation may write and which count as
implementation ([generation settings](../compiler/project-settings.md#generation)):

```toml
[[sets]]
id = "ds_main"
name = "Main"
docs = ["docs/**/*.md"]
source = ["src/**", "tests/**"]
```

- An empty `source` leaves the set without a generation scope.
- The set's docs patterns select its documentation
  ([docs settings](../compiler/project-settings.md#docs)). Generation metadata is not
  documentation: the ledger stays in the out directory, and an `llm` row's criteria
  file lives under `<out>/gen/criteria/` when the built-in worker writes it, or under
  the deliverable when an external worker writes it with its own file tools. The
  recorded path resolves against both, and a criteria file under the deliverable is
  never doc input, whatever the glob says.

`source` is the only setting that says where things go.
[`[gen] worker`](../compiler/project-settings.md#generation) picks the built-in
worker's mode and says nothing about the product either. What the deliverable is (a Rust
crate, a web app, a book, a schematic) is a fact the documents state, so it reaches the
generator through the graph and the loaded set like every other fact. The project file
never says what to build; there are no hints.

The generator chooses everything about the deliverable's form: the medium, the layout,
the file names, and the build files that make its recorded commands executable. What
binds the layout to the graph is the manifest: every resolved `generate` goal records
which deliverable files implement which requirements ([the ledger](#the-ledger)).

## The deliverable is the artifact, never a description of it

A requirement naming a format, a medium, or a piece of content is an obligation to
produce that thing. Writing a document that says the thing will be produced satisfies
nothing, and a test asserting that such a document mentions the format verifies nothing:
both sides are prose, and the artifact does not exist. The substitution is the most
common generation failure, because prose is what a language model produces most easily.

So the rule is: whatever the requirements say the deliverable is, that is what lands
under the deliverable directory.

- When the medium is text the requirements describe directly (source code, a manuscript,
  a configuration), the generated files are the deliverable.
- When the medium is a format a tool must produce (a slide deck, a PDF, a rendered site,
  a compiled binary, an image), the generated files are the source that produces it,
  plus [the build](#the-build) that produces it. The produced artifact is the
  deliverable, and it is what the tests inspect.

Content requirements are satisfied by content, not by placeholders. A requirement saying
an artifact shows a title, states a definition, or uses a color is met only when the
artifact carries that exact title, that definition, that color value. A generator that
does not know what to write is missing a requirement, and the honest outcome is a
failing row, not invented filler.

## The medium is decided once, before anything is generated

What the deliverable is made of is one decision for the whole deliverable, not a
judgment each session repeats. A per-session decision is where the substitution above
creeps in: asked to write "the About slide", a generator writes prose about a slide,
because nothing in front of it said the deliverable is a file a tool must produce.

So the first session that needs the medium decides it first, in its own step, and records
it in [the ledger](#the-ledger). Usually that is the first generation run; on a
deliverable that is bound before anything is generated, the first
[bind goal](./bind.md#the-bind-goal) makes the same decision the same way, because a
test is written in the medium's toolchain:

```yaml
medium:
  form: Microsoft PowerPoint deck            # what the deliverable is, in the model's words
  produced: built                            # written | built
  toolchain: python3 with python-pptx        # what writes or builds it
  artifact: jazyk.pptx                       # deliverable-relative; required when built
```

- The input is the requirements that say what the deliverable is: the same graph every
  session reads, budgeted like any [loaded set](../compiler/context.md#the-loaded-set).
- When the deliverable directory already holds files (a planted fixture, an earlier
  run), the decision also reads the tree's file listing: an existing tree pins the
  language and toolchain, and deciding from the statements alone applies only to an
  empty deliverable.
- When the ledger already records run commands (tests bound before any entity
  generated), the decision reads them too: recorded commands pin the toolchain the
  same way an existing tree does.
- Over MCP the serving has no model of its own to decide with. A `begin_binding` or
  `begin_generation` package whose ledger holds no medium says so (`medium: null` and
  a `mediumNote` asking for the decision), and the agent decides it the same way, from
  the requirements, the deliverable tree, and any recorded run commands, then records
  it with `record_medium({form, produced, toolchain?, artifact?})` before writing
  anything. Until an entity is generated a second `record_medium` replaces the
  decision; after that it is refused (`medium-settled`), since the files already
  follow it.
- `produced: written` means the generated files are the deliverable. `produced: built`
  means they are the source that produces `artifact`, and [the build](#the-build) runs
  it. If a written medium names an `artifact`, that file remains implementation.
  It belongs in the generation manifest and participates in code-change detection.
- Every goal package carries the decision, and every goal's instructions state it as a
  fact rather than asking again. A session that generates under `produced: built` writes
  source, never the artifact itself and never prose about it.
- The decision is made once and reused, like the toolchain and the build. It is
  re-decided only when nothing is generated: a ledger with no entities decides again,
  so wiping the deliverable is how a project changes its mind. `--force` regenerates
  against the recorded decision.
- The decision is checked against what the sessions actually wrote. When the medium's
  `toolchain` and the ledger's programmatic run commands name different tool families
  (a Python toolchain beside `cargo test` rows), the medium diverged. The check names
  a family per known tool word (`cargo` and `rustc` are Rust, `python3` and `pytest`
  are Python, `npm` and `jest` are Node) and fires only when both sides name a family
  and share none; unknown words decide nothing. A divergence is a `mediumWarning`
  naming both sides in the `record_generation` and `record_binding` reply, in every
  goal package while it stands, and in [`jazyk status`](../frontends/cli.md#jazyk-status).
  While no entity has been generated yet, the record clears the medium instead, and
  the next session re-decides it with the recorded commands as evidence. Once an
  entity is generated the medium stands and the warning is the record.
- Under `produced: built`, recording a build is not optional. The manifest step is
  rejected when it records none and none is recorded yet, with one corrective retry,
  the same gate that catches an unrunnable test command. A generator that cannot name
  the command that produces the artifact has not produced it.

## The build

A deliverable whose medium must be produced by a tool records one build command:

```yaml
build:
  run: python build_deck.py
  cwd: .
  produces:
  - jazyk.pptx
```

- The command runs from the deliverable directory, `cwd` relative to it.
- `produces` lists the artifact paths the command creates, relative to the deliverable.
  They are the deliverable's real output; the ledger keeps them so a reader knows what
  the run was supposed to make.
- The build is per deliverable, not per entity. The first session that needs one records
  it; every later session receives it in its package and reuses it, the same way run
  commands establish one toolchain.
- What the build runs is a [support file](#file-ownership-and-conventions), never an
  entity's own file. One artifact is assembled from every entity's part, and an entry
  point owned by the entity that happened to generate first would freeze the artifact
  at that entity's part: no later session may write into it. So the entry belongs to the
  deliverable, its current content travels in every goal package, and each session
  returns it updated so the artifact includes its part too. The convention the entry
  uses to include a part (a function it calls, a list it reads) is the generator's,
  visible to every later session in the entry itself.
- Under a built medium, the goal package adds readable text from previously generated
  part files to their paths and statements. It includes up to 4,000 characters per file
  and adds a truncation marker when it shortens the content. Files identified by the
  ledger as headline or criterion test artifacts do not supply part content.
- The stepwise pipeline checks a built medium's entry when it can identify the path and
  read the content. It looks for the file stem of the current product and each recorded
  part, excluding the entry itself and ledger test artifacts. A missing stem requests one
  corrective manifest reply.
- A generation run whose selected groups all complete ends by running the build. A built deliverable is not generated
  until the artifact exists, so `jazyk gen` produces it as its last step and reports
  it; a failure there is recorded like any other, which is what the next run reads.
- `jazyk test` runs the build once, before any row is judged. A non-zero exit, or a
  missing path in `produces`, fails the run and reports the build, since there is
  nothing to verify when the artifact was not produced. See [runners](#runners).
- A `task:<id>` build follows the saved task's project-relative working directory.
  Its `produces` paths remain deliverable-relative. Command success alone does not
  satisfy the build: each promised product must be present after collection.
- A failed build is recorded, not just printed. The ledger keeps the last run's
  outcome under `build.lastRun` (when, whether it succeeded, and the tail of what it
  said), and every goal package carries the failure while it stands, together with
  which of this entity's own files the failure names. Regenerating is how it gets
  fixed: the session that owns a file the failure names sees the message and writes
  source that runs. Without that, a generator repeats the same broken part every
  round, because nothing ever told it the artifact was never produced.
- An incomplete generation group stops the action before the next group starts.
  A partial write to a shared page or entry point is not input to another group.
  The error names the group, its unfinished targets, and the observed stop reason
  or unmet gate. Completed files and ledger records remain available for the next
  invocation. A failed or stopped generation action does not run the final build.
- A deliverable that is its own output records no build, and nothing runs.

The build is a fact the generator derives from the requirements, like every other
choice about form. Jazyk holds no list of media and no template per format.

Deliverable build: The deliverable build records the selected medium and assembles and checks its promised artifact when that medium requires a build.

## The entity is the unit of generation

Each [entity](../compiler/model/entity.md) is one `generate` goal. The goal's loaded set
is the entity in full: its `definition`, `stereotype`, `attributes`, its `parent` and
children, its requirements across all documents with their edges, and
transitions, its derived relationships, and its state machine when one derives
([the loaded set](../compiler/context.md#the-loaded-set)). Nothing outside the loaded
set leaks in, so each goal is small, repeatable, and auditable.

The goal produces the entity's part of the deliverable and its missing tests. The
package carries existing bindings and the current criteria. Inspect each existing
test against the documented obligation. Reuse valid checks. Correct assumptions
about implementation that the documents do not require, such as requiring
CloudFormation JSON when the documents require only CloudFront and S3. Preserve
assertions of required behavior. Explain each correction and the obligation it
still checks in the session summary. Never weaken a required check to force a pass.
A stale statement or criterion takes a test for the current obligation. A requirement with no current test takes a new test. Source and
tests may be written in either order and refined within the session.

An existing binding is reused from `boundTests`, including its criterion id,
artifact, kind and exact test selector. A suggested test name applies only when
no binding exists. Paths are resolved from the package's current deliverable root
and source selection. A missing package or a path, identity or reuse refusal
requires reloading `begin_generation` before another manifest submission.

A layout test observes the specified grouping and order of the complete content.
A count and independent sentence matches do not establish which sentences share
a paragraph. When a repair exposes a missing graph obligation, it must be
reconciled through the guarded graph workflow, not hidden in an unrelated test.

### Grouping by component

Where the graph carries containment structure, the session is wider than the goal: a
component and its subtree generate as one group, in one session, so the parts of one
component are written together under one set of conventions. The group is derived from
the graph at batch time, never stored:

- A system is a containment root with at least one child. Its
  [level view](../compiler/model/view.md#membership) is authored separately.
  A group root is a direct child of a system, whatever stereotype the documents
  gave it. A group is its root plus every descendant through `parent`.
- Every other entity generates alone: the system itself, for the requirements that name
  it directly, and a parentless entity without children.
- The `generate` goal stays per entity. The scheduler batches the ready goals of one
  group into one session under the session budget
  ([batching](../compiler/reconciler.md#batching)); the session's loaded set is the
  group. A group that does not fit one session splits in topological order over its
  members' relationships, and each later session receives the earlier parts as files
  with what they hold. Members whose facts match the ledger are not regenerated: their
  files ride in the package as context, the way other entities' parts do.
- Each member records its own manifest through `record_generation`, so fact hashes and
  incremental regeneration stay per entity. File ownership is the group's
  ([file ownership](#file-ownership-and-conventions)): a page two members realize is
  written by the session and recorded by both.

A flat graph (no `parent` anywhere) has no groups, and the entity is the unit
throughout. Nothing configures this; the containment the documents state, or an
`abstract-entity` goal introduced and the owner ratified, is what activates it.

## Order from relationships

[Relationships](../compiler/model/relationship.md) give structure and order. Each
contribution is directional (`a` acts on `b`), and the direction says what generates
first:

- `composition`, `aggregation` → ownership and nesting; the part before the whole.
- `association` → references; the referenced entity first.
- `dependency` → imports or injection; the dependency first.
- `realization` → an implementation of an «interface»; the interface first.
- `generalization` → inheritance or specialization; the general entity first.
- `instantiation` → fixtures and examples; the type first, the instance after.

Generation runs in topological order over the contributions: leaf entities (value
objects, interfaces) first, then the entities that compose, depend on, or realize them.
Between groups the order follows the lifted relationships between their members
([lifting](../compiler/diagrams.md#lifting-and-collapse)). A cycle breaks at its weakest
contribution, then by id. Each session can reference already generated files through the
manifest.

## File ownership and conventions

- Project scaffolding under `.github` and `.gitignore` files can be implementation
  or support files. They follow the same source selection, ownership, and path
  boundaries as other deliverable files. Other hidden paths remain excluded by
  the shared [file-role policy](../compiler/document-sets.md#matching-and-file-roles).
- Every deliverable file belongs to the entity whose session wrote it, recorded in
  [the ledger](#the-ledger), and ownership is shared across the entity's
  [component group](#grouping-by-component). The members of one group write and
  record each other's files: one session composes the group's part, and a
  document-like medium puts a component on one page (a handbook page for a department
  and its roles). An entity outside every group (a system, the entities of a flat
  graph) shares with nobody.
- A generation or binding session never overwrites an exclusive file an entity outside
  its group records: the harness
  rejects the path at `write_text_file` and at `record_generation`, naming the owner,
  and asks the worker for another path (one corrective retry, then the goal fails).
  Using another group's files goes through references (imports, includes, links),
  never through rewriting them. Test artifacts and criteria files are the rows', not
  an entity's: listing one is never an ownership conflict.
- A conversation writes any file of the source selection, as an agent with its own
  editor does. In a set [without a selection](../compiler/document-sets.md#project-configuration)
  it writes any project file that is neither a document nor protected. The reply names the entity the ledger records the file for in `owner`.
  The changed file makes the recorded rows stale, and
  [`sync`](../compiler/trace.md#sync) records its new state.
- A record names the files that realize the entity's requirements. `record_generation`
  rejects a manifest whose `files` name no implementing file (test artifacts, criteria
  files, and build outputs are not implementation) while a requirement of the entity
  has no row naming one, and the rejection names those requirements: the session
  writes the entity's part, or names the file that carries a requirement on that
  requirement's row. An entity whose every requirement is carried by other entities'
  files (an actor whose statements the tool it uses implements) records `files: []`.
  The organization handbook once recorded `files: []` for fourteen entities whose page
  another group had recorded first, and every one of their rows failed for want of an
  implementing file.
- The goal package names those files with the statements they carry, not just their
  paths. A composite deliverable is assembled from parts other sessions wrote, and a path
  alone says nothing about what is inside; the statements do, and they are what the
  graph already knows. So the entry per entity is its `files` and what each set
  `holds`, and the session composing them reads or imports those paths knowing what they
  contain.
- One toolchain per deliverable. The first generation or binding session that needs
  the medium establishes its toolchain. Later sessions reuse the settled choice.
  Generation packages carry the ledger's run commands, so a worker follows the
  existing test runner and build conventions.
- A recorded run command must execute from the deliverable directory as recorded. When
  it needs a build or configuration file no session has written yet (a `package.json`, a
  `Cargo.toml`), the session returns that file as a support file. Recording a command
  that cannot run is a generation defect; verification surfaces it as a failing row.
- Support files belong to the deliverable, not to an entity. They make recorded
  commands runnable or compose the shared artifact (a `package.json`, a `Cargo.toml`,
  the entry point a build runs, a crate root such as `src/lib.rs`, or a static page
  containing several unrelated entities). This applies when written files are the
  artifact too. Every session may extend one: a manifest that lists more parts than
  the last session saw is exactly why the file exists. The ledger keeps them in their own
  `support` list, ownership never applies to them, and their content does not enter an
  entity's fact hash.
- An existing exclusive entrypoint can become shared support through an explicit
  `record_generation`. First call `begin_generation` for its recorded owner. Preserve
  the file's current content and the owner's files and tests, then re-record that
  manifest with the entrypoint added to `supportFiles`. This unchanged record keeps
  existing requirement sites and evidence. Begin the entity being implemented again,
  read the shared entrypoint, and extend it while preserving its existing parts.
  List the path in `files` too when it implements that entity's requirements. An
  implementation change invalidates prior evidence through the normal source hashes.
  Promotion is for a real shared composition point, never a way to take over another
  entity's exclusive module. No filename is automatically shared. Source and Documents
  boundaries still apply to support files.
- A dependency manifest pins each dependency to a version that resolved: a caret or
  exact range on a version that exists (`^4.19.2`), never `latest`, `*`, or an empty
  range. A generation of a Node deliverable once pinned every dependency to `latest`
  with every test green; the tests judged the statements, and a manifest that installs
  a different program on every install is a defect no statement names, so the
  [contract](../compiler/goals/prompts/generation/20-generate-contract.md.mustache) states it and the
  [gen-node](../benchmark/cases/gen-node.md) case grades it.
- The package or module is named for the deliverable or the entity that owns it, never
  for one part of it. The same generation named the package that held the backend
  beside the frontend after the frontend alone.
- One entry point per deliverable: the file the manifest's `main` or `scripts.start`
  names. It is a support file, like the entry point a build runs, so a session that
  needs it extends it rather than writing a second one beside it. A second file that
  repeats the first's role (two servers, each requiring the framework and opening the
  database) is a defect the session repairs by keeping one. The harness cannot tell a
  duplicate from a module, so the rule lives in the contract and the benchmark case
  counts the modules that are not tests.
- The ledger's file lists are sets: the harness deduplicates them on write.
- Every path a manifest or a binding names is deliverable-relative, and the record
  confines it before any side effect: an absolute path, or one that climbs out with
  `..`, is rejected naming the path. Nothing the ledger records, strips markers from,
  hashes, or removes reaches outside the deliverable (criteria paths resolve under
  the out directory the same way). The served file tools apply the same rule
  ([file and command tools](../compiler/goals/generate.md#file-and-command-tools)).
- A path that starts with the deliverable directory's own name (`handbook/hiring.md`
  when the deliverable is `handbook`) while the deliverable holds no directory of that
  name restates the root. The file tools, `record_generation`, and `record_binding`
  strip the prefix, keep the path under the root (`hiring.md`), and say so in the
  reply's `note`, so the worker learns the convention. A deliverable that holds a
  directory of that name keeps the path as given. The organization handbook's
  generation once wrote every page one level too deep, under `handbook/handbook/`.
- Test contents follow the same convention, and the harness cannot rewrite them: a
  bound test runs from the deliverable directory, so one that opens
  `handbook/hiring.md` inside the `handbook` deliverable pins the doubled layout, and a
  later generation that writes under the root copies its pages back down to pass it.
  The [bind contract](../compiler/goals/prompts/generation/10-bind-contract.md.mustache) states the rule;
  the repair for a test already bound that way is a re-bind.
- A corrective retry never costs the parts of an answer the complaint did not name.
  The previous answer goes back with it, the request is to change only what the
  complaint names, and what comes back is merged over it: a retry that returns no
  support files and no build keeps the ones the first answer gave. Weak models answer
  a correction by writing a fresh reply, and a fresh reply drops whatever it forgot;
  the harness holds the rest.
- A step may return several files, and the contract says so. Nearly a third of
  generated replies carry more than one `FILE:` block, because a part that needs a
  dependency manifest, an entry point, or a second module is a normal thing to write.
  The first block is the entity's part; the rest are files the session wrote too.
  Tolerating what the protocol forbade is how a `requirements.txt` header once
  swallowed five files into one.
- Which of those extra files belongs to the entity is decided by the manifest, not by
  the order they arrived in. A file the manifest lists in `supportFiles`, or names as
  the build's entry point, belongs to the deliverable; everything else the session wrote
  belongs to the entity that wrote it. Classifying by arrival would make a second test
  file deliverable-wide, unowned, and rewritable by any later session.
- A pipeline manifest step never silently overwrites an owned file with support
  content, this goal's own product and tests included. Reclassifying a real existing
  composition point uses the explicit preserve-first record above.
- A reply in the wrong shape gets one corrective round before the goal fails: a
  product or tests reply whose `FILE:` line never appears, a manifest that is not
  valid JSON. The complaint is quoted back with the same request, and the correction
  shows the shape rather than describing it. A reply that opens with a sentence or a
  fence and then gives its `FILE:` line is not a shape failure: the preamble is dropped
  and the file starts at the line. Shape is the harness's contract, and a weak model
  drops it under a long prompt well before it gets the content wrong; failing the goal
  over a missing brace throws away work that was otherwise fine.
- The manifest must agree with the artifacts. The harness scans the tests artifact for
  the suggested test names and hands the found list to the manifest step. A manifest
  that contradicts the artifact (a declared programmatic test whose name is absent
  from it, or a present test left undeclared) gets one corrective manifest retry.
  A missing or invalid test row after the retry fails generation with the
  requirement ID and repair detail. Use an explicit `llm` row only for behavior
  that requires judgment. A known executable test or an existing programmatic
  declaration cannot change to `llm` during the retry.
- The suggested test name is a suggestion. What the harness requires is that the name
  the manifest declares for a requirement is really in the tests artifact and that the
  command selects it; a generator that named its test its own way has still written a
  test, and the ledger records the name it used. Only a declared name that appears
  nowhere in the artifact is a contradiction.
- A programmatic run command must execute its recorded test. The pipeline checks
  for a literal reference to the artifact path, its file name, or the test name.
  A command missing these signals gets one corrective manifest retry. If the
  command remains invalid, generation fails and names the requirement, test
  artifact, and declared selector.
- Recording enforces the shape for every worker: `record_generation` rejects a
  programmatic row whose `artifact` or `run` is empty, naming the row and the missing
  field. An empty artifact resolves to the deliverable directory itself and fails at
  run time with a path that explains nothing; the rejection at record time says what
  to fix.

File ownership and conventions: Generation uses file ownership and conventions to preserve exclusive implementation paths, shared support and safe file operations.

## Dense entities generate in parts

A stringent component legitimately carries 50 or more requirements, and one generation
call has an output ceiling. The generation divides:

- The first part generates the types, state, and the first group of requirements.
- Each further part receives what was generated so far and the next group of
  requirements, and extends the artifact while preserving the earlier parts.
- In file-reply mode, later replies contain only additions. The worker buffers
  and concatenates the product replies before one complete file write. This reply
  assembly does not authorize partial rewrites of an existing file. Traceability
  markers per requirement are unaffected.

Requirement groups are not file chunks. A worker never replaces an existing
complete file with a prefix intending to append the rest later. Prefer guarded
replacements for existing files. Each accepted write preserves unrelated content.
A complete rewrite includes the whole file in one call. If it does not fit, use
guarded replacements instead. Append is limited to append-oriented artifacts or
new output that cannot fit one call.

The group size is 20 requirements per part (the `{GROUP}` placeholder of the generation
contract). The `requirements-per-entity` limit (soft 50, hard 80) opens an
`abstract-entity` goal on an entity that grows past it
([the limits registry](../compiler/graph.md#limits),
[the abstract-entity goal](../compiler/goals/abstract-entity.md)), so splitting the
entity into a containment subtree, and proposing that structure to the documents, stays
a choice made in the graph, not an emergency at generation time.

## Tests tie criteria to the deliverable

Each [criterion](../compiler/model/criterion.md) derives a test, keyed by the criterion
id; the requirement it belongs to is the row that groups them, and the requirement
verifies when every criterion's test is green. Tests are written during generation
or explicit [binding](./bind.md). A failing test names the
criterion it verifies and the requirement above it. A changed requirement statement
marks its derived criteria [stale](../compiler/model/criterion.md#fields). The ledger
compares the current requirement and criterion statements with the recorded hashes.
When a requirement has no criterion, `bind`
waits on `derive-criteria` ([tiers](../compiler/reconciler.md#tiers)).
A requirement shared by several entities has one row. Later generation sessions
reuse its current criterion tests from `boundTests`.

`record_generation` accepts `manifest.tests` entries with `requirement` and
`criterion` for each criterion test. A requirement with no criteria uses a
requirement-level entry without `criterion`. Existing criterion entries may be
reused unchanged. New or changed test declarations start with verdict `none`. A
current test keeps its artifact, selector, and kind when reused. Its assertions may
be corrected against the documented obligation. Changed test bytes clear the
previous evidence. Its `run` and `cwd` may move to a shared saved suite task. That routing change clears its evidence and
must produce the same exact JUnit selector before the test can pass again.
Recording files or declarations does not invent execution evidence. A generation
cannot close with missing or stale required test declarations, or incomplete required
programmatic execution. Programmatic verdicts come from `run_tests`. Valid judgment
test declarations remain unjudged until the separate Review action. Generation
does not invent a passing verdict or require Review before producing the artifact.
Related requirements and criteria share ordinary project test tasks with distinct
JUnit selectors. Inspect the saved tasks and existing runner configuration before
adding one. Extend a discoverable suite rather than creating a command, task or
container for each criterion. Different toolchains, isolation needs or independently
useful suites can justify separate tasks. Run a useful group against meaningful
source. A failing baseline is not required before implementation.

A run of the row's headline test records its verdict on the criterion entry that is
the same test (the same test name; two criteria may share one runner command), so the
first criterion's entry never stays at
its binding-time verdict while the row moves. The criterion's `kind` names the test shape directly: `positive` a scenario on the
stated input, `negative` the provoked failure path, `boundary` the edge value and the one
past it, `quality` a measured check against `measure`. Criteria supply the arrangement, event, expected outcome and concrete bounds.
A requirement's [transition](../compiler/model/requirement.md#transition) supplies
its stated `from`, `trigger`, `guard` and `to` when the check concerns a state change.

There are exactly two test kinds. The generator picks the kind per requirement; unit,
integration, and cucumber are prompting examples of the first kind, not a taxonomy the
harness enforces:

- `programmatic`: any test a command can run. The generator writes the test artifact
  into the deliverable and records `task:<id>` with a report case selector, or a
  legacy command. A task imports that case's verdict from its fresh test reports.
  A legacy command's exit code is its verdict, so that command must propagate
  assertion failures. A successful task exit alone proves no individual case passed.
  Verification packages direct both forms through `run_tests`. An unavailable
  legacy runner leaves the test unverified; a model verdict cannot replace it.
- `llm`: a test that requires judgment an executable assertion cannot establish.
  Non-software artifacts can still have programmatic checks for their contents,
  structure, or format. When no programmatic definition exists, the harness gives an agent the
  requirement, its context, and the location of the implementing files, and asks it to
  confirm the behavior. The verdict is the test. See
  [criteria files](#criteria-files-for-llm-tests).

Command output, exit status, API responses, and automatically inspectable artifact
contents use programmatic tests. A suggested `criteriaPath` supplies a path for
judgment; it does not select the test kind. A missing runner is setup work. Define
or reuse a task with fresh JUnit reports instead of writing a passing verdict.

A programmatic test row's `artifact` names the test source, such as
`tests/test_greeter.py`, relative to the deliverable. It contains the declared test
name. The generated JUnit XML belongs in the task's `reports` globs, not in that
field. Do not write report cases to satisfy a manifest gate. A missing test name is
a source or selector mismatch to repair, not a reason to change the test to `llm`.
Every generation test row also names its `requirement` explicitly.

A test inspects the artifact the requirement is about, never a document that describes
it. Asserting that a manifest names a format, that a plan lists a feature, or that a
comment restates the statement is circular: both sides are the generator's own prose,
and the test passes whether or not the artifact exists. When the medium is produced by
[the build](#the-build), the test opens what the build produced. When the deliverable
cannot be inspected by a command at all, the honest kind is `llm`, not a programmatic
test pointed at prose.

A test must be falsifiable: its assertion has to fail when the requirement is violated.
The question that produces one is what change to the artifact would break this
requirement, and the assertion checks exactly that. A test that passes either way is
worse than no test, because the ledger then reports `verified` for a requirement nothing
checked. When no falsifiable assertion is available from the artifact at hand, the row
is `llm`. Choosing `llm` is a correct outcome, not a failure to try harder; inventing a
stand-in assertion is the failure.

Test runners: Generation uses test runners to execute recorded tests and retain criterion evidence for the deliverable.

## Traceability

Every quote-provenanced requirement carries a verbatim `quote`
([shared fields](../compiler/model.md#shared-fields)); a derived or decreed one carries
its upstream nodes or its author, and a ratification proposal toward a quote
([provenance](../compiler/model.md#provenance)). The trail from deliverable to prose has
two carriers:

- The suggested test name embeds the requirement or criterion ID and the first eight
  hexadecimal characters of its statement hash. E.g. `req_catalog_3_a1b2c3d4`.
  The ledger records the actual test name and selector and compares the stored
  statement hash with the current statement to detect stale bindings.
- Anchored sites in [the ledger](#the-ledger). While writing, a worker puts a
  single-line marker comment directly above each implementing site: `req:catalog-3
  hash:a1b2c3d4` in the medium's comment syntax, nothing else on the line. The marker
  is a wire format, not part of the product: `record_generation` strips every marker
  line from the written files and records each as a site on the requirement's row: the
  file, the line, and `head`, the verbatim next significant line. A doubled prefix
  (`req:req:catalog-3`) normalizes to one on strip; a marker-like line the strip
  cannot parse (trailing text after the hash, a mangled id) stays in the file, anchors
  nothing, and the record reply names it under `markerWarnings`. The deliverable
  carries no Jazyk metadata; the binding lives in the out directory.
- A marker may use a local requirement ID or the current document set's qualified
  ID, e.g. `req:ds_main::catalog-3`. Recording resolves the latter to the local
  requirement. A marker naming another document set remains unchanged and anchors
  nothing in this set.

The division of labor: the worker owns localization (it knows where each requirement
lands while it writes), the harness owns anchoring (recording, locating, healing).

Sites relocate defensively. A renderer locates a site by matching `head` against the
current file, whitespace-insensitively. More than one match: the occurrence nearest the
recorded line wins. No match: the site is `lost` and shown as such, never guessed.
Anchoring never parses the medium (no function names, no language syntax), so it works
for code, prose, or any other deliverable. Hand edits that move a site heal on the next
match; staleness stays a [hash comparison](#status-is-derived-never-stored), never an
anchor judgment.

The trail is test or site → requirement id → `quote` → section.

## Referenced assets

A selected text asset can reference further input assets. Include those dependencies
transitively in the package and byte fingerprint, preserving the originating fact's
quote reference. Read link metadata from the asset inventory. Do not extract product
requirements from the supplied asset text. Resolve each dependency through the same
path safety and Source boundary checks as a direct input. Stop at cycles.


An input classified as an asset is an input regardless of extension. A linked PDF
asset contributes its exact bytes to the referencing entity's `factHash`.
Classification is described in [parsing](../compiler/parsing.md#asset-classification).

Generation may use `link_asset` to expose an original asset at a Source path.
Record that destination in the existing entity file manifest. Reading or hashing
it resolves the target bytes. Editing the link never edits the asset. Use
`inspect_asset_link` and `remove_asset_link` to inspect or remove a link before
replacing it. Record generation only against current referenced asset hashes.

Task snapshots materialize allowed asset file links as their current exact bytes.
The resulting task input is self-contained; local originals remain symlinks.
A broken or unsafe link fails snapshot creation rather than silently disappearing.
Standalone consumers use the materialized bytes and do not need the original
docs directory. Website publishers package the resolved bytes at deliverable paths.

Selected opaque inputs also compile as whole-file blob sections. Their original
bytes remain inputs even when a generated copy exists at a different path. Blob
coverage links the input to requirements quoted from referring documents. Reuse
this asset fingerprint and ledger for delivery; do not create a second copy system.
A matching existing deliverable copy satisfies the copy obligation after verification.


Quoted requirements, their criteria, entity mentions and quoted attributes can name
local input files. Markdown links and images, including reference-style links, name
these inputs. The quote limits which references belong to the fact. Reference
definitions may occur elsewhere in the same document. Inline code, fenced code and
raw HTML do not declare inputs.
Directory navigation links do not declare input files.

- A relative URL resolves against its document. A leading `/` resolves against the
  project root. Query strings and fragments do not select different file bytes.
  Percent-encoded filenames retain their exact case.
- A format handled as a document remains a document link. A non-document path in
  the current set's Source, or a recorded generated file or build output, is an
  output reference. Output references do not contribute input hashes. This keeps
  links to generated pages and assets from reopening generation after its own writes.
- Every other local non-document reference is an input. Its resolved project-relative
  path, availability and SHA-256 digest of the exact bytes contribute to the owning
  entity's `factHash`. A link target change or input byte change reopens generation
  even when the extracted statement stays the same. Entities with no input references
  retain their existing fingerprint.
- References stay inside the selected project. Credentials, hidden files, Git and
  compiler internals, nested projects and symlinks outside the project are blocked.
  A public symlink into a nested project does not turn its files into parent inputs.
  Cache trees such as `target` and `node_modules` cannot supply inputs. Recorded build
  outputs there remain output references and their bytes are not read as inputs.
  External URLs are not fetched and do not become local dependencies.
- A missing, unreadable or blocked input remains explicit in the package. Generation
  cannot record success while it remains unavailable. It must not invent a substitute.

When a quote requires creating a linked output, such as `Home` linking to `index.html`,
declare its intended project path in Source with the existing scoped matcher tools
before recording generation. Then it is an output reference. Reload `begin_generation`
after changing roles to obtain the current package and `factHash`. Supplied input
assets stay inputs. Never reclassify one as Source to bypass a missing or unsafe input.

`begin_generation` supplies `referencedAssets`, with each resolved path, `status`,
`sha256` when readable, and the fact and document references that name it. The package
contains metadata, not binary file contents. Read the exact input with the existing
file tools. Copy it into the generated product when its layout needs another location.
Preserve the supplied appearance and content. Saved project tasks can copy binary
inputs through the project snapshot when text file tools cannot carry them, or when
an older deliverable layout places the input outside its directory. Source write
boundaries still apply.

Referenced assets: Generation resolves referenced assets and records their input evidence so deliverables can use the current original bytes.

## The ledger

The ledger is the generation and verification metadata under `gen/` in the out
directory, one file per row so two branches that generate or verify different entities
write different files:

- `gen/ledger.yaml`: the deliverable-wide keys below (`support`, `medium`, `build`,
  `contradicted`, `tasks`).
- `gen/entities/<entity slug>.yaml`: one `entities` row, starting with its `id`.
- `gen/requirements/<requirement file id>.yaml`: one `requirements` row, starting with
  its `id`. File ids are those of [node files](../compiler/graph.md#node-files).

A load reads all three into one ledger with two maps:

- `entities`: generation state. What was generated for each entity, against which facts.
  Drives incremental regeneration.
- `requirements`: the [bindings](./bind.md). How each requirement ties to the
  deliverable and how it is verified: the implementing files and sites on the
  requirement, one test per criterion under `tests`, keyed by criterion id. Rows are
  born by `record_binding` and updated by `record_generation` and test runs.

Five more keys sit beside them: `support`, the deliverable-wide files any session may
rewrite; `medium`, the deliverable's
[decided form](#the-medium-is-decided-once-before-anything-is-generated), written by
the first run; `build`, present only when that medium must be produced by a tool
([the build](#the-build)); `contradicted`, the rows recorded over an open error
diagnostic ([rows recorded over an open contradiction](#rows-recorded-over-an-open-contradiction));
and `tasks`, the project tasks a ledger session created
([session tasks are swept when unused](#session-tasks-are-swept-when-unused)).

Each file is written through a sibling temporary file renamed into place, so a reader
or a crash never sees a half-written ledger, the same way the
[store](../compiler/graph.md#writes-and-unreadable-files) writes. A save writes the
files whose bytes changed and deletes the files of rows that left the ledger. A ledger
file that exists but does not parse is reported, the ledger reads as empty, and every
path that would save it refuses, so a torn or hand-broken file is never replaced by an
empty one. Repair or remove the file; `jazyk test --audit` then rebuilds what the
artifacts carry. A ledger written whole into `gen/ledger.yaml` (store version 3) loads
as it is and is split by its next save.

Every path that changes the ledger loads, modifies, and saves it under the ledger lock,
`local/.ledger.lock` in the set directory, so two processes writing at once never lose each
other's rows. A test command never runs under the lock: its verdicts land on a fresh
load taken under the lock after the run. A save that fails is an error of the operation
that asked for it, never a recorded result.

The example shows the ledger as one document, the form a load assembles:

```yaml
support:                                  # deliverable-wide files any session may rewrite
  - build_deck.py                         # the build's entry point
  - requirements.txt

medium:                                   # decided once, carried by every goal package
  form: Microsoft PowerPoint deck
  produced: built                         # written | built
  toolchain: python3 with python-pptx
  artifact: jazyk.pptx                    # deliverable-relative; required when built

build:                                    # optional; absent when the files are the output
  run: python build_deck.py               # runs once, before any row is judged
  cwd: .                                  # deliverable-relative working dir
  produces:                               # deliverable-relative artifact paths
    - jazyk.pptx

contradicted:                             # rows recorded over an open error diagnostic
  req:catalog-3:                          # the diagnostic ids open at record time
    - diag:contradiction-1

tasks:                                    # project tasks a ledger session created
  test-unit:                              # the task id in .jazyk/jazyk.toml
    createdBy: g:bind:req:catalog-3       # the goal (or serving) whose update_tasks added it
    createdAt: 2026-09-26T16:40:11Z
    definition: 5c0e9f7a...               # the definition's hash; a different one is the author's

entities:
  catalog:
    factHash: 9f2ab4c1d0e77a3b            # hash of name, definition, stereotype, attributes,
                                          # every referencing statement with its edges,
                                          # and referenced input paths and byte digests
    requirements: [req:catalog-1, req:catalog-2, req:catalog-3]
    files:                                # deliverable-relative files this entity's
      - src/catalog.rs                    # generation produced or touched
      - tests/catalog.rs
    tasks: [copy-assets]                  # saved tasks this generation uses beyond its tests
    recordedAt: 2026-09-26T16:58:02Z      # when record_generation last landed for it
    recordSequence: 4                    # advances on every accepted entity record
    unattached:                           # the unattached remainder, measured at record time
      files: 0                            # owned files no requirement row names
      lines: 14                           # significant lines outside every site's run
      ratio: 0.11                         # unattached lines over significant lines

requirements:
  req:catalog-3:
    entity: ent:catalog                   # owning entity (first referenced; follows redirects)
    files:                                # manifest: deliverable-relative files
      - src/catalog.rs                    # implementing this requirement
    sites:                                # anchored implementing sites, from stripped
      - file: src/catalog.rs              # markers (see traceability)
        line: 41                          # 1-based, in the stripped file
        head: "fn add(&mut self, i: Item) {"  # verbatim next significant line
    test:                                 # the headline: the requirement's own test, or the
      kind: programmatic                  # first criterion's when criteria exist
      label: unit
      artifact: tests/catalog.rs
      name: crit_catalog_2_a1b2c3d4
      run: cargo test crit_catalog_2_a1b2c3d4
      cwd: .
    tests:                                # one per criterion, keyed by criterion id
      crit:catalog-2:
        test:
          kind: programmatic
          label: unit
          artifact: tests/catalog.rs
          name: crit_catalog_2_a1b2c3d4
          run: cargo test crit_catalog_2_a1b2c3d4
          cwd: .
        criterion_hash: <criterion statement hash>
        test_hash: <hash of test artifact bytes>
        verdict: pass
        last_run: 2026-07-03T18:40:00Z
        exit_code: 0
        evidence: "cargo test: 1 passed"
    hashes:
      requirement: <full statement hash>  # written at generation and binding, never by a run
      test: <hash of the headline test artifact bytes>
      files: <hash over the manifest files, sorted, concatenated>
    verdict: pass                         # the headline's outcome; fail when any criterion test fails
```

### Status is derived, never stored

A requirement's verification status is a pure function of the row, the live graph,
the current Source selection, and the files on disk, recomputed at every read.
First match wins:

1. No row, or a row that owes a [re-bind](./bind.md#when-binding-runs), and a
   [link settles](../compiler/trace.md#what-a-link-settles) the requirement →
   `linked`. An agent joined the text to the code while it worked. The reason is
   `tests-passed` when every test of the link last passed, `test-failed` when one
   failed, and `untested` otherwise. It is never actionable work.
2. No row → `missing` (reason `not-generated`). The test artifact is gone from disk,
   or a programmatic artifact no longer contains the declared test `name` → `missing`
   (reason `artifact-gone`): nothing judges the requirement any more, and the repair
   is a [re-bind](./bind.md#when-binding-runs). A row whose requirement id is absent
   from the graph is also `missing` (reason `requirement-gone`), but it is never
   actionable work: see [deletion](#deletion-prunes-the-ledger).
   A recorded implementing file or deliverable test artifact outside the set's
   current Source selection also reads `missing` (reason
   `source-selection-changed`). A file assigned to Documents in any set is outside
   Source. Re-bind against the current selection. The old ledger row and files
   remain; rerunning or recording a verdict cannot make the old binding current.
   Internal criteria under the set's output directory remain test metadata.
3. The live `statement` hash differs from `hashes.requirement` → `stale-requirement`.
   The test verifies a sentence the graph does not hold. The repair is a re-bind, then
   generation if the re-bind reads `unimplemented` ([the cascade](#the-cascade));
   `jazyk test` refuses to run the row and says so.
4. The test artifact bytes differ from `hashes.test` → `stale-test`. Rerun.
5. The manifest files hash differs from `hashes.files` → `stale-code`. Rerun. The hash
   covers the implementing files alone: a built medium's `artifact` and every path the
   build `produces` are output the tests inspect, rebuilt with fresh bytes on every run
   (a deck's zip carries new timestamps), so a row listing them would read `stale-code`
   after each run and its verify goal would never close, which the slides example did
   for two days. Binding drops such paths from `files` and names them in its reply.
6. Implementing files present and the criterion tests split, some passing and some
   failing → `partial` (reason `criteria-failing`): the requirement is implemented in
   part and the failing criteria are generation work, like an `unimplemented` row,
   never a contradiction. A requirement whose criteria go past what the code enforces
   (a Product with a name and a price that no constructor refuses without them) is the
   common case. Generation gets one turn per set of facts: when the entity's ledger
   entry records a generation over the current facts (its `factHash` equals the live
   one and its implementing files remain in Source) and a criterion test is still
   red after it, the row reads `failing` (reason
   `criteria-failing-after-generation`), a finding for the author, not more generation
   work. Without the rule a criterion that contradicts its neighbors (sort's example
   that lists unsorted output) regenerated its entity on every build.
   This prevents automatic rescheduling, not an authorized worker's repair.
   `run_tests` identifies a failed generated candidate from the current ledger.
   Its guidance asks the operator to compare the requirement, implementation and
   test. An implementation or test defect can be repaired through the owning
   entity's generation tools, then recorded and verified again. Existing ownership
   and completion gates apply. A document contradiction needs a diagnostic and an
   author decision. The tool never silently rewrites prose or schedules another
   generation loop.
7. A passing headline with any bound criterion lacking a passing verdict reads
   `unverified` (reason `criteria-incomplete`). A headline cannot hide an unrun,
   skipped, or interrupted case. Otherwise the last verdict: `pass` → `verified`; `fail` with an empty `files` list
   → `unimplemented` (the requirement is [bound](./bind.md) but nothing implements it:
   generation work, and the bound test is its acceptance gate; after a generation over
   the current facts it reads `failing` by the same rule; when a link names files that
   implement it, it reads `unverified` with reason `linked`, and the next run records
   those files in the row); `fail` with
   implementing files → `failing` (the deliverable contradicts the statement: the
   `failing-binding` [check](../compiler/compilation.md#checks) files the diagnostic
   for the author at the next check run, since the binding loop has no batch to file
   into; never automatic regeneration); `none` → `unverified`. A run whose
   command never executed leaves the verdict at `none` and the reason at
   `runner-failed`, so a broken machine reads as unverified, not as a failing
   deliverable (see [runners](#runners)).

Hashes are written at exactly four moments: generation resolves a goal (all three),
binding records a row (`record_binding` writes all three), a test run completes
(`test` and `files` rebaseline, never `requirement`), and
[`jazyk test --audit`](#runners) rebaselines `test` and `files` against the artifacts
on disk. Byte staleness is a deterministic hash comparison. The model owns three
judgments only: the test kind, the test itself, and the verdict of an `llm` run.

Every row a status surface lists carries its `reason` beside the status and a
`repair`: one sentence naming the command or goal that clears it (`jazyk gen <entity>`
for a re-bind and regeneration, `jazyk test <requirement>` for a rerun, nothing for a
`failing` row, which is a finding). `jazyk test --list` prints both.

Source membership is checked separately from byte hashes. A scope change loses
fresh evidence even when the file bytes do not change. Test artifacts and build
outputs never count as implementation. A generation entry whose implementing
files left Source is generation work. Its
gate rejects the old manifest. Reclassification never deletes or rewrites a file.

Each status that says action is a goal on the board, derived from a `ledger-stale`
change the ledger comparison computes at derivation and never stores: a `bind` goal for `missing`, `stale-requirement`, and a gone artifact
([when binding runs](./bind.md#when-binding-runs)), a `generate` goal for the entity of
an `unimplemented` or `partial` row or an entity whose facts moved, a `verify` goal for `stale-test`,
`stale-code`, and `unverified` ([the verify goal](../compiler/goals/verify.md)). A
`failing` row is a diagnostic, never a goal: `verification_tasks` and the board leave
it alone until its test or files change. `jazyk test` and `run_tests` with no target
rerun it anyway, because a rerun is what a person asking for one wants.

Generation ledger: The generation ledger records the deliverable evidence for each entity, requirement and criterion and derives status from current facts and files.

### Status words

Every frontend shows a reader one of six words for a requirement, mapped from the
derived status above. First match wins:

1. `question`: an open, unanswered, unsuppressed diagnostic with a
   [prompt](../compiler/model/diagnostic.md#prompts) names the requirement as a
   subject. A failed answer counts as unanswered. A diagnostic with triage
   `suppressed` does not count.
2. `failing`: status `failing` or `partial`, or `linked` with reason `test-failed`.
3. `stale`: any `stale-*` status, or `missing` with reason `artifact-gone`.
4. `verified`: status `verified`.
5. `linked`: status `linked`. A link names the code, and Jazyk ran no test of it.
6. `not built`: everything else (`missing` with reason `not-generated`,
   `unimplemented`, `unverified`, a project with neither a ledger nor links).

Each word has one color role:

| Word | Color role |
| --- | --- |
| `verified` | green |
| `linked` | blue |
| `failing` | red |
| `stale` | amber |
| `question` | violet |
| `not built` | neutral |

The word is for reading at a glance. The raw status, its reason, and its repair stay
available wherever a frontend shows detail (the [LSP](../frontends/lsp.md#capabilities)
requirement card, `jazyk test --list`).

### The cascade

Rewording a requirement flips its row to `stale-requirement`. Generation updates the
implementation and its affected tests against the current statement. Explicit
[binding](./bind.md) can inspect and re-anchor the row separately. Missing or stale
bindings open generation work without forcing that separate pass. Valid bound tests
are reused. Unsupported implementation assumptions are corrected with an explanation
and fresh evidence. Hand edits to the deliverable flip exactly the rows whose `files` hash moved
to `stale-code`. Reruns update verdicts; when the test passes, the requirement is
`verified`. Each arrow is a goal the board derives with its cause on record
([edit paths](../compiler/compilation.md#edit-paths)); nothing in this loop is
remembered by a human, and `jazyk ripple` replays it
([CLI](../frontends/cli.md#jazyk-ripple)).

### Deletion prunes the ledger

Deleting a requirement ends its obligation, and its ledger row must not outlive it:

- `record_generation` prunes every row whose requirement id is absent from the graph,
  whatever entity the call records. The manifest never needs to name a dead
  requirement to bury it; absence from the graph is the signal.
- Until a record runs, such a row reads `missing` with reason `requirement-gone`, and
  no `verify` goal derives from it: it is not work, and no repair applies to it.
  `run_tests` skips it the same way. `jazyk test --audit` prunes it too.

Without pruning, a compilation that deletes a requirement leaves a row no tool can
remove: the manifest only adds and updates, reruns skip the row, and the board would
keep deriving a repair (regenerate) that provably does not clear it.

### Session tasks are swept when unused

A binding, generation, or verification session can add tasks with `update_tasks`: a
goal batch whose goals include `bind`, `generate`, or `verify`, a `generate` or
`verify` MCP serving, or any serving whose worker holds a binding or generation claim
(`begin_binding`, `begin_generation`). The harness records each task it adds under the set's `tasks`
key, with the goal or serving that added it and the hash of the task's definition. A
later save by such a session keeps the hash current for the tasks it owns and drops
records of tasks no longer listed.

A task is session-owned while its current definition matches the recorded hash.
Every other task is the author's: one written in `.jazyk/jazyk.toml`, saved from the
editor, added in a chat, saved before ownership was recorded, or a session task the
author has since edited or written again. The sweep never touches an author's task.

A session-owned task is used while a ledger names it:

- a requirement row's `test` or a criterion's test has `run = "task:<id>"`;
- the `build` has `run = "task:<id>"`;
- an entity's generation record lists it under `tasks`. `record_generation` takes
  `manifest.tasks` for a utility the generation runs beyond its tests, such as a task
  that copies a supplied asset into the deliverable.

Every set's ledger counts, and a build with `--out` counts its own ledger too. Every
task owned by a set with work in progress (an open batch or ledger row, or a running
build) counts as used, since that worker may be about to bind it. The sweep ignores
only the closing build's own lease. Other active workers on the same output still
protect those tasks.

The sweep runs once at the end of a build: when a standalone
compile closes, or when a workflow job ends done or failed. A cancelled build does not
sweep. A workflow's `compile`
action does not sweep, so a later `task` action in the same workflow still finds its
task. The sweep never runs inside a session or at a batch's `done`, so a task added
for a binding still in progress survives until the build ends.

The sweep removes each session-owned task that no ledger uses. It edits the task list
through the same configuration lock and revision check as `update_tasks`, so a
concurrent edit is never overwritten. It then drops the ownership records of the
tasks it removed, so an author who restores one owns it. Only sets with no session at
work own a removed task, so no session's ledger write races that update. The build
report lists the removed task ids under `retiredTasks`. An unreadable ledger
stops the sweep: its references are unknown, so no task is provably unused. A removed
task that a later session needs is added again. Retained runs of a removed task stay
readable.

The sweep makes no model call. A task whose last binding a session moved or pruned
leaves the list when that build ends, so the task list converges with the ledger.

### Rows recorded over an open contradiction

A requirement that is a subject of an open `error`
[diagnostic](../compiler/model/diagnostic.md) (a `contradiction`, an unresolved
ambiguity) states something the graph itself disputes, and code written against it is
code written against one side of an open question. Generation and binding do not wait
for the answer (that is the [`answer` goal](../compiler/goals/answer.md)'s seam), but
they never run green over it silently:

- Every `generate` and `bind` package names the open error diagnostics on each of its
  requirements (`openDiagnostics`: the id, the rule, the message; suppressed ones
  excluded), so the session knows which statements are disputed before it writes a
  line.
- `record_generation` and `record_binding` write the rows that landed over an open
  error diagnostic into the ledger's `contradicted` map (requirement id to the
  diagnostic ids open at record time) and name them in the reply. A later record of
  the same row under a clean graph clears its entry.
- The flag is a record, never a verdict. A `verified` row that is `contradicted` is
  verified against one side of a dispute. Resolving the diagnostic (an answer, a docs
  edit) reworks the statement, [re-binds](./bind.md#when-binding-runs) the row, and
  the next record clears the flag.

## Criteria files for llm tests

The name predates acceptance criteria: a criteria file is the packaged setup of one
`llm` test, not a [criterion](../compiler/model/criterion.md) of the graph. For
`kind: llm` tests, generation writes one per criterion: front matter with the criterion
id, its requirement, and the criterion statement hash; body with the criterion, the
requirement's `statement`, the verbatim quotes, the manifest file paths, the steps to
confirm, and the verdict contract (`PASS` or `FAIL` plus reasoning). It is the packaged setup for any harness: context, the
location of the implemented product, and what to confirm. Editing it flips
`stale-test` like any test artifact.

The front matter is YAML with `requirement` and `hash`. A criterion test also
has `criterion`; its `hash` is the criterion statement hash. A requirement test
without a criterion uses the requirement statement hash. The body is nonempty
and states both `PASS` and `FAIL` outcomes. Recording validates the IDs, owning
requirement, live hash, and body. An executable test source is not a criteria file.
Previously recorded files that lack this contract require binding again. The model
still judges whether the steps and evidence actually establish the criterion.

The built-in worker writes it to `gen/criteria/crit-<slug>.md` in the out directory
(metadata, not deliverable). An external worker has no reason to know the out
directory and writes it where it writes everything else, under the deliverable. The
recorded artifact path resolves against both homes, the out directory first, so
neither reads as a gone artifact. Recording an identical manifest keeps existing
verdicts; only changed hashes reset a row.

## Runners

`jazyk test` runs [the build](#the-build) first, once, when the ledger records one. A
non-zero exit, or a path in `produces` that the command did not create, stops the run
before any row is judged and reports the build's own output. A row cannot say anything
true about an artifact that was never produced, so reporting failures per requirement
would name the wrong culprit.

- For a legacy `programmatic` test, `jazyk test` executes `run` in `cwd` under the
  deliverable within the [command timeout](../compiler/graph.md#budgets-and-thresholds). Exit
  0 is a pass, anything else is a fail. Before running, the runner greps the artifact for the
  test `name`; if absent the row is `missing` (reason `artifact-gone`), not `failing`,
  nothing executes, and the row is bind work. The row records the exit code beside the
  output, so a verdict can be read back without rerunning it.
- A `task:<id>` reference runs through the task runtime. The verification package
  directs the agent to `run_tests`, not to a shell command named `task:<id>`.
  Each selected saved task runs once after the build. Its JUnit cases supply separate
  verdicts by test name; an exit-zero suite can contain failing cases. Skipped,
  missing, ambiguous, and uncollected cases remain unverified. A selection may mix
  saved tasks and legacy commands. Native runners execute both; hosted runners
  return legacy commands as pending. Neither silently drops the other.
- `llm`: two harnesses, one contract. `jazyk test` packages the criteria file and the
  requirement's loaded set in-process and asks the configured model for a verdict
  ([the verify goal](../compiler/goals/verify.md)). An external agent connected to
  [`jazyk mcp graph`](../frontends/mcp.md) does the same through the
  [verification tools](../compiler/tools.md#verification-tools), using its own
  abilities to inspect or exercise the deliverable. Whichever harness runs, the ledger
  row comes out the same shape.
  Every bound LLM criterion receives its own verdict. The verification package
  includes all criteria files. The agent records an explicit list when there are
  multiple LLM criteria; the built-in runner judges them separately. A mixed row
  retains independent programmatic report evidence. Neither path copies a headline
  verdict onto a different criterion.

When implementing files change, refreshing a row's file hash clears previous
criterion verdicts. A report or judgment restores only the tests it covers.
Untested criteria remain unverified. Audit follows the same rule.

### A test that could not run says nothing

A command that never executed has not judged the requirement, so the row reads
`unverified` with reason `runner-failed` and keeps the output as evidence. The run
clears any previous verdict: it moved the row's `lastRun` and learned nothing, so the
honest state is unknown, not yesterday's answer restated with today's timestamp.
Recording it as `failing` would blame the deliverable for a broken machine, and the two
are indistinguishable in a status table.

The same rule applies to a criterion test. A failed launch or a runner failure
clears that criterion's previous verdict and retains the error as evidence. A
passing headline cannot hide the now unverified criterion.

The harness detects runner failure from standard exit codes or repeated evidence:

- Exit `127` or `126`: the command was not found, or was not executable. That is the
  runner, never the requirement.
- Exit `124`: the command ran past the command timeout (1800 seconds,
  `JAZYK_COMMAND_TIMEOUT` overrides) and the harness killed it, the convention of
  `timeout(1)`. A test that never finished judged nothing, and a build must not hang
  with it. The output captured until the kill stays as evidence, with a last line
  saying the command was killed.
- Every executed row in the run failed, none passed, and their evidence is identical
  once the command line is stripped. One broken runner produces one message, repeated;
  N unmet requirements do not. The run reports the runner once and leaves every row
  unverified.

Anything else is a real verdict. A row that fails on its own assertion, beside rows
that pass, is exactly what verification is for.

`jazyk test --audit` rebuilds the ledger from the artifacts, without running anything:

- Existing rows whose artifact still carries the test name derived from the live
  statement (for an `llm` row, the criteria file's front matter with the requirement
  id and the full statement hash) refresh their `test` and `files` hashes. A refresh
  that moves either hash drops the verdict to `none`: the old verdict judged other
  bytes, and an audit never turns a hand edit into a `verified` row nothing reran. The
  row reads `unverified` and reruns.
- Rows whose requirement left the graph are pruned, the same way `record_generation`
  prunes them.
- Lost `llm` rows are recreated from their criteria files: the file carries everything
  the row needs. A lost programmatic test the scan finds is reported under `found`,
  never recreated by an audit. A generation or [bind goal](./bind.md#the-bind-goal)
  records the command that runs it. The requirement stays `missing` until that
  session finds and records the existing test instead of writing a duplicate.
- Sites are not rebuilt: only generation records them.
- The `requirement` hash is never rewritten from the live graph: an artifact carrying
  an outdated statement hash stays `stale-requirement` until it is re-bound.

## Incremental regeneration

A rerun skips entities whose `factHash`, including [referenced inputs](#referenced-assets),
is unchanged and whose recorded files still
exist, so a docs edit regenerates only the entities it touched; a group session
regenerates only the members whose facts moved
([grouping by component](#grouping-by-component)). An entity with no ledger entry is
generation work through a missing or stale binding, or an `unimplemented` row
([the generate goal](../compiler/goals/generate.md#created-when)), so adopted code whose
rows all read `verified` is never regenerated over unless it names referenced inputs
without an entity fingerprint. That entity generates once to establish its input
baseline. `jazyk gen` names the reason for
every entity it skips: unchanged, or current adopted rows with no generation work. It
counts an entity as generated only when its monotonic `recordSequence` advances during
the session. `recordedAt` remains the display timestamp. Records without a sequence
start at zero. Saved sessions from before sequence receipts keep their timestamp-based
completion check; new sessions save the admitted sequences. Two records in the same
clock second remain distinct completions. An entity whose session ended without
recording is a failure naming why the
session stopped (a rate limit, the round budget, a cancel), never a regeneration, since a
run under an exhausted quota once printed "generated" for an entity whose record was the
day before's.
An admitted generation session keeps its identity across referenced input changes and
releases that add input fingerprints. Its identity uses the graph facts admitted for
the group. Input bytes are checked by the current generation gate, not by the saved
session's lookup key. A resumed tool call keeps its retained reply and request identity.
An old completed session whose records lack newly recognized input fingerprints
continues with a checkpointed generation session for those entities. Already current
members remain complete. The old record does not count as current input evidence.
The new session must read the supplied inputs and record their current fingerprint.

`--force` regenerates everything. A regeneration overwrites the entity's recorded file
set: files the previous generation recorded that the new manifest omits are removed
from the deliverable (snapshotted first, see below), so a test file under a new name
does not leave its predecessor behind. `record_generation` does the removal, whichever
worker records, and names the removed files in its reply; a file another entity also
records, a support file, or another row's test artifact is never removed. A file
outside current Source, including any set's Documents, is never removed by
predecessor cleanup. Entity ids are stable
([identifiers](../compiler/model.md#identifiers)):

- A merged entity leaves a redirect ([mutations](../compiler/graph.md#mutations)); the
  generator follows it and folds the absorbed files into the survivor's.
- An entity whose name changes keeps its id, so its files migrate in place.
- An entity that gains a `parent` (containment the documents state, or an
  `abstract-entity` split the owner ratified) keeps its id and its files; only its group
  changes, and the next session of that group sees the files as parts.
- A deleted requirement's row is [pruned at the next record](#deletion-prunes-the-ledger);
  the journal holds the deletion, so removals are never silent.

Before a run rewrites or removes a deliverable file, the previous content is
snapshotted to `<out>/local/deliverable-baseline/` under the file's relative path, once per
run per file. The snapshot is the diff baseline for frontends: the
[GUI](../frontends/gui.md#editor-specification) shows what the last generation changed
against it. A file the run creates fresh has no baseline.

Incremental regeneration: Incremental regeneration uses component grouping and current fact evidence to regenerate only needed parts in dependency order.

## Command

`jazyk gen [entity...]` runs the built-in generation worker. See
[CLI](../frontends/cli.md#jazyk-gen).

- With no arguments it works every `generate` goal on the board, in topological order
  over the relationship contributions, group by group. The session develops source
  and tests together. A separate binding pass is optional.
- Named entities restrict the run to their goals.
- Criteria come first. The run works the
  [`derive-criteria`](../compiler/goals/derive-criteria.md) goals of the entities it will
  generate before the first generation session. A criteria session that fails or leaves a
  goal open is reported, and generation goes on with the criteria that exist. Entities
  the run skips owe no criteria session.
- `--force` ignores the fact-hash skip.
- In `manual` mode the command records the generate release
  ([the generate release](../compiler/control-plane.md#the-generate-release)).
- The run stops early the way a build does ([escalation](../compiler/reconciler.md#escalation)):
  five sessions failing in a row without spending a token, or one naming a rate
  limit, stop the binding or the generation with the reason (`stopped` in the
  report, a line in the trace naming what was not tried), so an agent answering
  only errors (a spent quota, a model it does not know) is not run once per
  requirement. A novel gen once ran fifty such sessions in a row.
- An unfinished generation report names the entity and the observed stop reason.
  A session that records no completion says so in plain language. Structured trace
  events keep the entity id for technical inspection.
- `jazyk codegen` and `jazyk testgen` are aliases that print a pointer to `jazyk gen`.

`jazyk test [target...]` runs verification ([CLI](../frontends/cli.md#jazyk-test)). With
no arguments it processes every runnable row; entity ids select their requirements'
rows; requirement ids select rows directly. `--kind` filters `programmatic` or `llm`;
`--force` also reruns `verified` rows; `--list` prints the derived status table without
running anything. Exit 0 when every targeted row is `verified`, 1 otherwise.

### Test artifact selection

A verification job may supply nonempty `testPaths`, an exact list of project-relative
test files. It does not combine them with requirement or entity `targets`.
Every selected file must have a current recorded test binding. An unbound file,
missing artifact, changed requirement, or unsupported runner fails before the build
or any test starts. No empty selection means every test.

Only criterion tests whose artifacts match the selected files execute. Other tests
on the same requirement keep their evidence. Re-running a selected artifact also
runs its already passing tests. Saved tasks execute once per job, including across document sets. Their reports
are evaluated separately for each selected test name. Identical legacy commands
in the same execution directory also share one execution. A build task already
executed by this job supplies its report to selected tests.
A saved task or legacy command recorded for artifacts outside the selection is
unscopable and fails before execution. The user can select a containing folder or
configure separate scoped tasks. Test commands are never guessed from filenames.

All affected sets' build prerequisites finish after validation, before verification. A shared
receipt is usable only while its test, requirement, criterion, and implementing
hashes remain current. After the builds, the job retains an input fingerprint for
all selected tests. It covers their bindings, criterion and requirement facts,
judgment context, implementing and support file bytes, test artifact bytes, and
project configuration. The durable
cursor keeps that fingerprint across suspension. A restored result without an
input fingerprint fails closed. The job checks every selected input before each
observation, after execution before recording evidence, and before returning its
report. A later test command or task product cannot refresh an earlier observation.
Changed inputs fail visibly and require another explicit run. Normal build
prerequisites remain unchanged.
A scoped result records each selected criterion independently. The row cannot pass
until every bound criterion has current passing evidence. Existing verification
without `testPaths` keeps its target and pending-row behavior.

## Pluggable workers

Generation and verification are defined by the
[generation tools](../compiler/tools.md#generation-tools) and
[verification tools](../compiler/tools.md#verification-tools), not by the built-in
commands. `jazyk gen` and `jazyk test` are workers: they consume the same goal
packages in-process, drive the configured model, and mark results. An external agent
connected to [`jazyk mcp generate`](../frontends/mcp.md#toolsets) is another worker
with the same contract: same instructions, same loaded set, same change diffs, same
ledger ([generation over MCP](../frontends/mcp.md#generation-and-verification-over-mcp)).
The executor per goal kind is a setting
([executors](../compiler/project-settings.md#executors)).

The two workers hold the same power. The external agent edits files and runs commands
with its own tools; the built-in worker runs each group as a session
([the generate goal](../compiler/goals/generate.md#tools)) whose toolset carries file
and command tools sandboxed to the deliverable, so it too writes multiple files, runs
the build it wrote, reads failures, and repairs its own work before recording. A goal
resolves when the ledger says so: the harness checks that `record_generation` landed
for the entity, not the model's word. What separates the workers is model quality,
never capability.

The `record_generation` reply carries the measure under `unattached` with an
`unattachedNote` saying it is informational: the generation is accepted, and a large
ratio suggests the deliverable states behavior the documents do not.

## Invented choices

Anything the deliverable needs that the documents do not state is an ambiguity
([edit paths](../compiler/compilation.md#edit-paths)). Generation does not stall on one:
it chooses with best judgment, records the choice, and raises it. The manifest a session
records through `record_generation` carries every choice it had to invent
(`choices: [{choice, scope, reasoning, requirements?}]`: the choice in one sentence,
its `scope` (`product`, `behavior`, or `detail`), the model's reasoning, and the
requirements it fills in when any exist), and the harness files one `invented-choice`
[diagnostic](../compiler/model/diagnostic.md) per entry, its subjects the entity and
those requirements, its `reasoning` the model's. Each choice is its own finding: the
sticky identity of `invented-choice` includes the choice sentence, so two choices over
the same subjects never merge. The severity follows the scope of the
invention:

- `error`: the invention decides what the deliverable or an entity is. A medium no
  statement names, an entity whose requirements do not say what it does, a whole feature
  the documents only allude to. "Build me a Facebook" is an error: the invention is the
  product.
- `warning`: the invention decides observable behavior a statement leaves open. An
  unspecified out-of-memory behavior, a default limit, an error response nobody stated.
- `info`: the invention has no behavioral consequence. A background color, a file name,
  an internal identifier. A human may suppress it in triage, and a suppressed one stays
  suppressed across regenerations.

Each diagnostic carries a `prompt` in the shape of a
[ratification proposal](./docsgen.md#ratification-proposals): the question, an `edit`
option with the sentence that would make the documents state the choice (targeting the
requirement's source section when the choice fills in a requirement, otherwise the
section the proposal's target rule picks for the entity), and an `answer` option to keep
the choice unstated. An unanswered prompt is a `prompt-unanswered` change, so a blocked
[`answer` goal](../compiler/goals/answer.md) rides in the verdict's `blocked` count
until a human decides; the deliverable never waits for it. Accepting the edit writes the
prose; the next build extracts the statement with quote provenance, the requirement
binds, and the choice stops being invented. Keeping it unstated records the answer and
resolves the diagnostic. Re-recording an entity overwrites its invented set: a choice the
new manifest omits resolves, so a regeneration under better documents clears its own
debt, and a choice it repeats keeps its diagnostic, so triage and answers survive
regeneration.

Invented choices: Generation records invented choices for human review and reports the unattached part of an implementation.

### The unattached remainder

The deliverable itself measures how much was invented. Generated mass attached to no
requirement is exactly the invented detail, and the ledger already computes attachment
([traceability](#traceability)). At record time the harness measures each entity's
unattached remainder over the files it owns (support files excluded):

- `files`: owned files no requirement row names in `files`, the per-entity slice of the
  [unclaimed report](./bind.md#the-unclaimed-report).
- `lines`: significant lines (non-blank, non-comment in the medium's comment syntax)
  that no site's run covers. A site's run starts at its `head` line and ends before the
  next site in the same file, or at the end of the file; the lines before the first site
  are unattached.
- `ratio`: `lines` over the entity's significant lines.
- `markerless`: no site anchors any line of the owned files. The medium carries no
  traceability markers (a Markdown handbook, a slide deck), so every line reads as
  unattached and the ratio says nothing; the `record_generation` reply's note says so
  instead of reporting an invented remainder of one.

The measure lands on the entity's ledger entry (`unattached`), and the message of every
`invented-choice` diagnostic on the entity names the ratio, so the grade and the measure
read together. Three words of documentation show up as an enormous remainder; documents
written near pseudo-code leave almost none. No threshold fires on the remainder by
itself: it is evidence beside the graded diagnostics, shown as a line in
[`jazyk status`](../frontends/cli.md#jazyk-status) and returned in the
`record_generation` reply.

## Coverage as a graph query

Coverage is a query over the graph, not over the deliverable:

- requirements with no [binding](./bind.md): each is a `bind` goal on the board, counted
  in the verdict, never a silent gap,
- entities with no interaction evidence: no requirement with an edge or transition
  names them. The informational line appears in detailed
  [`jazyk status`](../frontends/cli.md#jazyk-status) and in the whole-build report
  ([`jazyk ripple`](../frontends/cli.md#jazyk-ripple)).

The inverse query, deliverable files no binding names, is the
[unclaimed report](./bind.md#the-unclaimed-report), and its per-entity slice is the
`files` part of the [unattached remainder](#the-unattached-remainder).

## Requirement source locations

Generation reads all requirement sources. The ledger hashes the requirement statement
text. A suggested requirement test name combines the immutable requirement ID and
that statement hash. Moving a source location leaves the ledger hash and suggested
test name unchanged.
A merge follows redirects and preserves only evidence matching the surviving obligation.
