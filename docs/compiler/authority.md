# Authority

Authority says who writes a document: the agent, or a person. It is a setting of a
document set, not a workflow. A write the setting does not allow becomes a suggestion. No
write is refused for authority.

## Settings

```toml
[[sets]]
id = "app"
name = "App"
docs = ["docs/**/*.md"]
authority = "agent"

[[sets.authority_paths]]
paths = ["docs/product/**", "docs/safety.md"]
authority = "human"
```

- `authority` is `agent` or `human`. The default is `agent`.
- `authority_paths` overrides it for the documents its glob patterns select. The last
  matching entry decides, like every [pattern list](./project-settings.md#glob).
- A common mixture: people own the product documents and the agent owns the design
  documents. The person states what, the agent records how.

`trace` and `list_document_sets` say who owns a document. The
[project block](../frontends/agent-context.md) states it per set.

## Agent-owned documents

The agent edits the document directly, with its own tools or with
[`write_document`](./tools.md#conversational-document-writes). No review opens for its
text. A contradiction or an open question still goes to a person, as a
[diagnostic](./model/diagnostic.md). An agent without the graph tools records one with
[`sync`](./trace.md#questions-in-sync).

## Suggestions

For a document a person owns, `write_document` and `sync` store a suggestion instead of
writing.

- A suggestion is a [diagnostic](./model/diagnostic.md) of the rule `doc-suggestion`. Its
  prompt has one option that lands the text and one that rejects it. A person answers it
  where every question is answered: in the editor, over the LSP, with
  [`jazyk answer`](../frontends/cli.md#jazyk-answer), or in a chat. Neither option starts
  a model session.
- Its message says which text comes, after which sentence it goes or what it replaces,
  and why.
- One suggestion covers one section, which may be a new one. Suggesting the same section
  again replaces the suggestion while nobody answered it.
- The document does not change until someone accepts it.

`write_document` compares the new text with the document and files one suggestion per
section it changes. Its optional `reason` says why. The reply has `written: false` and
the ids under `suggestions`. A base hash that is no longer current refuses the call, as
it does for a write.

A document that does not exist yet, or is empty, has nothing to protect. The write
creates it and records it as [`authored`](#edits-by-hand), so a person reviews it.

`revise_requirement`, `add_requirement`, `retract_requirement`, and an `edit_fact` that
rewrites a sentence suggest their sentence the same way. The graph does not change
either. A revised statement lands with the accepted sentence, as one
[dual write](./compilation.md#edit-paths). Every other accepted text reaches the graph
with the next extraction.

`sync` takes suggestions as `{section, text, old_text?, reason}`:

- With `old_text` the text replaces it, and an empty `text` takes it out. Without it the
  text is added at the end of the section. A section that does not exist yet is added under
  the nearest heading that does. The edit keeps the [shape of the document](./graph.md#mutations),
  e.g. the width its paragraphs wrap at.
- `intent` also names the section, `document` its document, `new_text` the text, and
  `quote` the old text, as other tools spell them. Any other key rejects the item, and the
  rejection shows the shape.
- An `old_text` that the document does not hold rejects the item with the nearest sentence.
- `notes` says where each text goes. A dry run says it too.
- On the command line, `jazyk sync --propose SECTION=TEXT` adds a text without a reason
  ([`jazyk sync`](../frontends/cli.md#jazyk-sync)).

### Working against a suggestion

The agent may implement what it suggested without waiting. It links the code to the
suggestion, whose id stands for the suggested text:

```yaml
links:
  - intent: diag:doc-suggestion-7k2p
    files: [src/calendar/repeat.py]
```

`jazyk sync --link diag:doc-suggestion-7k2p=src/calendar/repeat.py` does the same. The
suggested sentence as `quote` works too, also in the call that files the suggestion. The
link reads `suggested`, and the suggestion is a `pending-suggestion`
[follow-up](./follow-ups.md#authority).

- A link of the section around it says nothing about the suggested text. `notes` says so
  when a `sync` confirms that section and no code is linked to the suggestion. When the
  change edited code of the section, the follow-up offers to link it.
- Accepting the suggestion lands the text. The link then locates its quote and reads
  `current`. So does a link of the section around it that was `current` before, because the
  new text has a link of its own. Without one, the link of the section reads
  `intent-changed`: someone has to check that the code does what the text adds.
- Rejecting it opens `rejected-intent` on the link, an error: the code implements
  something a person declined. It closes when the link is removed or moved to other
  intent.

### Neither writing nor suggesting

An agent that implements something no document states, and does not suggest it, records
the choice as an [invented choice](../consumers/gen.md#invented-choices).

## Edits by hand

An agent with its own editor can write a document a person owns. Nothing stops it, and
the engine cannot tell its text from a person's.

- The agent names the sections it wrote as `authored` in `sync`, or with `--authored` on
  the command line. Each opens `review-intent`, an `info` follow-up for a person.
- A person closes it with `dismiss`, or by editing the section.
- When a document a person owns changed in the change and `sync` was not told who wrote
  it, its reply asks once, as `authoredBy`. It does not ask about
  [waiting text](./trace.md#waiting-text), which somebody committed before.
