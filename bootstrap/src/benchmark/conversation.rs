//! A conversation case: what a person asks for, carried out in a sandbox project and
//! graded on the files, the links, and the follow-ups it leaves behind.
//! Mirrors docs/benchmark/cases.md#conversation-cases.
use super::checks::{compile, within};
use super::sandbox::write_deliverable;
use super::session::{write_transcript, TurnFail};
use super::*;
use crate::harness::{self, AgentEvent, LoopArgs, ModelHost, Stop};
use crate::llm::Llm;
use crate::mcp::{BridgeFlags, McpServer};
use crate::model::split_section_ref;
use crate::session_recovery::McpTools;
use crate::trace::At;
use serde_json::{json, Value};
use std::path::Path;

pub const CONVERSATION_CHECKS: [&str; 3] = ["commandPasses", "linkTo", "followUpCount"];

// The whole sandbox project. A look by a check never moves the change it is about.
fn at(root: &Path) -> At<'_> {
    At {
        root,
        project: None,
        set: None,
        base: None,
        looks: false,
    }
}

// The project as the session finds it: documents, code, and the links a sync recorded.
// The sync also marks where the change starts, since the sandbox has no repository.
pub fn seed_conversation(case: &Case, root: &Path) -> Result<(), String> {
    prepare_runtime_fixture(case, root)?;
    write_deliverable(case, root)?;
    let reply = crate::trace::sync(
        &at(root),
        &json!({"links": case.links}),
        &crate::mcp::record_requirements,
    )
    .map_err(|refused| refused.to_value().to_string())?;
    if reply["rejected"].as_array().is_some_and(|r| !r.is_empty()) {
        return Err(format!("the links were rejected: {}", reply["rejected"]));
    }
    Ok(())
}

// The serving a connected agent gets, with file tools for a model without an editor.
pub fn conversation_serving(root: &Path) -> Result<McpServer, String> {
    let project = crate::document_sets::Workspace::load(root)
        .map_err(|e| e.1)?
        .files_project();
    let out = project.out.clone();
    let flags = BridgeFlags {
        ephemeral: true,
        serve_files: true,
        ..Default::default()
    };
    Ok(McpServer::without_transcript(
        project,
        out,
        vec!["chat".into()],
        false,
        flags,
    ))
}

// What the serving tells every agent that connects: the project's policy.
pub fn conversation_policy(server: &McpServer) -> Result<String, String> {
    let hello = json!({"protocolVersion": "2025-06-18", "clientInfo": {"name": "benchmark"}});
    server
        .handle("initialize", &hello)
        .map(|v| v["instructions"].as_str().unwrap_or_default().to_string())
        .map_err(|(_, message)| message)
}

// One conversation about the case's request. The model ends it by ending its turn, and
// nothing reminds it of what it left out. Answers the rounds and how it fell short.
pub(super) fn run_conversation(
    llm: &Llm,
    model: &mut dyn ModelHost,
    case: &Case,
    root: &Path,
    transcript: Option<&Path>,
) -> (u32, Option<TurnFail>) {
    let server = match conversation_serving(root) {
        Ok(server) => server,
        Err(e) => return (0, Some(TurnFail::Abort(e))),
    };
    let policy = match conversation_policy(&server) {
        Ok(policy) => policy,
        Err(e) => return (0, Some(TurnFail::Abort(e))),
    };
    let mut history = vec![json!({"role": "user", "content": case.request})];
    let mut rounds = 0u32;
    let mut emit = |event: AgentEvent| {
        if matches!(event, AgentEvent::Usage { .. }) {
            rounds += 1;
        }
    };
    let mut dispatch = |_: &str, _: &Value| Err("the serving answers every call".to_string());
    let stop = harness::run_with_hosts(
        LoopArgs {
            llm,
            history: &mut history,
            // The serving lists its tools before every round.
            tools: &[],
            dispatch: &mut dispatch,
            emit: &mut emit,
            cancelled: &|| false,
            max_rounds: crate::limits::CONVERSATION_CASE_ROUNDS,
            label: format!("bench {}", case.name),
            conversation: true,
            inputs: None,
            input_close: None,
        },
        &policy,
        model,
        &mut McpTools::plain(&server),
        &mut harness::MemoryRecovery,
    );
    write_transcript(transcript, &history);
    let failed = match &stop {
        Stop::EndTurn => None,
        stop => Some(TurnFail::Abort(crate::runner::unlanded_reason(
            stop, rounds,
        ))),
    };
    (rounds, failed)
}

