---
purpose: "Keep an agent to the sentences it wrote in a section that nobody has read, so one new sentence does not cost it the whole page."
workflow: >-
  The first hint of a section goal that asks for a part of its section. The goal's change lists
  the sentences under `only`. A small batch of a conversation says the same in its own words.
used_by:
  - "bootstrap/src/goals/reconcile_section.rs"
---
nobody has read this section, and this work needs only the sentences under `only`: the rest waits for a compile of its own
