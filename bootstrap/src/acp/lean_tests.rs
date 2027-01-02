// What jazyk asks of a Claude Code session, and what it reads from its answer, with an agent that
// stands where the adapter does. Mirrors docs/frontends/acp.md#lean-claude-sessions.
use super::host::{session_meta, Purpose};
use super::runner::AcpRunner;
use crate::project::Project;
use crate::session::{Trace, TraceEvent, TraceLevel};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[test]
fn a_lean_session_asks_claude_for_none_of_its_own_tools() {
    let own = |name: &str, value: &str| (name.to_string(), value.to_string());
    let env = [
        own("CLAUDECODE", ""),
        own("CLAUDE_CODE_PROMPT_CACHE_TTL", "1h"),
    ];
    let meta = session_meta(Purpose::Lean, true, &env);
    let options = json!({
        "tools": [],
        "strictMcpConfig": true,
        "promptSuggestions": false,
        // The profile decides about the cache.
        "env": {
            "CLAUDE_CODE_DISABLE_CLAUDE_MDS": "1",
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
        },
    });
    assert_eq!(meta["claudeCode"]["options"], options);
    assert_eq!(meta["jazyk"]["purpose"], "worker");
}

#[test]
fn other_sessions_and_other_agents_keep_what_they_have() {
    for (purpose, claude, told) in [
        (Purpose::Worker, true, "worker"),
        (Purpose::Chat, true, "chat"),
        (Purpose::Lean, false, "worker"),
    ] {
        let meta = session_meta(purpose, claude, &[]);
        assert_eq!(meta, json!({"jazyk": {"purpose": told}}), "{purpose:?}");
    }
}

// Answers as the adapter does, and reads the one section of its batch over the serving that
// `session/new` names. It logs what it was sent.
const AGENT: &str = r##"
import json, sys, urllib.request
log = open(sys.argv[1], "a")
server = {}
def note(what, value):
    log.write(json.dumps({what: value}) + "\n")
    log.flush()
def mcp(method, params):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    headers = {"Content-Type": "application/json"}
    headers.update({h["name"]: h["value"] for h in server["headers"]})
    reply = urllib.request.urlopen(urllib.request.Request(server["url"], body, headers))
    return json.loads(reply.read())["result"]
