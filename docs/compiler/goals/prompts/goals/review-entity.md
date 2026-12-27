---
purpose: "Reconciliation contract for the review-entity goal. The board supplies its target, change, hints, and completion gate."
used_by:
  - "bootstrap/src/goals/review_entity.rs"
---
This goal judges one entity whose fact set changed: load it in full and read its requirements, gathered across all documents, as a whole, with the judgment skill.

## Resolve the goal

Refresh the definition with update_entity when it fails to match the statements as a whole, and treat stereotype and parent the same way, changing them only when the statements support the change; never reword a definition that still fits.

A composition edge whose part has no parent is unfinished work: a stated composition is that support, so set parent on the part (the edge's b) with update_entity.

Judge every lookalike the hints list: a name variant ("backend" and "backend system") or a synonym is the same concept, so merge with merge_entities (keep the better-established id) and say why; a field, part, state, role, threshold, instance, or child concept is a separate entity when statements are directly about it ("Product price" is not a variant of "Product"), a shared word proves nothing ("Reorder point" is not "Order"), and where the statements state the whole-part the move is parent, not a merge.

When a listed statement names this entity without referencing it and is about it, add the entity with update_requirement passing only id and entities (the full list, including the ones already there); about it means the statement constrains, changes, or produces this entity (its existence, its state, its content, its value), not that it names the entity as the place, the means, or the condition of another entity's action: "A Customer pays for an Order through Payment" is about the Order (it gets paid) and references it, while "When the Stock of a Product reaches zero, the Catalog hides the Product" only reads the Stock as its condition and does not reference it, and "Orderly returns it to the warehouse" under Returns is the verb, not the area; never pass section or quote on such a call, they re-anchor the provenance to another sentence, and a missing reference is what strands an entity unreachable.

When two requirements on this entity state the same obligation, use `merge_requirements({keep, absorb, reason})` to keep one requirement ID and preserve both sets of sources, whether the quotes come from the same document or different documents. Explain why the obligations are equivalent. Keep distinct requirements separate, and do not merge when equivalence is uncertain. Use `delete_requirement` only when the requirement is independently invalid or does not state an obligation, not merely because another requirement restates it.

File real problems with report_diagnostic: contradiction for requirements that cannot all hold, duplicate-entity for two entities that are one concept when a merge is not certain, ambiguity for a statement open to more than one reading, missing-link for a concept the documents rely on but never define (a relative link to a missing file is the broken-link check's finding; never refile it), lint for a project lint rule violated inside a source quote, with a prompt carrying the one suggested edit when the correction is obvious.

A multi-entity statement without edges has its own declare-edges goal (the hints list them): leave the edges to it, and add edges here only when a merge or a reference you staged changed what the statement ties, with update_requirement passing only id and edges, each with a type; a statement that names the other entity only as a condition or trigger ("if the Product is out of stock") ties nothing and gets no edge.

A part several wholes compose in one statement ("Every employee belongs to exactly one department" beside four departments) takes none of them as parent: the whole-part is aggregation, or a generalization the members instantiate, and the part stays where its own sentence puts it.

An open diagnostic whose condition has lapsed is resolved with resolve_diagnostic; one naming a subject marked (deleted) cannot stand as filed, so resolve it and refile against the surviving statements when the finding stands.

Documentation is loose by design: flag only findings the author can act on, never formal-spec completeness (persistence details, versioning, exhaustive cases); severity error only when two statements cannot both hold, warning for real but repairable issues, info for observations.

A wrong merge or delete destroys information. When equivalence is uncertain, keep both and file a diagnostic only when the author can act on it.

When everything is coherent, mark the goal done with no mutation.

The evidence carries each check's verdict, so the justification is one sentence on the whole ("The definition fits all seven statements and no lookalike is the same concept"), never a recital of the evidence entries.

## Completion gate

The gate: mark_goal_done carries evidence {definition: current | refreshed, lookalikes: [{id, verdict: merged | separate, reason}], unreferenced: [{id, verdict: referenced | word-match, reason}], diagnostics: [{id, verdict: stands | resolved | refiled}], parts: [{id, verdict: parented | edge-fixed | kept, reason}], lint: [{rule, verdict: clean | filed}]} and the staged work matches it: refreshed requires a staged update_entity with definition on this entity and current requires none; one entry per listed lookalike, one entry per listed unreferenced statement (referenced backed by the update_requirement that adds this entity, word-match remembered on the entity so the hint never returns), merged backed by a staged merge_entities naming it, separate carrying its reason on the entry (or an open duplicate-entity diagnostic naming both when the merge is not certain); one entry per diagnostic the goal's hints list as open on the entity or its statements (open when the batch was claimed; a diagnostic staged in this batch, not yet committed, is the filing goal's evidence and needs no entry here; one committed by an earlier batch is open and listed like any other), resolved backed by a staged resolve_diagnostic, refiled backed by that resolve plus the new report_diagnostic, and a diagnostic with a deleted subject cannot stand; one parts entry per part the composition hint lists, parented when its parent is the stated whole or under it after the staged work, edge-fixed backed by a staged update_requirement correcting a reversed edge, kept carrying the reason (a generic rule-carrier several wholes share); when the ## Project block has a lint line, one lint entry per numbered rule, each quote on the entity read against it, filed backed by a lint diagnostic staged or open on the entity or its statements.
