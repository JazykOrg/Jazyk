---
purpose: "Name the sentences an edit added or changed that the session said nothing about, so none is skipped and no good quote is cut to fit."
workflow: >-
  A session claims a changed section covered. The gate found new or changed sentences that
  no quote and no coverage note accounts for. The arguments are the section and the
  sentences, each in quotation marks.
used_by:
  - "bootstrap/src/goals/reconcile_section.rs"
---
{} is claimed covered, but nothing accounts for what the edit added or changed here: {}. Quote each sentence whole in the requirement or criterion that carries it, or repeat its first words in the coverage note and say why it states nothing.
