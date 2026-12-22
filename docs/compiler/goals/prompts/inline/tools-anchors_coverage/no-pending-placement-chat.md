---
workflow: >-
  When Jazyk reads documentation, the agent links extracted facts back to exact source
  sentences and records whether a section has been accounted for. These messages correct
  missing or inconsistent source links and section coverage claims.
used_by:
  - "bootstrap/src/tools/anchors_coverage.rs"
---
No placement is pending for `{}`: nothing is left to decide for it. `update_requirement` with `section` and `quote` records where a requirement is stated now, and `delete_requirement` drops one that no document states.