---
workflow: >-
  An agent holds a goal batch, which records what the documents say, and one of its writes
  carries the decision of a person. The write is refused, and this message names the call
  that takes such a fact beside the batch.
used_by:
  - "bootstrap/src/tools/entities.rs: decided"
---
a goal batch records what the documents say, so it takes no `decision`. In a conversation `edit_graph` records the user's decision on its own and leaves the batch as it is
