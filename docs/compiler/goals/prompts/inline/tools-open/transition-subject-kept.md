---
workflow: >-
  A coding agent gives a requirement a new entity list outside a compile batch. The list
  leaves out the entity whose states the requirement's transition describes. The edit
  applies, and this note travels in the reply's `advice`.
purpose: >-
  The agent learns why the entity is still on the list, and what takes it off.
used_by:
  - "bootstrap/src/tools/open.rs"
inputs: >-
  The id of the entity and the id of the requirement, in this order.
---
{} stays listed, because the transition of {} is about its states; give another `transition` with the entity it is about, or `remove_transition: true` when the text states no change of state any more
