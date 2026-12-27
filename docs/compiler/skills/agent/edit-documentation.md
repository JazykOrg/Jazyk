---
name: edit-documentation
description: "Change, merge, or delete entities, requirements, criteria, and views in the graph. Details on editing documents."
requiredCapabilities: "document writes"
cost: "Your own edits. No model session."
tools:
  - open_work
  - read_open_work
  - adopt_open_work
  - discard_open_work
  - unstage
  - edit_graph
  - edit_fact
  - revise_requirement
  - add_requirement
  - retract_requirement
  - retract_decree
  - bump_limit
  - answer_diagnostic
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
  - suppress_diagram_coverage
  - unsuppress_diagram_coverage
  - upsert_view
  - update_view
  - delete_view
  - preview_document_set
  - save_document_set
  - create_document_set
  - update_document_set
  - remove_document_set
  - update_project_settings
---
# Edit documentation

Use for prose, requirements, criteria, and intended behavior changes.

- Read current text with `read_document`. For a change to an existing document,
  call `write_document` with `old_text` copied exactly from that read and `text`
  as its replacement. It sends only the changed region, preserves unrelated prose,
  and guards the edit with the hash of your read. Use `replaceAll` to change every
  occurrence. Replace a whole document only for a complete rewrite, with its
  `hash` as `baseHash`. New files omit `baseHash`.
- A document a person owns gets suggestions: `write_document` files them and the file
  stays as it is. Pass `reason`. The person answers, in the editor, with `jazyk answer`,
  or in the chat through `answer_diagnostic`. Do not wait for the answer.
- Use format-specific editing for binary documents. Do not overwrite DOCX or PDF
  with text. A stale hash requires a fresh read before retrying.
- For an identified compiled requirement, prefer `revise_requirement`,
  `add_requirement`, or `retract_requirement`. Use `edit_fact` with `id`, `field`,
  and `value` for an identified entity, requirement, or view fact.
- Use `update_criterion` for a criterion. It can commit in chat without
  opening a compile batch. `edit_fact` does not accept criterion IDs.
  `section` and `quote` together replace the criterion's quote.
- For relevant graph repairs, use the authored mutation tools directly in writable
  chat. No build goal is needed. Use `edit_graph` for related
  mutations that must commit together or for an edit independent of an open batch.
  Supply derived provenance for model judgment. Use `decision` only to record an
  explicit human choice. When the user decided something and wants it in no document,
  `upsert_requirement`, `upsert_entity`, or `upsert_criterion` with `decision` in place of
  a quote records it in one call.
- `delete_requirement` and `delete_entity` leave the documents as they are.
  `retract_requirement` removes the sentence too. `merge_entities` and
  `merge_requirements` keep one of two and redirect the other.
- Every edit applies, a deletion with dependents too. The reply's `followUps` names what
  the edit broke or left open. Repair it, `dismiss` it with a reason, or report it.
  `revert` undoes one graph edit by the `generation` its reply gave.
- For asset reclassification, inspect the input's `quoteReferences`. When
  extracted requirements describe the supplied content rather than this product,
  delete those requirements with `delete_requirement` and classify the input in
  one `edit_graph` transaction. This preserves prose and prunes their cached
  entity mentions. `retract_requirement` removes prose and is unsuitable here.
  Use `retract_entity_mention` for an independent mention, naming its `section` and
  `quote`. Repair other independent quoted fields explicitly. Do not infer a missing capability merely
  from an entity's mention list. Keep referring layout requirements as requirements.
- When the text is final, compile the change: `begin_goals` with `select: ["change"]` opens the
  text you wrote, and `done` saves what it says. That also drops the requirements of text that is
  gone, so deleting them by hand is optional.
- If a requested behavior conflicts with what the documents state, surface that
  conflict. Ask for the missing decision rather than silently choosing an
  interpretation.
- A design document names each component, the source paths it owns, and what it may not
  depend on. `sync` maps those paths, and the follow-ups name code that breaks the rule.
- Text that others changed is not part of your change. Read the `compile` skill when the user
  wants that compiled too.
- `sync` after the edit. Its follow-ups name the code a changed section affects.
- Report the saved documents and the open follow-ups. Saving prose alone does not
  establish an implementation.
