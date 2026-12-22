---
workflow: >-
  An agent revises a recorded requirement and leaves several fields of the call empty,
  the list of edges among them. A model that fills in every field of a tool does that, so
  an empty field counts as absent. The requirement has edges, and they stay.
purpose: >-
  The agent learns that its empty list removed nothing, and how to remove the edges when
  it meant to.
used_by:
  - "bootstrap/src/tools/guard.rs"
---
`edges` was empty beside other empty fields, so it counts as absent and the recorded edges stay; to take them off, send `edges: []` and leave no other field empty