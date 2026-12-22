---
name: bind
description: "Record implementation and test evidence for compiled requirements in the ledger."
requiredCapabilities: "binding"
cost: "Your own work, with a claim and records per entity. Starts no model session."
tools:
  - binding_tasks
  - begin_binding
  - record_binding
  - verification_tasks
  - begin_verification
  - run_tests
  - record_verdict
  - release_work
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
# Bind existing implementation

Use for recorded bindings: ledger rows that tie a requirement and its criteria to code
and to tests Jazyk can run.

- To link code you know to the text it implements, `sync` is enough. A linked
  requirement opens no bind goal. `trace` with `suggest: true` proposes files for text
  without a link. Use the steps below when the user asks for bindings, for evidence per
  criterion, or to cover many compiled requirements of existing code.
- Inspect `binding_tasks` for the requested scope. Claim it with `begin_binding`.
- In MCP, set `deferInstructions: true` on `begin_binding` when you can keep
  the bind skill body available. Follow the returned `instructionSkill` reference
  if its digest differs or you no longer have that body.
- Fetch the `execute-task` skill before using saved tasks when you do not
  have that guidance.
- Read the package's requirements, criteria, existing code inventory, and tests.
  Inspect actual implementation and executable evidence with available tools.
- Record observed implementation and test links with `record_binding` using the
  returned hashes and schema. A filename or test name alone proves no coverage.
- Distinguish satisfied, missing, stale, and uncertain behavior. Do not rewrite
  requirements or mark evidence passing merely to make binding succeed.
- For an authorized repair, read `change-code`. For undocumented observed
  behavior, read `reverse-compile`. Those are separate procedures and authority.
- Follow the active package's completion and lease rules. Report the recorded
  bindings and any remaining generation or verification work.
