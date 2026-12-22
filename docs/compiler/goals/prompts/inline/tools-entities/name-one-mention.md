---
workflow: >-
  An agent takes one mention off an entity, and the call names no mention of it, or more
  than one. Nothing is recorded. This text is the refusal.
purpose: >-
  The agent sees the mentions the entity has, so its next call names one of them.
used_by:
  - "bootstrap/src/tools/entities.rs"
inputs: >-
  The id of the entity, and the list of its mentions, in this order.
---
name one mention of {} with `section` (`doc#section`) and its `quote`; it has: {}
