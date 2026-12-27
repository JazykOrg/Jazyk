---
workflow: >-
  The user decided something, and the agent records it as a requirement. A document states
  the same already, so the requirement keeps its quote, and the reply says so.
purpose: >-
  A fact has one origin, and the sentence of a document is the stronger one
  (docs/compiler/tools.md#a-decision-no-document-states).
used_by:
  - "bootstrap/src/tools/requirements.rs: decided_requirement"
---
<!-- {} {}: the requirement, and the section that states it as document#section. -->
`{}` says this already, with a sentence of {} as its quote. The quote stays, and the decision is not recorded beside it
