---
purpose: "Reconciliation contract for the review-entity goal. The board supplies its target, change, hints, and completion gate."
used_by:
  - "bootstrap/src/goals/review_entity.rs"
---
This goal judges one entity by everything the documents say about it. Its card shows the entity. The Statements list at the end holds what the documents state, similar statements next to each other. The judgment skill defines the verdicts.

## Compare the statements

<!-- Two readings of the same lists were compared on four entities of a large project. The one that went through the topics found more contradictions than a plain request for them. Source: bootstrap/VALIDATION.md. -->
Work through the list topic by topic: for every statement marked `*`, look for the other statements about the same thing, wherever they stand in the list, and compare them fact by fact. Two statements marked `-` were compared before. Take every pair of these two kinds, the small ones too:

- Contradiction: the two cannot both hold. They give other values, another default, another place, another order, or another behavior for the same thing under the same condition. One clause of a long statement is enough.
- Repetition: the two state the same obligation in other words.

A shared topic alone is neither. Statements about different conditions are neither.

<!-- The owner answers a contradiction by choosing an edit (docs/compiler/model/diagnostic.md#answers). The list carries no quotes and load takes one target a call, so an edit names its statement, and the error shows the quote when the words are not in it. -->
For a contradiction, use `report_diagnostic`: rule contradiction, both IDs as subjects, a message that quotes the conflicting claims, and a prompt. The prompt asks the owner which claim holds and has one edit option per side. `subject` is the requirement the option corrects, `old_text` the words of it that change, and `new_text` the words that replace them. Change only the words in conflict. The list shows statements, and the document can word one differently: when old_text is not in its quote, the error shows the quote, so take the words from there. Leave the prompt out only when no edit settles the conflict. One conflict that runs through several statements is one diagnostic that names them all.

For a repetition, use `merge_requirements({keep, absorb, reason})`. It keeps one requirement ID and the sources of both, whether the quotes come from the same document or different documents, and it resolves a diagnostic that ties only these two. Keep the statement that says more. When each of the two says something the other leaves out, keep both. Use `delete_requirement` only when a requirement is invalid or states no obligation by itself, never because another one restates it.

A wrong merge or delete destroys information. When you are not certain that two statements say the same, keep both, and file a diagnostic only when the author can act on it.

## Check the entity

Refresh the definition with `update_entity` when it fails to match the statements as a whole. Treat stereotype and parent the same way, and change them only when the statements support the change. Never reword a definition that still fits.

A composition edge whose part has no parent is unfinished work: a stated composition is that support, so set parent on the part (the edge's b) with `update_entity`. A part several wholes compose in one statement ("Every employee belongs to exactly one department" beside four departments) takes none of them as parent: the whole-part is aggregation, or a generalization the members instantiate, and the part stays where its own sentence puts it.

Judge every lookalike the hints list. A name variant ("backend" and "backend system") or a synonym is the same concept: merge with `merge_entities`, keep the better-established ID, and say why. A field, part, state, role, threshold, instance, or child concept is a separate entity when statements are directly about it ("Product price" is not a variant of "Product"). A shared word proves nothing ("Reorder point" is not "Order"). Where the statements state the whole-part, the move is parent, not a merge.

When a listed statement names this entity without referencing it and is about it, add the entity with `update_requirement`, passing only id and entities (the full list, including the ones already there). About it means the statement constrains, changes, or produces this entity (its existence, its state, its content, its value), not that it names the entity as the place, the means, or the condition of another entity's action. "A Customer pays for an Order through Payment" is about the Order (it gets paid) and references it. "When the Stock of a Product reaches zero, the Catalog hides the Product" only reads the Stock as its condition and does not reference it, and "Orderly returns it to the warehouse" under Returns is the verb, not the area. Never pass section or quote on such a call: they re-anchor the provenance to another sentence. A missing reference is what strands an entity unreachable.

File the other real problems with `report_diagnostic` too: duplicate-entity for two entities that are one concept when a merge is not certain, ambiguity for a statement open to more than one reading, missing-link for a concept the documents rely on but never define (a relative link to a missing file is the broken-link check's finding, never refile it), lint for a project lint rule violated inside a source quote, with a prompt carrying the one suggested edit when the correction is obvious.

<!-- declare-edges owns the edges of a statement on several entities (docs/compiler/goals/declare-edges.md). -->
Leave missing edges to their own declare-edges goals. Add edges here only when a merge or a reference you staged changed what the statement ties, with `update_requirement` passing only id and edges, each with a type.

An open diagnostic whose condition has lapsed is resolved with `resolve_diagnostic`. One naming a subject marked (deleted) cannot stand as filed: resolve it, and refile it against the surviving statements when the finding stands.

Documentation is loose by design: flag only findings the author can act on, never formal-spec completeness (persistence details, versioning, exhaustive cases). Severity error only when two statements cannot both hold, warning for real but repairable issues, info for observations.

When everything is coherent, mark the goal done with no mutation.

## Completion gate

The evidence carries each check's verdict, so the justification is one sentence on the whole ("The definition fits all seven statements and no two of them conflict"), never a recital of the evidence entries.

The gate: mark_goal_done carries evidence {definition: current | refreshed, lookalikes: [{id, verdict: merged | separate, reason}], unreferenced: [{id, verdict: referenced | word-match, reason}], diagnostics: [{id, verdict: stands | resolved | refiled}], parts: [{id, verdict: parented | edge-fixed | kept, reason}], lint: [{rule, verdict: clean | filed}]} and the staged work matches it: refreshed requires a staged update_entity with definition on this entity and current requires none; one entry per listed lookalike, one entry per listed unreferenced statement (referenced backed by the update_requirement that adds this entity, word-match remembered on the entity so the hint never returns), merged backed by a staged merge_entities naming it, separate carrying its reason on the entry (or an open duplicate-entity diagnostic naming both when the merge is not certain); one entry per diagnostic the goal's hints list (a diagnostic staged in this batch, not yet committed, needs no entry here), resolved backed by a staged resolve_diagnostic or by the merge of the statements it ties, refiled backed by that resolve plus the new report_diagnostic, and a diagnostic with a deleted subject cannot stand; one parts entry per part the composition hint lists, parented when its parent is the stated whole or under it after the staged work, edge-fixed backed by a staged update_requirement correcting a reversed edge, kept carrying the reason (a generic rule-carrier several wholes share); when the ## Project block has a lint line, one lint entry per numbered rule, each quote on the entity read against it, filed backed by a lint diagnostic staged or open on the entity or its statements.
