---
workflow: >-
  An agent records what the user decided as a fact of the graph and writes the decision into
  `provenance`, which takes derivations only. This message names the argument that takes it.
  It comes in a conversation, because no other session records decisions.
used_by:
  - "bootstrap/src/tools/args.rs: parse_derived"
---
`provenance` takes a derivation, {derived: {from, reasoning}}. What the user decided goes into `decision`, a text in the user's own words, in place of `provenance`
