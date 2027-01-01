---
workflow: >-
  A build gives one batch of goals to the session of an external agent. The agent ended its
  turn in prose while goals of the batch are open, and this is the one reminder it gets.
used_by:
  - "bootstrap/src/acp/runner.rs"
inputs: One positional argument listing the goals that are still open.
---
These goals are not resolved: {}. Continue with the tool calls the instructions name, mark each goal with mark_goal_done or mark_goal_failed, then finish with done. When no batch is open, begin_goals opens what is left.
