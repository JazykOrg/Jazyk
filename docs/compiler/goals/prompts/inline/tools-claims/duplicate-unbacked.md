---
purpose: "Repairs a duplicate verdict that has no staged merge."
used_by:
  - "bootstrap/src/tools/claims.rs"
---
`{}` claims duplicate without a staged merge. Call `merge_requirements` with `keep`, `absorb` and `reason` to preserve both sets of sources, then retry the verdict. Alternatively, submit the duplicate verdict through `settle_pairs`, which stages the merge for you.
