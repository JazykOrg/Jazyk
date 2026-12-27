---
workflow: >-
  An agent adds an entity without the sentence that talks about it. Jazyk looks for one in
  the section the call names, by the entity's name and its aliases, and finds none.
purpose: >-
  The document can use another word for it. The quote or that word repairs the call
  (docs/compiler/tools.md#write-tools).
used_by:
  - "bootstrap/src/tools/entities.rs: naming_sentence"
---
<!-- {} {}: the section as document#section, and the name of the entity. -->
no sentence of {} names `{}`. Pass the sentence that talks about it as `quote`, and in `aliases` the word it uses there
