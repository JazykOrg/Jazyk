---
workflow: >-
  This is the description of a tool that changes the project graph. Two kinds of caller
  read it: a compiler session that works on one goal batch, whose edits pass gates, and a
  coding agent in a conversation, whose edits apply and come back with follow-ups.
used_by:
  - "bootstrap/src/tools/catalog.rs"
---
Unbuild one level: the entity goes, its children move to its parent (to the scope root when it has none), and its id redirects to its parent. Meant for a derived grouping no document mentions. A goal batch refuses it on an entity a document states: revise the documents instead. In a conversation it applies there too, and the reply lists what still names or states the entity.