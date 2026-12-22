---
workflow: >-
  An agent changes a recorded entity, and the call names no field to change, or leaves
  every field empty. Nothing is recorded. This text is the refusal.
purpose: >-
  The agent sees which fields an update can change and that an empty field counts as
  absent, so its next call says what it means.
used_by:
  - "bootstrap/src/tools/entities.rs"
---
pass `id` and at least one field to change: `name`, `definition`, `add_aliases`, `remove_aliases`, `stereotype`, `parent`, `remove_parent`, `attributes`, or `remove_attributes`. An empty field counts as absent