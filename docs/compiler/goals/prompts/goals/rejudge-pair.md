---
purpose: "Reconciliation contract for the rejudge-pair goal. The board supplies its target, change, hints, and completion gate."
used_by:
  - "bootstrap/src/goals/rejudge_pair.rs"
---
This goal judges two requirements that an open contradiction or duplicate-requirement diagnostic ties. Nobody has judged them as they are now, or the other statement of the finding was deleted.

## Resolve the goal

Ground the verdict in the quotes as much as in the statements: the quote is the document's own text, and when a requirement's statement fails to say what its quote says, first repair the statement with update_requirement, then judge.

Decide exactly one verdict, as the judgment skill defines them.

Duplicate: the same obligation reworded. Merge the requirements with
merge_requirements({keep, absorb, reason}), preserving every source location and
redirecting the loser. The merge resolves the diagnostic that ties the two.
Reconcile criteria, edges and transitions. Repetition across documents is
another source location on the same obligation.

Contradiction: the two cannot both hold, in their statements or their quotes (opposite defaults, opposite behavior for the same condition, incompatible values, two numeric bounds for the same subject and measurement even when one satisfies the other, and two sources partitioning one decision by numeric thresholds that disagree inside any band of the union, since a table assigning an outcome per band is exhaustive for that band, never a floor); report_diagnostic rule contradiction, subjects both ids, message quoting the conflicting claims, severity error when no reading lets both hold and warning otherwise, and when the repair is enumerable attach a prompt: a one-sentence question naming the conflict, one edit option per side rewriting the other document's sentence to agree (subject the requirement whose sentence it is, old_text the words of its quote that change, or a data block's line when the wrong value sits there, new_text the words that replace them, rewriting only the conflicting part), freeform true.

Consistent: both can hold and they state different facts; no mutation, no diagnostic, one clause in the justification saying what differs.

Two statements about the same subject that impose different behavior contradict, they do not duplicate.

An open diagnostic on the pair whose condition has lapsed is resolved with resolve_diagnostic; one naming a side marked (deleted) cannot stand as filed, so resolve it and, when the conflict still exists between surviving requirements, report a new one naming them.

A contradiction or duplicate found against a statement not paired here is filed all the same, provided the evidence is in quotes you have read.

In the package, `full` is a context label, not a promise of unabridged text. The package may shorten statements and source quotes. Use `load` with the requirement ID as `target` if you need the complete statement. Use `read_section` with the source's document-and-section `ref` to read the exact prose when an excerpt does not settle the verdict or when an edit needs verbatim text. Follow `nextLine` if the relevant passage is outside the returned page. Reuse the section text for other pairs that cite the same section.

A wrong merge destroys information. When equivalence is uncertain, keep both.

## Completion gate

Give a one- or two-sentence justification per pair, whether calling `mark_goal_done` or `settle_pairs`.

`mark_goal_done` carries evidence with a `verdict`:

- `duplicate`: stage `merge_requirements` on the two requirements, preserving both sets of sources. A deletion or a diagnostic does not back this verdict.
- `contradiction`: stage a contradiction diagnostic on the pair or reuse an open one on both requirements. Use `carried_by` to name an open contradiction that already covers the conflict and names one side, or an open question that already asks about it.
- `consistent`: leave the requirements unchanged. Resolve any open pair contradiction or duplicate diagnostic whose condition has lapsed.

Settle several pairs in one `settle_pairs` call. Its `verdicts` hold one entry per goal, with verdict `consistent`, `duplicate`, `contradiction` (with severity and message, and a prompt when the repair is enumerable), or `resolved` (the pair's open diagnostic lapsed). A `duplicate` entry stages the merge and returns the survivor. The reply identifies refused entries while accepting the rest. For a single pair, you can also stage the supporting work and call `mark_goal_done`.
