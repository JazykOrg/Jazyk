# The diagram-coverage goal

Review one area's visual explanation once its sections are extracted and its structure
settles. The model loads its facts and existing diagrams, chooses a useful kind, and saves
an authored diagram or a reasoned suppression. Diagrams are updated in the background
and can lag the documents. No goal waits for a review. Explicit obligations cannot
be silently suppressed. The [plan](../../../plans/authored-diagrams.md) defines
kind selection, schema, and test scenarios.

## Readiness

A review is ready when the sections its area comes from are extracted
([sources of a goal](../reconciler.md#sources-of-a-goal)). It also waits for an open or
parked mandatory `abstract-entity` goal on that area. Optional abstraction and open
judgment do not delay it. See [GC gating](../reconciler.md#gc-gating).

## Questions

The harness asks when it counts enough elements in an area. A question is mandatory past a
second count.

| question | its elements | asked from | mandatory from | kinds | answered by |
|---|---|---|---|---|---|
| `structure` | the direct children of an entity or of a scope root, without instances | 4, or 2 that are connected or are both groups | 10 | `class`, `component`, `package`, `composite` | one diagram that shows four fifths of them, or several with this `area.target` between them, or a `composite` of the target |
| `system` | the children of a «system» entity and the outside elements it deals with | 1 | 8 | `component` | one diagram that shows every outside element and the target |
| `flow` | the statements of one document that reach one level | 4, or 2 that interact and involve 3 elements | 12 | `activity`, `sequence`, `communication`, and `use-case` when actors take part and nothing interacts | diagrams that have four fifths of them as members between them |
| `state` | the states of one machine | 3 | 8 | `state` | a diagram of the subject |
| `timing` | the criteria with a `measure` of a subject with states | 1 | never | `timing` | a diagram of the subject |
| `object` | the instances of a type | 2 | 8 | `object` | diagrams that show four fifths of them between them |
| `deployment` | the attributes with a `value` in a system | 1 | 6 | `deployment` | diagrams that show the elements behind four fifths of them between them |
| `overview` | the `sequence` diagrams of one area | 3 | never | `overview` | diagrams whose `links` name four fifths of them between them |
| `drift` | the elements that a diagram with `area.extent: area` lacks | over a fifth of its area | over two fifths | the kind of the diagram | adding them, or `area.extent: selection` |
| `source` | one `diagram` section | 1 | 1 | every kind | a diagram that quotes the section |

- A diagram answers by what it shows, whatever `area` it names. Only the diagrams that show
  a part of one structure need its `area.target` to count together, because a part says
  nothing about how the whole fits together.
- The same statements are asked about once. A statement that names a part also reaches the
  level of the system around it. A `flow` question whose statements all stand in the question
  of another level on the same document is left out. Of two equal ones the deeper level stays.
- One statement is never a `flow` question. A diagram of it says no more than the sentence.
- An area has several questions. A diagram of the whole area falls behind the one it shows the
  most of. So a picture of what stands around a system lacks none of its parts.

## Hints

The first hint is the question and what answers it. So nobody has to guess how the gate
counts. The error of a claim that comes too early repeats it. E.g.:

```
asks what stands around ent:orderly; answered by one component diagram that shows all of
ent:orderly, ent:customer, ent:operator
```

The other hints name the target, the elements, and the `diagrams` skill.

## Gate

Every finding is covered by live compatible diagrams or a current suppression.
The gate recomputes membership and source support. An empty diagram never passes.
Model completion claims and staged mutations commit atomically. What another session added to
the area since the batch opened refuses nothing and
[opens the review again](../graph.md#commit-conflicts).

## Tools

Read with `load`, `expand`, `unload`, `graph_status`, `search`, `read_section`,
`get_entity`, `get_view`, `diagnostics`, `list_views`, and
`list_diagram_suppressions`. Save with `upsert_view`, `update_view`, `delete_view`,
`suppress_diagram_coverage`, and `unsuppress_diagram_coverage`. Complete or fail
with `mark_goal_done`, `mark_goal_failed`, and `done`; `load_skill` loads guidance.
`report_feedback` and `report_spend` record session observations.

`inspect_input` reads the identity and source sections of referenced input.

## Source diagrams

A source PlantUML section opens a source-backed diagram obligation after semantic
extraction. Diagram-review tools author its quoted view. Extraction itself keeps
its existing semantic tools. A heuristic suppression cannot waive this obligation.

## Evidence for suggestions

Interaction candidates use directional dependency edges, transitions, and existing
criteria with scenario conditions. They never inspect requirement classifications.
Stateful subjects with measured criteria can receive an optional timing review.
The model confirms whether the bound concerns time. Criteria may arrive after
initial diagram review and open a later optional review. No count requires a
speculative timing diagram.
