# The consolidate-requirements goal

`consolidate-requirements` consolidates clusters of near-identical obligations.

- Class: GC. Optional at the soft limit and mandatory at the hard limit.
- Unit: one connected cluster from the mechanical duplicate-requirement signal.
- Limits live in `limits.rs`.
- Ready only when no open compile goal remains in the cluster's cone.
- Search and compare the obligations. Merge confirmed duplicates with
  `merge_requirements`, preserving all locations and redirecting absorbed ids.
- Reconcile criteria, edges and transitions before completion.
- Keep genuinely distinct obligations and record why they are distinct.
- Completion requires each candidate to be merged or explicitly distinguished.

Completion evidence lists `distinct: [{a, b, reason}]` for each surviving pair.
The store remembers `distinct` pair verdicts with statement hashes.

`merge_requirements` preserves the union of source locations and redirects absorbed IDs.
The goal also serves `update_requirement` and `report_diagnostic`.

Read with `load`, `expand`, `unload`, `graph_status`, `search`, `read_section`,
`get_entity`, `get_view`, `diagnostics`, and `inspect_input`. Complete or fail the
batch with `mark_goal_done`, `mark_goal_failed`, and `done`. The session also serves
`load_skill`, `report_feedback`, and `report_spend`.

Read authored diagrams with `list_views` and decisions with `list_diagram_suppressions`.
