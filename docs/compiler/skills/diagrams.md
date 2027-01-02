---
name: diagrams
description: Choose and author diagrams that answer specific questions.
---
<!--
Rationale: The harness asks the questions and counts what answers them (../goals/diagram-coverage.md#questions), so this page only helps to choose a diagram and to draw it. The notes on how the harness finds its questions are in plans/authored-diagrams.md.
Sources of the selection: OMG UML 2.5.1 (https://www.omg.org/spec/UML/2.5.1/PDF) defines the structural, behavioral and interaction notations. C4 (https://github.com/simonbrowndotje/c4model/blob/master/diagrams/index.md) distinguishes context, container, component and code zoom levels. Kruchten's 4+1 view model (https://arxiv.org/abs/2006.04975) separates logical, process, development and physical concerns, connected by scenarios.
-->
# Diagram selection

Choose a question before a notation. Reuse an existing diagram when it answers
that question. Match the abstraction level to its reader. Prefer a small diagram
with linked detail to a complete graph dump. Do not draw when prose is clearer,
facts are absent, or an existing diagram suffices. Use sourced semantic facts.

| Kind | Draw it when | What it shows |
|---|---|---|
| `class` | Domain concepts have attributes, associations, inheritance, or composition worth explaining. | The concepts, their relevant attributes, and selected relationships at one abstraction level. An actor or a service is no data class. |
| `component` | A system needs its boundary shown, or its internal units need their places. | The system with the actors and systems outside it, or the stated internal units with their responsibilities and interfaces. One perspective per diagram, with links to detail. |
| `package` | Relationships cross the borders of existing groups. | The borders of the groups and the dependencies across them. Do not invent layers. |
| `composite` | One whole has connected parts. | One boundary, its parts, and sourced connectors. A presentation group is no containment. |
| `use-case` | The question is who wants what from the system. It does not answer how a process runs or who talks to whom. | The externally meaningful goals and their actors. A sentence is no goal, and an internal part is no actor. |
| `activity` | Statements have guards, triggers, or alternatives, so the paths and decisions matter. | The actions in their sourced order, the alternatives, and the recovery, with a source for every guard. Do not invent a branch, a join, or concurrency. |
| `state` | One subject goes through states. A sequence does not replace it. | The states and the allowed transitions of its actual machine. Leave a missing transition missing. |
| `sequence` | The order of the messages between participants matters. | One scenario: who sends each step to whom, in sourced order, with failure paths where the text states them. Not every statement is a message. |
| `communication` | Who talks to whom matters more than the order. | The participants and their numbered interactions. Do not add it beside a sequence of the same steps. |
| `object` | Known instances have values or links worth comparing. | One concrete snapshot with the known values and links. Do not invent examples or draw types as instances. |
| `deployment` | The graph states where parts run. | Only these artifacts and placements. Do not assume hosts, replicas, networks, or cloud services. |
| `timing` | Measured criteria are about time. Read their source first, because a bound can be about throughput. | The state changes with their stated durations and deadlines. |
| `overview` | Several interaction diagrams are phases of one scenario. | The phases in their sourced order, linked. A common parent or similar titles do not make phases. |

Two diagrams of the same statements need two different questions. An easier question does
not stand in for the one that was asked.

A person or a document that asks for a diagram gives an instruction. Draw that kind, or
report the facts that are missing. A suppression does not waive it.

## Selection examples

Good: an activity diagram explains checkout alternatives and a separate sequence
explains participant order. Bad: create both merely because the catalog has both.
Good: suppress a timing suggestion when the measure concerns throughput rather
than time. Bad: invent durations. Good: link sourced interaction phases in an
overview. Bad: infer phase order from matching titles.
