---
workflow: >-
  An agent writes a source file in a conversation. The generation ledger records the
  file for an entity. The write is accepted, and this note says how the record catches
  up. It adds no obligation to claim the entity.
used_by:
  - "bootstrap/src/tools/files.rs"
---
The generation ledger records this file for its `owner`. `sync` records the new state and lists what to check.
