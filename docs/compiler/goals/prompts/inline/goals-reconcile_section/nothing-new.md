---
purpose: "Tell a session that a changed section needs a look and a mark, so it does not load the extraction method for nothing."
workflow: >-
  The last hint of a section goal. An edit only moved or deleted sentences there, and a
  recorded quote holds each one that is new in the section.
used_by:
  - "bootstrap/src/goals/reconcile_section.rs"
---
nothing here is new to the graph, so no skill is needed: read what the edit took away or moved, then set_coverage exactly once
