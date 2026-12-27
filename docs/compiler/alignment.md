# Alignment

Alignment is the step between [parsing](./parsing.md) and the
[dirty set](./reconciler.md#dirty-set). It matches the fresh section trees against the
stored ones, classifies every change, and carries each anchored node (a requirement's
`source`, an entity's `mentions`) to the section that now holds its text. Criteria, quoted
attributes, and questions [go along](#what-goes-along). It runs in two passes: a
deterministic pass that applies what is certain and proposes the rest, and a
[`place-anchors` goal](./goals/place-anchors.md) that decides the proposals. Only then does
[ingest](./compilation.md#a-build) run.

Without alignment, a section that moved and changed one word is a removal plus an
addition: every statement sourced from it becomes a stale anchor, and the
`reconcile-section` goal must re-record each one from scratch. Alignment keeps the ids,
keeps the provenance, and tells the session what actually happened.

## The deterministic pass

Inputs: every document's entry in `sources/` (its sections as the graph last reflected
them) and the fresh parse of every matched file, all documents at once. A document whose
content hash in `local/build.yaml` is unchanged drops out whole.
A section whose reference and identity (below) are unchanged drops out. Matching is global: a
section that left one file for another is a move, not a removal.

### Fingerprints

Each remaining section is fingerprinted on demand (nothing new is stored):

- identity: the title plus the whitespace-collapsed body, for exact matching. Unlike
  the raw `hash` it survives a heading level change and trailing blank lines, which
  move no statement.
- tokens: `raw` without its heading line, lowercased, punctuation stripped, whitespace
  collapsed (the same normalization requirement statements use).
- shingles: the set of word 3-grams over the tokens. Shorter bodies use the whole token
  list as one shingle set.
- the title slug, the document, and the parent reference.

### Phases

Each phase consumes its matches. A section is matched at most once.

1. Exact. An old and a new section with the same identity. Same reference →
   `unchanged`. New reference → `moved`. When several candidates share an identity,
   the pairing prefers the same document, then the same parent, then the nearest
   sibling `order`, so two identical sections that both moved pair one to one. A code
   block without a record is `unchanged` with the section that holds it, whose text
   includes it. Records of an older version lack such blocks.
2. Same place. An old and a new section with the same document and reference but a
   different identity → `edited`, with the similarity recorded. A heading renamed in
   place is `edited` too: an old and a new section in the same document with the same
   parent (or a parent that itself renamed in this pass), the same `order`, the same
   whitespace-collapsed body, and a different title. Its reference changed with its
   slug, so the pair is recorded as a rename, and the anchors under the old reference
   follow it mechanically ([what applies](#what-applies-and-what-is-proposed)). A
   renamed parent heading is this case for the parent (its title changed) and an exact
   move for each child. A section with a new title and a new body at the same place
   is not a rename; it falls through to the fuzzy phase.
3. Fuzzy, over what remains. Splits and merges come first because they are one-sided
   containments, and a half would otherwise pair with its whole as a move:
   - `split`: one old section whose shingles are covered at or above the split
     threshold (`0.6`) by two or more new sections (remaining or
     `edited`). Parts are taken by descending containment in the old, each at least
     `0.3` contained, and each further part must add at least `0.2` of the old's
     shingles the earlier parts did not cover (the guard that keeps a moved section
     with a loosely similar neighbor from reading as a split),
   - `merged`: the mirror, one new section covered by two or more old sections under
     the same rules,
   - `moved`: every remaining old section is scored against every remaining new
     section. The score is the Dice coefficient over shingles, plus `0.15` for the
     same title slug, `0.05` for the same document, and `0.05` for the same parent,
     capped at `1.0`. Pairs at or above the move threshold (`0.5`) are taken greedily
     by descending score, one to one, the rule git uses for rename
     detection. A pair with the same title slug whose coefficient alone reaches the
     threshold is `carried`: a section that keeps its title and at least half of its text
     is the same section, wherever it stands now,
   - what remains: old → `deleted`, new → `added`.

The result is one operation per section: `unchanged`, `edited`, `moved`, `split`,
`merged`, `deleted`, or `added`, each with its similarity where one applies. The two
thresholds and the candidate cap below are registry constants
([budgets and thresholds](./graph.md#budgets-and-thresholds)), not settings.

### Anchor relocation

Section matching supplies candidates and order. The quote decides. An anchor is a
requirement's `source`, or an entity mention of its own: a mention that coincides with a
requirement's source was derived from it at commit and follows the requirement wherever
it is placed. For every anchor in an old section that is not `unchanged`:

- look for exact quote hits in the matched sections, the original document, and other
  documents. A hit is a candidate with `quoteLocates: true`. The search is
  whitespace-insensitive, like the [gates](./graph.md#validation-gates), so a quote
  rewrapped across lines in another file still locates,
- score sections without a hit by their best fuzzy window, the span whose tokens hold the
  longest common subsequence with the quote's tokens, scored as that length over the
  quote's length, with the matched window recorded as `nearest`. A sentence can only
  have moved into text the edit wrote. So windows are taken over the matched sections,
  over the anchor's own section, and in the other sections of the old section's document
  over the sentences the edit added or changed,
- a section without a hit is a candidate only when one of these sentences is a version of
  the quote: the two share at least half of their telling words, the
  [measure of the trace](./trace.md#status). Common words such as `the` and words of one or
  two letters tell nothing. An agent once had to place "The end time is after the start
  time." because a changed sentence elsewhere shared `the`, `is`, and `time` with it. The
  anchor's own section needs no version. Once that section is gone, the sections it was
  matched with need none either. One deleted section once asked for eighteen placements,
  over words such as `its` and `when` in sections that the same edit had changed,
- everywhere else only a quote hit counts. A fuzzy window in text that stood there
  before, or in an unrelated document, is noise, and scoring every section of every
  document against every anchor is a cost with no signal behind it. The removal of one
  feature once asked for five placements in sections nobody had edited, over words such
  as `by default` and `reminder fires`.

A candidate scoring under `0.3` is discarded. Candidates are ordered by descending
similarity. At equal similarity, matched sections come first, then other sections
in the original document, then sections in other documents. Candidates with the same
score and location priority sort by section reference. The session sees at most three
candidates per anchor (`alignment-candidates`). The outcome per anchor is a
relocation (`anchor`, `from`, `to`, `quoteLocates`, `similarity`, `nearest`),
nothing when it [stays in its section](#what-applies-and-what-is-proposed),
or `homeless`.

### What applies and what is proposed

- Exact moves apply mechanically: the anchor's `section` (and `doc`, for a move across
  files) is rewritten, the quote is untouched because it still locates, coverage
  carries to the new reference, and nothing is dirty. The rewrites are journaled as one
  `align` entry per build. An `unchanged` section keeps its coverage the same way, so
  a heading level change or a trailing blank line dirties nothing.
- A rename moves anchors without a pending placement to the new reference and
  journals the rewrite in the same `align` entry. An anchor with a pending
  placement keeps its previous source until the placement is decided. A quote
  from the unchanged body still locates. A quote taken from the old heading
  surfaces as a stale anchor. The renamed section is dirty (`section-dirty`,
  outcome `edited`) and the `reconcile-section` session marks coverage again.
- A carried move is an edit at a new place. Its anchors move to the new reference in the
  same `align` entry. The section is dirty like an edited one, with the diff against its
  old text. A quote that no longer locates there is stale, and the section's own goal
  re-records it with the `nearest` text beside it. An anchor whose sentence went to
  another section follows the rules below. A page split that reworded five
  of thirteen sentences once asked an agent for twelve placements, and every one went to
  the section of the same name.
- A sentence that moved word for word takes its anchor along. No other section held the
  quote before the edit, and exactly one section holds it now. The anchor moves to that
  section in the same `align` entry, and nobody is asked. The section is dirty, because the
  edit wrote the sentence into it. Its own goal names the requirement as
  [moved here](./goals/reconcile-section.md#hints), so its reader checks the statement among
  its new neighbors. Editing this documentation once asked for thirteen placements, and
  each of them had exactly one such section. Three cases stay a proposal, because the
  sentence can be another one:
  - Another section held the quote before the edit, or several hold it now.
  - The anchor's own section says a version of the quote that it did not say before. Two
    sections can have traded values, e.g. "The limit is 5." and "The limit is 10."
  - The quote has fewer than three telling words (`alignment-telling-words`), e.g.
    "Default: 10 minutes." It can stand anywhere by chance.
- A sentence that was reworded on its way takes its anchor along when only one section can
  have it. No section holds the quote word for word, the anchor's own section says no version
  of it any more, and the edit wrote a [version](./trace.md#status) of it into exactly one
  section. The anchor moves to that section in the same `align` entry, and nobody is asked.
  The quote is stale there. The section's own goal re-records it, with the `nearest` text
  beside it ([hints](./goals/reconcile-section.md#hints)). A placement would ask a question
  with one possible answer, and that goal asks for the new quote anyway. An agent that
  reworded one sentence while it moved it once needed a batch of its own before it could read
  the page. Alignment looks in the anchor's document and in the documents its section was
  matched in. Three cases stay a proposal:
  - Several sections say a version of it now.
  - The section said a version of it before the edit. Its own facts can stand for the
    sentence there.
  - The quote has fewer than three telling words.
- A section that only lost sentences to other sections stays read. Each sentence it lost
  stands word for word in a section that the edit wrote it into, no other section had it
  before, and the rest of the text is as it was. The section keeps its coverage and is not
  dirty, so no goal asks anybody to read it again. Gathering the defaults of a page in one
  section once cost an agent a batch of three sections in which nothing was left to do. The
  section is dirty all the same in these cases:
  - It had no coverage, or nothing is left of its text.
  - An anchor in it waits for a placement, or a quote in it no longer locates.
  - It is `covered`, and no requirement or criterion quotes it any more.
  - The edit deleted a sentence of it. What is left can depend on that sentence.
  - Neighbors it lost have fewer than three telling words together, so where they went is
    not certain.
- An anchor whose quote still locates under its own reference has not moved, whatever
  happened around it (an `edited` section, or the half of a `split` that kept its
  heading): no proposal, and the dirty section's ingest sees it as an extracted
  statement as usual.
- An anchor whose best candidate is its own section has not moved either. Its sentence was
  edited where it stands, so there is nothing to place and no proposal. The anchor is stale
  in its section. The section's own `reconcile-section` goal re-records it, with the
  `nearest` text beside it ([hints](./goals/reconcile-section.md#hints)). A quote that
  another section holds word for word is the exception: the sentence can have moved there.
  Two quotes that had each gained a clause once cost an agent a
  placement batch of its own before it could read the first changed section.
- Every other relocation with at least one candidate is a proposal. It is one of the cases
  above, an anchor whose own section still says a version of the quote while another section
  fits it better, or a quote whose section is gone and whose matched sections only share
  some words with it.
  The section itself is dirty by its hash, as always; the proposal concerns where the anchor
  belongs and whether its statement must be re-judged.
- A homeless anchor with no candidate stays stale while its old section exists.
  A pending placement protects its exact source location. When the section is gone
  and no placement is pending for that location, the [sweep](./graph.md#the-sweep)
  removes the location. The requirement survives while it has another source or
  independent provenance. Reconcile replacement prose against the surviving facts.

Pending placements travel with the graph in `graph/alignment.yaml`. Each records
the anchor, old location, verbatim quote, historical excerpt, and candidate evidence.
A structured
[MCP opening](../frontends/mcp.md#compilation-over-mcp) also shows current text at
the original reference when that section survives. The source section tree can
advance at intake. Pending placement evidence protects the exact old source during
the sweep, including on a fresh checkout with no local run files.

A later edit refreshes pending candidates from the current sections. It follows
section matches through the new edit. An earlier candidate counts while the text that made
it one still stands. What the new edit wrote in the original document and exact quote hits
anywhere join them. The old location, quote and historical excerpt stay fixed.
An anchor that locates again at its old reference clears its proposal, and so does
one that fits its own section best again. A fresh search with no candidate clears
protection and ordinary stale-source rules apply.
Placement or orphaning clears the exact decided source.

A question that has one possible answer by then is answered in the same step. Its anchor
moves like [any sentence that moved](#what-applies-and-what-is-proposed), and what quotes
the sentence [goes along](#what-goes-along). All of this holds:

- The quote has at least three telling words, and the anchor's own section says no version
  of it any more.
- Exactly one section holds the quote word for word. Or none does, and exactly one section
  says a version of it, in the anchor's document and in those of its candidates. That one is
  a candidate.
- No other anchor in that section quotes a version of it. What stood there before the edit
  that asked is not known any more, so a fact of its own can stand for the sentence.

A version before these rules once left 72 questions in a project, in front of all its other
work. Any other pending source requires an explicit placement, even when a candidate
section moves mechanically again.

A placement is about one source of one node, and it goes when that source goes:

- An edit that deletes the node, removes the source, or records its quote anew takes the
  placement along.
- A merge hands the placement to the node that took the source over.
- A [revert](./follow-ups.md#undo) that puts the source back makes it pending again.
- A load leaves out a placement whose source no node holds, e.g. after a git merge.

On an older checkout, local pending proposals remain readable and enter the
canonical record on the next save. If two Git branches change that record
incompatibly, the merge reports a conflict.

### What goes along

A criterion's `source`, a quoted attribute, and a diagnostic about a section are no anchors
of their own. A placement never asks about them.

- An exact move, a rename, and a carried move take them to the new reference. A sentence
  that moved takes them to its section, word for word or reworded.
- A criterion or an attribute that quotes the same sentence as its requirement follows the
  requirement: to its placement and to its new quote. Nearly every criterion of a real
  project does. When the same edit changes the requirement's `statement`, a criterion it
  does not revise stays behind, because its evidence was written against the old one.
- A quote of its own goes to the section that holds it word for word. A matched section
  comes first, then another section the edit wrote, in its own document before the others.
- A quote that no section holds stays while its own section stands. When that section is
  gone, the quote goes to the section that took its requirement from there, and it waits
  while that requirement waits for a placement. When nothing took the requirement, the quote
  goes to the matched section.
- A criterion whose quote does not locate where it ended up is a stale anchor of that
  section ([created when](./goals/reconcile-section.md#created-when)).
- When its section is gone and nothing took it over, the [sweep](./graph.md#the-sweep)
  removes the criterion or the attribute, and the commit's reply names it.
- A diagnostic keeps its subject when nothing took the section over.

Renaming a heading once deleted every quoted criterion of its section, and the tests bound
to them lost what they were evidence for.

Anchor relocation: The Reconciler uses anchor relocation and placement to preserve the sources of facts when sections move or change.

## The place-anchors goal

One `place-anchors` goal per document holding proposals. The model sees each anchor's
previous location and wording, its new candidates and their wording, and decides per
anchor:

- `place_anchor` moves the source to the section that states it. An explicit
  `reevaluate: true` or a quote that no longer locates records pending
  reevaluation for the exact replacement source. The owning `reconcile-section`
  goal reads that anchor as stale and re-records, revises, or deletes the fact
  under its [gate](./goals/reconcile-section.md#gate). Unchanged sibling sources
  stay available as context. Completing the owning goal clears that source's
  reevaluation, while independently flagged sources still owe their own review.
- `orphan_anchor`: the statement is no longer made anywhere. The anchor stays a stale
  anchor on its old document.

The session only places anchors and sets their state. Extraction, revision, and deletion
stay with `reconcile-section`; judgment stays with the review goals. A
[conversational edit](./tools.md#conversational-graph-edits) can decide a pending
placement with the same two tools, without the goal. The page
[place-anchors](./goals/place-anchors.md) states exactly what the model sees.

The `place-anchors` goals sit in [readiness tier 0](./reconciler.md#readiness), all
documents at once: placing anchors needs no vocabulary from the roots, and every ingest
session benefits from seeing the anchors in their new place. A document with pending
proposals blocks its own `reconcile-section` goals until the `place-anchors` goal
commits; a `place-anchors` goal this build parked parks the document's ingest with it. A build with
no proposals derives no `place-anchors` goal, so a no-op rebuild still makes zero LLM
calls. The store never reaps an anchor named by a pending proposal:
[garbage collection](./graph.md#garbage-collection) waits for the decision.

## Opaque inputs

A blob participates in change detection by its envelope hash and stable file
reference. Alignment never searches its generated context as a quote home or
matches its contents as prose. A referring sentence remains anchored in its
authored document even when repeated in an input envelope.

## Independent requirement anchors

Alignment tracks every requirement source separately. Moving or orphaning one
location preserves all other locations on the requirement. A multi-sentence quote
locates as one contiguous whitespace-insensitive passage within its section.
