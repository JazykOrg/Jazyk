---
name: compile
description: "Compile documentation into the semantic graph and resolve reconciliation goals."
requiredCapabilities: "compile orchestration or goal loop"
cost: "A few sections are your own work, batch by batch. A build starts model sessions. Only when asked."
tools:
  - open_work
  - read_open_work
  - adopt_open_work
  - discard_open_work
  - unstage
  - goals
  - begin_goals
  - stage
  - done
  - abandon_goals
  - mark_goal_done
  - mark_goal_failed
  - settle_pairs
  - load_skill
  - report_spend
  - release_work
  - compile_document_sets
  - await_changes
  - upsert_entity
  - update_entity
  - retract_entity_mention
  - delete_entity
  - merge_entities
  - group_entities
  - dissolve_entity
  - add_requirement_source
  - remove_requirement_source
  - merge_requirements
  - upsert_requirement
  - update_requirement
  - delete_requirement
  - upsert_criterion
  - update_criterion
  - delete_criterion
  - classify_input
  - set_coverage
  - report_diagnostic
  - update_diagnostic
  - resolve_diagnostic
  - place_anchor
  - orphan_anchor
  - upsert_view
  - update_view
  - delete_view
  - edit_graph
  - edit_fact
---
# Compile documentation

Use when the user asks to compile, reconcile, or build the semantic graph. Compilation
resolves the documents into the graph. It does not generate or deploy the deliverable.
Check explicit authority and project cost rules.

There are two routes:

- You read the sections in this conversation, with the goal loop below. No other model runs.
  Take this route for about a dozen changed sections or fewer, and whenever the user wants
  you to do it.
- `compile_document_sets` starts model sessions that read them, as `jazyk compile` does. Take
  it for a large document set or when the user asks for a build. Omit `setIds` for all dirty
  sets, or pass the requested IDs. Do not launch it as a side effect of answering or editing
  prose.

If this serving offers neither, identify the available CLI or UI build path. Do not claim
that merely reading this skill enables a build.

## The goal loop

1. Changed sections nobody has read yet can wait for a release. A request to compile
   authorizes the compile stage: call `release_work` with `stage: compile`, and go on with
   `begin_goals`. A request about one change or some documents authorizes only that part. Name it
   with `select`, e.g. `["change"]` or `["docs/orders.md"]`, and the later calls stay inside.
   Without a request to compile or without the tool, report what waits. Human
   decisions and paid actions still need their own authority. Never edit the control files.
2. `begin_goals` opens the next ready batch, or the assigned one. After a small edit one
   batch holds all of it. Its reply holds the sections, the contract, and what the gate
   checks. Follow them. It says a contract or a skill once, and later batches refer to it.
   `goals` shows the whole board, for a question about it or to pick another batch. This loop
   does not need it.
3. Look before you create graph facts: `search` finds entities, and `trace` with `query` finds
   requirements. Then write what the sections say, one entry per section: its entities, its
   requirements with their stated criteria, its coverage, and the justification that claims
   its goal. Each write stands alone, so send only a refused one again. What names a refused
   entity is kept and goes in with it. `load`, `expand`, `unload`, and `graph_status` manage
   the context.
4. `done` validates and commits the batch. It takes the entries as `edits`. A larger batch can
   send some earlier with `stage`. A goal that no entry claims gets its evidence or a
   one-line justification under `goals`, or earlier with `mark_goal_done`. Use
   `mark_goal_failed` for a concrete failure. With `beginNext: true` the reply opens the next
   batch.
5. The verdict reads `converged` once the graph reflects the documents, and `done` claims
   nothing more. Judgment and restructuring still open are its backlog. Stop there unless the
   user asked to work the backlog too. A later build takes it. With `select`, `next` says that
   the selected text is read and how many sections wait elsewhere. That ends the request.
6. When you noticed that two documents disagree, leave it as a question with `sync` before
   you stop, and name it in your answer. Nothing else keeps it until somebody works the
   backlog. When the documents answer a question that is still open, `dismiss` it and give
   the sentence that answers it as the reason.

Continue only within the requested compile scope. Use `abandon_goals` to release unfinished
work when it cannot continue.

## Limits

- A criterion that a section states is extracted with that section. Deriving further criteria,
  binding, and generation are not part of a compile. They start when the user asks for them. A
  gap between the documents and the code is no reason to start them.
- When document writes are available, use the
  [edit-documentation skill](./edit-documentation.md) for an authorized wording repair to an
  identified quoted requirement before opening a compile batch. Check that other sources
  still support any proposed statement change. Use the normal reconcile path for prose edits
  already on disk.
- While other sections wait, `done` writes only what belongs to the documents of its batch.
  The batch that reads the last one brings in the rest, which can be many files under
  `.jazyk/`. Commit the documents, the code, and their links first, so that everything
  uncommitted there afterwards comes from the compile. Where others work in the same checkout,
  compile in a worktree of your own.
- A graph edit outside a batch, e.g. with `sync`, does not mark a section as read. Its goal
  stays open until a batch reads the section.
- Report the actual verdict, failed and parked goals, diagnostics, and cost evidence. Do not
  claim convergence from a successful tool call.
