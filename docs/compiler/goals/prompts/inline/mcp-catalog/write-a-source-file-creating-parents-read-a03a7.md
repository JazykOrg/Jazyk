---
workflow: >-
  An external agent discovers Jazyk operations from the tool server before calling them.
  These texts describe those operations or their available capabilities; they are
  tool-facing instructions, not results of executing the operation.
used_by:
  - "bootstrap/src/mcp/catalog.rs"
---
Write a project file that is not a document, creating parents. For an existing file, read it first and prefer a literal edit: pass old_text (copied exactly from your last read, matching once, or every match with replaceAll true) and content as its replacement; only the changed region is sent. The edit applies to the file as you last read or wrote it, so expectedHash is optional. Rewrite with content alone only for new files or complete rewrites. append adds content. A source selection of the document set is enforced. `owner` in the reply names the entity the file is recorded for. A conversation writes such a file like any other; a generation or binding batch writes only the files of its own entities.