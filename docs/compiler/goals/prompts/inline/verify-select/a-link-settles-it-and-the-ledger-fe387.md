---
workflow: >-
  A worker asked the verification workflow to run the tests of a requirement by name. The
  requirement has no recorded test, because an agent joined it to its code and tests with
  a trace link while it worked. The message replaces the usual advice to bind it.
used_by:
  - "bootstrap/src/verify/select.rs"
---
a link settles it and the ledger holds no test of it: run the tests the link names (`trace` lists them), or record one with begin_binding and record_binding so that run_tests can repeat it
