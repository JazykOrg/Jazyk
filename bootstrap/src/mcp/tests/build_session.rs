// The session of a build finds its batch open and the same tools from start to end.
// Mirrors docs/frontends/mcp.md#the-open-batch-of-a-build.
use super::*;

const TEXT: &str =
    "# Intro\n\nFirst note.\n\n## Middle\n\nSecond note.\n\n## Last\n\nThird note.\n";
const SECTIONS: [&str; 3] = ["/intro", "/intro/middle", "/intro/last"];

struct Given {
    dir: PathBuf,
    out: PathBuf,
    server: McpServer,
}

impl Drop for Given {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.dir).ok();
    }
}

fn goal(section: &str) -> String {
    format!("g:reconcile-section:docs/a.md#{section}")
}

// The serving that a build gives a session with the three sections of one document.
fn given(name: &str) -> Given {
    let dir = bare_dir(&format!("build-{name}"));
    crate::vfs::write(dir.join("docs/a.md"), TEXT).unwrap();
    let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
    let project = workspace.resolve(Some("ds_main")).unwrap();
    let out = project.out.clone();
    crate::board::tests::control_auto().save(&out);
    crate::control::claim_goals(&out, "b1-1", "build-1", &SECTIONS.map(goal)).unwrap();
    let flags = BridgeFlags {
        ephemeral: true,
        only: Some("b1-1".into()),
        build_token: Some("build-1".into()),
        packaged: true,
        ..BridgeFlags::default()
    };
    let modes = vec!["compile".to_string()];
    let server = McpServer::with_bridge(project, out.clone(), modes, true, flags);
    Given { dir, out, server }
}