#[cfg(test)]
mod tests;

// The checks over what a conversation left. Mirrors docs/benchmark/cases.md#checks.
pub(super) fn eval_conversation_check(kind: &str, arg: &Value, root: &Path) -> Option<String> {
    match kind {
        "commandPasses" => {
            let run = arg["run"].as_str().unwrap_or_default();
            match crate::sys::run_shell(run, root) {
                Ok(out) if out.success => None,
                Ok(out) => Some(format!(
                    "`{run}` fails: {}",
                    crate::llm::truncate(String::from_utf8_lossy(&out.stderr).trim(), 300)
                )),
                Err(e) => Some(format!("`{run}` did not run: {e}")),
            }
        }
        "linkTo" => link_failure(arg, root),
        "followUpCount" => {
            let asked = json!({"scope": "project", "kinds": arg["kinds"]});
            let reply = match crate::trace::all_follow_ups(&at(root), &asked) {
                Ok(reply) => reply,
                Err(refused) => return Some(refused.to_value().to_string()),
            };
            let severities = str_list(&arg["severities"]);
            let open: Vec<&str> = reply["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    let severity = item["severity"].as_str().unwrap_or_default();
                    severities.is_empty() || severities.iter().any(|s| s == severity)
                })
                .filter_map(|item| item["id"].as_str())
                .collect();
            within(open.len(), arg, "open follow-ups")
                .map(|why| format!("{why}: {}", open.join(", ")))
        }
        other => Some(format!("unknown conversation check `{other}`")),
    }
}

// A link from the document to the file, anchored at a text that matches, in the status
// the case expects.
fn link_failure(arg: &Value, root: &Path) -> Option<String> {
    let text = |key: &str| arg[key].as_str().unwrap_or_default();
    let (file, document) = (text("file"), text("document"));
    // Editing linked code asks nobody to record anything.
    let want: Vec<&str> = match arg["status"].as_str() {
        Some(status) => vec![status],
        None => vec!["current", "code-changed"],
    };
    let pattern = match compile(text("textPattern")) {
        Ok(pattern) => pattern,
        Err(e) => return Some(e),
    };
    let reply = match crate::trace::trace(&at(root), &json!({"paths": [file]})) {
        Ok(reply) => reply,
        Err(refused) => return Some(refused.to_value().to_string()),
    };
    let written = crate::vfs::read_to_string(root.join(document)).unwrap_or_default();
    let sections = crate::md::parse_sections(&written);
    // A section link covers every section under it.
    let covered = |id: &str| -> String {
        let below = format!("{id}/");
        sections
            .iter()
            .filter(|(key, _)| *key == id || key.starts_with(&below))
            .map(|(_, section)| section.raw.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut seen = Vec::new();
    let links = reply["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["path"] == file)
        .flat_map(|entry| entry["intent"].as_array().into_iter().flatten());
    for link in links {
        let label = link["section"].as_str().unwrap_or_default();
        let status = link["status"].as_str().unwrap_or_default();
        let (doc, section) = split_section_ref(label).unwrap_or((label.into(), String::new()));
        let said = match link["quote"].as_str() {
            Some(quote) => quote.to_string(),
            None => covered(&section),
        };
        if doc == document && want.contains(&status) && pattern.is_match(&said) {
            return None;
        }
        seen.push(format!("{label} ({status})"));
    }
    let want = want.join(" or ");
    Some(format!(
        "no {want} link joins `{document}` to `{file}` at a text matching `{}`; its links: {}",
        text("textPattern"),
        if seen.is_empty() {
            "(none)".to_string()
        } else {
            seen.join(", ")
        }
    ))
}
