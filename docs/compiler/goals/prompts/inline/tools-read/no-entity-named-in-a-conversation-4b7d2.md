---
workflow: >-
  The agent searches the graph for an entity by name while it answers a user or changes
  documents and code.
purpose: >-
  A miss in a conversation is an answer, e.g. after the entity was deleted. The agent is
  not extracting facts, so the text does not ask for a new entity
  (docs/compiler/tools.md#read-tools).
used_by:
  - "bootstrap/src/tools/read.rs"
---
<!-- {}: the name that was searched. -->
no entity is named `{}`, and none has a name close to it. `trace` with `query` finds the words in the documents, requirements, and components
