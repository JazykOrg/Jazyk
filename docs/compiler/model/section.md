# Section

A section is a unit of document structure: a heading and its body, or a fenced block
inside that body (a code block or a diagram). An opaque input has one whole-file
`blob` section. Prose sections form a tree per document. They
carry no semantic meaning. All meaning lives in [entities](./entity.md),
[requirements](./requirement.md), and [views](./view.md) extracted from section text, and
in what derives from them. A blob is interpreted through its referring documents
and linked requirements. Its generated envelope is not prose evidence.

Sections exist for three purposes:

- Provenance. Entity mentions, requirement sources, and attribute quotes name a section,
  and their `quote` is located in the section's `raw` by whitespace-insensitive string
  search. See [provenance](../model.md#provenance).
- Reconstruction. Concatenating the `raw` of the heading kinds in tree order rebuilds
  the document. See [reconstruction](../parsing.md#reconstruction).
- Navigation. "Show the documentation around this entity" resolves to its sections.

## Fields

As produced by [parsing](../parsing.md#section-tree):

- `title`: the heading text, or a block's info string.
- `kind`: `preamble`, `root`, `heading`, `code-block`, `diagram`, or `blob`. A `diagram`
  section holds a PlantUML block found in a source document. It is input, parsed as
  prose. See [diagrams as input](../diagrams.md#diagrams-as-input). A `code-block`
  section holds any other fenced block. Both are children of the section whose body
  holds them. List items and blockquotes stay inside their section's body
  ([section tree](../parsing.md#section-tree)).
- `order`: position among siblings.
- `parent`: the internal reference of the parent section. The preamble, the root (the
  document's first heading, whatever its level), and a later top-level heading have
  none ([section tree](../parsing.md#section-tree)).
- `raw`: the verbatim source text. A block's `raw` repeats inside its parent's.
  A `blob` instead carries the generated input envelope, never quotable prose.
  Its reference is `/` and its line range is `[0, 0]`.
- `hash`: a content hash of `raw`, the input to
  [section diffing](../parsing.md#section-diffing) and [alignment](../alignment.md). The hash is SipHash-1-3 with zero keys, 16 hex
  digits, section hashes use this function. UTF-8 prose `content_hash` uses this
  whole-file hash. DOCX and PDF use SHA-256 of original bytes. A blob
  `content_hash` hashes its byte and context envelope. It is pinned
  to that algorithm, never the standard library's default hasher, so a toolchain
  change can never make every document read as changed.
- `lines`: the line range in the source file, for editor integration.

The graph's last reflected section tree for each document is stored under
`sources/<doc path>.yaml`. See [storage layout](../graph.md#storage-layout).

## References

A section reference joins the document path and the internal reference with `#`. The
internal reference is the section's path inside the document, derived from heading slugs;
a block's is its parent's followed by `/<kind>-<n>`. E.g.
`docs/cli.md#/cli/commands/compile`, `docs/cli.md#/cli/commands/diagram-1`. See
[references](../parsing.md#references).

## Coverage

Every section carries a coverage state in the store (`unprocessed`, `covered`, or
`non-normative`, with a `note` and `claimedBy`). Coverage is the completeness meter of a
build. `reconcile-section` sessions set it through `set_coverage`. The harness sets it for an
opaque input that
[leaves nothing to decide](../goals/reconcile-section.md#inputs-that-leave-nothing-to-decide).
See [coverage](../compilation.md#coverage).
