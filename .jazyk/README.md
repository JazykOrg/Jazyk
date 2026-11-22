# .jazyk

Jazyk keeps this project's compiled state here. Jazyk writes every file; edit the
documents, not these files. See https://jazyk.org for the full reference.

- `jazyk.toml`: the project configuration. Committed.
- `<set>/` (one folder per document set, e.g. `my-set-ks8mf/`): the current graph.
  Committed: `store.yaml`, `graph/` (the nodes and the decisions), `sources/` (each
  document as the graph reflects it), and `gen/` (the ledger).
- `<set>/local/` and `local/`: what this machine's runs leave behind: build state, the
  journal, locks. Never committed.
- `<set>/derived/`: rebuilt from the committed files: diagrams, generated docs. Never
  committed, safe to delete.

Logs (transcripts, chats, feedback) live outside the project; `jazyk status` prints
where. `.gitignore` and `.gitattributes` here are generated: keep them committed.
