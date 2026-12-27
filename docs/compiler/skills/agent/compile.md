---
name: compile
description: "Compile more than your own change: a backlog, a whole document set, or judgment goals."
requiredCapabilities: "compile orchestration or goal loop"
cost: "Your own work, batch by batch. A build starts model sessions, so run one only when asked."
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

Compiling brings the semantic graph in line with the documents. It does not generate or deploy
the deliverable. It needs no approval, and no other work waits for it.

Your own change needs no more than `begin_goals` with `select: ["change"]`, and `done`. Read on
for more than that: a backlog, a whole document set, judgment, or a build. A backlog can cost far
more than a change, so work it off when the user asks for it.

There are two routes:

- You read the sections in this conversation, with the goal loop below. No other model runs.
  Take this route for up to a few dozen sections, and whenever the user wants you to do it.
- `compile_document_sets` starts model sessions that read them, as `jazyk compile` does. Take
  it when the user asks for a build, and suggest it for a large document set. Omit `setIds` for
  all dirty sets, or pass the requested IDs. Do not launch it as a side effect of answering or
  editing prose.

If this serving offers neither, identify the available CLI or UI build path. Do not claim
that merely reading this skill enables a build.

## The goal loop

1. `begin_goals` opens the next ready batch, or the assigned one. For a request about one change
   or some documents, name the part with `select`, e.g. `["change"]` or `["docs/orders.md"]`, and
   the later calls stay inside. After a small edit one batch holds all of it. Its reply holds the
   sections, the contract, and what the gate checks. Follow them. It says a contract or a skill
   once, and later batches refer to it. `goals` shows the whole board, for a question about it or
   to pick another batch. This loop does not need it.
2. Look before you create graph facts: `search` finds entities, and `trace` with `query` finds
   requirements. Then write what the sections say, one entry per section: its entities, its
   requirements with their stated criteria, its coverage, and the justification that claims
   its goal. Each write stands alone, so send only a refused one again. What names a refused
   entity is kept and goes in with it. `load`, `expand`, `unload`, and `graph_status` manage
   the context.
3. `done` validates and commits the batch. It takes the entries as `edits`. A larger batch can
   send some earlier with `stage`. A goal that no entry claims gets its evidence or a
   one-line justification under `goals`, or earlier with `mark_goal_done`. Use
   `mark_goal_failed` for a concrete failure. With `beginNext: true` the reply opens the next
   batch.
4. The verdict reads `converged` once the graph reflects the documents, and `done` claims
   nothing more. Judgment and restructuring still open are its backlog. Stop there unless the
   user asked to work the backlog too. A later build takes it. With `select`, `next` says that
   the selected text is read and how many sections wait elsewhere. That ends the request.
5. When you noticed that two documents disagree, leave it as a question with `sync` before
   you stop, and name it in your answer. Nothing else keeps it until somebody works the
   backlog. When the documents answer a question that is still open, `dismiss` it and give
   the sentence that answers it as the reason.

Use `abandon_goals` to release unfinished work when it cannot continue. Human decisions and paid
actions still need their own authority. Never edit the control files.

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
