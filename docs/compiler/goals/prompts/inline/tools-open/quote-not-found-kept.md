---
workflow: >-
  A coding agent edits one graph fact outside a compile batch and passes a quote that
  its section does not contain. The edit applies. This note travels in the reply's
  `advice` when the fact already had a provenance, which it keeps.
purpose: >-
  The agent learns that its quote was not recorded, without redoing the rest of the edit.
used_by:
  - "bootstrap/src/tools/open.rs"
inputs: >-
  The section's document, the section, and the id of the fact, in this order.
---
the quote was not found in {}#{}, so {} keeps the provenance it has; pass the sentence as the document writes it
