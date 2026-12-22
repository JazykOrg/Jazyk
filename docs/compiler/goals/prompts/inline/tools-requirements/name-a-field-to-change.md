---
workflow: >-
  An agent revises a recorded requirement, and the call names no field to change, or
  leaves every field empty. Nothing is recorded. This text is the refusal.
purpose: >-
  The agent sees which fields a revision can change and that an empty field counts as
  absent, so its next call says what it means.
used_by:
  - "bootstrap/src/tools/requirements.rs"
---
pass `id` and at least one field to change: `statement`, `entities`, `edges`, `transition`, `remove_transition`, or `section` with `quote`. An empty field counts as absent; an empty `edges` list takes the edges off when no other field is empty