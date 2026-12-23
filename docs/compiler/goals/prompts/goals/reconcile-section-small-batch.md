<!--
Purpose: Ask an agent for the facts in a few new sentences and for what the edit left behind, with the rules that its batch needs and no others.
Used by: bootstrap/src/session/small_batch.rs.
A small batch of a conversation (docs/frontends/mcp.md#a-small-batch) carries this contract in place of the full one, and the extraction skill stays out. One block per goal follows, with its lines, its text, and its requirements.
This is a fragment bundle in the order of the page. `start` and `mark` come with the first batch, `new-sentences` with a sentence that the graph lacks, and `moved-here`, `moved-away`, `stale`, and `lost` with the line of a goal that each explains. `derived` comes with a criterion that is marked so. `left` is the heading of these five. An agent reads each part once.
-->
<!-- start -->
Each goal is one section that an edit changed. `New` names the sentences the graph lacks, and the other lines name what the edit left behind. A sentence they show as `nearest now` is new too. Settle what a goal names, then mark its section. The other sentences are recorded already.

<!-- new-sentences -->
### New sentences

- What the product or a part of it is, does, has, shows, allows, needs, or limits is a requirement. `statement` is one such thing in a clear sentence that can be read without the heading, `quote` is the whole sentence of the section, and `entities` are what it is about. A sentence that says several things gives several requirements.
- A sentence that changes or completes a requirement of the section keeps its ID: `update_requirement` with the sentence as it reads now as `quote`, and with a new `statement` when the meaning changed. When a requirement of another section says the same already, `add_requirement_source` gives it this one as a source.
- An example or a case with concrete values is a criterion of the requirement it shows. A value inside a rule belongs to the statement.
- What one entity does to another goes into `edges`, a state it enters into `transition`, and a typed property or a value into the `attributes` of the entity, beside the requirement.
- An entity exists only for what a statement is about. "The system" is the product, not the topic of the page. "It" and the page's own noun are the `primarySubject`, where a goal names one.
- A new entity can come in the same call, and the call can use its name in place of an ID. When its name is that of another entity and a word like module or service, give it a `note` that says how the two differ.
- Record what the sentences say, also when two sections disagree.

When a sentence is hard to record, `load_skill` with `extraction` brings the whole method.

<!-- left -->
### What the edit left

<!-- moved-here -->
<!-- Alignment moves such an anchor without a placement goal, so somebody has to look (docs/compiler/alignment.md#what-applies-and-what-is-proposed). -->
- `moved here`: the sentence of these requirements moved into this section word for word, and their quotes stand. Read it in its new place. When it speaks of something else now, send `update_requirement` with the new `statement` and `entities`, and update or delete its criteria. Otherwise leave it alone.

<!-- moved-away -->
- `moved away`: the section it names looks after them.

<!-- stale -->
<!-- The three outcomes of the stale anchor contract (docs/compiler/goals/reconcile-section.md#tools). -->
- `stale`: the quoted sentence is gone. When the section says it in other words, send `update_requirement` or `update_criterion` with the ID, the `section`, and the sentence as it reads now as `quote`, and with a new `statement` when the meaning changed. When it says it no more, send `remove_requirement_source` or `delete_criterion`. Criteria under `the same sentence` follow their requirement, unless its `statement` changes.

<!-- derived -->
<!-- An agent reworded a requirement, and two criteria under it went stale with the commit (docs/compiler/model/criterion.md#lifecycle). It had them in front of it and needed two more calls. -->
- A criterion marked `derived` was written for the `statement` above it. When you send a new one, send `update_criterion` for the criterion in the same call, with its old words when they still hold.

<!-- lost -->
- An entity or an attribute that lost its sentence can be renewed with `upsert_entity`. No gate waits for that.

<!-- mark -->
### The mark

Each section gets one mark: `coverage` in its entry, or `set_coverage`. It is `covered` when a requirement or a criterion quotes the section. Only a text that states nothing is `non-normative`, e.g. one that leads to the sections below it, with a `note` that says what it is for. "It states a fact, not a requirement" is no such note.

The gate holds when the section has its mark, every `stale` line is settled, every quote stands in its section, and every new sentence is accounted for: by a quote you send, or by the `note` of the mark, which repeats the sentence and says why it states nothing.

E.g. a whole batch in one call of `done`:

```json
{"summary": "read the new text about holds", "edits": [
  {"section": "docs/orders.md#/orders/holds",
   "requirements": [{"statement": "An order is held for at most 14 days.", "quote": "Nobody holds an order for longer than 14 days.", "entities": ["ent:order"]}],
   "coverage": "covered", "justification": "The new sentence is a requirement."},
  {"tool": "update_requirement", "arguments": {"id": "req:orders-6", "section": "docs/orders.md#/orders/holds", "quote": "A held order is not billed."}}
]}
```
