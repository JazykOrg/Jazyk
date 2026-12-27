// Permission policy for ACP sessions. Worker sessions answer by rule and never block
// on a human. Chat sessions answer for Jazyk's own bookkeeping and forward the rest to the
// user. Mirrors docs/frontends/acp.md#permissions.
use crate::tools::{BIND_TOOLS, GEN_TOOLS, GOAL_TOOLS, GRAPH_WRITE_TOOLS};
use agent_client_protocol::schema::v1::{
    PermissionOption, PermissionOptionKind, RequestPermissionOutcome, RequestPermissionRequest,
    SelectedPermissionOutcome,
};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PermissionPolicy {
    // Automated work: allow the agent to proceed. The real safety boundary is the
    // tool serving (validation gates, path sandboxes, leases), not the prompt.
    Auto,
    // Chat sessions: the request surfaces to the user as a HostEvent and the host
    // waits for an answer. Unanswered requests cancel with the turn.
    Forward,
}

// The answer of a worker session.
pub fn answer(req: &RequestPermissionRequest) -> RequestPermissionOutcome {
    let allows = |o: &&PermissionOption| {
        matches!(
            o.kind,
            PermissionOptionKind::AllowOnce | PermissionOptionKind::AllowAlways
        )
    };
    let allow = req.options.iter().find(allows);
    match allow.or_else(|| req.options.first()) {
        Some(o) => selected(o),
        None => RequestPermissionOutcome::Cancelled,
    }
}

// The answer of a chat session, or None when the user has to give it.
pub fn answer_in_chat(req: &RequestPermissionRequest) -> Option<RequestPermissionOutcome> {
    let tool = jazyk_tool(req).filter(|tool| is_bookkeeping(tool))?;
    if decides(tool, req.tool_call.fields.raw_input.as_ref()) {
        return None;
    }
    let once = |o: &&PermissionOption| o.kind == PermissionOptionKind::AllowOnce;
    req.options.iter().find(once).map(selected)
}

fn selected(option: &PermissionOption) -> RequestPermissionOutcome {
    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option.option_id.clone()))
}

// The tool of the injected `jazyk` server that a request is about, as the Claude adapter
// names it beside the call. A title is text the model writes, so it names nothing.
fn jazyk_tool(req: &RequestPermissionRequest) -> Option<&str> {
    let claude = req.tool_call.meta.as_ref()?.get("claudeCode")?;
    let server = claude["mcpServer"]["name"].as_str();
    let name = claude["toolName"].as_str()?;
    name.strip_prefix("mcp__jazyk__")
        .filter(|_| server.is_none_or(|server| server == "jazyk"))
}

// Whether a call records what a person decided. A graph write that shows no arguments could.
fn decides(tool: &str, arguments: Option<&Value>) -> bool {
    let writes = tool == "edit_graph" || GRAPH_WRITE_TOOLS.contains(&tool);
    arguments.map_or(writes, holds_decision)
}

fn holds_decision(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.get("decision").is_some_and(|said| !said.is_null())
                || fields.values().any(holds_decision)
        }
        Value::Array(items) => items.iter().any(holds_decision),
        _ => false,
    }
}

