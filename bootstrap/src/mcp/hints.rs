// What a call of a tool can do, for an agent that asks or reviews before some calls.
// Mirrors docs/frontends/mcp.md#tool-hints.
use super::loop_tools::{LOOP_READS, LOOP_TOOLS};
use super::*;
use crate::tools::{BIND_TOOLS, GEN_TOOLS, GOAL_TOOLS, GRAPH_WRITE_TOOLS};

// Whether a tool only reads the project or writes Jazyk's own records under `.jazyk/`.
// Mirrors docs/frontends/acp.md#permissions.
pub(crate) fn is_bookkeeping(tool: &str) -> bool {
    crate::tools::read_only(tool)
        || LOOP_TOOLS.contains(&tool)
        || GRAPH_WRITE_TOOLS.contains(&tool)
        || GOAL_TOOLS.contains(&tool)
        || GEN_TOOLS.contains(&tool)
        || BIND_TOOLS.contains(&tool)
        || matches!(
            tool,
            "edit_graph"
                | "begin_goals"
                | "stage"
                | "unstage"
                | "abandon_goals"
                | "settle_pairs"
                | "open_work"
                | "read_open_work"
                | "await_changes"
                | "begin_verification"
                | "record_verdict"
                | "report_feedback"
        )
}

fn only_reads(tool: &str) -> bool {
    crate::tools::read_only(tool)
        || LOOP_READS.contains(&tool)
        || matches!(tool, "open_work" | "read_open_work" | "await_changes")
}

pub(super) fn add_hints(list: &mut Value) {
    for tool in list["tools"].as_array_mut().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        if !is_bookkeeping(name) {
            continue;
        }
        tool["annotations"] = match only_reads(name) {
            true => json!({"readOnlyHint": true, "openWorldHint": false}),
            false => json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "openWorldHint": false,
            }),
        };
    }
}
