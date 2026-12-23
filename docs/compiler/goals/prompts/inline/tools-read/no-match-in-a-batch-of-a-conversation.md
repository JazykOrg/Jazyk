---
workflow: >-
  An agent in a conversation holds a batch and looks up the names a section uses before it
  creates entities.
purpose: >-
  It has the whole list of names at hand once, however many of its names missed
  (docs/compiler/tools.md#read-tools).
used_by:
  - "bootstrap/src/tools/read.rs"
---
<!-- {}: the names that were searched. {} of {}: the listed entities and all of them. -->
no entity is named `{}`, and none has a name close to it. entities lists {} of the graph's {}. When one of them is the same concept under another name, use its id and record yours as an alias. Otherwise create it. `search` does not read requirements: `trace` with `query` finds the ones that say something already
