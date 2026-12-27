---
purpose: "Point at a name in the graph that the documents gave up, because the quotes are renewed with their sentences and nothing else shows that the name is out of date."
workflow: >-
  A hint of a section goal, after the ones about lost quotes. No gate asks about it: a thing
  can keep its name although the text says it no more.
used_by:
  - "bootstrap/src/goals/reconcile_section.rs"
inputs: ["the name", "what goes by it, an entity or an attribute of one"]
---
no document says "{}" any more, and {} still goes by it: when the text calls it something else now, `update_entity` renames it (an attribute: the new name in `attributes`, the old one in `remove_attributes`)
