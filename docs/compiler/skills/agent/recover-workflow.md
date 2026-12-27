---
name: recover-workflow
description: "Diagnose failed tools, conflicts, interrupted work, or missing prerequisites."
requiredCapabilities: "relevant inspection and repair tools"
cost: "Reading and small repairs."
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
  - load_skill
  - report_spend
  - release_work
  - await_changes
  - task_context
  - update_tasks
  - run_task
  - inspect_run
  - wait_run
  - cancel_run
  - read_run_log
  - search_run_log
  - read_run_changes
  - preview_document_set
  - save_document_set
  - create_document_set
  - update_document_set
  - remove_document_set
---
# Recover a workflow

Use for failed tools, conflicts, interrupted work, and blocked synchronization.

- Inspect the actual error, active batch or run, current files, and returned
  repair. A failed write is not saved work. A stale hash needs a fresh read.
- An applied edit that reports follow-ups did not fail. `follow_ups` names what it
  broke or left open. Repair it, `dismiss` it with a reason, or undo the edit with
  `revert` and the `generation` its reply gave.
- A compile that is blocked, parked, or not converged stops no work on documents and
  code. Go on, `sync`, and report the state of the compile separately.
- Repair the named failure within the authorized scope. A suggested lifecycle
  does not authorize a build with model sessions, generation, task execution, or publication.
- Preserve successful commits, completed evidence, and active ownership. Resume
  an existing recoverable run instead of repeating uncertain external actions.
- If requirements are ambiguous, surface a diagnostic or ask for the concrete
  missing decision. Do not settle a product choice silently in code.
- Before declaring a missing capability, inspect the current tool catalog and
  the actual rejected operation. Check supported equivalent tools and atomic
  transactions. A reference list alone does not prove a capability is missing.
  Feedback describes observed errors and attempted repairs, not an untested
  assumption. If one part is blocked, continue independent authorized work.
- A missing capability, credential, release, or approval is a blocker. Name it
  once and stop dependent actions. Do not try unrelated lifecycles to evade it.
- Use `report_feedback` for wrong or confusing Jazyk instructions, tools, or
  errors. It writes local feedback, transmits nothing, and does not resolve the
  work or replace a diagnostic.
- Report the failure, what actually landed, and the exact remaining prerequisite.
