---
workflow: >-
  An agent working on a batch of compile goals deletes an entity, and requirements still
  name it once the batch's earlier edits are counted. The delete is refused, because a
  batch leaves no reference dangling.
purpose: >-
  The agent sees which requirements hold the entity and the two ways to free it.
used_by:
  - "bootstrap/src/tools/entities.rs"
inputs: >-
  The id of the entity, and the list of the requirements that name it, in this order.
---
cannot delete {}; requirements still reference it: {}. Name another entity in them with update_requirement, or delete them first