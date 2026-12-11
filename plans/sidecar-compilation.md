# Plan: sidecar compilation

Status: proposal under review, started 2026-12-11. Nothing here is implemented or
documented under `docs/`. Every phase lands docs first, then code. This file changes
as the review proceeds. Settled points move to the [decision log](#decision-log).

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

- Downstream work waits for upstream completeness.
  [Tier 4](../docs/compiler/reconciler.md#tiers) is ready only when no tier 0 to 2 goal
  is open anywhere in the set. `generate` also waits for its entity's `derive-criteria`.
- The procedure follows Jazyk's units, not the agent's task. The
  [loop after a docs edit](../docs/frontends/mcp.md#generation-and-verification-over-mcp)
  takes about 20 calls across four lifecycles for one sentence. A code repair starts by
  claiming the entity with `begin_generation`
  ([conversational repairs](../docs/compiler/tools.md#conversational-repairs)).
- Gates refuse harmful edits instead of recording their consequences. E.g.
  `delete_entity` is refused while a requirement references the entity
  ([validation gates](../docs/compiler/graph.md#validation-gates)).
- Debt blocks instead of informing. Derived criteria each open a ratification for a
  human; the external app had 394 pending.
- Compiling became an operations job with its own worktree, capped runs, and
  graph-only merges. A feature agent does not run that on the side.

## Principles

1. The change is the unit of work. A change is the uncommitted edits plus the commits
   since the branch left its integration branch.
2. Accept and report. A mutation that can be represented is applied. Its reply lists
   the follow-ups it opened and resolved.
3. Refuse only what cannot be represented: malformed calls, an edit naming no existing
   target, a stale content hash, and the invariants the engine computes with.
4. Follow-ups are derived state. A follow-up exists while its condition holds and
   closes when the state is fixed. No claim, justification, or `done` resolves one.
5. Nothing waits. A link needs no extraction, extraction needs no judgment, code needs
   no criteria. Tier order survives only as scheduling advice for the background
   compiler.
6. Guidance is local and capped: the current change's follow-ups, ranked, at most five
   listed, counts for the rest, one action each.
7. Authority is a project setting, not a workflow. A write the setting does not allow
   becomes a suggestion.
8. Strictness is a profile. CI can require a clean change. Interactive work never does.

## The model

Five layers. Each works without the layers after it.

| Layer | Content | Written by | Model cost |
|---|---|---|---|
| Intent | product and design documents | people, agents, accepted suggestions | none |
| Trace | links from intent anchors to code, tests, and components | the agent that made the change, through `sync` | none |
| Graph | entities, requirements, criteria, views | background compile, inline extraction, conversational edits | sessions |
| Follow-ups | derived findings and stored diagnostics | derived on every read | none to derive |
| Evidence | test results and criterion judgments | the agent or a Jazyk run | per run |

### Intent anchors

- A section, `{doc, section}`. It works before any compilation. Exact moves follow
  [alignment](../docs/compiler/alignment.md).
- A quote in a section, `{doc, section, quote}`. It narrows a link to one obligation and
  stays current while the quote locates.
- A requirement id. Ids are immutable and follow merge redirects.
- An entity id, for component mappings.

A section or quote link resolves to the requirements whose sources overlap it. The
resolution is computed at read time and never stored, so it cannot conflict in a merge.

### Code anchors

- Files, each with its content hash at confirmation. Optional
  [sites](../docs/consumers/gen.md#traceability) narrow a file to a region.
- Path globs, for component mappings.
- Tests: a file and an optional test name, with optional evidence.

### Link status

Status is a pure function of the link, the documents, and the files on disk:

- `current`.
- `intent-changed`: the section hash moved, or the quote stopped locating, since the
  link was confirmed.
- `code-changed`: a linked file's hash moved since confirmation.
- `intent-gone` and `code-gone`.

`sync` confirms links and stores their current hashes. While a change is open,
`code-changed` is not a follow-up of its own: the closing `sync` offers to confirm
every link whose code the change touched.

## Architecture and design documents

Design documents are ordinary documents. They describe components, responsibilities,
dependencies, data shapes, and decisions. The model already holds what they say:

- Components are entities with a stereotype. Containment forms
  [levels](../docs/compiler/concepts/levels.md), e.g. system → service → module.
- Dependencies are requirement edges, and relationships derive from them.
- Views render component, class, and sequence diagrams of them.
- A decision is a requirement like any other. A decision that contradicts a product
  requirement surfaces through background judgment.

The sidecar adds the missing piece: components to code.

### Components map to code

A component mapping links an entity to path globs, e.g. `ent:billing` →
`src/billing/**`. Mappings come from three sources, cheapest first:

1. Stated paths. A design sentence that names a path in a code span is a candidate
   mapping when the path resolves inside Source. E.g. "`billing/` owns the invoice
   ledger described in invoices.md" names `billing/`, which resolves to
   `src/billing/`. No model finds the candidate. A path that resolves to several
   directories lists them all. `sync` or the background compiler confirms one. The
   [`pinned-fact-drift`](../docs/compiler/compilation.md#checks) check already reads
   code spans this way.
2. Recorded mappings. The agent records `{entity, paths}` in `sync`.
3. Inferred mappings. Files linked to a component's requirements suggest its paths.
   They stay suggestions until confirmed.

### Traceability through the architecture

With mappings, every mapped file has a coarse trace without a link of its own:

```
src/billing/ledger.go → ent:billing (mapping) → requirements naming ent:billing
  or an entity it contains → their sections
```

A component reaches the domain entities it contains through the existing containment
tree, so a requirement about `Invoice` traces to the code of the component that holds
`Invoice`. Per-file links refine the trace where one file carries specific obligations. Most code
needs only its component. A project with 40 components needs about 40 mappings, not
thousands of bindings. The architecture is the hub that keeps linking cheap.

### Design and product links

Markdown links between documents are already parsed for link levels and the
`broken-link` check ([references](../docs/compiler/parsing.md#references)). A design
section that links to a product document is a refinement link for free. `sync` records
an explicit intent-to-intent link where the prose has none.

### Design thinking in the loop

- `trace` returns the component context for the files or topic: the components, their
  stated responsibilities and dependency rules, their neighbors, mapped code, and open
  findings. The agent designs from the existing architecture.
- Structural changes draw guidance, never a gate. A new package no component maps, a
  new dependency between components, or a new persisted shape asks the agent to record
  the design: an edit to an agent-owned design document, or a suggestion to a
  human-owned one.
- A common mixture: people own the product documents and the agent owns the design
  documents. The person states what; the agent records how.

### Architecture follow-ups

| Kind | Condition | Detected by |
|---|---|---|
| `unmapped-code` | a source path the change touched that no component maps | trace, no model |
| `unmapped-component` | a component with stated responsibilities and no mapping | trace, no model |
| `stated-path-missing` | a design sentence names a path absent from Source | check, no model |
| `unallocated-intent` | a product section whose requirements name no mapped component | trace, after extraction |
| `dependency-rule` | code crosses a stated dependency rule | optional project task or background review |

## Free edits with follow-ups

### The mutation reply

A mutating call applies and returns its consequences:

```yaml
applied: true
effects: {graph: [...], files: [...]}
followUps:
  opened:
    - id: g:dangling-reference:req:contacts-12
      severity: error
      note: references ent:contacts-resolver, deleted by this call
      do: point it at another entity, or delete it
    # at most five listed
  resolved: [g:unlinked-change:src/contacts/merge.go]
  counts: {opened: 14, resolved: 1, change: {error: 3, warning: 6}, project: {error: 41}}
```

The reply compares the derived follow-ups before and after the commit, within the
mutation's cone. The [bubbling preview](../docs/compiler/reconciler.md#bubbling)
already computes this for staged mutations. `effects` is the existing
[edit effects](../docs/frontends/acp.md#edit-effects) block.

### Refusal policy

A call is refused only when:

- it is malformed, or an in-place edit names no existing target;
- its content hash is stale, so applying it would overwrite newer work;
- it would break an invariant the engine computes with: unique ids, an acyclic
  containment tree, exactly one provenance per fact.

Authority never refuses. A write to a human-owned document becomes a suggestion.

### Current refusals and their new behavior

| Today | New behavior |
|---|---|
| `delete_entity` refused while referenced | Deletes. A tombstone keeps the id, kind, name, and reason. Children move to its parent. Each referencing requirement and view opens `dangling-reference`. Links to it open `intent-gone`. |
| A quote that does not locate (`quote-not-found`) | Applies as a `derived` fact. Its reasoning keeps the attempted quote. Opens `unquoted-fact`. An empty quote (`bad-quote`) stays a refusal. |
| An entity mention that does not name it (`mention-unnamed`) | Same as a quote that does not locate. |
| A name variant of an existing entity | Creates the entity and opens a lookalike follow-up (today `dedupe-candidates`). |
| A requirement with no entity | Applies and opens `unattached-requirement`. |
| An edge or transition endpoint missing from `entities` | Adds the endpoint to `entities`. |
| A view member that does not exist | Applies and opens `dangling-reference` (today `retrace`). |
| `dissolve_entity` on a stated entity (`stated-entity`) | Dissolves and opens `doc-graph-drift` on the sections that still state it. |
| `non-normative` coverage without a note | Applies and opens an info follow-up. |
| `begin_generation` before a code repair | Not needed. Links are many-to-many and ownership is information, not a lock. |
| `awaiting-release` on the agent's own writes | Does not apply. Releases gate only sessions Jazyk runs. |

Today a deleted entity leaves a redirect with an empty target, and a deleted
requirement leaves nothing. The empty redirect reserves the id, so an entity
re-created under the same name mints a suffixed id. Tombstones change both:

- Every deleted node leaves a committed tombstone with its kind, name, natural key, and
  reason, so a follow-up can name what is missing after a clone or a merge.
- An upsert whose natural key matches a tombstone revives its id. The dangling
  references heal and their follow-ups close without further work. Flip detection
  still reports a key deleted and re-created across builds (`unstable-extraction`).
- Tombstones persist like today's redirects.

Deleting outside a tool call works the same way. A removed document section takes
its quoted facts with it at the next commit, as the
[sweep](../docs/compiler/graph.md#the-sweep) does today. Code linked to those facts
opens `intent-gone`. A deleted source file opens `code-gone` on its links.

Jazyk-run compiler sessions keep their batch gates in the first phases. They protect
automated extraction from weak models. Relaxing them waits for measurement.

### Follow-up lifecycle

- Identity is the existing goal id, `g:<kind>:<target>`, and `cause` comes from the
  journal as today.
- A follow-up closes when its condition stops holding.
- `dismiss({id, reason})` records a decision. Kinds that already have a decision
  record keep it (`pairs/`, `reviews/`, `structure/`, `lookalikes/`). The rest write a
  generic decision keyed by the follow-up's input hash, so a dismissed follow-up returns
  only when its inputs change.
- Severity is `error`, `warning`, or `info`, assigned per kind in the
  [catalog](#follow-up-catalog).
- A follow-up belongs to the change when its cause is a commit or an edit of the change.
  Replies count the change's follow-ups apart from the rest of the project.

### Undo

Accepted edits make undo worth having. `revert({generation})` applies the inverse of one
graph changeset from its journal entry. Documents revert through git. Later phase.

## Follow-up catalog

Follow-up is the agent-facing name for an open goal or an open diagnostic. Goals stay
derived and diagnostics stay stored.

| Group | Kinds | Detection | Resolved by |
|---|---|---|---|
| Trace | `intent-changed`, `intent-gone`, `code-gone`, `unlinked-change`, `unimplemented`, `untested`, `failing` | no model | an edit, `sync`, or `dismiss` |
| Architecture | the [architecture kinds](#architecture-follow-ups) | no model, later a task or review | an edit, `sync`, or `dismiss` |
| Graph integrity | `dangling-reference` (today `retrace` on `node-deleted` and `view-member-gone`), `unquoted-fact`, `unattached-requirement`, `doc-graph-drift` | no model | an edit or the background compiler |
| Extraction | `unextracted-section` (today `reconcile-section`), `alignment-pending` (today `place-anchors`) | no model | the background compiler, or `sync` inline |
| Judgment | `rejudge-pair`, `review-entity`, `conform-instance`, `declare-edges`, `dedupe-candidates`, `curate-view`, `split-view`, `abstract-entity`, `diagram-coverage` | candidates without a model, verdicts with one | the background compiler, budgeted |
| Human | `answer`, `ratify`, `review-intent` | no model | a person |
| Findings | stored diagnostics: contradictions, ambiguity, check results | sessions and checks | an answer, a resolution, or an edit |

Agents see human follow-ups only as counts. A judgment follow-up reaches an agent's
guidance only when it produced a finding in the change's cone, e.g. a contradiction.

`unimplemented` is an info count project-wide. It rises to a warning in the change's
cone, and on human-owned documents when a person asks for implementation.

## The agent loop

### Tools

Four tools are always listed in writable servings, and each has a CLI twin with
`--json` for agents without MCP:

- `trace({paths?, query?, cursor?})`, read. For a document: its sections, requirements
  once extracted, linked code and tests with status, components, and open findings. For
  a source path: the intent it implements through links and mappings. For a query:
  matching sections and requirements. Size-bounded and paged.
- `sync({links?, confirm?, mappings?, suggestions?, requirements?, dryRun?})`, write.
  It computes the change, applies the valid items, returns rejected items with a
  repair, and returns the change's follow-ups. With no arguments it is a dry run.
- `follow_ups({scope?, kinds?, severity?, cursor?})`, read. `scope` is `change` (the
  default), a path, or `project`.
- `dismiss({id, reason})`, write.

Existing tools change behavior:

- The graph write tools apply under the [refusal policy](#refusal-policy) and return
  `followUps`.
- `write_document` writes or suggests according to [authority](#who-writes-the-docs).
  Its reply carries the follow-ups of the edited sections.

### A sync call

```yaml
sync:
  links:
    - intent: docs/calendar.md#/calendar/attendees
      quote: The editor expands each group into its members.
      files: [src/calendar/attendees.go]
      tests:
        - {path: src/calendar/attendees_test.go, name: TestExpandGroups, result: pass}
  mappings:
    - {entity: ent:calendar, paths: ["src/calendar/**"]}
  confirm: change
```

```yaml
change: {base: origin/main, sections: 2, files: 5}
recorded: {links: 1, mappings: 1, confirmed: 3}
rejected: []
followUps:
  change: {error: 0, warning: 2, info: 3}
  top:
    - id: g:intent-changed:docs/calendar.md#/calendar/reminders
      severity: warning
      note: changed in this change; linked src/calendar/reminder.go is untouched
      excerpt: Reminders fire ten minutes before the event starts.
      do: check the code, then confirm the link or fix the code
    - id: g:unlinked-change:app/calendar/AttendeePicker.kt
      severity: warning
      note: changed, linked to nothing, outside every mapped component
      do: link it, map its component, or describe it in the design docs
  more: {change: 3, project: 418}
background: {unextracted: 2, note: the background compiler extracts these}
```

Test evidence records its source. `agent` means the agent ran the test. `jazyk` means
`jazyk test` or `run_tests` ran it. The strict profile can require the latter.

### The loop in the generated project block

The project block states the loop in about ten lines. Proposed wording:

```
Jazyk links this project's documents (intent) to its code.
- Before changing behavior, `trace` the files or topic you touch.
- Change documents and code in the order the work needs. For a structural change,
  think through the design and record it in the design documents.
- After a meaningful step and before you finish, `sync`: link what you implemented to
  the sections it implements, then act on the follow-ups or report them.
- Edits are accepted. Follow-ups show what an edit broke or left open.
- Contradictions and questions go to the user. Do not pick silently.
- Semantic compilation runs separately. Start it only when asked.
```

A line per document set states its authority. The table of fix, doc tweak, and new
behavior that the field reports asked for follows it.

### The change boundary

- In git: the uncommitted edits plus the commits since the merge base with the default
  branch that the
  [project integration context](../docs/frontends/mcp.md#project-integration-context)
  already reports.
- Without git: the edits since the last `sync`, recorded under `local/`.
- The serving answers for the worktree the agent edits. It binds to the client's MCP
  roots when the client sends them, and every reply names the root it serves. A
  serving bound to another checkout says so instead of answering for it.

## Who writes the docs

One setting per document set, with path overrides:

```toml
[[sets]]
id = "app"
docs = ["*.md"]
authority = "agent"

[[sets.authority_paths]]
paths = ["roadmap.md", "safety.md"]
authority = "human"
```

- `agent`: the agent edits documents directly. `sync` records the sections it wrote.
  People see them as `review-intent` until they review them, and that list is the
  handover path when people take over the documents.
- `human`: `write_document` stores a suggestion instead, as a diagnostic with an `edit`
  option ([answers](../docs/compiler/model/diagnostic.md#answers)). The agent may
  implement against its own pending suggestion, and its links point at the suggestion.
  An accepted suggestion lands as a human edit and the links move to the new text. A
  rejected one opens `rejected-intent` on the linked code.
- An agent that neither writes nor suggests records its choice as an
  [invented choice](../docs/consumers/gen.md#invented-choices).
- An agent that edits a human-owned file with its own tools is not blocked. `sync` opens
  `review-intent` on the changed sections.

## Background compilation

- The scheduler, batches, sessions, and batch gates stay, for sessions Jazyk runs.
- Judgment and restructuring kinds become advisory. They never hold the verdict and
  never gate other work.
- Priority goes to the newest cause first, then tier order as advice. A per-run budget
  bounds spend.
- `derive-criteria` runs on request only. Criteria are extracted where documents state
  them, or written by whoever writes a test. `criterion-missing` stays an info check.
  This removes most ratification work.
- Ratification becomes a review queue grouped by document, as planned under LATER in
  the TODO.
- `bind`, `generate`, and `verify` leave the automatic schedule. Trace follow-ups replace
  them. Factory generation keeps them until its own phase.
- The verdict becomes meters: extraction, trace coverage, stale links, judgment
  backlog, and findings by severity. `converged` means extraction reflects the
  documents and nothing failed.
- `jazyk check --strict` serves CI: no error follow-up the change introduced compared
  with its integration branch, current extraction for the changed documents, and
  passing linked tests. `jazyk check` runs a full compile today. `--strict` runs no
  session: stale extraction fails it instead.
- The background compiler runs in its own worktree on the integration branch and lands
  graph-only commits. Agents keep working meanwhile.

## Mapping from the current implementation

### Concepts

| Current | New |
|---|---|
| Goal board, tiers, readiness | Follow-up list. Tiers order only the background scheduler. |
| `mandatory` and `optional` | Severity. Only extraction and failures count toward `converged`. |
| `begin_goals` and `done` | The background compiler's batch protocol, unchanged at first. |
| Semantic gate refusals | Applied edits with follow-ups. |
| Bubbling preview | The `followUps` block of every mutating reply. |
| `retrace` on `node-deleted` and `view-member-gone` | `dangling-reference`, same derivation. |
| Ledger requirement rows | Trace links anchored to requirements. |
| Ledger entity rows (`files`, `factHash`) | Component mappings, plus factory generation state. |
| `begin_binding` and `record_binding` | `sync` links. Retired. |
| `begin_generation` and `record_generation` | `sync` for coding agents. Kept for factory generation, which also writes trace links. |
| Requirement markers in code | Optional input to `sync`. |
| Releases in `control.yaml` | Gate sessions Jazyk runs. Agents' own writes never wait for one. |
| `recent_edits`, `await_changes` | Inputs to the change boundary and `follow_ups`. |
| Skills `change-code`, `generate`, `bind`, `edit-documentation` | The loop in the project block. Specialized skills stay. |
| Skill `compile` | The background compiler's skill. |

### Modules

Paths are under `bootstrap/src/` on `master` as of 2026-11-30. The phase column refers
to [phases](#phases).

| Module | Today | Change | Phase |
|---|---|---|---|
| `tools/entities.rs`, `tools/requirements.rs`, `tools/args.rs`, `tools/anchors_coverage.rs` | Stage-time refusals: `still-referenced`, `still-a-parent`, `stated-entity`, `near-duplicate`, `parentless-twin`, `mention-unnamed`, `no-entities`, `bad-edge`, `quote-not-found` | These apply under the refusal policy and report follow-ups. `parent-cycle`, `bad-merge`, `ambiguous-name`, `provenance-required`, and `bad-quote` stay refusals. | 1 |
| `store/apply.rs` (`apply_inner`) | Commit-time refusals go to `CommitReport.skipped`: a referenced entity or a parent deleted, a quote that does not locate | Matches the stage-time policy, so stage and commit agree. A delete reparents children and writes a tombstone. Cycles, unknown targets, and missing provenance stay skipped. | 1 |
| `store/minting.rs` (`id_taken`, `redirect`), `store/gc.rs` (`gc`) | An entity delete writes an empty redirect that reserves the id. A requirement delete leaves nothing. | Tombstones with kind, name, natural key, and reason for every deleted node. An upsert with a tombstoned key revives the id. | 1 |
| `store/gc.rs` (`propagate_deletions`, `deletion_ripple`), `goals/retrace.rs` | `node-deleted` and `view-member-gone` records open `retrace` | The same records open `dangling-reference`, extended to trace links. | 1 |
| `board/explain.rs` (`staged_opens`), `tools/guard.rs` (`opens`), `tools/entities.rs` (`level_opens`), `tools/session.rs` (`condensed_status`) | Bubbling preview: up to 12 lines naming goals a staged mutation opens | One `followUps` block from a before-and-after derivation within the mutation's cone, on staged and committed replies alike. | 1 |
| `effects.rs`, `mcp/chat.rs` (`commit_graph_edits`, `attach_effects`), `mcp/router.rs` (`write_document`) | Edit effects on replies. Conversational graph edits commit immediately. | `followUps` sits beside `effects`. | 1 |
| `goals/mod.rs` (`REGISTRY`, `tier`), `board/derivation.rs` | 19 goal kinds, each `Compile` or `Gc`, derived per board | Follow-ups derive from the same registry plus the trace and architecture kinds. Each kind gains a severity. | 1 to 3 |
| New `followups/` | | Severity table, change scoping, the before-and-after comparison, `follow_ups`, and `dismiss` decisions. | 1 |
| New `trace/` | | Anchors, link status, the change boundary, `trace`, `sync`, and component mappings. | 2, 3 |
| `gen/ledger.rs` (`ReqRow`, `EntityGen`), `verify/status.rs` (`status_with`) | Requirement rows with `files`, `sites`, `tests`, and `hashes`, and a status order from missing to verified | Rows load as requirement-anchored links. Section links and entity `paths` join them. Link status replaces the stale states. | 2, 3 |
| `gen/task.rs` (`fact_hash`, `gate`), `gen/mark.rs`, `gen/files.rs` (`file_owner`), `tools/ledger.rs` | The `factHash` gate, requirement markers, and one owning entity per file | Factory generation keeps `factHash`. Markers become optional `sync` input. Ownership becomes information. | 2, 6 |
| `bind.rs`, `bind/receipt.rs`, `mcp/ledger.rs` | Binding tasks, cohorts, and receipts | Retired after `sync` covers binding. | 6 |
| `control.rs` (`allows_generation`), `mcp/dispatch.rs`, `mcp/lifecycle.rs`, `mcp/ledger.rs` | Manual mode refuses `begin_generation`, `begin_binding`, binding cohorts, and gated batches with `awaiting-release` | Unchanged for those lifecycles. `sync` and conversational edits never consult releases. | 2 |
| `tools/catalog.rs`, `mcp/catalog.rs` (`enabled_tools`, `skill_gated`), `agent_workflows.rs` (`CORE_TOOLS`) | Tools listed per mode, most behind a skill read | The four loop tools join `CORE_TOOLS` in every writable serving and are never skill-gated. | 2 |
| `mcp/watch.rs`, `edit_watch.rs` (`recent_edits`) | Edit watching for clients | Records the change boundary without git. | 2 |
| `agents_md.rs`, `agent-main.md.mustache` | The generated project block | States the loop. Coordinate with the prompt revamp. | 2 |
| `board/answer.rs` (`answer_compact`), `mcp/lifecycle.rs` (`INLINE_LIMIT`) | Bounded board replies | Reused to bound follow-up lists and `trace` replies. | 2 |
| `board/readiness.rs` (`tier_open`, `verdict`), `goals/rejudge_pair.rs` (`tier3_ready`), `goals/generate.rs`, `goals/bind.rs`, `goals/verify.rs` | Tier 4 waits for tiers 0 to 2 across the set. `generate` and `bind` wait for `derive-criteria`. `converged` needs zero open mandatory goals. | Readiness orders background sessions only. The verdict becomes meters. | 4 |
| `reconcile/build_loop.rs`, `board/batching.rs`, `reconcile/build_loop/concurrent.rs` | Session cap, GC batches first, tier order, four attempts then parking | Newest cause first, a per-run budget, judgment advisory. | 4 |
| `goals/declare_edges.rs` (`gc_ready`), `board/cones.rs` | GC kinds wait while a compile goal is open in their cone | Unchanged. GC stays background work. | none |
| `cli/build.rs` (`run_check`), `reconcile/checks.rs` | `jazyk check` runs a full compile, then reports | `--strict` evaluates the change without a session. | 4 |
| `lsp/annotations.rs`, `lsp/navigation.rs`, `lsp/traceability.rs` | Status words and code navigation from ledger rows and sites | Read links and mappings, and show follow-ups. | 2, 3 |
| `store.rs` (`STORE_VERSION`), `store/files.rs` (`open_for_build`) | Version 7. Version 6 upgrades in place. | Version 8 with the first on-disk change. Version 7 upgrades in place. | 1 |

### Data

- `gen/requirements/<id>.yaml` rows become requirement-anchored trace links. `files`,
  `sites`, `tests`, `hashes`, and `verdict` carry over.
- New `gen/sections/<doc file id>/<section>.yaml` files hold section and quote links,
  one file per section, so parallel branches merge cleanly.
- `gen/entities/<slug>.yaml` gains `paths`. `factHash`, `medium`, and `build` stay for
  factory generation.
- Tombstone files under `graph/redirects/` gain `kind`, `name`, the natural key, and
  `reason`. Requirement and view deletions write them too.
- `control.yaml` keeps modes and releases for model sessions.
- Store version 8. Version 7 loads and rewrites at the next build opening, the way 6
  does today.

### Unchanged

Parsing, alignment, the graph store and journal, extraction and judgment sessions,
diagrams and rendering, checks, docsgen, the task runtime, and the LSP and GUI surfaces.
The LSP and GUI gain follow-up views.

## Phases

Each phase lands docs first, then code and tests, then a release build.

1. Follow-ups and free edits. Mutating replies carry `followUps`. `follow_ups` and
   `dismiss` land. The refusals in the table convert. Tombstones land.
2. Trace. Anchors, link status, the change boundary, `trace` and `sync` with CLI twins,
   bounded replies, and the loop in the project block.
3. Architecture. Component mappings, stated-path candidates, architecture follow-ups,
   component context in `trace`, and mapped code on component views.
4. Background decoupling. Advisory judgment, newest-first priority, budgets, criteria
   on request, the ratification queue, meters, `--strict`, and the ledger kinds out of
   the schedule.
5. Authority. The setting, suggestions, `review-intent`, and `rejected-intent`.
6. Extraction and backfill. Optional inline extraction in `sync`, link resolution by
   quote overlap, link suggestions mined from git history (sections and files that
   change in the same commits), factory `jazyk gen` rebuilt on the loop, and retirement
   of the binding lifecycle.

## Validation

- Per change, from MCP transcripts: Jazyk calls, the share of changes that end with
  `sync`, added tokens, and follow-ups acted on or dismissed.
- On a copy of the external app: links and mappings created, stale links over time, and
  background compile cost per document commit.
- Fixtures: a deletion with dependents, a document edit whose linked code stays
  untouched, a new package without a mapping, and a suggestion accepted and rejected.
- Later, a benchmark case where a correct finish requires acting on a follow-up.

## Risks

- Advisory judgment can leave contradictions open longer. Newest-first priority and
  the strict profile limit this.
- Accepting imperfect quotes as derived facts can grow ratification work. The
  `unquoted-fact` count is visible per change.
- Section links are coarse. Large sections make `intent-changed` noisy. Quote anchors and
  the existing `section-too-large` check help.
- Agents may still skip `sync`. Follow-ups derive from disk and git regardless, so a
  later `sync` catches up over a larger diff in one call.
- Agent-reported test evidence is weaker than a Jazyk run. Its source is recorded.
- The plan rewrites invariants in `AGENTS.md`: tier order before ledger work,
  convergence, mandatory judgment, and refusing gates.
- It overlaps the agent prompt revamp on the `prompt-revamp` branch. Its finer skills
  still fit specialized work, but the feature loop must not need a skill read.

## Open decisions

1. Section links with optional quotes as the default anchor, resolving to requirements
   by quote overlap.
2. Judgment and restructuring advisory by default, with `--strict` for CI.
3. Criteria only where documents state them or a test is written.
4. Retire the binding lifecycle, and keep the generation lifecycle only for factory
   generation.
5. A quote that does not locate: a derived fact with a follow-up, or still a refusal.
6. Authority per set with path overrides, or per section.
7. Evolve the ledger under `gen/`, or start a separate trace store.
8. Store version 8 with a rewrite of version 7, and what happens to version 6.
9. Whether Jazyk-run batch sessions keep their gates once free edits land.
10. Tool names: `trace`, `sync`, `follow_ups`, `dismiss`.
11. Revive a tombstoned id when its natural key returns, or mint a new id and let the
    `dangling-reference` follow-up offer the repoint. Reviving can join a different
    concept that reuses a deleted name to the old id's links.

## Decision log

None yet.