def update(kind, name, fields):
    update = {"sessionUpdate": kind, "toolCallId": name, **fields}
    say({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
def call(name, arguments):
    title = {"title": "mcp__jazyk__" + name, "status": "pending", "rawInput": {}}
    update("tool_call", name, title)
    update("tool_call_update", name, {"rawInput": arguments, "content": []})
    answer = mcp("tools/call", {"name": name, "arguments": arguments})
    note(name, answer)
    update("tool_call_update", name, {"status": "completed", "rawOutput": answer["content"]})
def say(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if "id" not in m or method is None:
        continue
    result = {}
    if method == "initialize":
        result = {"protocolVersion": m["params"]["protocolVersion"],
            "agentInfo": {"name": "@agentclientprotocol/claude-agent-acp", "version": "1"},
            "agentCapabilities": {"mcpCapabilities": {"http": True, "sse": True}}, "authMethods": []}
    elif method == "session/new":
        note("new", m["params"])
        server = m["params"]["mcpServers"][0]
        result = {"sessionId": "s1"}
    elif method == "session/prompt":
        note("prompt", m["params"]["prompt"][0]["text"])
        note("tools", [tool["name"] for tool in mcp("tools/list", {})["tools"]])
        at = "docs/a.md#/notes"
        call("set_coverage", {"section": at, "state": "non-normative", "note": "A plain note."})
        call("done", {"summary": "read", "goals": [{"goal": "g:reconcile-section:" + at,
            "justification": "The section is a plain note and obliges nobody to anything."}]})
        result = {"stopReason": "end_turn",
            "usage": {"inputTokens": 120, "outputTokens": 8300, "cachedReadTokens": 360000,
                "cachedWriteTokens": 70000, "totalTokens": 438420},
            "_meta": {"quota": {"model_usage": [{"model": "claude-opus-5-5",
                "token_count": {"totalTokens": 438420}}]}}}
    say({"id": m["id"], "result": result})
"##;

#[test]
fn a_claude_worker_finds_its_batch_open_and_says_what_it_used() {
    let python = std::process::Command::new("python3").arg("-V").output();
    if python.is_err() {
        eprintln!("skipping: python3 not available for the stand-in agent");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (script, log) = (root.join("agent.py"), root.join("log.jsonl"));
    std::fs::write(&script, AGENT).unwrap();
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::create_dir_all(root.join(".jazyk")).unwrap();
    std::fs::write(root.join("docs/a.md"), "# Notes\n\nA plain note.\n").unwrap();
    let config = format!(
        "version = 1\n\n[[sets]]\nid = \"ds_main\"\nname = \"Main\"\ndocs = [\"docs/**/*.md\"]\n\n\
         [acp]\nagent = \"stand-in\"\n\n[acp.agents.stand-in]\ncommand = \"python3\"\nargs = [{:?}, {:?}]\n",
        script.to_str().unwrap(),
        log.to_str().unwrap()
    );
    std::fs::write(root.join(".jazyk/jazyk.toml"), config).unwrap();
    let project = Project::load(root);
    assert!(project.config_error.is_none(), "{:?}", project.config_error);
    let llm = crate::llm::Llm {
        api: "openai".into(),
        reasoning_summary: None,
        base_url: "http://127.0.0.1:9/v1".into(),
        model: "none".into(),
        api_key: String::new(),
        temperature: None,
        trace: None,
    };
    let runner = AcpRunner::start_selected(&project, &llm, &project.out, Some("stand-in"));
    let events: Arc<Mutex<Vec<TraceEvent>>> = Default::default();
    let sink = events.clone();
    let trace = Trace::to_sink(
        TraceLevel::Normal,
        Arc::new(move |event| sink.lock().unwrap().push(event.clone())),
        Default::default(),
    );
    let guard = crate::control::begin_internal_build(&project, &project.out, "compile").unwrap();
    let report = crate::reconcile::compile_under(
        &project,
        &project.out,
        &trace,
        Default::default(),
        &runner.unwrap(),
        guard,
    );
    let said = std::fs::read_to_string(&log).unwrap();
    let said: Vec<Value> = said
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let sent = |what: &str| -> Vec<&Value> {
        let sent = said.iter().filter_map(|entry| entry.get(what));
        sent.collect()
    };
    assert!(report.converged(), "{report:?}\n{said:#?}");
    assert_eq!(
        (report.sessions, report.coverage_pct),
        (1, 100),
        "{report:?}"
    );

    let new = sent("new");
    assert_eq!(new.len(), 1);
    let options = &new[0]["_meta"]["claudeCode"]["options"];
    assert_eq!(options["tools"], json!([]), "{options}");
    assert_eq!(options["env"]["CLAUDE_CODE_PROMPT_CACHE_TTL"], "5m");
    // One prompt: the batch landed, so nobody reminded the agent.
    let prompts = sent("prompt");
    assert_eq!(prompts.len(), 1);
    let prompt = prompts[0].as_str().unwrap();
    assert!(prompt.contains("already open"), "{prompt}");
    assert!(!prompt.contains("begin_goals"), "{prompt}");
    let tools = sent("tools")[0].as_array().unwrap();
    assert!(tools.contains(&json!("done")) && !tools.contains(&json!("begin_goals")));
    assert!(sent("done")[0]["isError"] == false, "{said:#?}");

    let costs = crate::store::Store::load(&project.out).status.costs;
    assert_eq!((costs.tokens, costs.unmeasured), (438_420, 0));
    assert_eq!(costs.main_model(), Some("claude-opus-5-5"));
    let journal = crate::goals::read_journal(&project.out);
    let entry = journal
        .iter()
        .find(|entry| entry.kind == "session")
        .unwrap();
    assert_eq!(entry.cached_tokens, Some(360_000));
    assert_eq!(entry.model.as_deref(), Some("claude-opus-5-5"));
    let closing = "claude-opus-5-5, 438k tokens, 360k of them cached";
    let events = events.lock().unwrap();
    let marked = events.iter().filter(|event| match event {
        TraceEvent::ToolCall { name, summary, .. } => {
            name == "set_coverage" && summary.contains("docs/a.md#/notes")
        }
        TraceEvent::ToolResult { activity, .. } => {
            activity == "docs/a.md#/notes marked non-normative"
        }
        TraceEvent::Section { section, .. } => section == "/notes",
        _ => false,
    });
    assert_eq!(marked.count(), 3, "{events:#?}");
    let notes = events.iter().filter(|event| match event {
        TraceEvent::Note { text, .. } => text == closing,
        _ => false,
    });
    assert_eq!(notes.count(), 1, "{events:#?}");
}
