---
workflow: >-
  Before changing the project graph, Jazyk validates the fields the agent sent to a
  write tool. These messages explain how to represent the documented fact using the
  existing schema, rather than inventing unsupported structure.
used_by:
  - "bootstrap/src/tools/args.rs"
---
<!-- {0} {1} {2}: the quote as the call gave it, the origin beside it, and the argument that holds that one. -->
{2} dropped: the call carried {0} and {1}; a fact the documents state keeps its quote as its one provenance, so send `{2}` only for what no sentence states