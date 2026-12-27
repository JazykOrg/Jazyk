# derive-criteria

The goal writes the [criteria](../model/criterion.md) of one entity's requirements: the
observable evidence each requirement is met, which [bind](../../consumers/bind.md) turns
into tests. Extraction already recorded the criteria the documents state (test cases,
examples, thresholds); this goal reads the requirements that still have none, or whose
statement changed since their criteria were written, and completes them. It first links existing prose that states the observable
condition and outcome, including the requirement's own quote. Rephrasing that
observation as a test does not require a new sentence in the documents. Only
criteria with no supporting passage enter as derived facts with proposals.

## Created when

One goal per entity in the generation scope, `g:derive-criteria:<entity id>`, derived
when the selected document set has a nonempty `source` selection
([project settings](../project-settings.md)) and the entity has a requirement that:

- carries no criterion, or
- carries a derived criterion marked `stale` because the requirement's statement
  changed since the criterion was written ([criterion fields](../model/criterion.md#fields)).

Work is computed, never stored ([what needs building](../graph.md#what-needs-building)):
both conditions are read from the graph at every derivation. A requirement that a
[link settles](../trace.md#what-a-link-settles) is not listed: nothing will bind it.

A requirement with no criterion that waits on an open question is not listed: an open
`invented-choice`, or an open `contradiction`, `decision`, or `ambiguity` with a prompt,
names it (the condition the [`open-question`](#gate) verdict stands on). It keeps no
criterion until the answer, and the goal derives for it again once the question closes.
Listing it would re-open a goal a session just resolved honestly, with the same change,
until the [reopen cycle](../reconciler.md#parked-and-failed) parked it and the build
ended `incomplete` (a local model on f2 parked two entities this way).

The `change` carries two id lists, `none` (no criterion yet) and `revised` (a derived
criterion gone stale); the `cause` is the newest local journal entry that changed one of
those statements, when this machine's journal holds it. Up to four goals
share a batch ([batching](../reconciler.md#batching)), within the context budget, and
the changeset's mutation budget grows by three per listed requirement
([budgets](../sessions.md#budgets)). A batch that packed twelve entities' goals
against one budget once failed three of them unstaged; one goal per batch then cost a
session per entity, seventeen sessions for seven entities on one build, most of them
spent on the same fixed opening. A set without source mapping derives none:
stated criteria still enter through extraction. Nothing there binds to a criterion, so
a requirement without one is no finding ([checks](../compilation.md#checks)).

## Readiness

- In `manual` mode the goal is `blocked {on: release}` until the generate
  [release](../control-plane.md#the-generate-release) lands. Compiling documents writes
  the criteria the documents state and derives none.
- `jazyk gen` and a workflow's `bind` or `generate` action are that release. Each works
  the `derive-criteria` goals of its own targets first
  ([command](../../consumers/gen.md#command)).
- Tier 4: a released goal is ready when the
  [sources](../reconciler.md#sources-of-a-goal) of its entity are extracted.
- `bind` on a requirement waits for at least one criterion on it and for its entity's
  `derive-criteria` work to finish. See [tiers](../reconciler.md#tiers).

## Gate

`mark_goal_done({goal, justification, evidence})` carries one entry per requirement the
`change` listed: `{id, criteria: [crit ids], verdict: complete | stated-only | open-question}`,
under `requirements` (`bad-evidence` for another shape). A listed requirement without an
entry is refused (`criteria-unjudged`), naming it.

- `complete`: at least one criterion is staged or recorded on the requirement
  (`criterion-missing` otherwise), and no staged criterion has the same normalized text
  as the requirement's statement (`criterion-restates` otherwise).
- `stated-only`: the documents' own criteria cover the requirement and the session
  added none; at least one criterion exists (`criterion-missing` otherwise).
- `open-question`: the requirement's evidence depends on a value the documents do not
  give, or give twice, and an open diagnostic with a prompt names the requirement: an
  `invented-choice` staged here for a value nobody stated
  ([invented choices](../../consumers/gen.md#invented-choices)), or a standing
  `contradiction`, `decision`, or `ambiguity` whose prompt already carries the
  question (the 21 versus 30 day deadline is that case; filing a second question
  would be a twin; `unbacked-question` otherwise). The requirement keeps
  no criterion until the answer; `bind` stays blocked on it.
- Every verdict requires that no criterion remaining on the requirement is stale
  (`criterion-stale` otherwise). Read stale criteria against the revised requirement.
  Refresh each criterion that still applies with `update_criterion`, passing its id
  and current or corrected statement, even when the wording stays the same, or
  replace or delete it. Citing an existing criterion in
  evidence does not refresh it. An `open-question` verdict also removes stale
  criteria so the unanswered requirement does not reopen the same goal.
- Every derived criterion staged carries `from` naming the requirement, `reasoning`, and
  a ratification proposal sentence toward the requirement's section
  ([ratify](./ratify.md)).

## Hints

- `requirements: <n> (<m> without criteria, <k> revised)`.
- For each listed requirement: id, statement, transition, and the criteria it
  already has (id, kind, one line).
- `examples nearby: <section refs>`: sections of the requirement's document titled
  Examples, Test cases, or holding a table or a code block with values, which extraction
  may have left for this goal.
- `skill criteria`.

## What the model sees

The entity as a stub, each listed requirement in full with its criteria under it, and
the source section of each listed requirement in full, once per section: the values a
criterion needs live there, and a session that had to fetch them spent one to nine
`read_section` rounds before its first criterion (every criteria session of one f2
run did). A section past the loaded set's budget arrives as a handle. The contract paragraph is
`goals/prompts/goals/derive-criteria.md`.

## Tools

`inspect_input` reads a selected file's byte identity and processing decision without parsing it.

The `derive-criteria` toolset ([toolsets](../tools.md#toolsets)):

- The [read tools](../tools.md#read-tools): `load`, `expand`, `unload`, `graph_status`,
  `search`, `read_section`, `get_entity`, `get_view`, `diagnostics`.
- The [goal tools](../tools.md#goal-tools): `mark_goal_done`, `mark_goal_failed`,
  `load_skill`, `done`, and [`report_feedback`](../tools.md#feedback-tool).
- `upsert_criterion({requirement, statement, kind, measure?, given?, when?, then?,
  entities?, section?, quote?, provenance?})`: a stated criterion carries `section` and
  `quote`; a derived one carries `provenance: {derived: {from: [req id], reasoning}}` and
  the proposal follows at commit.
- `update_criterion({id, statement?, kind?, measure?, given?, when?, then?, entities?, section?, quote?})`.
- `delete_criterion({id, reason})`.
- `report_diagnostic` (`invented-choice`, `ambiguity`).

`list_views` and `list_diagram_suppressions` inspect authored diagrams and decisions.
