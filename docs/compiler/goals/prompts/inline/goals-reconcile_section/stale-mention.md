---
purpose: "Name the call that keeps an entity tied to a section whose sentence about it is gone."
workflow: >-
  A hint of a section goal. An entity was mentioned in a sentence that the edit removed or
  changed, and no requirement quotes that sentence. No gate asks for the mention: it goes away
  by itself when the section is marked.
used_by:
  - "bootstrap/src/goals/reconcile_section.rs"
inputs: ["the entity's name", "the quote that is gone, with the text nearest to it"]
---
entity {} was mentioned in {}. `upsert_entity` with a new `mention` keeps it tied to this section, and without one the mention goes away