impl Given {
    fn call(&self, name: &str, args: Value) -> Value {
        let params = json!({"name": name, "arguments": args});
        let reply = self.server.handle("tools/call", &params).unwrap();
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn list(&self) -> Value {
        self.server.handle("tools/list", &json!({})).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let list = self.list();
        let name = |tool: &Value| tool["name"].as_str().unwrap().to_string();
        list["tools"].as_array().unwrap().iter().map(name).collect()
    }

    fn is_open(&self) -> bool {
        self.server.open.lock().unwrap().is_some()
    }

    fn reads(&self, section: &str, checkpoint: bool) -> Value {
        let at = format!(
            "docs/a.md{}",
            &goal(section)["g:reconcile-section:docs/a.md".len()..]
        );
        let note = json!({"section": at, "state": "non-normative", "note": "A plain note."});
        let covered = self.call("set_coverage", note);
        assert!(covered["error"].is_null(), "{covered}");
        let why = "The section is a plain note and obliges nobody to anything.";
        let claims = json!([{"goal": goal(section), "justification": why}]);
        let args = json!({"summary": "read", "goals": claims, "checkpoint": checkpoint});
        let done = self.call("done", args);
        assert_eq!(done["committed"], true, "{done}");
        done
    }
}

// An agent that reads the list once has every tool of its batch, and what it does not need is
// not in it.
#[test]
fn the_tools_of_a_build_session_never_change() {
    let given = given("tools");
    let before = given.list();
    let names = given.names();
    for tool in [
        "set_coverage",
        "upsert_requirement",
        "search",
        "load",
        "load_skill",
    ] {
        assert!(names.iter().any(|name| name == tool), "{tool}: {names:?}");
    }
    for tool in ["done", "abandon_goals", "unstage", "report_feedback"] {
        assert!(names.iter().any(|name| name == tool), "{tool}: {names:?}");
    }
    let left_out = [
        "goals",
        "begin_goals",
        "report_spend",
        "project_context",
        "open_work",
        "read_jazyk_skill",
        "list_jazyk_skills",
    ];
    for tool in left_out {
        assert!(!names.iter().any(|name| name == tool), "{tool}: {names:?}");
    }
    given.reads(SECTIONS[0], true);
    assert_eq!(given.list(), before, "after a checkpoint");
    given.call("get_entity", json!({"ids": ["ent:none"]}));
    assert_eq!(given.list(), before, "while the batch is open");
    given.reads(SECTIONS[1], true);
    given.reads(SECTIONS[2], false);
    // The build closes its entry when the session ends.
    crate::control::release_lease(&given.out, "b1-1", "build-1");
    assert_eq!(given.list(), before, "after the last commit");
    // They still answer.
    assert!(given.call("goals", json!({}))["error"].is_null());
}

#[test]
fn a_call_opens_the_batch_of_a_build_session() {
    let given = given("opens");
    assert!(!given.is_open());
    given.names();
    assert!(!given.is_open(), "a list alone opens nothing");
    // The transport opens it after the first list that it answered.
    assert!(given.server.open_for_a_build().is_none());
    assert!(given.is_open());

    // An agent that opens it all the same hears what it has.
    let again = given.call("begin_goals", json!({}));
    assert_eq!(again["batch"], "b1-1", "{again}");
    assert_eq!(again["goals"], json!(SECTIONS.map(goal)), "{again}");
    assert!(
        again["note"]
            .as_str()
            .unwrap()
            .contains("open here already"),
        "{again}"
    );

    // A checkpoint leaves two goals, and the next call goes on with them.
    let done = given.reads(SECTIONS[0], true);
    let note = done["next"]["note"].as_str().unwrap();
    assert!(note.contains("the batch is open for them"), "{note}");
    assert!(!note.contains("begin_goals"), "{note}");
    assert!(!given.is_open());
    given.reads(SECTIONS[1], true);
    let done = given.reads(SECTIONS[2], false);
    let note = done["next"]["note"].as_str().unwrap();
    assert!(note.contains("session is complete"), "{note}");
    let over = given.call("set_coverage", json!({"section": "docs/a.md#/intro"}));
    assert_eq!(over["error"]["rule"], "session-complete", "{over}");
    assert!(!given.is_open());
}

// Other work can resolve the goals before the session works on them.
#[test]
fn a_build_session_without_goals_says_so_for_every_call() {
    let given = given("gone");
    crate::control::release_lease(&given.out, "b1-1", "build-1");
    for name in ["search", "set_coverage", "done", "begin_goals"] {
        let over = given.call(name, json!({}));
        assert_eq!(over["error"]["rule"], "session-complete", "{name}: {over}");
    }
    let said = json!({"kind": "confusing", "message": "The batch was gone."});
    assert!(given.call("report_feedback", said)["error"].is_null());
}

// The session prompt carries the contract, so the handshake repeats none of it.
#[test]
fn a_build_session_starts_with_one_line_of_instructions() {
    let given = given("instructions");
    let hello = json!({"protocolVersion": "2025-06-18", "clientInfo": {"name": "test"}});
    let reply = given.server.handle("initialize", &hello).unwrap();
    let text = reply["instructions"].as_str().unwrap();
    assert!(text.contains("the session prompt"), "{text}");
    assert!(text.len() < 200, "{text}");
}

// The stdio transport opens the batch after it answered the list, and no reply tells the agent
// that the list moved.
#[test]
fn a_build_session_over_stdio_opens_after_the_list() {
    let given = given("stdio");
    let mut out = Vec::new();
    let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n";
    given.server.serve(input.as_bytes(), &mut out);
    assert!(given.is_open());
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
}

// A lean session has no tool that reads the file a long reply went to. Anywhere else the mark
// is on the replies that the work needs whole.
// Mirrors docs/frontends/mcp.md#long-replies.
#[test]
fn tools_with_long_replies_ask_for_them_whole() {
    let most = json!({"anthropic/maxResultSizeChars": crate::limits::LONG_REPLY_CHARS});
    let marked = |list: &Value| -> Vec<String> {
        let tools = list["tools"].as_array().unwrap().iter();
        let marked = tools.filter(|tool| tool["_meta"] == most);
        marked
            .map(|tool| tool["name"].as_str().unwrap().into())
            .collect()
    };
    let given = given("long");
    assert_eq!(marked(&given.list()), given.names());

    let project = given.server.project.clone();
    let flags = BridgeFlags {
        all_tools: true,
        ..BridgeFlags::default()
    };
    let modes = vec!["chat".to_string()];
    let chat = McpServer::with_bridge(project, given.out.clone(), modes, true, flags);
    let marked = marked(&chat.handle("tools/list", &json!({})).unwrap());
    for tool in ["begin_goals", "done", "load", "expand"] {
        assert!(marked.iter().any(|name| name == tool), "{tool}: {marked:?}");
    }
    assert!(!marked.iter().any(|name| name == "search"), "{marked:?}");
}

// An agent with a reviewer of its own asks about no graph write of a build.
// Mirrors docs/frontends/mcp.md#tool-hints.
#[test]
fn no_tool_of_a_build_session_reads_as_destructive() {
    let given = given("hints");
    for tool in given.list()["tools"].as_array().unwrap() {
        let hints = &tool["annotations"];
        let safe = hints["readOnlyHint"] == true || hints["destructiveHint"] == false;
        assert!(safe && hints["openWorldHint"] == false, "{tool}");
    }
}
