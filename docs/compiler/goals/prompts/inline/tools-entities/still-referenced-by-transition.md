---
workflow: >-
  An agent working on a batch of compile goals deletes an entity that requirements still
  name. This is the entry of one requirement in the refusal's list, when the entity is the
  one whose states the requirement's transition describes.
purpose: >-
  A new entity list alone does not take such an entity off the requirement. The entry says
  what holds it.
used_by:
  - "bootstrap/src/tools/entities.rs"
inputs: >-
  The id of the requirement.
---
{} (its `transition` is about it)