---
workflow: >-
  These are descriptions of tools available to the model while it reads and edits the
  project graph. The graph stores concepts mentioned in the docs, requirements stated
  about them, supporting evidence, diagrams, and unresolved findings. The description
  tells the model what an operation means and how to supply its arguments.
used_by:
  - "bootstrap/src/tools/catalog.rs"
---
One entity (ent:...) with its definition, mentions, requirements, and relationships. Each list holds up to 30 entries. query takes words and puts the requirements and mentions that say most of them first, and offset goes on where a cut list ended. For requirements (req:...) and other node kinds use load with target instead.