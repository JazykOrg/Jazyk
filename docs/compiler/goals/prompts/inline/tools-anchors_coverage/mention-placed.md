---
workflow: >-
  When Jazyk reads documentation, the agent links extracted facts back to exact source
  sentences and records whether a section has been accounted for. These messages correct
  missing or inconsistent source links and section coverage claims.
used_by:
  - "bootstrap/src/tools/anchors_coverage.rs"
---
<!-- {}#{}: the section that holds the sentence. {}#{}: the section the call named. -->
the sentence stands in {}#{}, not in {}#{}, so the mention is recorded there