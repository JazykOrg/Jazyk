---
workflow: Diagram review follows requirement judgment and precedes implementation.
consumer: diagram-coverage sessions
---
This goal reviews one question about an area. The first hint says what it asks and what answers it. Inspect existing diagrams before creating.
Load the relevant statements and source sections. Choose the smallest useful set
of diagrams; suggested kinds are alternatives unless explicitly required. Save
purpose, membership, ordering and sourced annotations through view tools. Never
invent semantic facts or raw PlantUML. When a diagram would only repeat the
statements, use `suppress_diagram_coverage` with the ID behind `g:diagram-coverage:`
and a concrete reason. Report missing prerequisites for explicit requirements rather
than suppressing them. Claim completion only with saved diagram or decision IDs.
