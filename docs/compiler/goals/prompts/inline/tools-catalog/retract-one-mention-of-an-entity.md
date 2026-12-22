---
workflow: >-
  This is the description of a tool that changes the project graph. Two kinds of caller
  read it: a compiler session that works on one goal batch, whose edits pass gates, and a
  coding agent in a conversation, whose edits apply and come back with follow-ups.
purpose: >-
  An entity can hold a mention nobody meant, e.g. a sentence that is about something else.
  Most mentions come with a requirement and leave with it, so the description says when
  this tool is the wrong one.
used_by:
  - "bootstrap/src/tools/catalog.rs"
---
Remove one mention of an entity from the graph. The prose, the entity's other mentions, and its facts stay. Name the mention with section and quote, or with source as get_entity shows it. A mention that comes with a live requirement leaves through that requirement: take the entity off it, or delete it. Can share edit_graph with asset classification. The sweep still removes an entity that nothing names any more.