// Whether a tool only reads the project or writes Jazyk's own records under `.jazyk/`.
fn is_bookkeeping(tool: &str) -> bool {
    crate::tools::read_only(tool)
        || crate::mcp::LOOP_TOOLS.contains(&tool)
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(tool: &str, server: &str, options: &[&str]) -> RequestPermissionRequest {
        with(tool, server, options, json!({}))
    }

    fn with(tool: &str, server: &str, options: &[&str], args: Value) -> RequestPermissionRequest {
        let options = options
            .iter()
            .map(|kind| json!({"optionId": format!("id-{kind}"), "name": kind, "kind": kind}));
        serde_json::from_value(json!({
            "sessionId": "s",
            "toolCall": {
                "toolCallId": "t",
                "title": "mcp__jazyk__sync",
                "rawInput": args,
                "_meta": {"claudeCode": {"toolName": tool, "mcpServer": {"name": server, "source": "acp"}}},
            },
            "options": options.collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    const ALL: [&str; 3] = ["allow_always", "allow_once", "reject_once"];

    // Mirrors docs/frontends/acp.md#permissions.
    #[test]
    fn a_chat_allows_jazyks_own_records_once() {
        let picked = |tool: &str| match answer_in_chat(&request(tool, "jazyk", &ALL)) {
            Some(RequestPermissionOutcome::Selected(s)) => Some(s.option_id.to_string()),
            _ => None,
        };
        for tool in [
            "trace",
            "sync",
            "begin_goals",
            "done",
            "upsert_entity",
            "edit_graph",
            "revert",
            "read_section",
            "read_jazyk_skill",
            "record_binding",
        ] {
            let name = format!("mcp__jazyk__{tool}");
            assert_eq!(picked(&name).as_deref(), Some("id-allow_once"), "{tool}");
        }
        // These write documents or files, run something, or decide in place of a person.
        for tool in [
            "write_document",
            "write_text_file",
            "revise_requirement",
            "edit_fact",
            "compile_document_sets",
            "run_tests",
            "run_task",
            "release_work",
            "answer_diagnostic",
            "update_project_settings",
            "save_document_set",
            "init_project",
            "submit_draft",
            "discard_open_work",
            "a_tool_of_tomorrow",
        ] {
            assert_eq!(picked(&format!("mcp__jazyk__{tool}")), None, "{tool}");
        }
    }

    // Mirrors docs/frontends/acp.md#permissions.
    #[test]
    fn a_chat_asks_the_person_about_a_decision_of_theirs() {
        let allowed = |tool: &str, args: Value| {
            let name = format!("mcp__jazyk__{tool}");
            answer_in_chat(&with(&name, "jazyk", &ALL, args)).is_some()
        };
        let edit = |more: Value| {
            let mut arguments = json!({"id": "req:a-1", "field": "statement", "value": "A."});
            let fields = arguments.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            json!({"edits": [{"tool": "edit_fact", "arguments": arguments}]})
        };
        let derived = json!({"provenance": {"derived": {"from": ["req:a-2"], "reasoning": "r"}}});
        assert!(allowed("edit_graph", edit(derived)));
        assert!(!allowed(
            "edit_graph",
            edit(json!({"decision": "They said so."}))
        ));
        for tool in ["upsert_view", "update_view", "suppress_diagram_coverage"] {
            assert!(allowed(tool, json!({"id": "view:x"})), "{tool}");
            assert!(
                !allowed(tool, json!({"id": "view:x", "decision": "Keep it."})),
                "{tool}"
            );
        }
        // A request that shows no arguments can hide one, and only a graph write can take it.
        let bare = |tool: &str| {
            let mut request = request(&format!("mcp__jazyk__{tool}"), "jazyk", &ALL);
            request.tool_call.fields.raw_input = None;
            answer_in_chat(&request).is_some()
        };
        assert!(!bare("edit_graph") && !bare("upsert_view"));
        assert!(bare("sync") && bare("trace"));
    }

    #[test]
    fn a_chat_forwards_what_only_looks_like_jazyk() {
        let asked = |tool: &str, server: &str, options: &[&str]| {
            answer_in_chat(&request(tool, server, options)).is_none()
        };
        assert!(asked("Bash", "jazyk", &ALL));
        assert!(asked("mcp__other__sync", "other", &ALL));
        assert!(asked("mcp__jazyk__x__sync", "jazyk__x", &ALL));
        assert!(asked("mcp__jazyk__sync", "jazyk-of-somebody", &ALL));
        assert!(asked(
            "mcp__jazyk__sync",
            "jazyk",
            &["allow_always", "reject_once"]
        ));
        // An adapter that says nothing beside the title.
        let mut bare = request("mcp__jazyk__sync", "jazyk", &ALL);
        bare.tool_call.meta = None;
        assert!(answer_in_chat(&bare).is_none());
    }
}
