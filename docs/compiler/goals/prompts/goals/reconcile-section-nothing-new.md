---
purpose: "Ask a session for the one look and the one mark that a section needs after an edit that only moved or deleted sentences, without the extraction rules it would not use."
workflow: >-
  Recorded quotes hold every sentence of the changed sections a batch reads. The batch then
  carries this contract in place of the full one. A single section that says something new
  brings the full one back for the whole batch.
used_by:
  - "bootstrap/src/session/prompt.rs"
  - "bootstrap/src/session/small_batch.rs"
---
This goal checks one section after an edit that only moved or deleted sentences. The graph already quotes every sentence that stands here now, so there is nothing to extract.

## Resolve the goal

<!-- Alignment moves such an anchor without a placement goal, so this goal checks what the new place makes of the sentence (docs/compiler/alignment.md#what-applies-and-what-is-proposed). -->
A hint `moved here` lists requirements whose sentence the edit moved into this section word for word. Their quotes stand. Read each sentence among its new neighbors. When it now speaks of another subject, condition, or scope, call `update_requirement` with the revised `statement` and the `entities` it names now. Update or delete the criteria of that requirement too, because they are evidence for the old statement. Otherwise leave the requirement alone.

A hint `moved away` lists requirements whose sentence went to the section it names. They need no call here.

<!-- The three outcomes of the stale anchor contract (docs/compiler/goals/reconcile-section.md#tools). -->
A hint `stale` names a requirement or a criterion whose sentence is gone from this section. Each one needs a call:

- The section says it in other words: `update_requirement` or `update_criterion` with the ID, this section, and the sentence as it reads now. Add `statement` when the fact changed.
- The section says it no more: `remove_requirement_source` for this section, or `delete_criterion`. Removing the last source deletes the requirement.

Then call `set_coverage` for the section exactly once. It is `covered` when a requirement or a criterion quotes the section. Otherwise it is `non-normative`, with a note that says what the text is for, e.g. that it only leads to the sections below it.

## Completion gate

The gate checks the section's coverage mark, every stale anchor, and whether each staged quote locates in the section it names. For `covered`, a requirement or a criterion must be sourced from the section.
