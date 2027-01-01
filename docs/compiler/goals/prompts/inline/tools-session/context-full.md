---
workflow: >-
  A session loads parts of the graph into a working set with a size budget. This message
  tells the agent what to unload when the set is full, and that unloading loses nothing it
  has read.
used_by:
  - "bootstrap/src/tools/session.rs"
---
<!-- Agents held on to a large block they had read already, because unloading sounded like losing it. -->
{} refused: unload one of: {}, then retry. What you read stays in this conversation. The loaded set is at {} characters, past the high-water mark {} (budget {}). If this refusal seems wrong, say so with report_feedback.
