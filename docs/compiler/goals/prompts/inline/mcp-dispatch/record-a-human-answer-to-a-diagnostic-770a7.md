---
workflow: >-
  The Jazyk tool server receives a named tool call and routes it to the relevant project
  operation. These texts describe available calls or explain how the caller should
  proceed in the current workflow.
used_by:
  - "bootstrap/src/mcp/dispatch.rs"
---
Record a human answer to a diagnostic's prompt, relayed from conversation. Pass id with option (index) for a chosen option or text for a freeform reply. An edit option applies as a dual write and resolves the finding before this returns; any other answer is recorded and the reply hands the handling contract back to you: act on it with the tools, then resolve_diagnostic. To answer every ratification proposal of a document at once, pass document with decision (accept or retract) instead, only when the person decided it for the whole document.