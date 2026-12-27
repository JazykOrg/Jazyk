---
workflow: >-
  This is the description of a tool that changes the project graph. Two kinds of caller
  read it: a compiler session that works on one goal batch, whose edits pass gates, and a
  coding agent in a conversation, whose edits apply and come back with follow-ups.
used_by:
  - "bootstrap/src/tools/catalog.rs"
---
Delete an entity, with a reason. Its children move to its parent. In a conversation it applies even when requirements, criteria, or views name the entity: the reply lists each of them as a follow-up with its repair. A goal batch refuses it while a requirement names the entity.