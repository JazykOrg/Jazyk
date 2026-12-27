# Binding

A project opens all [document sets](../compiler/document-sets.md). Graph operations address one set
explicitly. Each set owns `.jazyk/<set-id>/`; project file operations share the
physical files and report every membership. The document-set contract defines
configuration, aggregate reads, management commands, and grouped compilation.

A binding ties one requirement to the deliverable: the files that carry it (possibly
none), the tests that judge its criteria, and the recorded verdicts. The binding is the requirement's
row in the [ledger](./gen.md#the-ledger); this page defines how rows are born.

Binding can run inside generation or as an explicit action over existing source.
It is not a mandatory phase before implementation. A requirement enters the graph
knowing nothing about the deliverable. The bind goal answers three questions in one bounded
session: is it already implemented, is it already tested, and does the deliverable satisfy
it. The verdict sorts the requirement into existing work, new work, or a contradiction,
and the same goal serves every arrival: a requirement extracted from a fresh document,
a whole project [adopted](#adoption) at once, or a statement reworded after its binding
existed.

## The bind goal

One requirement per goal, `g:bind:<requirement id>`
([the bind goal](../compiler/goals/bind.md)), ready once the requirement carries at
least one [criterion](../compiler/model/criterion.md)
([tiers](../compiler/reconciler.md#tiers)). The goal's loaded set is the requirement in
full: its `statement`, edges, and transition, the verbatim quote, its criteria
(id, kind, statement, quote or proposal), and its entity as a stub with its definition. The contract rides the `begin_binding` reply as
`instructions`, with the package: the statement, the quote, the reason, the suggested
test name, the decided medium and build when they exist, the entity's recorded files,
the ledger's recorded conventions (the run commands, the files other rows name: the
toolchain and command style to reuse, never an assertion style, and a
`testConventionsNote` says so, since an earlier row's test that read a descriptive object
literal once read as the convention to follow), the
open error diagnostics naming the requirement, and `existingTests`: the deliverable
files matching the requirement id, test-name slug, or statement hash, or a criterion
id or criterion statement hash. This finds a test recorded under an earlier id or hash
for reuse ([binding tools](../compiler/tools.md#binding-tools)). Every path
in the package and in the recorded binding (`existingTests`, `files`, a test's
`artifact`) is relative to the deliverable directory, and a `pathsNote` says so. The
steps:

- Search the deliverable for an implementation, starting at the entity's recorded files.
  Record the carrying files, or record none. Absence is a finding, not a failure. A
  file that only restates the statement (a page repeating the sentence, a comment, a
  heading) carries nothing: `files` lists the files a criterion test inspects, and stays
  empty when no such file exists, so the row reads `unimplemented` and generation opens
  instead of `failing`. A test is never an implementing file: a path that is this
  binding's own test artifact, or any row's recorded test artifact, is dropped from
  `files` and named in the reply (`droppedFiles`), since 22 of 389 recorded rows across
  three runs listed their own tests as implementation and so read `failing` where they
  were `unimplemented`. A build output is not one either: the medium's `artifact` and
  the build's `produces` are dropped the same way, since the verify goal on a row that
  listed the slides example's deck reopened after every run
  ([status](./gen.md#status-is-derived-never-stored)). A constant, an object literal, or a table that describes the
  artifact (a list of endpoint paths, a runtime name, a framework name) is a description
  in another syntax, not the artifact; a file holding only that carries nothing, and a
  test that reads it inspects prose. Codex once generated an `apiContract.js` object
  naming Express, PostgreSQL, and four endpoints, then bound nine requirements against
  it as verified. A binder once listed a handbook page that named a role without
  stating any of its criteria, and the row read as a contradiction.
- Search for an existing test per criterion. Bind to it when found; never write a
  duplicate beside it. The exception is a test that reads a description of the artifact
  rather than driving it (it imports a constant, an object literal, or a table naming
  what the artifact should be): it is rewritten in place under the same name so it
  drives the artifact. Reuse otherwise wins: a single bind session on a generated ERP
  found a passing test that asserted `backendApi.style === 'REST'` on a descriptor
  object, bound to it, and recorded a backend with no server as verified. A test written for an unimplemented criterion fails by design
  but must be one an implementation can pass: it asserts the refusal or outcome the
  criterion states, never a contradiction of its own input (the embedded agent once
  asserted that an order built from no items has items, a gate nothing could clear). One test per criterion, keyed by the criterion id and its
  statement hash; the requirement's row groups them. Test functions can share source
  files and a project suite across requirements. For `run = "task:<id>"`, every
  entry can name the same saved task. Its `name` selects its exact JUnit case, so
  one suite run still judges each criterion independently. Only a legacy command
  whose exit code supplies the verdict must select its own case.
  Requirement IDs remain stable within a graph. IDs and statement hashes locate
  candidate tests. Inspect each candidate against the current criterion.
  Keep a valid existing test's name and runner selector. Use the suggested name
  for a newly written test.
- When a criterion has no test, write one. Both directions get one:
  - Implementation found: the test pins the observed behavior against the criterion.
    It should pass.
  - Implementation absent: the test encodes the criterion and fails by design. The
    failing tests are the spec, and they are the acceptance gate
    [generation](./gen.md) later has to clear.
- Inspect `task_context` and the existing runner before defining execution. Reuse
  an ordinary project task, such as `test` or `test-unit`, and extend its suite.
  One requirement per bind goal does not mean one task, test file or container per
  requirement. Separate suites are useful when their toolchain or isolation differs.
- Run the useful suite and record the binding with `record_binding`: the files, the test row,
  the verdict, the evidence.

Binding is an explicit inspection workflow. Its acceptance tests do not require
generation to use test-first development. Generation can implement source before
execution. A deliberately chosen failing baseline remains useful for focused
bug fixes or acceptance work. It is not a reason to launch one empty-source run
per criterion.

The session observes and judges; it never changes implementation files. Test and
criteria files are the only files it writes: a write to a path the ledger records as an
entity's implementing file is rejected with the owner named
([file and command tools](../compiler/goals/generate.md#file-and-command-tools)).

`record_binding` is the gate. The goal resolves when a current row is recorded (its
`hashes.requirement` equals the live statement hash, and the test artifact exists and
contains the declared name; for an `llm` row, the criteria file has valid YAML IDs,
a current statement hash, and a verdict contract), never on the
model's word: `mark_goal_done` is validated against the row and rejected naming the gate
otherwise, and a session that recorded the row and ended without marking still resolves
the goal at the next derivation. The verdict is not part of the gate: a failing test on
an unimplemented requirement is the intended outcome. The reply to `record_binding`
previews what the row opens ([bubbling](../compiler/reconciler.md#bubbling)): an
`unimplemented` row opens `generate` on the owning entity.

The test follows the same contract as generation's tests: the
[criteria supply the test shape](./gen.md#tests-tie-criteria-to-the-deliverable),
the two kinds are `programmatic` and `llm`, the test must be
[falsifiable](./gen.md#tests-tie-criteria-to-the-deliverable). The suggested name
for a criterion test embeds its criterion id and the hash of its `statement`.
A legacy statement-level test suggestion uses the requirement id and statement hash
([traceability](./gen.md#traceability)). When no falsifiable programmatic assertion
exists, the kind is `llm` and the artifact is a
[criteria file](./gen.md#criteria-files-for-llm-tests). A deliverable with no
[decided medium](./gen.md#the-medium-is-decided-once-before-anything-is-generated) yet
gets the decision from the first bind goal, the same way the first generation session
decides it: a test is written in the medium's toolchain, so the decision cannot wait.
`record_binding` replies with a `mediumWarning` when the recorded run commands
[diverge](./gen.md#the-medium-is-decided-once-before-anything-is-generated) from
the decided medium; while no entity has been generated yet the medium is cleared
instead, and the next bind session re-decides it from the recorded commands.

A requirement under an open `error` diagnostic binds anyway. The package names the
diagnostic (`openDiagnostics`), the row lands in the ledger's `contradicted` map, and
the reply says so
([rows recorded over an open contradiction](./gen.md#rows-recorded-over-an-open-contradiction)):
the verdict judges one side of a dispute, and the record says which.

## What the verdict means

The bound row's [derived status](./gen.md#status-is-derived-never-stored) classifies
the requirement:

- A passing headline with all required criteria bound and passing reads
  `verified` when the binding is current. The reply says the deliverable
  satisfies the statement. A passing headline cannot supply a missing
  criterion verdict.
- Before generation over the current facts, a failing current binding with no
  implementing files reads `unimplemented`. The requirement's entity gains a
  `generate` goal ([incremental regeneration](./gen.md#incremental-regeneration)),
  and the bound test is its acceptance gate. After generation over current facts,
  a remaining failure reads `failing` even if the binding names no files.
- The `record_binding` reply reports the derived `status`, `reason`, and `note`.
  For `partial` with implementing files and mixed criterion verdicts, its note
  identifies generation work for the failing criteria. For
  `criteria-failing-after-generation`, the note says generation already ran and
  directs the author to the `failing-binding` finding. This note also applies to
  a binding that names no implementing files.
- Test fails and the binding names implementing files → `failing`. The deliverable
  contradicts the statement. That is a
  [diagnostic](../compiler/model/diagnostic.md) for the author (the docs are wrong,
  or the code is), filed by the `failing-binding`
  [check](../compiler/compilation.md#checks) since the binding loop has no batch of
  its own to file into, never a silent regeneration: rewriting existing code because a
  sentence disagrees with it is a decision, not a default.

The package supplies `criteriaFrontMatter` for each criterion and the requirement,
and `sourceSelection` for allowed deliverable paths. A rejected criteria write must
be repaired before recording. `list_document_sets` shows the source globs;
`update_document_set` can include the intended criteria path without adding docs.

## When binding runs

The board derives a `bind` goal from a `ledger-stale` change whose `detail.goal` is
`bind`, computed at derivation (never stored) whenever the ledger and the graph disagree
about a requirement
([goal derivation](../compiler/reconciler.md#goal-derivation)). Nothing invokes binding
by name; the board notices the gap, with the reason in the finding's `detail`:

- `unbound`: the requirement has no row. It is new (just extracted), or the whole ledger
  is (an adopted project).
- `requirement-changed`: the `statement` hash moved. The requirement was reworded, so
  the recorded test judges a sentence the graph does not hold.
- `criterion-unbound`: the requirement has a criterion without a recorded test.
- `criterion-changed`: a criterion's statement hash differs from the hash saved with its test.
- `artifact-gone`: the saved test artifact is missing or fails its artifact checks.
  A programmatic check can fail when its declared test name is absent. An LLM test
  can fail criteria-file validation. The session searches for usable test evidence.
- `source-selection-changed`: a recorded implementing file or deliverable test
  artifact left this set's current Source selection, including a file assigned to
  Documents by another set. Re-bind to allowed files or record no implementation.
  The previous files and row remain until the binding is replaced.

The goal exists exactly while the row is absent or stale and disappears the moment a
current row lands. A requirement that left the graph derives nothing: its row is
[pruned](./gen.md#deletion-prunes-the-ledger), never bound.

A requirement that a [link settles](../compiler/trace.md#what-a-link-settles) derives
nothing either, whatever its row says: an agent already joined it to the code.
`begin_binding` still takes it when somebody asks for a recorded test.

A `bind` goal sits in the ledger tier (tier 4): it becomes ready when the sections the
requirement is quoted from are extracted, so the statement reflects the documents before
a test encodes it ([readiness](../compiler/reconciler.md#readiness)). Batches group by locality:
the requirements of one entity, and under containment the entities of one component
subtree, so one session searches one part of the deliverable
([batching](../compiler/reconciler.md#batching)). The goal writes test files into the
deliverable, so in `manual` mode it is blocked on the generate
[release](../compiler/control-plane.md#the-generate-release) beside generation; a blocked
goal counts in the verdict. The executor resolves per goal kind
([executors](../compiler/project-settings.md#executors),
[dispatch](../compiler/control-plane.md#dispatch)); a coding agent is the natural choice,
because searching a codebase is what its own tools are best at. The embedded agent
performs the same goal in-process with file tools served over the deliverable; what
separates the executors is model quality, never capability. `jazyk gen` develops
source and tests together and records current bindings as part of generation
([command](./gen.md#command)).
Over MCP, `binding_tasks` lists the open goals and `begin_binding` opens the row; the first recording wins
([workers and open work](../compiler/control-plane.md#workers-and-open-work)).

## Generation makes bound tests pass

Binding draws the boundary between the two workflows:

- Binding owns the tests. Generation owns the product.
- The `generate` goals derive from bindings: an entity is generation work when its
  facts moved, or when any of its requirements' rows is `unimplemented`.
- The bound test defines the interface, and the product conforms to it. A generation
  session that cannot make a bound test pass without changing it reports that; the
  repair is a re-bind, never a quiet rewrite of the judge.

The cascade after a docs edit is: compile → re-bind the reworded requirements →
generate the `unimplemented` ones → the tests go green → `verified`. Each arrow is a
goal the board derives with its cause on record; nothing in the loop is remembered by a
human, and `jazyk ripple` replays it ([edit paths](../compiler/compilation.md#edit-paths),
[the cascade](./gen.md#the-cascade)).

## Adoption

Pointing Jazyk at an existing codebase is not a mode. The code is the
[deliverable](./gen.md#the-deliverable), the docs (written or
[decompiled](./decompile.md)) compile into the graph, and every requirement arrives
unbound. The resulting burst of `bind` goals classifies the whole document against the
whole codebase: `verified` where the doc described what exists, `unimplemented` where
it described what is missing, `failing` where the two disagree. A document mixing
existing and new functionality needs no annotation saying which is which; the code is
the arbiter, requirement by requirement. An adopted entity whose rows all read `verified`
derives no `generate` goal.

## The unclaimed report

The inverse of coverage. Every binding names its files, and so does every
[link](../compiler/trace.md#links); the deliverable files named by neither are
unclaimed: behavior the code carries that no requirement describes.

- The scope is the set's [`source`](../compiler/project-settings.md#generation)
  selection minus the files any set claims as documents and the standard exclusions.
- A build output is never unclaimed: it is made, not written. That is every path in
  the [build](./gen.md#the-build)'s `produces`, and the medium's `artifact` while no
  build is recorded (a built deck a fixture carries).
- The report surfaces in `jazyk status`, in the [GUI](../frontends/gui.md), in the
  whole-build report, and in `monitor` and `await_changes` payloads.
- It is the worklist [decompilation](./decompile.md) consumes: unclaimed territory is
  exactly what has no docs yet. A [component](../compiler/trace.md#components) that maps
  a folder says who owns it, not what it does, so its files stay on the list.
- Its per-entity slice is the `files` part of the
  [unattached remainder](./gen.md#the-unattached-remainder) generation measures.

## Portable file names

Test candidates use deliverable-relative paths with `/` separators on every native
platform. Native filesystem separators do not enter their serialized file names.

## Requirement locations

Binding reads every requirement source and follows requirement redirects. Adding
or removing a location alone preserves requirement hashes and current test bindings.
