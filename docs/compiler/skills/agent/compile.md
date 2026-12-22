---
name: compile
description: "Compile documentation into the semantic graph and resolve reconciliation goals."
requiredCapabilities: "compile orchestration or goal loop"
tools:
  - open_work
  - read_open_work
  - adopt_open_work
  - discard_open_work
  - unstage
  - goals
  - begin_goals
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

Use when the user asks to compile, reconcile, or build the semantic graph.

- Compilation resolves docs into the graph. It does not by itself generate or
  deploy the deliverable. Check explicit authority and project cost rules.
- Use `compile_document_sets` when available for an internal compile. Omit
  `setIds` for all dirty sets, or pass the requested IDs. This can start model
  sessions. Do not launch it as a side effect of answering or editing prose.
- When document writes are available, use the
  [edit-documentation skill](./edit-documentation.md) for an authorized wording
  repair to an identified quoted requirement before opening a compile batch.
  Check that other sources still support any proposed statement change. Use the
  normal reconcile path for prose edits already on disk.
- When acting as the compiler worker, or when the serving offers the goal loop,
  call `goals`, then `begin_goals` for the next ready or assigned batch. Follow
  the returned contract, skills, loaded context, and gate.
- Use `load`, `expand`, `unload`, and `graph_status` to manage context. Stage
  findings with the allowed tools. Search before creating graph facts.
- Resolve each goal with `mark_goal_done` and evidence or a one-line
  justification as required. Use `mark_goal_failed` for a concrete failure.
- Call `done` to validate and commit the batch. Follow its result. Continue only
  within the requested compile scope. Use `abandon_goals` to release unfinished
  work when it cannot continue.
- The verdict reads `converged` once the graph reflects the documents. Judgment and
  restructuring still open are its backlog. Stop there unless the user asked to work
  the backlog too. A later build takes it.
- Criteria, binding, and generation are not part of a compile. They start when the
  user asks for them. A gap between the documents and the code is no reason to start
  them.
- An `awaiting release` result is a gate, e.g. for changed sections nobody has read yet.
  A request to compile authorizes the compile stage: call `release_work` with it, then
  `begin_goals`. Without such a request or without the tool, report what waits. Human
  decisions and paid actions still need their own authority. Never edit the control files.
- If this serving cannot run compilation, identify the available CLI or UI build
  path. Do not claim that merely reading this skill enables a build.
- Report the actual verdict, the backlog, failed and parked goals, diagnostics, and
  cost evidence. Do not claim convergence from a successful tool call.
