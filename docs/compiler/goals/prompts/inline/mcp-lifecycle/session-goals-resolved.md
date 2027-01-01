---
workflow: >-
  A tool-server session opens a batch of work, supplies its instructions and optional
  skills, and eventually commits or discards the batch. These messages explain that
  session lifecycle and which work remains open.
used_by:
  - "bootstrap/src/mcp/lifecycle.rs"
---
batch `{}` has no open goal for this session any more: other work resolved them, or the build that gave it ended. Nothing is left to do in this session; end your turn now
