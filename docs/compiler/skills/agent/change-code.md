---
name: change-code
description: "Remove a feature, move a responsibility, or change generated files."
requiredCapabilities: "source reads and writes"
cost: "Your own edits. No model session."
tools:
  - generation_tasks
  - begin_generation
  - record_medium
  - record_generation
  - binding_tasks
  - begin_binding
  - record_binding
  - verification_tasks
  - begin_verification
  - run_tests
  - record_verdict
  - link_asset
  - inspect_asset_link
  - remove_asset_link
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
# Change code

Use for bug fixes, refactors, and features in an existing deliverable.

- `trace` the files or the topic first. It shows the sections, requirements, and tests
  behind the code, the component that owns it, and what is not linked yet.
- Locate code by content with `search_files` and by path with `list_files` and a glob
  `pattern` before reading files one by one. Continue a search with
  `scanComplete: false` by passing its `next` as `cursor`. Read the surrounding code
  with `read_text_file`, then edit with `old_text`; the edit applies to that read.
- A repair within documented behavior keeps the documents and the test assertions.
  Limit work to the requested files and directly affected tests.
- A change of behavior changes the documents too, in the same piece of work and in the
  order it needs. Write down what the code does for its users, not how a line works.
- A new module, a moved responsibility, or a new dependency is a design change. Think it
  through and record it in the design documents. The `components` of `sync` map the folder
  to the section or entity that describes it.
- To remove a feature, `trace` it before the first edit: the reply lists the sections,
  requirements, files, and tests that go. Delete the text, the code, and the tests with
  your own editor, then `sync`. The follow-ups carry the call that drops each link and
  mapping that is left. Compiling the change drops the requirements of the deleted text.
- Resolve ambiguity before choosing behavior. A contradiction goes to the user.
- Implement real code and tests. Do not remove a failing assertion to manufacture
  evidence. Refactoring must preserve behavior.
- `sync` when a piece of work is done: link the sections that state the behavior to the
  files and tests that carry it, with each test's result. Its reply names what is still
  open. Repair the errors and warnings, `dismiss` one with a reason, or report it.
- Compile the text you wrote or implemented last: `begin_goals` with `select: ["change"]`, then
  `done`.
- When `sync` offers candidates, check each against the text before linking it. A link
  says that the code does what the text says.
- Code that no document explains is either missing its documentation or out of scope.
  Read `reverse-compile` to document existing behavior.
- A reply that names an `owner` tells which entity the generation ledger records the
  file for. Writing needs no claim. Read `generate` only when the user asks for a
  recorded generation, and `verify` to run recorded checks.
- Report source changes, document changes, test results, and open follow-ups.
