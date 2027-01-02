# The rejudge-pair goal

`rejudge-pair` judges two requirements that an open finding ties, when nobody has judged
them as they are now. The session owes exactly one verdict: duplicate (merge the two and
union their sources), contradiction (the finding stands, or a new one says what conflicts
now), or consistent (the finding lapsed and is resolved). A finding whose other subject
died is settled the same way.

Most findings never need this goal. [`review-entity`](./review-entity.md) reads every new
or changed statement beside the others on its entities. It finds the conflicts and the
repetitions, and it settles the findings on the statements it reads. This goal is for the
findings that no review will read ([pairs](../reconciler.md#pairs)).

- Class: compile. Mandatory. Readiness tier 2.
- Unit: one pair. Goal id `g:rejudge-pair:req:a~req:b`, the smaller id first, e.g.
  `g:rejudge-pair:req:orders-6~req:payment-9`.
- Skill: [`judgment`](../skills/judgment.md).

## Created when

Work is computed, never stored ([what needs building](../graph.md#what-needs-building)).
Two findings derive the goal:

- An open `contradiction` or `duplicate-requirement` diagnostic ties two requirements, and
  no [`pairs/` decision](../jazyk-folder.md#graphdecisionskindidyaml) holds both statements
  as they are now. A diagnostic ties the first requirement it names, by id, to each other
  one.
- A requirement survived the deletion of the other subject of such a diagnostic
  (`node-deleted`). The goal shows the dead subject marked `(deleted)`. The session resolves
  the diagnostic when the finding died with the requirement, or refiles it against the
  surviving statements. A diagnostic left with no existing subject at all is settled by the
  store at commit (`settle-diagnostics`, [journal](../graph.md#journal)).

No goal derives while a review is due on an entity of a living side. That review lists the
finding and settles it. So an edit of one side of a known conflict opens one review, and no
pair beside it.

These judge a pair and write its decision, with the statement hashes of both sides:

- A verdict on this goal.
- Filing the finding, in a session or in a conversation. Whoever files it has read both
  statements.
- A [review](./review-entity.md#gate) that lets the finding stand.
- A [consolidation](./consolidate-requirements.md) that found the two distinct.

A statement that another commit changed since the session opened does not count as judged. A
diagnostic that a person or an older version left without a decision gives the goal once.

E.g.:

```yaml
g:rejudge-pair:req:orders-6~req:payment-9:
  kind: rejudge-pair
  class: compile
  mandatory: true
  target: req:orders-6~req:payment-9
  unit: pair
  change: {findings: [diag:contradiction-3], changed: [req:orders-6],
           shared: {entity: ent:order}}
  cause: {generation: 413, mutation: 2, via: quote}
  state: open
```

`changed` names the sides that a local commit has written since they were last read. The
cause is the earliest of those commits, and a finding without one has no cause.

```yaml
# Jazyk decision: two requirements judged against each other. Written by jazyk.
# yaml-language-server: $schema=https://jazyk.org/schemas/pair.json
id: req:orders-6~req:payment-9
verdict: diagnosed
statements:
  req:orders-6: 9f2c41aa07b3d118
  req:payment-9: 41d0e7c2b9aa6f30
```

The verdict is `diagnosed` when the finding stands, `consistent` when the two agree, and
`distinct` after a consolidation. The hash ignores case and punctuation. A decision goes
when a side changes in substance. It also goes when no open finding ties the pair any more,
except for `distinct`, which [consolidation](./consolidate-requirements.md) asks again. Older
versions of Jazyk kept a decision for every pair they compared. Those go with the first
commit.

## Readiness

- Tier 2: ready when the sections both sides come from are extracted
  ([sources of a goal](../reconciler.md#sources-of-a-goal)). A statement still being
  extracted is not worth judging. Unfinished work elsewhere in the set holds no pair.
- Pairs that share a requirement or an entity batch together
  ([batching](../reconciler.md#batching)).

## Gate

`mark_goal_done({goal, justification, evidence})` carries `evidence` naming the verdict
for the pair. A contradiction may name its carrying diagnostic:

```yaml
evidence: {verdict: consistent}
evidence: {verdict: duplicate}                                  # staged merge of the pair
evidence: {verdict: contradiction, carried_by: diag:contradiction-3}
```

The harness validates the claim over the store plus what the session has staged, and
refuses a false one naming the rule:

- `verdict` is one of `duplicate`, `contradiction`, `consistent`, handed as
  `{verdict}` or bare. A claim without one is `bad-evidence`.
- `duplicate`: a `merge_requirements` on the two ids is staged (`duplicate-unbacked`).
- `contradiction`: an open `contradiction` diagnostic naming both ids is staged or
  recorded, or `carried_by` names an open diagnostic that already states the conflict
  (`contradiction-unbacked`):
  - A `contradiction` that names one side. The same threshold conflict across several
    pairs is one finding.
  - A [`question`](../trace.md#questions-in-sync) about one side, or about the section it
    is quoted from. A person is already asked. A compile once filed a conflict that the
    coding agent had asked about, and the person got both.
- `consistent`: the open `contradiction` or `duplicate-requirement` diagnostic on the
  pair is resolved in this session (`pair-diagnostic-open`). A consistent verdict is a
  claim that the finding lapsed, and the diagnostic must say so. A diagnostic that names a
  third statement does not say which of them conflict, so `consistent` is accepted beside
  it.
- A pair with a subject marked `(deleted)`: the diagnostic naming it is resolved in this
  session, refiled or not (`dead-subject`).
- The justification is present. Brevity is the contract's demand and the journal
  records it beside the goal ([journal](../graph.md#journal)).

`done` runs the same gate over every goal in the batch and the per-mutation gates on
what was staged ([validation gates](../graph.md#validation-gates)): `report_diagnostic`
subjects exist, a prompt's `old_text` locates in the section it names, a
`delete_requirement` carries a reason. Staging nothing is a correct outcome when the
finding stands.

A batch of pairs settles in one call: `settle_pairs({verdicts: [{goal, verdict,
justification, ...}]})` takes one entry per goal (`consistent`, `duplicate`,
`contradiction`, or `resolved`), stages the diagnostic the verdict carries or resolves
the pair's open one. A duplicate stages a merge. Each entry marks its goal done
under the same gate, with the justification
and evidence recorded per goal. An entry the gate refuses is reported with the rule
and the repair while the other entries land
([goal tools](../tools.md#goal-tools)).

The gate verifies completeness, not correctness: it checks that a verdict with a
justification exists per pair; it cannot know a `consistent` verdict is true. Verdict
quality is the skill's demand and a benchmarking concern
([judgment](../concepts/judgment.md)). `mark_goal_failed({goal, reason})` is for a pair
the session cannot honestly decide: a quote that contradicts its own statement in a way
no `update_requirement` can repair without re-extraction, or two statements whose
documents changed under the session. A failed goal becomes a `goal-failed`
[diagnostic](../model/diagnostic.md) whose subjects are the two requirements.
The failure blocks the pair and holds convergence while it applies.
Qualifying changes in evidence can reopen the pair under
[parked and failed](../reconciler.md#parked-and-failed).

## Hints

Computed by the harness and rendered under the goal block:

- Why the pair exists: `tied by diag:contradiction-3; req:orders-6 changed in g413; shares
  ent:order`, or `req:payment-9 (deleted in g413); diag:contradiction-3 names it`.
- Whether the two quote the same document: merge duplicates regardless of source document.
- The open diagnostics naming either side, and whether each is on the pair or on one side.
- The open questions about a section that either side is quoted from, and that
  `carried_by` may name one.
- `load req:<id>` for both sides.
- `skill judgment`, and what each verdict does to the finding. `contradiction` lets a
  standing contradiction stand, `duplicate` resolves the finding with the merge, and
  `consistent` is wrong while it stands. When every such finding names a third statement
  too, `consistent` is right if the conflict is with that one.

## What the model sees

The session prompt is [assembled](../sessions.md#the-prompt) like every session's: the
agent contract, the active skills, the project block, the goals block, the loaded set.
The goal block carries the contract paragraph from
[`prompts/goals/rejudge-pair.md`](./prompts/goals/rejudge-pair.md):

- Ground the verdict in the quotes as much as in the statements, and repair a drifted
  statement first.
- Decide exactly one verdict. A shared topic is insufficient evidence of equivalence.
  Different behavior for one subject contradicts, it does not duplicate.
- Merge equivalent requirements and retain their sources, whatever documents they quote.
- File a contradiction with severity `error` when no reading lets both hold and `warning`
  otherwise, with one `edit` option per side when the repair is enumerable.
- Resolve a lapsed diagnostic and refile one that names a dead subject.
- When in doubt keep both and file. Several verdicts go in one `settle_pairs` call.

Then the change in one line, the gate in one line, and the hints.

The `judgment` skill is active from the first round: the three verdicts, the review
asymmetry, prompts, findings, severity, verdict quality
([the review asymmetry](../concepts/judgment.md#the-review-asymmetry)).

The initially loaded set for the batch holds:

- Both requirements in full: `statement`, quote, section, entities, edges, transition,
  `confidence` and `reasoning`.
- The shared entity as a stub (name, one definition line, stereotype, edge count).
- The open diagnostics naming either requirement, each with its rule, severity,
  message, and subjects, `(deleted)` where a subject is gone.

A requirement loaded once serves all its pairs of the batch.

E.g.:

```
## Goals
- [g:rejudge-pair:req:orders-6~req:payment-9] mandatory
  [contract paragraph]
  Change: findings: diag:contradiction-3; changed: req:orders-6; shared: ent:order (g413 via quote)
  Gate: a verdict for the pair in evidence; for an acting verdict, the mutation or diagnostic that carried it
  Hints: tied by diag:contradiction-3; same document: false; skill judgment

## Loaded (4.2k of 96k chars)
- req:orders-6    full   docs/orders.md#/orders/holds
- req:payment-9   full   docs/payment.md#/payment/holds
- ent:order       stub (definition only)   [7 requirements loadable: h:ent:order:requirements]
skills: judgment (active); extraction, flow-views, structural-views, abstraction, conformance (load_skill)
```

`jazyk preview <goal>` renders the prompt before it is spent
([preview](../sessions.md#preview)).

## Tools

`inspect_input` reads a selected file's byte identity and processing decision without parsing it.

The `rejudge-pair` toolset ([toolsets](../tools.md#toolsets)):

- The [read tools](../tools.md#read-tools): `load`, `expand`, `unload`, `graph_status`,
  `search`, `read_section`, `get_entity`, `get_view`, `diagnostics`.
- The [goal tools](../tools.md#goal-tools): `mark_goal_done`, `mark_goal_failed`,
  `load_skill`, `done`.
- `settle_pairs({verdicts: [{goal, verdict, justification, severity?, message?,
  reasoning?, prompt?}]})`: the batch claim, one entry per pair. `consistent` marks
  the goal done; `duplicate` merges the pair, returns the survivor ID, and marks
  the goal done;
  `contradiction` files `contradiction` with the entry's `severity`, `message`, and
  `prompt`, resolves a `duplicate-requirement` that names only the two, and marks, or,
  when an open `contradiction` already names both sides,
  lets that one carry the verdict with no second filing and no `severity` or
  `message` required (the hint names it); an entry may also name `carried_by`, an
  open contradiction on one side that states the same conflict (one threshold against
  three statements of the other document is one finding), or an open question that already
  asks about it, and that one carries it; `resolved` resolves the pair's open
  diagnostic and marks. The
  session prefers it when it holds several verdicts; `mark_goal_done` still serves a
  single pair.
- `update_requirement({id, statement?, ...})`: repair a statement that drifted from its
  quote before judging. A call that only changes the `statement` passes `id` and
  `statement`; `section` and `quote` re-anchor the provenance and are for a quote that
  itself must move.
- `merge_requirements({keep, absorb, reason})`: merge equivalent obligations,
  retaining their sources and redirecting the absorbed requirement.
- `delete_requirement({id, reason})`: remove a requirement that independently
  fails to state a valid obligation.
- `update_entity({id, add_aliases})`: a wording the pair's quotes settle (plot.md's
  `Nessa` against characters.md's "Dot has called her Nessa since she was six") lands
  as an alias here instead of waiting for the entity's next review.
- `report_diagnostic({rule, severity, subjects, message, reasoning, prompt?})`, rules
  `duplicate-requirement` and `contradiction`.
- `resolve_diagnostic({id, reason})`: a pair diagnostic whose condition lapsed, or one
  naming a dead subject.
- [`report_feedback`](../tools.md#feedback-tool).

Pair sessions can add supported entity aliases. Coverage belongs to extraction.
The error asymmetry governs every verdict: a wrong delete destroys information, a missed duplicate only
leaves a finding for the next build. A contradiction or duplicate found against a
statement the batch did not pair is filed with `report_diagnostic` all the same,
provided the evidence is in quotes the session has read.

## Duplicate consolidation

A `duplicate` verdict calls `merge_requirements`. Union all sources and reconcile
criteria, edges and transitions. Keep one immutable id and redirect the
loser. Cross-document repetition supplies another location on the same obligation. The
merge [ends the finding](../model/diagnostic.md#lifecycle-and-triage) that tied the two.

`list_views` and `list_diagram_suppressions` inspect authored diagrams and decisions.
