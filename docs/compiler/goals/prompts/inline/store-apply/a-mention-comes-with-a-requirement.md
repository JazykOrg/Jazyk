---
workflow: >-
  An agent takes one mention off an entity while a requirement that lists the entity quotes
  the same sentence. A load would add the mention back, so nothing is recorded. This text
  is the refusal.
purpose: >-
  The agent sees which requirement gives the mention and how to end it there.
used_by:
  - "bootstrap/src/store/apply.rs"
inputs: >-
  The id of the entity, and the ids of the requirements, in this order.
---
retract_entity_mention {}: the mention comes with {}, which lists the entity and quotes the sentence; take the entity off its `entities`, or delete the requirement
