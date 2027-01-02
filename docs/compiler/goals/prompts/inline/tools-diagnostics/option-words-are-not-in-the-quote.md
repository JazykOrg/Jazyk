---
workflow: >-
  A model files a contradiction and offers the owner one edit per side. It names the
  statement an edit changes, because it read statements and not the documents. The engine
  looks the words up in the quote of that statement.
used_by:
  - "bootstrap/src/tools/suggested_edits.rs"
---
<!-- Arguments: the index of the option, the words it gave, the statement it names, and the quotes of that statement, one per line. A statement can word its sentence differently, so the quotes stand here and nobody has to load them. -->
option {}: "{}" is not in the text of {}. Take old_text from that text, or leave it out to change all of it:
{}