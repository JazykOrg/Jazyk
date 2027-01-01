# A justification that is an essay

The embedded agent on f2 met eight refusals for three- and four-sentence justifications,
and the agents of a large project met 34 more. Each refusal cost a round and made nothing
better. So a long justification resolves its goal like a short one.

```yaml
name: justification-essay
description: A four-sentence justification resolves the goal
goal: {kind: reconcile-section, target: docs/shop.md}
given:
  docs:
    docs/shop.md: |
      # Shop

      The pages below describe the Shop.
steps:
  - call: set_coverage
    args: {section: docs/shop.md#/shop, state: non-normative, note: "\"The pages below\" leads to them and states nothing."}
  - call: mark_goal_done
    args:
      goal: g:reconcile-section:docs/shop.md
      justification: The section has one sentence. It leads to the pages below it. The coverage mark says so. Nothing else remains here.
    expect: {ok: true}
assert:
  - entityCount: {max: 0}
```
