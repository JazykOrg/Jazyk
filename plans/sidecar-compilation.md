# Plan: sidecar compilation

Status: implemented, every phase and every optional item. It goes out with Jazyk 0.3.0.
The pages under `docs/` specify the behavior, starting with
[follow-ups](../docs/compiler/follow-ups.md), the [trace](../docs/compiler/trace.md), and
[authority](../docs/compiler/authority.md). This plan keeps the reasons.
[Results](#results) says what was checked, and the [decision log](#decision-log) what is
settled and why.

## Goal

- A coding agent implementing a feature updates the docs, writes the code, and links
  the two in a few calls, in any order.
- The agent sees light guidance on the gaps its own change left. Guidance never
  blocks it.
- The agent still thinks through architecture and design. Design documents stay
  linked to product documents and to code, without a mandatory design phase.
- Almost every edit is accepted. A harmful edit, such as deleting something others
  depend on, still happens. Its reply lists the follow-ups it caused, and they stay
  visible until resolved.
- Docs can be written by an agent, by a human, or both. The agent may write docs,
  suggest them, or do neither.
- Semantic compilation (extraction, judgment, structure, diagrams) continues off the
  agent's critical path.

## What stays, what changes

The plan removes no capability. It removes waiting.

Everything below keeps working and keeps its commands, tools, and files:

- Entities, requirements, criteria, views, relationships, state machines, diagnostics,
  provenance, and levels.
- Every diagram, its rendering, and the kinds that curate them (`diagram-coverage`,
  `curate-view`, `split-view`).
- Every goal kind, under its current name. `bind`, `generate`, `verify`, and
  `derive-criteria` sessions stay and run when asked for.
- Decompile, docsgen, tasks, checks, releases, the LSP, the GUI contract, and the
  benchmark.

What changes is who waits for whom:

| Today | New |
|---|---|
| Linking code waits for extraction, all judgment, diagram review, and criteria, across the set | A link needs none of them |
| `converged` needs every judgment and over-limit restructuring done | `converged` needs current extraction and no failed goal. The rest is a backlog the build works through and `jazyk status` counts. |
| Writes that would leave the graph imperfect are refused in conversations | They apply and report follow-ups |
| Criteria are derived for every requirement, and each opens a ratification | Criteria are derived when generation is released |
| A compile in a conversation reads whatever changed anywhere, and its commit holds all of it | It can cover one page or one change, and its commit holds the files of that part |
| In `manual` mode a compile waits for a release somebody records | Anybody compiles at any time. The agent that edited a document compiles that change as its last step. |
| Diagram review holds generation | Diagrams are updated in the background and can lag the docs |

The last row is the price. A diagram or a judgment can be older than the documents. The
backlog counts say by how much.

### What the graph gains

The node schema does not change. No kind, field, or file format of today's graph is
removed or rewritten. Four additions, each in a new folder:

- `graph/tombstones/`: what a deleted node was, while something still names it.
- `graph/decisions/dismissed/`: follow-ups someone dismissed, with the reason.
- `gen/links/`: links from documents to code and tests.
- `gen/components/`: the source paths each component owns.

One rule loosens. Today a commit never leaves a requirement naming a missing entity.
After a conversational delete it can, until the follow-up is resolved. Readers already
tolerate this, because a git merge of two branches can produce the same state.

### Existing projects

A compiled project opens as it is. There is no migration and nothing recompiles.

- The store version stays 7. A version 6 store still upgrades to 7, as today.
- Node ids, decisions, sources, coverage, parked goals, and diagrams are untouched.
- Ledger rows from `bind` and `generate` read as links anchored to their requirement.
- The first run with the new binary changes no committed file.
- An older binary keeps working on the same project. It ignores the four new folders,
  so mixed versions, other worktrees, and an editor with a pinned engine are safe. It
  does not show the new follow-ups.
- New settings are optional. Without them a project behaves as described here with the
  agent as the author of its docs, which is today's behavior.

What a project with a stalled compile sees on its first `jazyk status`: extraction
coverage, the trace gaps, and the judgment backlog as separate numbers instead of one
wall of open mandatory goals.

## Evidence

- Dogfood compile (`compile-jazyk` worktree, see the
  [compilation log](./jazyk-compilation.md)): 1,388 sessions and 13,440 rounds built
  3,618 requirements and 3,713 criteria and recorded about 11,500 pair verdicts. All
  829 sections are covered. About 125 requirements are verified against code; the
  rest have no binding. The open board is 3,492 `bind` and 141 `generate` goals plus
  1,211 optional `declare-edges`.
- An external app (about 50 documents, docs written by agents): compiles ran as
  capped runs in a separate worktree. The last graph commit has 3,224 open mandatory
  goals and an empty ledger. Since then 414 commits changed the docs (about 5,700
  lines added across 49 documents) and 274 changed code, with no reconciliation.
- [A doc-first project](../docs/TODO.md#field-report-a-doc-first-project-2026-11-22):
  634 mandatory goals, 535 of them pairs, held generation.
- [A docs and code change](../docs/TODO.md#field-report-a-docs-and-code-change-2026-11-25):
  six agents changed docs and code, and almost none used a workflow skill or tool.
  They asked for a short recipe, a model-free view of what a diff affects, a way to
  link code to a section without a full compile, worktree-aware status, and a cost
  note per workflow.
- [A stuck tier-0 goal](../docs/TODO.md#field-report-a-stuck-tier-0-goal-2026-11-25):
  one parked `place-anchors` goal held about 620 mandatory goals. Doc churn outran
  compilation.

The causes:

- Downstream work waits for upstream completeness across the whole set.
- The procedure follows Jazyk's units, not the agent's task. One sentence of docs takes
  about 20 calls across four lifecycles.
- Gates refuse harmful edits instead of recording their consequences.
- Debt blocks instead of informing. The external app had 394 pending ratifications.
- Compiling became an operations job. A feature agent does not run that on the side.

## Principles

1. The change is the unit of work. A change is the uncommitted edits plus the commits
   since the branch left the default branch.
2. Accept and report. A mutation that can be represented is applied. Its reply lists
   the follow-ups it opened and resolved.
3. Refuse only what cannot be represented: malformed calls, an edit naming no existing
   target, a stale content hash, and the invariants the engine computes with.
4. Follow-ups are derived state. A follow-up exists while its condition holds and
   closes when the state is fixed. No claim, justification, or `done` resolves one.
5. Work waits only for what it reads. A judgment waits for the sections it judges, not
   for the set.
6. Guidance is local and capped: the current change's follow-ups, ranked, at most eight
   listed, counts for the rest, one action each.
7. Authority is a project setting, not a workflow. A write the setting does not allow
   becomes a suggestion.
8. Strictness is a profile. CI can require a clean change. Interactive work never does.
9. Never open a queue nobody can empty. Derived debt is a count, not a gate.
10. Ask for a record only where it says something new. A confirmation given by reflex is
    noise, and it teaches people to stop reading.

## The model

Five layers. Each works without the layers after it.

| Layer | Content | Written by | Model cost |
|---|---|---|---|
| Intent | product and design documents | people, agents, accepted suggestions | none |
| Trace | links from intent anchors to code, tests, and components | the agent that made the change, through `sync` | none |
| Graph | entities, requirements, criteria, views | background compile, conversational edits, requirements passed to `sync` | sessions |
| Follow-ups | derived findings and stored diagnostics | derived on every read | none to derive |
| Evidence | test results and criterion judgments | the agent or a Jazyk run | per run |

### Intent anchors

- A section, `{doc, section}`. It works before any compilation.
- A quote in a section, `{doc, section, quote}`. It narrows a link to one obligation and
  stays current while the quote locates.
- A requirement id. Ids are immutable and follow merge redirects.
- An entity id, for component mappings.

A section or quote link resolves to the requirements whose sources overlap it. The
resolution is computed at read time and never stored, so it cannot conflict in a merge.
A section that moved is found again by its unchanged body or its quote.

### Code anchors

- Files, each with its content hash at confirmation.
- Path globs, for component mappings.
- Tests: a file and an optional test name, with an optional result and who ran it.

### Link status

Status is a pure function of the link, the documents, and the files on disk:

- `current`.
- `intent-changed`: the section hash moved, or the quote stopped locating, since the
  link was confirmed.
- `code-changed`: a linked file's hash moved since confirmation. It asks nobody for a
  record, because code changes without a change of intent all the time.
- `intent-gone` and `code-gone`.
- `suggested`: the link points at a doc suggestion nobody accepted yet.

`sync` confirms links and stores their current hashes.

## Architecture and design documents

Design documents are ordinary documents. They describe components, responsibilities,
dependencies, data shapes, and decisions. The model already holds what they say:

- Components are entities. Containment forms
  [levels](../docs/compiler/concepts/levels.md), e.g. system → service → module.
- Dependencies are requirement edges, and relationships derive from them.
- Views render component, class, and sequence diagrams of them.
- A decision is a requirement like any other. A decision that contradicts a product
  requirement surfaces through background judgment.

The sidecar adds the missing piece: components to code.

### Components map to code

A component mapping links an entity, or a design section before any extraction, to path
globs, e.g. `ent:billing` → `src/billing/**`. Mappings come from three sources,
cheapest first:

1. Stated paths. A design sentence that names a path in a code span is a candidate
   mapping when the path resolves in the project. E.g. "`billing/` owns the invoice
   ledger" names `billing/`, which resolves to `src/billing/`. No model finds the
   candidate. `sync` confirms it.
2. Recorded mappings. The agent records `{component, paths}` in `sync`.
3. Inferred mappings. Files linked to a component's requirements suggest its paths.
   They stay suggestions until confirmed.

### Traceability through the architecture

With mappings, every mapped file has a coarse trace without a link of its own:

```
src/billing/ledger.go → ent:billing (mapping) → requirements naming ent:billing
  or an entity it contains → their sections
```

A component reaches the domain entities it contains through the existing containment
tree. Per-file links refine the trace where one file carries specific obligations.
Most code needs only its component. A project with 40 components needs about 40
mappings, not thousands of bindings.

### Design and product links

Markdown links between documents are already parsed. A design section that links to a
product document is a refinement link for free. `trace` shows both directions. `sync`
records an explicit intent-to-intent link where the prose has none.

### Design thinking in the loop

- `trace` returns the component context for the files or topic: the components, the
  sections that state them, their neighbors, mapped code, and open findings. The agent
  designs from the existing architecture.
- Structural changes draw guidance, never a gate. A new source folder no component maps
  asks the agent to record the design: an edit to an agent-owned design document, or a
  suggestion to a human-owned one.
- A common mixture: people own the product documents and the agent owns the design
  documents. The person states what; the agent records how.

### Architecture follow-ups

| Kind | Severity | Condition |
|---|---|---|
| `unmapped-code` | warning | the change added a source folder no component maps |
| `unmapped-component` | info | a component whose document names a path nobody confirmed |
| `stated-path-missing` | warning | a design sentence names a path that is not in the project |
| `unallocated-intent` | info | a product section whose requirements reach no mapped component |
| `dependency-rule` | warning | code of one mapped component uses another's against a stated rule |

`dependency-rule` reads the files of mapped components for references to another mapped
component's path. It reports only a dependency a document denies, and says which line.

## Free edits with follow-ups

### The mutation reply

A mutating call applies and returns its consequences:

```yaml
committed: true
effects: {graph: [...], files: [...]}
followUps:
  opened:
    - id: f:dangling-reference:req:contacts-12
      severity: error
      note: names ent:contacts-resolver ("Contacts resolver"), deleted by this call
      do: update_requirement to name another entity, or delete it
    # at most eight listed
  resolved: [f:unattached-requirement:req:contacts-9]
  counts: {opened: 14, resolved: 1, openInGraph: {error: 14, warning: 3, info: 0}}
  background: the next compile has 4 more goals (3 retrace, 1 review-entity). You have nothing to do for them
```

The reply compares the derived follow-ups before and after the commit. `effects` is the
existing [edit effects](../docs/frontends/acp.md#edit-effects) block.

### Refusal policy

A conversational edit is refused only when:

- it is malformed, or an in-place edit names no existing target;
- its content hash is stale, so applying it would overwrite newer work;
- it would break an invariant the engine computes with: unique ids, an acyclic
  containment tree, exactly one provenance per fact;
- it is ambiguous, so the engine cannot tell which node it means.

Authority never refuses. A write to a human-owned document becomes a suggestion.

### Current refusals and their new behavior

These apply to conversational edits. Batch sessions of the compiler keep their gates:
they protect automated extraction from weak models.

| Today | New behavior |
|---|---|
| `delete_entity` refused while referenced or a parent | Deletes. Children move to its parent. Each requirement and view still naming it opens `dangling-reference`. |
| A quote that does not locate (`quote-not-found`) | Applies as a `derived` fact whose reasoning keeps the attempted quote. Opens `unquoted-fact` with the nearest sentence. |
| An entity mention that does not name it (`mention-unnamed`) | Applies. |
| A name close to an existing entity (`near-duplicate`, `parentless-twin`) | Creates the entity. The existing `dedupe-candidates` finding reports the pair. |
| A requirement with no entity (`no-entities`) | Applies and opens `unattached-requirement`. |
| An edge or transition end missing from `entities` (`bad-edge`) | Adds the end to `entities`. |
| A view member that does not exist | Applies and opens `dangling-reference`. |
| `dissolve_entity` on a stated entity (`stated-entity`) | Dissolves. Opens `doc-graph-drift` on the sentences that still state it. |
| Deleting a requirement its document still states | Already applies. Now opens `doc-graph-drift`. |
| `non-normative` coverage without a note | Applies and opens an info follow-up. |
| `begin_generation` before a code repair | Not needed. Links are many-to-many and ownership is information, not a lock. |
| `awaiting-release` on the agent's own writes | Does not apply. A release gates the generate stage alone. |

### Tombstones

- A deleted node leaves a committed tombstone with its kind, name, natural key, reason,
  and the quotes it stood on, while something still names the id or a document still
  states the quote. The sweep drops it afterwards.
- An upsert whose natural key matches a tombstone revives the id. Its dangling
  references heal and their follow-ups close. The reply says the node was revived.
- Entities keep writing today's empty redirect as well, so an older binary reads the
  same state.

Deleting outside a tool call works the same way. A removed document section takes its
quoted facts with it at the next commit, as the
[sweep](../docs/compiler/graph.md#the-sweep) does today. Links to it read
`intent-gone`. A deleted source file reads `code-gone`.

### Follow-up lifecycle

- Identity: goals keep `g:<kind>:<target>`, diagnostics keep their id, and the new
  findings use `f:<kind>:<target>`.
- A follow-up closes when its condition stops holding.
- `dismiss({id, reason})` records a decision keyed by the follow-up's input hash, so a
  dismissed follow-up returns only when its inputs change. A diagnostic is dismissed
  through its existing suppressed triage.
- Severity is `error`, `warning`, or `info`, assigned per kind in the
  [catalog](#follow-up-catalog).

### Undo

`revert({generation})` restores the nodes one conversational graph commit changed, from
a copy the commit kept under `local/`. It is an edit like any other: it applies and
reports follow-ups. Documents revert through git.

## Follow-up catalog

Follow-up is the agent-facing name for an open finding, goal, or diagnostic. Goals stay
derived and diagnostics stay stored.

| Group | Kinds | Resolved by |
|---|---|---|
| Trace | `intent-changed`, `code-changed`, `intent-gone`, `code-gone`, `test-gone`, `unlinked-change`, `unimplemented`, `untested`, `failing-test`, `broken-link` | an edit, `sync`, or `dismiss` |
| Architecture | the [architecture kinds](#architecture-follow-ups) | an edit, `sync`, or `dismiss` |
| Graph integrity | `dangling-reference`, `unquoted-fact`, `unattached-requirement`, `doc-graph-drift`, `unexplained-non-normative` | an edit or the background compiler |
| Authority | `review-intent`, `pending-suggestion`, `rejected-intent` | a person, or an edit |
| Extraction | `place-anchors`, `reconcile-section` goals | the background compiler, or `sync` with requirements |
| Judgment | every other compile and restructuring goal | the background compiler |
| Human | `answer`, `ratify` goals | a person |
| Findings | stored diagnostics: contradictions, ambiguity, check results, questions an agent left | an answer, a resolution, or an edit |

Extraction, judgment, and human follow-ups reach an agent as counts. A judgment reaches
the agent's list once it produced a finding on something the change touches, e.g. a
contradiction.

Severity in short: `error` for something that is broken now (a dangling reference, a
link whose code or intent is gone, a failing linked test, rejected intent),
`warning` for a likely gap in this change, `info` for the rest. An `info` can stay open.

## The agent loop

### Tools

Five tools are listed in every writable serving without reading a skill, and each has a
CLI twin with `--json` for agents without MCP:

- `trace({paths?, query?, suggest?, base?, cursor?})`, read. For a document: its sections,
  requirements once extracted, linked code and tests with status, components, and open
  follow-ups. For a source path: the intent it implements through links and mappings.
  For a query: the sections that say the topic, best first, with the sentence that says
  it, their requirements, code, and components. With no arguments: the current change.
  `suggest` adds link candidates from names, the change, and git history.
- `sync({links?, confirm?, components?, unlink?, refines?, requirements?, questions?,
  suggestions?, authored?, base?, dryRun?})`, write. It computes the change, applies the
  valid items, returns rejected items with a repair, and returns the change's follow-ups.
  With no arguments it only reports.
- `follow_ups({scope?, kinds?, severity?, cursor?})`, read. `scope` is `change` (the
  default), `project`, or a path.
- `dismiss({id, reason})`, write.
- `revert({generation})`, write ([undo](#undo)).

CLI: `jazyk trace`, `jazyk sync`, `jazyk follow-ups`, `jazyk dismiss`, `jazyk revert`.

Existing tools change behavior:

- The graph write tools apply under the [refusal policy](#refusal-policy) and return
  `followUps`.
- `write_document` writes or suggests according to [authority](#who-writes-the-docs).
  Its reply carries the links of the sections it changed.

### A sync call

```yaml
sync:
  links:
    - intent: docs/calendar.md#/calendar/attendees
      quote: The editor expands each group into its members.
      files: [src/calendar/attendees.go]
      tests:
        - {path: src/calendar/attendees_test.go, name: TestExpandGroups, result: pass}
  components:
    - {component: ent:calendar, paths: ["src/calendar/**"]}
  confirm: change
```

```yaml
change: {root: /work/app, base: origin/main, sections: 2, files: 5}
recorded: {links: 1, components: 1, confirmed: 1}
confirmed: [docs/calendar.md#/calendar/agenda]
followUps:
  counts: {error: 0, warning: 2, info: 3}
  top:
    - id: f:intent-changed:lnk:calendar-reminders-1f0c2a9b
      severity: warning
      note: "docs/calendar.md#/calendar/reminders changed and its code did not: src/calendar/reminder.go"
      excerpt: Reminders fire ten minutes before the event starts.
      do: change the code to match and link it again, or confirm this id when it already does what the text says
      call: {sync: {confirm: [lnk:calendar-reminders-1f0c2a9b]}}
    - id: f:unlinked-change:app/calendar
      severity: warning
      note: "changed, and no link or component says what for: AttendeePicker.kt"
      do: link the section each file implements, or map the folder to a component
  more: 3
unread:
  count: 2
  sections: [docs/calendar.md#/calendar/attendees, docs/calendar.md#/calendar/reminders]
  note: the graph does not hold what this change wrote there. Compile it when the text is final
  call: {begin_goals: {select: [change]}}
```

`confirm: change` confirms every link whose text and code the change both edited, and the
ones whose text or files only moved. A link whose text changed while its code did not
stays a follow-up until it is confirmed by id. That is the one case worth a second look.
A link whose code alone changed needs no confirmation: `code-changed` names the other
sections an edited file implements, and their tests.

Test evidence records its source. `agent` means the agent ran the test. `jazyk` means
`jazyk test` or `run_tests` ran it.

### The loop in the generated project block

```
Jazyk links this project's documents (intent) to its code.
- Before changing behavior, `trace` the files or topic you touch. It matches words and
  finds no contradiction, so read the text around what you change too.
- Change documents and code in the order the work needs. For a structural change,
  think through the design and record it in the design documents.
- When a piece of work is done, `sync`: link each section that states the behavior to its
  files and tests, and map a new module to the design section or entity that describes it.
  New files join what a link already names.
- `sync` answers with follow-ups. Repair the errors and warnings, or report them. An
  `info` can stay open.
- When you edited documents, compile your change as the last step. `begin_goals` with
  `select: ["change"]` opens the sections you edited and says what to write down, and `done`
  saves it. You read your own text, so no other model runs and nobody has to approve it.
- Edits are accepted. Follow-ups show what an edit broke or left open.
- Contradictions and questions go to the user. Do not pick silently. When nobody can
  answer while you work, take the smallest option, record the question with `sync`, and
  repeat it in your final message.
- `sync`, `done`, and graph edits write small files under `.jazyk/`. Commit them with the
  change.
```

Examples of the tool calls follow, then a line per document set with who owns its documents.
The [template](../docs/compiler/goals/prompts/conversation/agent-main.md.mustache) holds the
full text.

### The change boundary

- In git: the uncommitted edits plus the commits since the merge base with the default
  branch. On the default branch itself: the uncommitted edits plus the commits that are
  not pushed. `--base REF` names another base, e.g. in CI.
- Text a person committed before anybody wrote its code belongs to the change too, until a
  commit touches code ([waiting text](../docs/compiler/trace.md#waiting-text)). So the next
  agent sees it as work. It is counted apart, and `--strict` leaves it out.
- Without git: the edits since the last `sync`, recorded under `local/`.
- Every reply names the root it serves and its base, so a serving bound to another
  checkout is visible.

## Who writes the docs

One optional setting per document set, with path overrides. The default is `agent`:

```toml
[[sets]]
id = "app"
docs = ["*.md"]
authority = "agent"

[[sets.authority_paths]]
paths = ["roadmap.md", "safety.md"]
authority = "human"
```

- `agent`: the agent edits documents directly. No review queue opens for its text.
- `human`: `write_document` stores a suggestion instead, as a diagnostic with an accept
  option ([answers](../docs/compiler/model/diagnostic.md#answers)). The agent may
  implement against its own pending suggestion, and its links point at the suggested
  text. Accepting lands the text and the links become current. Rejecting opens
  `rejected-intent` on the linked code.
- An agent that neither writes nor suggests records its choice as an
  [invented choice](../docs/consumers/gen.md#invented-choices).
- An agent that edits a human-owned file with its own tools is not blocked. It names
  the sections in `sync` as `authored`, and they open `review-intent` for a person.
  When it does not, `sync` asks. The engine cannot tell its text from a person's.

## Background compilation

- The scheduler, batches, sessions, and batch gates stay, for sessions Jazyk runs.
- Readiness narrows from the set to what a goal reads. A pair, a review, or a retrace
  waits for open `place-anchors` and `reconcile-section` goals on its own documents.
  Tier order remains the order batches start in.
- Within a tier the newest cause goes first, so a project with a backlog keeps up with
  current work before old debt. `--sessions` bounds a run as today.
- `converged` means extraction reflects the documents and nothing failed. Judgment and
  restructuring goals are counted as `backlog`. The build still works on them. A changed
  section is unread until somebody compiled it, and holds the verdict.
- Compiling needs [no approval](../docs/compiler/control-plane.md#compiling-needs-no-approval).
  The mode `compile` says whether it starts by itself, and a compile release asks an attached
  agent to do it.
- `derive-criteria` joins `bind` and `generate` in the generation release stage. The
  default workflow mode is already `manual`, so none of them run until
  `jazyk release generate`, `jazyk gen`, or an equivalent request.
- A requirement covered by a current link needs no `bind`.
- Ratification is a queue grouped by document, with accept and retract for a whole
  document. Nothing waits for it.
- `jazyk status` prints meters: extraction, trace, backlog, and findings by severity.
- `jazyk follow-ups --strict [--base REF]` serves CI. It runs no session and fails on an
  error or a warning the change opened. `jazyk check` keeps running a compile.
- The background compiler can run in its own worktree on the default branch and land
  graph-only commits. Agents keep working meanwhile.

## Mapping from the current implementation

### Concepts

| Current | New |
|---|---|
| Goal board, tiers | Unchanged, as the background compiler's schedule |
| Readiness across the set | Readiness over what the goal reads |
| `mandatory` | Order and display. Only extraction and failures hold `converged`. |
| `begin_goals` and `done` | Unchanged, the batch protocol. `stage` and `done` also take several writes, or a whole section, in one call. A conversation lists both without a skill. |
| Semantic gate refusals | Unchanged in batches. Applied with follow-ups in conversations. |
| Bubbling preview | Unchanged on staged writes. `followUps` on committed ones. |
| `retrace` | Unchanged. It also covers requirements naming a dead entity. |
| Ledger requirement rows | Unchanged. They read as links anchored to requirements. |
| `begin_binding`, `begin_generation` | Unchanged, on request. No longer the only way to link. |
| Releases in `control.yaml` | The generate stage waits for one as before. A compile release only asks for the work. |
| `recent_edits`, `await_changes` | Unchanged |
| Workflow skills | Stay for specialized work. The loop needs none of them. |

### Modules

Paths are under `bootstrap/src/`.

| Module | Change | Phase |
|---|---|---|
| `tools/session.rs`, `tools/entities.rs`, `tools/requirements.rs`, `tools/args.rs`, `tools/anchors_coverage.rs`, `tools/views.rs` | An edit policy on the session. Conversations use the open policy, batches the gated one. | 1 |
| `store/apply.rs`, `store.rs` (`Commit`) | The commit carries the same policy, so stage and commit agree. | 1 |
| `store/minting.rs`, `store/gc.rs`, `store/files.rs` | Revival and the sweep of tombstones | 1 |
| `goals/retrace.rs` | Covers requirements naming a dead entity | 1 |
| New `followups.rs` | Kinds, severities, integrity findings, the before-and-after comparison, dismissals | 1 |
| `mcp/chat.rs`, `mcp/dispatch.rs`, `mcp/router.rs` | `followUps` beside `effects`, the new tools | 1, 2 |
| New `store/tombstones.rs`, `store/undo.rs` | Deleted nodes, and copies for `revert` | 1 |
| New `trace/` | Links, anchors, status, the change, `trace`, `sync`, candidates | 2 |
| `tools/catalog.rs`, `mcp/catalog.rs`, `agent_workflows.rs` | The loop tools are always listed | 2 |
| `agents_md.rs`, `agent-main.md.mustache` | The project block states the loop | 2 |
| New `trace/components.rs` | Mappings, stated paths, architecture follow-ups, dependency rules | 3 |
| `card.rs`, `render.rs` | A component's mapped code on its card and in component views | 3 |
| `goals/*.rs` (`ready`), `board/readiness.rs`, `board/derivation.rs` | Scoped readiness, the backlog count, `converged` | 4 |
| `board/batching.rs` | Newest cause first within a tier | 4 |
| New `cli/trace.rs`, `cli/inspect.rs` | The CLI twins, `--strict`, meters | 2, 4 |
| `answer.rs`, `cli/control.rs` | Ratification by document | 4 |
| `document_sets.rs`, `project.rs` | `authority` and `authority_paths` | 5 |
| `verify/status.rs`, `bind.rs` | A linked requirement counts as bound | 6 |
| `lsp/` | Follow-ups on documents and code, navigation through links and components | 6 |
| `webapi.rs` | Follow-ups, trace, sync, and dismiss for editors | 6 |

### Data

- `gen/links/<id>.yaml`: one link per file. Its id is a hash of the intent anchor, so two
  branches linking different sections never touch one file. The merge driver unions the
  files and tests of a link both sides changed.
- `gen/components/<id>.yaml`: one mapping per component.
- `graph/tombstones/<id>.yaml` and `graph/decisions/dismissed/<id>.yaml` as above.
- `local/undo/`: the copies `revert` reads. Bounded, never committed.
- `local/sync.yaml`: the last synced hashes, for a project without git.

## Phases

1. Follow-ups and free edits: the edit policy, tombstones and revival, `followUps` in
   replies, `follow_ups`, `dismiss`, `revert`, and `retrace` over requirements.
2. Trace: links and status, the change boundary, `trace` and `sync` with CLI twins,
   candidates from git history, and the loop in the project block.
3. Architecture: component mappings, stated paths, architecture follow-ups, component
   context in `trace`, and mapped code on component cards and views.
4. Background decoupling: scoped readiness, newest first, `converged` and backlog,
   criteria with the generation release, ratification by document, meters, `--strict`.
5. Authority: the setting, suggestions, `review-intent`, and `rejected-intent`.
6. Reach: requirements passed to `sync`, ledger rows as links, links that satisfy
   `bind`, the LSP, the web API, workflow skills, and a benchmark case.
7. Live test: agents implement features in sample projects with the release binary, and
   the friction they report is fixed.

## Validation

- Fixtures: a deletion with dependents and its repair, a document edit whose linked code
  stays untouched, a new folder without a mapping, a suggestion accepted and rejected, a
  dismissed follow-up that returns when its input changes.
- Compatibility: open a compiled version 7 store with the new binary and compare every
  committed file byte for byte. Run the previous release on a store the new binary
  wrote.
- Scale: `follow_ups`, `trace`, and `sync` on a copy of a graph with thousands of
  requirements.
- Live: an agent that writes docs and code, an agent under human-owned docs, and an agent
  that deletes something others depend on.

## Risks

- Advisory judgment can leave contradictions open longer. Newest-first order and the
  backlog count limit this.
- Accepting imperfect quotes as derived facts can grow ratification work. The
  `unquoted-fact` follow-up names each one.
- Section links are coarse. Large sections make `intent-changed` noisy. Quote anchors and
  the existing `section-too-large` check help.
- Agents may still skip `sync`. Follow-ups derive from disk and git regardless, so a
  later `sync` catches up over a larger diff in one call.
- Agent-reported test evidence is weaker than a Jazyk run. Its source is recorded.
- The plan rewrites invariants in `AGENTS.md`: tier order before ledger work,
  convergence, mandatory judgment, and refusing gates.
- It overlaps the agent prompt revamp on the `prompt-revamp` branch. The generated
  project block needs a merge by hand.
- Published schemas live under `site/`. Pushing them to `master` publishes jazyk.org. The
  owner asked for the merge and the release on 2026-12-27.

## Results

Checked on the branch on 2026-12-23:

- Repository validation passes: library and command tests, formatting, Clippy with
  warnings denied, the WASM check, and the release build.
- Compatibility: on a clone of a compiled project with about 31,000 files under `.jazyk/`,
  every reading command of the new binary leaves every committed file as it was. A link, a
  dismissal, and a deletion write only the files the pages name. Release 0.2.3 opens the
  store afterwards, works on it, and leaves the new folders alone.
- Scale: on the same clone (3,600 requirements) `trace` answers in 1.2 s, `follow-ups` in
  1.5 s, and `sync --dry-run` in 1.7 s. `jazyk status` takes 4.1 s, where release 0.2.3 takes
  10.8 s.
- A project whose compiling had stopped, measured on a copy with 8,344 files, 295 prompts,
  and 1,229 sections, of which 4% are extracted. Its graph held 72 placement questions over
  twelve documents, in front of every other goal. Release 0.2.3 takes 61 s for `jazyk status`
  and 84 s to open the first of twelve batches that only ask for placements. Now `status`
  takes 3.3 to 4.4 s, also beside 100,000 more files of build output, and after 7 s a batch is
  open that reads changed sections. No question is left: six facts moved to the one section
  that says their sentence, sixty stay with their section, whose own goal reads it again, and
  six belong to sections that are gone.
- The same project worked on in parts. A question left with `sync` writes one file. The graph
  step for one changed section opens with about 9,200 characters, commits in 5 s, and writes 8
  files, and one page with one changed section writes 15 or 16, where the first attempt wrote
  1,139. Agents needed 189 s, 124 s, and 76 s for the first in rounds 20 to 22, and 236 s,
  213 s, and 146 s for the second. A page of nine sections that nobody had read took 208 s in
  round 23. Three refused entities in its first batch made the agent send 22,500 characters
  again, twice. In a replay with the rules of today one is refused, and its repair of 527
  characters commits all 77 writes.
- A compile by an agent over MCP: 12 sections from nothing took 153 s and about 100 calls in
  round 4, and 92 to 113 s and at most 20 tool uses since. Bringing five changed sections up
  to date took 139 s and 25 tool uses in round 7, and 67 s and 15 in round 8.
- A new module with its design section, code, tests, links, and graph took 77 s, 196 s, 92 s,
  and 85 s in rounds 16 to 19. Six requests in a row in one project took 167 s, 19 s, 42 s,
  33 s, 29 s, and 66 s in round 19. The first five changed documents and code and left the
  graph alone, and the last one brought it up to date over their five commits. A compile that
  waits is cheap to catch up with, which is what the plan set out to show.
- Removing a feature from the documents, code, tests, and graph of a compiled project took
  110 s in round 9, 404 s in round 10, and 97 s in round 11. The graph part of round 11 was
  three batches. A replay with the rules of today needs one and ends with the same graph.
- Text that only moved asks for less in every round. On the edits of this repository, with 91
  changed documents, alignment asked for thirteen placements before and asks for none now. A
  page split took 115 s in round 12 and 83 s in round 13.
- The reply that opens a batch after a small edit, with the extraction method it asked for,
  was about 56,000 characters in round 14. The rule that moved to another plan in that round
  opens with 8,300 now, a new module with 11,400, and a feature over two documents with
  14,800. The prompts of a build differ from round 16 by one clause.
- Each release binary of these rounds was compared with the one before it on 34 to 42 sample
  projects. Every difference in what `status`, `trace`, and `follow-ups` print was intended.

Checked again on 2026-12-27, with the release step of compiling gone:

- Repository validation passes: 1,918 library tests, the command tests, formatting, Clippy with
  warnings denied, the WASM check, and the release build.
- An agent compiles its own change within the request that made it. A feature with its document,
  code, tests, links, and graph took 102 s, 34 s, and 59 s in rounds 26 to 28 in the small project.
  In the large one it took 421 s, 301 s, and 200 s in rounds 25 to 27.
- A whole set that nobody had compiled, 25 sections in eleven documents, took 167 s, 329 s, 146 s,
  and 261 s in rounds 25 to 28. From round 26 on the task was to name its contradictions too.
- Over ACP the person is asked for shell commands and for a decision that is recorded in their
  name, and for nothing else.
- `trace` on the large project answers in 2.4 s, where it took 5.2 s in round 25.
- `jazyk compile` on `f1`, with its sessions on an ACP agent and the machine under heavy load:
  converged after 482 s and nine sessions, one of them a repeated diagram review. The next build
  found nothing to do. One changed sentence took 260 s and five sessions. `f2` was compiled by
  agents over MCP only.

### Live rounds

Agents worked on a real request in a sample project and wrote a field report afterwards. From
round 2 on, `AGENTS.md` was the only text that told them about the loop.

| Round | Agents | What it showed | What changed |
|---|---|---|---|
| 1 | Four: a shop, a kiosk, a planner, and a copy of this repository | All four finished and linked their work. One asked which of two contradicting sentences holds. One removed a feature from documents, code, tests, and graph. They had to guess what some replies meant. | Replies that say what changed and give the next command |
| 2 | Five, two of them in one checkout | All linked their work unasked. Four of the five called confirming a reflex. Open questions had no place. | `code-changed` as a note that asks for no record, a narrower `confirm: change`, `--ask`, and test names in `--link` |
| 3 | Two: a document a person owns, and a large project with ledger rows | A ready command would have confirmed a sentence the code did not follow. An answered question reached nobody. | Ready confirms only where text and code changed, suggested links that quote the new passage, answers that wait for the next agent, and dead links read from disk |
| 4 | Two: work beside a suggestion nobody had answered, and a compile over MCP | Code ahead of its document had no link. A compile of 12 sections took about 100 calls and went on after it converged. | Links by suggestion id, `stage`, contracts and receipts once, and an end at convergence |
| 5 | Three: a compile over MCP, a feature whose rule belongs in a person's document, and a fresh agent after that person had answered and written more | The compile took 92 s and stopped at convergence. The two features needed 6 and 10 tool uses. A document edit that was committed first showed only in git, and naming one test narrowed a link without a word. | Text that waits for code belongs to the change, a link says what it keeps, the state `backlog`, `done` with the last writes, and lighter compile replies |
| 6 | Two: "implement what I wrote" after a person had committed a new section, and a compile over MCP | `trace` showed exactly the work, and the agent finished it in 47 s and 9 tool uses. The compile still sent one entry per fact. | An entry per section, one shared note for edited files, `newFiles`, and counts instead of long id lists |
| 7 | Three: a feature in a compiled project whose request did not name Jazyk, a compile, and the small compile after that feature | The feature took 44 s and 6 tool uses. The small compile of 5 sections took 139 s and 25 tool uses, longer than the whole project (113 s and 20). Five of its nine `done` calls were refused. | An edit in place opens no placement goal, the gate compares sentences, claims come after all writes, and the board names only what the verdict waits for |
| 8 | One: the small compile of round 7 again, from the same commit | 67 s and 15 tool uses. Three `done` calls committed everything, and none was refused. A skill the agent had loaded came again with the next batch, and a hint showed the wrong sentence for a lost quote. | Open batches and delivered skills are kept by the server of the document set, also behind `jazyk mcp all`. A longer sentence that took a quote in is what the quote reads as |
| 9 | Two: a feature in a project nobody had compiled, and the removal of a feature from documents, code, tests, and graph | The feature took 50 s and 8 tool uses, the removal 110 s and 26. The second agent reported two defects itself: an empty `edges` list changed nothing and answered `updated`, and a batch refused to delete an entity whose requirements the same call had deleted. | A batch counts its own staged work, an entity that leaves a requirement takes its edges along, and an update that changes nothing is refused |
| 10 | Two: a restructuring that prepares reminders for other channels, and the removal of round 9 again, from the same commit | The restructuring took 66 s and 8 tool uses: a new design section, a component mapped to its folder, a link with its tests, and a question recorded instead of guessed. The removal took 404 s and 35. Its agent deleted the requirements before the build had read the edited sections. Their placements stayed pending, and the batch that held them could not be finished. It reported that itself, took its edits back with `revert`, and went the other way round. | A pending placement goes with its source and returns with a revert, a conversation can decide one, and a quote lent by a deleted requirement leaves with it |
| 11 | One: the removal of round 9 a third time, with the fixes of round 10 | 97 s and 18 tool uses. The agent compiled the edited sections at once. Two of its three batches only asked where deleted sentences belong now, and offered sections nobody had edited. A link whose text was gone said that code still implements it, although the change had edited that code. | A removed sentence is looked for only in text the edit wrote, so the same removal is one batch. A link whose text and code both went offers its `unlink`, a question says when its section is gone, and `done` names what its sweep deleted |
| 12 | One: a page split. Reminders and quiet hours moved from the product page to a page of their own, in tighter words, with the graph brought up to date | 115 s and 20 tool uses. All twelve requirements kept their ids. Alignment asked for twelve placements, and every one went to the section of the same name. What hung on the moved text did not come along: a criterion was deleted and written again under a new id, two quoted attributes disappeared without a word, two questions kept naming the old section, and the trace called the text of the links gone. Every release has part of this: renaming one heading deletes the quoted criteria of its section at the next commit | A section that keeps its title and half of its text is the same section, wherever it stands. Criteria, quoted attributes, questions, and links go along with their text, and the reply names what a sweep removes |
| 13 | One: the page split of round 12 again, from the same commit | 83 s and 15 tool uses. Every id survived with its criterion, attributes, questions, and links, and no call was refused. One placement was still asked for, about a sentence that had moved word for word. The trace showed moved sections as changed ones | A sentence that moved word for word takes its anchors along without a question, and the trace says what only moved |
| 14 | Two: gather the defaults of a page in one section, and move a rule from one plan to the other | 61 s and 17 tool uses, 69 s and 18. Both converged and kept every id. A section that had only lost sentences was read again. A batch without new text brought the whole extraction method. A statement kept the words of its old heading | A section that only lost sentences stays read, a batch with nothing new has a short contract, and a hint names the words that came from the old heading |
| 15 | Two: the same two requests, from the same commits | 46 s and 9 tool uses, 48 s and 12. The one refusal was right. Links on whole sections read as changed although nothing new stood there, and the moved text had no link in its new place | Links on text that only gave sentences away are confirmed with the change, moved text offers the files of the link it left, and `confirm: change` names what it left out |
| 16 | Three at once: the same two requests, and a module and a design section for one feature | 44 s and 8 tool uses, 40 s and 10, 77 s and 18. All converged without a refused call. A concept answered for the module of the same name. A confirmation named the older edits it covered only afterwards. One new sentence still asked for 25,000 characters of method | A component keeps the name it was given, older edits are named before the confirmation, hints name the criteria that came along and the list a new section is missing from, and a batch in a conversation opens lightly |
| 17 | Three at once: the plan swap and the module of round 16 again, and a feature over two documents of a compiled project | 40 s and 10 tool uses, 196 s and 16, 205 s and 20. All right and converged. The graph took 26 s and 24 s of the last two, and the rest was the agent's own work and a shell that hung for 120 s. All three wanted only the parts of the contract that fit their batch. Entities, requirements, and the diff came twice, and counts of the same thing differed | A small batch that says each thing once, one batch for an edit over several documents, counts that mean the same everywhere, and a mention that goes along with its requirement |
| 18 | The same three requests at once, from the same commits | 49 s and 10 tool uses, 92 s and 16, 61 s and 11. Each graph took one batch and one or two calls of `done`, the one over two documents 13 s. One entity name was refused, and the three writes that named it read as three more mistakes. A mapping sent with `--input` had the wrong field, and no example showed the right one | A contract in parts, writes that wait for a refused entity, a `done` reply that says the state alone, and an example for `--input` |
| 19 | Two at once: the module of round 16 again, and six requests in a row in one project. Only the last one named Jazyk | 85 s and 20 tool uses. The six took 167 s and 10 tool uses, 19 s and 3, 42 s and 4, 33 s and 4, 29 s and 3, and 66 s and 7 for the graph over five commits. Documents, code, tests, and links were in step after each one, and the graph was right at the end. A sentence that was reworded on its way needed a batch of its own. One agent gave a batch up because it did not know whether a document may change while one is open | A batch commits the text it read, a reworded sentence with one home goes along, a changed sentence stands once in a batch, and `sync` no longer repeats what the compiler has left |
| 20 | Two, on copies of the project whose compiling had stopped: a feature and then the graph for that change alone, and one page out of a backlog of 1,197 sections | The feature took 86 s and 8 tool uses, over a document, Go, Kotlin, tests, and the link. Its graph step took 189 s and 18, and ended without reading the section: the release approved all 1,197 sections, the batch held two foreign ones, and `done` refused twice because of them. The page took 236 s and 22, and its commit had 1,139 files for one section | A selection for the release, the board, and the batches, commits that take in only their documents, and a `done` that answers for its own goals |
| 21 | Two, on fresh copies of the same project: the feature and its graph step again, and the one page again | The feature took 75 s and 8 tool uses. Its graph step took 124 s and 11, with one batch, one `done`, and 9 files. Most of that time went into finding out why files had changed that the agent had not edited. The page took 213 s and 20, because the agent did its batch three times. A second source had pulled another page into the commit, and a question left with `sync` had deleted facts of two other pages | A write that only adds to a fact leaves the page of that fact out, a write about no page takes none in, and `done` names what it wrote beside the edits |
| 22 | The same two requests again, from the same commits | The feature took 81 s and 7 tool uses, its graph step 76 s and 7 with 8 files, and the page 146 s and 17 with 16. Each graph step was one batch. The page used a requirement of another page as it should, and the closing messages explained the files from the reply. One `done` was refused, because the agent had copied `id` from the list of goals. Both agents read that a finding about a missing criterion no longer holds, and there was still no criterion | `done` takes a goal by its `id`, such a finding stays while it is true, a long changed sentence stands once and in full, and the opening marks the criteria that a new statement concerns |
| 23 | One, on a copy of the same project: a page of nine sections that nobody had compiled | 208 s and 23 tool uses for 110 requirements, 14 criteria, and 4 entities, in three batches and one commit of 131 files, all about the page. Every quote stands in the page, and a real contradiction was left as a question. Two of the five `done` calls were refused, for one name the gate stops and for two entities filed under the wrong section. The refused entities held back 58 other writes, and the agent sent everything again, twice. Each name that `search` did not find brought the same 25 of 65 names | The batch keeps what waits for a refused entity, a mention goes to the section that holds its sentence, and `search` lists the names of the graph once |
| 24 | Eight, over MCP and ACP, with the release step gone. Each had a feature and compiled its own change: a small project, the same with text a person had committed, one that nobody had compiled, one with a document a person owns, the large project of round 20, two agents at once in one project, and one over ACP with a real model | None met an approval. The small ones took 65 to 104 s in all and 72k to 88k tokens, the large one 249 s, and the two at once 570 s, with a commit of their own each. The ACP session asked the person for none of Jazyk's own calls and took 55 s. The binary before asked for five of them, refused `begin_goals`, and took 114 s. One sentence in a page of the large project cost 30 requirements, because the whole section was unread | A change that asks for its own sentences of an unread section, a small batch of forty sentences, the contract with every opening, `positive` as the default kind of a criterion, and a link of a subsection that speaks for itself |
| 25 | Five, each with a feature and the compile of its own change: a whole set of eleven documents that nobody had compiled, a chapter of a novel with a plot change, the small project, the large one, and one over ACP on text a person had left uncommitted, in the mode that always asks | The set took 167 s and 132k tokens for 25 sections, with 44 requirements, 14 entities, the planted contradiction filed once, and no planted trap taken. It had no edge and no transition, because the short contract only named the fields. The novel took 111 s, the small project 58 s, ACP 56 s without one question to the person. The large project took 421 s, with calls of 4 to 17 s, for 4 requirements instead of 30 | Edges and transitions explained and shown in the short contract, short sections read whole, alignment in half the time, a `trace` that says when nothing is linked, and less advice nobody can use |
| 26 | Three: the small project, the set of round 25 with the task to name its contradictions, and the large project. Beside them three builds of `jazyk compile` whose sessions ran on an ACP agent, and a review of the whole branch by an agent that had not seen it before | The small project took 102 s and 71k tokens. The set took 329 s and 162k tokens for 49 requirements, 31 edges, 6 transitions, and exactly the planted contradiction, with no planted trap taken. The large project took 301 s and 110k tokens, where round 25 needed 421 s and 120k. A build of the small example converged after 482 s and nine sessions on a machine under heavy load. The next one found nothing to do, and one changed sentence took 260 s and five sessions. Agents lost most of their calls to refusals that named one problem at a time, to an entity whose second refusal nobody told them, and to a claim that had been dropped with it. The review found eight defects. The gravest: over ACP an agent could record a person's decision without asking, and a build started by hand compiled text that was saved after its start | A refusal names every problem and keeps the claims that hold. The text somebody asked for comes first, and a build ends with it. A chat asks the person before a decision is recorded. The change brings its diagrams, and fenced lines are no sentences |
| 27 | Four: the small project, the set of round 25 with the same task, the large project, and one over ACP that also had to record a decision the person wanted in no document. A second reader reviewed the changes since round 26 | 34 s and 70k tokens, 146 s and 139k, 200 s and 110k, where round 26 needed 102 s, 329 s, and 301 s. The small project had no refused call. The set had 48 requirements, 19 with edges, 4 transitions, the planted contradiction, and a part of the glossary trap. Over ACP the person was asked only for shell commands and for their decision, which took the agent three attempts. The reader found nine defects in sequences that no test had, e.g. a workflow that failed when a document was saved while it compiled | A decision goes into a new fact with one call, an entity finds its own quote, replies repeat less, and the nine defects are fixed, each with a test |
| 28 | Three: the small project with a feature and a decision in one request, the same over ACP, and the set of round 25 with the same task | 59 s and 81k tokens, 65 s, and 261 s and 166k tokens. The decision took one call both times, and over ACP the person was asked for it once. The set had 51 requirements, the planted contradiction, and eight questions. Its 25 sections were read after about 100 s. The rest went into the pairs and entities that the agent judged to find contradictions, in two open batches. One of them asked three times for 38 verdicts on findings that the agent had filed itself in the other one, and a right `consistent` was refused | A review owes no verdict for what came after it opened, and a finding on three statements leaves a pair of them a `consistent` verdict |

Round 4 also explained a compilation that stops without a word. When changed sections
waited for a release, `goals` and `jazyk status` reported `converged` and `clean`, so an
agent had nothing left to do. Release 0.2.3 does the same. A project left in that state
repairs itself: the new binary reports the unread sections, and the next build reads them.

Round 19 led to a second way to a false `converged`. Since 12 November a commit read the
documents from disk again. A sentence written into a section while a batch was reading it got
the mark of that batch: no goal, no follow-up, and nothing of it in the graph. Release 0.2.3
does this too. It concerns every project whose documents change while a build runs. Where it
happened before, the graph cannot tell, because the mark looks like any other. A build reads
the whole section again after its next edit.

## Decision log

Settled 2026-12-21, after the owner asked whether the plan removes functionality and
whether compiled projects stay compatible, and asked to work it through. The owner can
reverse any of them.

1. Section links with optional quotes are the default anchor.
2. Judgment and restructuring are advisory. `--strict` serves CI.
3. Criteria derive with the generation release, not for every requirement.
4. The binding and generation lifecycles stay, on request. An earlier draft retired
   binding. A model pass that links existing code is still the way to backfill a
   project, so it stays and `sync` stands beside it.
5. A quote that does not locate becomes a derived fact with a follow-up in a
   conversation, and stays a refusal in a batch.
6. Authority is set per document set with path overrides. The default is `agent`.
7. Links and mappings live under `gen/`, in new folders beside the ledger.
8. The store version stays 7. An earlier draft moved to version 8, which would lock every
   older binary and pinned editor engine out of an upgraded project. New data goes into
   folders version 7 ignores.
9. Batch sessions keep their gates.
10. The tools are `trace`, `sync`, `follow_ups`, `dismiss`, and `revert`.
11. A tombstoned id revives when its natural key returns, and the reply says so.
12. Goal kinds keep their names. An earlier draft renamed three, which would have
    orphaned parked goals and journal entries.
13. Agent-owned documents open no review queue. An earlier draft listed every section an
    agent wrote, which repeats the ratification debt.
14. `--strict` looks at follow-ups only. It does not require extraction, so a project
    that compiles rarely can still use it.

Settled 2026-12-22, from the [live rounds](#live-rounds):

15. `code-changed` asks for no record, and `confirm: change` covers only links whose text
    and code the change both edited. Asked for more, agents confirmed by reflex.
16. A link settles the requirements it covers. A reworded sentence belongs to the link that
    quotes it.
17. Follow-ups of ledger rows are grouped: one per section for changed text, one per
    missing file for gone code.
18. A question left with `sync` outlives the final message and stops nobody. Its answer
    waits for the next agent and starts no session.
19. A topic search matches words. Finding a contradiction stays the compiler's work, and
    the project block says so.
20. A path a design sentence names is a candidate mapping only where the sentence is about
    that path.
21. A dead link between documents is read from disk. A finding about a text closes with
    the text.
22. A ready confirm call appears only when text and code both changed. A suggested link
    quotes the passage the change added.
23. Work that waits for an approval is never reported as converged or clean.
24. The counts of the board are the ones of the verdict. An unread section is open work.
25. A compile an agent runs ends at convergence with the checks and the verdict of a build.
    The backlog reads as backlog and opens on request.
26. A serving sends each contract and skill once, and the receipt of a batch once.
27. `stage` sends several writes of a batch in one call. It is a call with entries, not a
    transaction: a refused entry leaves the others staged.
28. `criterion-missing` is filed only while a binding waits for a criterion. Criteria come
    with the generation release, so a compile used to store one finding per requirement.
29. A question somebody asked can carry a contradiction. The same conflict is not filed
    twice.
30. The id of a suggestion is an intent. Code linked to it stays linked when the text
    lands, and a link of the section around it is not confirmed for it.
31. `follow-ups` lists the answers a person gave, wherever they are. A count in a footer was
    overlooked.
32. Commits that touch documents alone belong to the change until a commit touches code. They
    count apart, and `--strict` ignores them.
33. A link is never narrowed in silence. `sync` adds to it and says what it keeps, and only
    `unlink` takes something away.
34. Outside the change, text and code that both changed since the last confirmation are a
    warning. Nobody knows whether the two agree.
35. `backlog` is a state of its own. `dirty` means text that nobody has read.
36. `done` takes the last writes of a batch, and one entry can hold what a section states.
37. Notes about edited files share one entry. They ask for nothing, so they take one line.
38. The meters count by severity, whichever change opened an item.
39. An edit within a section places no anchor. The section's own goal records the sentence
    again. An anchor is placed only where another section is a better home.
40. The gate for added text compares sentences. Lines change when a paragraph is wrapped.
41. A claim answers for its own section, after every write of its call.
42. `goals` names only what the verdict waits for, and counts the rest by kind.
43. A confirmation says when it covers edits from before the change.
44. A document is read only when the recorded sections match the document. A local hash alone
    let a graph read as converged after git had taken its records back.
45. The server of a document set keeps what a session holds: its open batches and the skills it
    was sent. A server of the whole project holds none of its own.
46. `begin_goals` that names no batch opens no second copy of the goals the session has open. It
    names the open batches instead.
47. A gate counts what the batch staged before the call. A refusal that names a requirement the
    same call deleted tells an agent nothing.
48. An entity that leaves a requirement takes its edges along, in a batch as in a conversation.
    When `abstract-entity` swaps an entity for a part of it, the edges follow to the part.
49. Empty means absent, except where a call says nothing else. `edges: []` takes the edges off,
    unless other fields are empty too. The reply says when an empty list was ignored.
50. An update that names nothing to change is refused. Otherwise it answers `updated`, raises
    the generation, and opens a goal in the background.
51. A pending placement is about one source of one node, and it goes where that source goes.
    Both placement tools work in a conversation too. Otherwise a free edit leaves a goal that
    nobody can finish.
52. A quote an entity had only through a requirement leaves with that requirement, once its
    document no longer holds the sentence. When nothing else holds the entity, the quote stays
    and the sweep decides about both.
53. A sentence can only have moved into text an edit wrote. Everywhere else only the sentence
    itself counts as its new home. On the documents of this repository, with 88 files edited,
    every fact that had moved kept its true home as the first candidate.
54. A question goes along with its text. One whose text is gone stays open and says so. Only
    whoever took the text away knows whether the question went with it.
55. A section that keeps its title and at least half of its text is the same section,
    wherever it stands. Its anchors move without a question, and its own goal records the
    sentences that changed. A section that also changed its title stays a proposal.
56. What quotes the sentence of a requirement goes where the requirement goes. In the graph of
    this repository 3,696 of 3,713 criteria do, so one placement decides about both.
57. A link follows reworded text by what git says the text was. It reads `intent-changed` at
    the new place, so somebody looks before it counts. Without git only unchanged text is
    found again.
58. A sentence that moved word for word takes its anchors along, and nobody is asked. Its
    goal still asks what the sentence means among its new neighbors. The cases in which it
    can be another sentence stay a [proposal](../docs/compiler/alignment.md#what-applies-and-what-is-proposed).
59. A section counts as moved only when it is new and has the whole text of one that is gone.
    Sections that traded headings, and copies, are changes.
60. `remove_transition` takes a transition off a requirement. An empty transition could not be
    told from an absent one.
61. Two quotes of one section that differ only in whitespace are the same quote.
62. `retract_entity_mention` names the quote it takes away.
63. While changed sections are unread, nothing starts on the backlog unasked. It would
    judge a graph that the new text has not reached.
64. A section that only lost sentences to other sections stays read.
65. A changed section with nothing new asks for a look and a mark, not for an extraction.
66. Text that waits for code waits as long as something it opened is open. A dismissal answers
    it for good.
67. An edit reply counts the goals the next compile will open, by kind.
68. The contract of a batch is as long as its work needs. Whoever read a longer one is not sent
    the shorter one.
69. A hint names the words a statement took from the heading its sentence left, also when an
    entity stood for that heading.
70. A refused `begin_goals` leaves the board to `goals`.
71. A link on a section whose text only gave sentences away is confirmed with the change. Git
    tells which sentences went where, so without git somebody looks.
72. Moved text that no link covers in its new place is an `info`, with the files of the link it
    left.
73. `confirm: change` names the places it left out. Agents took them for confirmed.
74. A section below a linked one that the change took away belongs to the change.
75. A component is called what the call named. A section reads as the entity of its heading
    once the graph has read the section. Until then such an entity can be a concept of that
    name.
76. The follow-up that asks for a confirmation names the older edits the confirmation covers,
    with the command that shows them. Named afterwards, they came too late.
77. The goal of moved text names the criteria that came along. They restate what the
    requirement said in its old place.
78. The goal of a new section names a list above it that does not hold it. A lead-in such as
    "The package has these modules." stands as before when a module joins.
79. A batch in a conversation opens lightly: a short contract, no block that repeats, and the
    extraction method on offer for up to ten new sentences. A build's worker reads what the
    benchmark measured.
80. A note says what a call did beyond its arguments, so what the same call confirms gets none.
81. A small batch says each thing once. Its contract holds what a few sentences need. Each goal
    is one block: the new sentences, what the edit left behind, the text, and the requirements
    there. All three agents of round 17 asked for this first.
82. One edit is one batch in a conversation, whatever documents it touched. A build keeps one
    document per batch, because the benchmark measures its sessions. Goals that a call names
    open only the batch that holds them.
83. A mention that a requirement quotes too goes along with the requirement. A mention of the
    entity's own is named with the call that renews it.
84. A number means the same in every reply. The optional goals stand apart, and the verdict
    says how many blocked goals wait for a release and how many for a person.
85. A section that only got moved sentences is not read yet. Otherwise the requirements that
    came along turn a concept into the module of the same name.
86. Older edits are named by the subject of their commits. A command alone cost an agent a call
    that showed nothing new.
87. The replies of a conversation leave out the loaded set and the backlog. A worker plans with
    them.
88. After git took `sources/` back, only the sections that differ from their record are unread.
89. A finding of a check leaves the list with its condition, before the next build resolves it.
    The check itself decides, and only the rules with an open finding run.
90. A statement that keeps the words of its old heading is pointed out, unless a sentence that
    moved along says them. All three agents of round 18 read such a line for nothing.
91. The contract of a small batch comes in parts. A batch gets the parts its goals need, and an
    agent reads each part once.
92. Writes that name a refused entity wait under its refusal. One name had looked like four
    separate mistakes, and three of the four answers told the agent to use another entity.
93. The gate for similar names stays, also for a concept and the module of its name. The `note`
    it asks for settles the pair for good, which a silent pass by a name pattern would not.
94. The `done` reply of a conversation says the state and nothing about work that only starts on
    request. A worker still reads the counts.
95. A long quote that is gone is shown from shortly before the place where it differs.
96. A line about a requirement of another section shows that requirement with its edges.
97. An answer of git that comes too late refuses the call. Taken for "no" it had turned a
    project with git into one without. Git has 30 seconds per question about the change.
98. Considered and not done, from the wishes of round 18: `release_work` as a part of
    `begin_goals` (a client can ask a person about it), a `done` call filled in beforehand (it
    would push one requirement per sentence), and a shorter reply when a skill is read (clients
    that do not refresh their list of tools need it).
99. A batch commits the text it read. Its gates and marks are about that text, and what
    somebody wrote meanwhile is the next change of its section. Following the documents
    instead would change the text under an agent that has already read it. `changedSince`
    names the documents.
100. A sentence that was reworded on its way takes its facts along when one section only can
    have it. The question had one possible answer, and the goal of that section asks for the
    new quote anyway.
101. A section goal names a name that the documents gave up. It is a hint and no gate, because
    a thing can keep its name.
102. A changed sentence stands once in a small batch, beside the quote it stands in for.
103. `sync` leaves out what the compiler has left. The line stood under every reply and asked
    for nothing. `follow_ups` and `jazyk status` still count it.
104. Considered and not done, from the wishes of round 19: a hint that the users of a new
    module are not stated (a statement of the module above or a link says it), a note when a
    test changed and its recorded result went with it (the test shows without a result), one
    answer for several links whose text changed (each answer stands for a look at the code),
    and a refusal of a quote that is only part of its sentence (a long sentence can hold two
    facts).
105. Finding the files of a set opens only the folders its patterns can reach. The project
    whose compiling had stopped holds 1.8 million files, most of them build output that its
    settings exclude, and every command looked at each of them.
106. The requirements that link each whole-file input are read once per derivation. That
    project has 295 prompts, and each of them went through all requirements.
107. A section is offered for a placement only when it says a version of the sentence, also
    when the sentence lost its section. One deleted section asked for eighteen placements over
    words such as `its` and `when`.
108. A stored placement question with one possible answer is answered by the next edit. The
    rules that ask less help a new edit only, and that project had its 72 questions already.
109. A placement goal shows its evidence once in a conversation, in the instructions. It stood
    there and in the row of the goal, and an opening with 29 questions had 230,000 characters.
110. A request about one change or some documents is a selection. `release_work`, `goals`, and
    `begin_goals` take `select`, and a release approves only that part. Asked for one small
    change, the agent of round 20 had approved 1,197 sections and got a batch with two foreign
    ones.
111. A commit in a conversation takes in the documents it is about, and those that exchanged a
    section, a fact, or a placement question with them. The batch that leaves nothing to read
    takes in the rest. In round 20 the commit for one section had 1,139 files, nearly all of
    them about other pages. A build still takes everything in, because it reads everything.
112. `begin_goals` in a conversation writes no committed file. It had written 126 before the
    agent had read a sentence.
113. `done` answers for the goals it resolves and the sections it marks. A goal that failed,
    or that a checkpoint leaves open, holds nothing up. This was the first point of the owner's
    report about a stuck goal.
114. The checks and the sweep of such a commit look at what it wrote and at its documents. What
    is wrong elsewhere belongs to the request that reads it.
115. The graph reads of a conversation align the documents in memory. An answer and an edit that
    writes text and graph together take in their own documents, in every frontend.
    `release_work` for generation approves the graph as it stands.
116. A change that leaves nothing to read is taken in by `begin_goals`, before a batch for
    judgment opens. A deleted sentence had brought twelve unrelated questions.
117. A selection includes the placement questions about its own facts, also when they stand on
    the page the sentence left for.
118. A sentence that a quote holds only in part is new text, and its line names the facts with
    such a quote. Without the names the agent wrote a second requirement for the same sentence.
119. The board has a bound in characters and says what it leaves out. The agent of round 20
    asked for all goals and got 9.2 MB.
120. A later decision of a batch about a placement replaces the earlier one. Both had been
    staged, and the second one was lost with `source not found`.
121. A requirement that comes to quote more of its section takes the shorter quote along. Five
    entity files had kept the short one as a mention of their own.
122. Every write outside a build takes in a part of the documents, and one about no document
    takes in none and sweeps nothing. A question that an agent left with `sync` had deleted
    two requirements and three criteria of other pages. Release 0.2.3 sweeps the whole graph
    with every write too.
123. A page stays out when the write only adds to one of its facts, e.g. a second source or a
    criterion, and when a finding names it. The agent of round 21 wrote a near duplicate
    instead, because the second source had pulled the other page into its commit. A broader
    rule, that a changed fact never brings its page in, broke a delete with its criteria and
    was taken back.
124. `done` names under `alsoWrote` what its commit wrote beside the edits of the batch. Both
    agents of round 21 had read the diff of `.jazyk/` to find out. A graph edit needs no such
    list, because `effects` names its nodes already.
125. An entity file that lists a mention its requirements give anyway stays as it is until the
    entity's own mentions change. Files of an earlier version had changed with commits about
    something else.
126. `release_work` refuses an empty `select` and says how many sections it approved. An agent
    had meant to end its selection and approved the whole project.
127. `sync` says nothing about what waits elsewhere for a person, and `follow_ups` does. The
    same 339 questions stood under each reply. A conversation sees one generation number on
    the board, because two that differ explained nothing to it.
128. A small batch does not name a similar requirement of another page. `trace` with `query`
    finds it, the `compile` skill asks for the look, and the review of pairs judges what was
    missed.
129. A `criterion-missing` on file stays while its requirement has no criterion, also when the
    generation release is over. It narrows decision 28. The project whose compiling had
    stopped holds 811 of them. A compile would have settled them all, and its next generation
    release would have filed them again.
130. `done` takes a goal by its `id` too. `begin_goals` names it so, and an agent had copied
    the entry.
131. A small batch shows a long changed sentence in full beside its old quote. The line had
    been cut, so the sentence stood under `New` again and read like a second fact.
132. A derived criterion that the same commit updates stays current, whichever of the two edits
    comes first. A small batch marks such criteria, because an agent had them in front of it
    and still needed two more calls.
133. `openDiagnostics` of a conversation counts by rule, and a finding alone is named with what
    it is about. A severity did not say which one it was.
134. Considered and not done, from the wishes of round 22: a ready call of `done` at the end of
    an opening (the statement is the agent's to write, and the quote now stands in one place),
    and a `done` that waits for stale criteria (an edit applies and says what it left).
135. The batch keeps a write that names a refused entity, and stages it by itself once the
    entity is there. This replaces the list of places from round 18. An agent had 58 writes
    held back by two refused entities and sent all of its 77 again. `done` never leaves a kept
    write out in silence: it answers `edits-waiting`, or counts what `leaveOut` left. Only the
    same statement or name replaces a kept write, because one sentence can carry several
    facts.
136. The mention of an entity is recorded in the section that holds its sentence, and the reply
    says so. A requirement only hears which section that is, because its section decides which
    goal it counts for, and a short quote can stand in another section by chance. Both hold in
    a build too: the refusal said the quote was not verbatim, and it was.
137. `search` with several names lists the names of the graph once, in a conversation only. A
    build keeps one answer for each name, because its tools are what the benchmark measures.
138. Considered and not done, from the wishes of round 23: requirements in the reply of
    `search` (`trace` has them, and the reply points there), an explanation of why the backlog
    of judgments grew (nobody in a conversation waits for it), and larger batches (the agent
    found three sections right, because a refusal stayed local).
139. The published schema describes the batch tools as they are: what they take, down to
    `select` and `leaveOut`, and what they answer. The pages had both arguments and the schema
    had neither. Tests now compare the requests, and real replies, with it.
140. A compile waits for no release. The approval protected nothing: a commit passes the gates,
    changes files that git tracks, and touches no document and no code. In the project this
    plan started from, agents kept the documents up to date and stopped compiling them.
    Decisions 23, 110, and 126 still hold for the generate stage.
141. The mode `compile` says whether a compile starts without anybody asking. A compile release
    asks an attached agent for it. Text nobody asked for is counted everywhere, can be opened at
    any time, and wakes nobody.
142. A changed section is unread until a batch read it, whether somebody asked for it or not. An
    opening that names nothing reads before it judges.
143. Text nobody asked for holds other extraction, and the review of a diagram it draws itself.
    It can wait for months, so the judgment and the generation of what the graph holds do not
    wait with it. Decision 170 lets it hold only other such text.
144. The agent that edited a document compiles its change as the last step. `begin_goals` and
    `done` are core tools, the project block says when to call them, and `sync` names the
    sections as `unread` with the ready call. It is no follow-up: it has no severity, nobody has
    to dismiss it, and `--strict` leaves it out.
145. A selection of `change` takes each touched section alone. One new sentence under the title
    of a document used to select every section under it, and in a project with a backlog that is
    the burden this plan removes.
146. An opening with nothing left to read is an answer and no refusal. An agent asks at the end of
    every piece of work, also when it changed code alone.
147. The project block shows tool calls. Coding agents work over MCP, and the block showed shell
    commands. A test holds every example against the schema of its tool.
148. A chat over ACP allows Jazyk's own records without asking the person: links, graph writes,
    batches, and ledger records. The adapter names the tool and its server beside the call, and a
    title names nothing, because the model writes it. Documents, project files, builds, tests,
    tasks, answers, and settings still ask.
149. Considered and not done: a generate stage without a release. It writes tests and code and
    starts model work for every entity, so a person starts it. `auto` stays the switch of a
    person for both stages.
150. Without git a `sync` ends the change, and the agent compiles after it. So the baseline
    keeps the sentences it moved out before the graph read them, and `change` still selects
    them.
151. Text that a person committed belongs to the change that implements it. Whoever linked it has
    read it, and nobody is better placed to compile it. The link decides, not the author.
152. A selection of `change` that finds nothing says why: no document was touched, the edit is
    committed already, a first look without git, or text of a person that no link covers yet.
    The last one names its sections. An agent that got one sentence for all of them guessed.
153. In a section nobody has read, a change asks for its own sentences only. In a project with a
    backlog one new sentence used to cost the whole page: 30 requirements in the largest trial.
    The section stays unread, so it takes no mark and the backlog keeps it. A build with models
    reads whole sections.
154. A small batch holds forty new sentences, up from ten. An agent wrote 23 requirements from
    its short form without a mistake, and the long form carries a manual for sessions.
155. Every `begin_goals` brings the contract. Two agents of one client share a server, and the
    second one read that it knew a contract it had never seen. Only the batch that `beginNext`
    opens refers to the one before it.
156. A criterion is `positive` unless a call says otherwise. The refusal for the missing word was
    the most common one of a small batch.
157. A link of a section does not answer for a subsection that has a link of its own. New
    features mostly arrive as subsections, and each asked for a `confirm` of the link around it,
    for text that its own link had just confirmed.
158. `code-changed` leaves the reply of `sync`. It asks for nothing, two agents named it as noise,
    and `trace` and `follow_ups` still show it.
159. An open batch takes in what the other tools record. The reply said so in a field nobody could
    act on, so it is gone there.
160. The short contract explains `edges`, `transition`, `attributes`, `stereotype`, and `parent`,
    and both of its examples use them. An agent compiled eleven documents into 44 requirements
    without one edge, so no diagram had an arrow and no order had a state machine.
161. A section with at most five other unread sentences is read whole (`READ_ALONG_SENTENCES`).
    Decision 153 was made for a page with 30. An agent that had implemented a section of three
    sentences was asked for a part of it, and the section stayed in the backlog.
162. `trace` says when no document is linked to a file that the call names, and its refusal of an
    unknown path says that words go into `query`. One agent could not tell a missing link from a
    failed call, and another one passed a topic as a path.
163. Prose needs no test, so a link without code never opens `untested`. A chapter did.
164. A follow-up without an action leaves `do` out. One about size is `before` when the text was
    too large already, also when the compile of the change was the first to measure it.
165. `unreachable-entity` waits until every section of the set is read. In a project that reads
    only its changes, nearly every new entity was unreachable, because the text that ties it to
    the rest had not been read.
166. The folder of all code is no candidate for a component. It would answer for every edit.
167. Alignment looks a quote up in the folded text of all sections at once, and computes words and
    shingles only for a section that holds it. `trace` on the large project takes 2.4 s instead of
    5.2 s, with the same reply.
168. The replies of MCP keep the set in their IDs, also in a project with one set, while the loop
    tools leave it out there. An agent noticed the difference and no call failed over it. Both
    spellings are accepted, and the editor and the hosted service read the long one.
169. A chat over ACP asks the person before a call that records a decision of theirs, i.e. one whose
    arguments hold a `decision`, and before a graph write whose arguments it was not shown. The
    freedom of decision 148 covered that too, so an agent could have written a decree in the name
    of a person who never saw it. A fact with derived provenance stays free.
170. Text that nobody asked for holds only other such text. A request for one page had to wait for
    the alignment, the link levels, and the referring documents of text somebody else had left.
171. What somebody asked for comes first, and no batch holds both. After the last of it `done` says
    that the request is read and how much other text is left, and `beginNext` opens nothing. An
    agent that somebody wakes for one page would otherwise go on with everything that is unread.
172. A build started by hand reads the text of its start. What is saved afterwards is the next
    build's, and the last line of the log counts it. A build can run for an hour beside somebody
    who writes, and it would compile half of a page. The mode `auto` takes it in, because its
    purpose is to follow.
173. The lines of a fenced block are no sentences when a change asks for a part of its section. An
    example of six lines made its section count as somebody else's long text. The mark on a part
    still accounts for them, because it speaks for the section.
174. A PlantUML block that the change drew is selected with the change. The compiler reads the block
    as a section of its own, and nothing named it.
175. `unread.call` names the text that the change implements when git does not hold the links. The
    later call sees a change without them, so the text it promised was not in its selection.
176. A refusal names every problem at once, up to `PROBLEMS_IN_REFUSAL`. The rule of the first one
    stays the rule of the refusal, because agents and tests read it. What the gates find over the
    whole changeset comes once nothing is missing, because they repeat it.
177. The claims of a refused `done` that hold are kept, also when its writes were refused before
    anything looked at them. The next `done` checks them again over what is staged by then. The
    contract had promised that a refusal keeps everything else, and the reply asked for all claims
    again.
178. An entity does not wait for its own name. Its second refusal looked like a write that waits, so
    the reply said nothing of it.
179. A refused entity takes nothing from the claim of its section. The refusal asks for the entity
    alone, and the agent that sent it alone lost its justification.
180. A `repeated-call` says the reason of the refusal it repeats.
181. `begin_goals` with the batch of an open one gives its opening again. An agent that lost the
    reply had to release the batch to read it.
182. `dismiss` takes an ID in both spellings, as every other tool does.
183. Considered and not done: a stored section text without its last blank line. A section that gets
    a neighbor below it changes its stored hash, which shows as one line in a commit and opens no
    goal. Cutting the line would change the hash of nearly every stored section of every project.
184. A person's decision becomes a new fact in one call: `decision` in place of a quote on
    `upsert_requirement`, `upsert_entity`, and `upsert_criterion`, in a conversation only. An agent
    that was told to keep a rule out of the documents wrote a derived fact first and decreed it
    afterwards, after two refusals.
185. A mention without a quote takes the first sentence of its section that names the entity. One
    forgotten quote held back the whole entry of a section. When no sentence names it, the refusal
    stands.
186. A later miss of `search` in a batch says that the names were listed before. Each miss had
    brought up to 65 of them again.
187. A list with several questions says once what to do with one. A finding with a choice puts the
    question to the person, and any other one has no `do`: why somebody filed it is no action.
188. A deleted fact whose sentence stands in a `non-normative` section is no drift. An agent took
    the entity of a glossary term back and was warned about its own correction.
189. Beside an open batch, `sync` names the unread text without a `call` and names the batch to
    finish. It said nothing there, and an agent whose `done` had been refused searched for what the
    graph held.
190. `sync` counts what was open before the change and no longer lists it. The same old size
    warnings came with every reply. `trace` lists them.
191. The examples of the short contract show a new entity with its quote. A glossary that says that
    it sets no rules is `non-normative` and brings no entity.
192. The compile action of a workflow is done when it read the text of its start. Decision 172 left
    later text to the next build, and the workflow then failed over that text. `later` in the
    result lists its goals. The actions after it still refuse, as they did before.
193. A document that gets anchors to place while a build started by hand runs is the next build's
    as a whole. Its unchanged sections waited for a placement that nobody took, and the other
    documents waited for them. Placing anchors in a half-written document would give facts away.
194. A request for a section asks for the placement it waits for, also when the anchors lost their
    place after the request. The request reached nobody otherwise.
195. The later word on a goal holds, whichever call brought it, and withdrawing a write drops the
    kept claims. A goal marked failed stayed failed although a later claim about it held.
196. A refusal says what each goal lacks, also when two goals lack the same. Decision 176 compared
    the rules alone, so the second goal was not named.
197. `done` says that a request is read only when it is. Another open batch that holds a part of it
    comes first, and a section whose goal failed is named.
198. An opening that is asked for again is whole: the contracts and skills that `beginNext` left
    out, and what identifies the work of an exact review.
199. Where git ignores the links, `sync` remembers the ones of the change, and `unread.call` is
    `change` alone. This replaces decision 175. The section it named was read whole with everything
    under it, and a second call of the same change no longer knew the text.
200. A request for a section is compared without the blank lines at its end. A new section right
    below a requested one changed them, and the request was forgotten.
201. A review owes an entry for what its hints listed when the batch opened. The store of that
    moment decides, so a statement that another commit changed asks for none either. A verdict on
    something newer is checked like any other.
202. `consistent` stands beside a finding that names a third statement. The finding does not say
    which of them conflict. The agent would have had to resolve a true finding to give a right
    verdict.
203. A record without its fenced blocks is no change while the sections that hold them match. An
    older version stored no entry for a block, and the comparison of the section trees took each
    one for new text. Three of the six demo projects of the editor would have had to read five
    sections again after an upgrade. Release 0.2.3 has the same fault as soon as another part of
    such a document changes.
204. An id names one batch of a build and its retries. Every board of a build counted its batches
    from one again as long as nothing was committed, so the batch after a failed one took over its
    name. A build that goes on after a section stays unread, which this plan introduced, showed
    it: the editor dropped the mark `Needs attention` of the document within milliseconds.
