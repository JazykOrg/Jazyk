use super::*;
use crate::benchmark::tests::own_dir;
use crate::harness::{LocalFuture, ModelRequest, ModelResponse};
use crate::store::Store;
use std::path::PathBuf;

const DOC: &str = "docs/reminders.md";
const CODE: &str = "src/reminders.js";
const TEST: &str = "test/reminders.test.js";

// A model that makes the calls of a script, one a round, and then ends its turn.
struct Script {
    calls: Vec<(&'static str, Value)>,
    replies: Vec<Value>,
    offered: Vec<String>,
    system: String,
}

impl Script {
    fn new(calls: Vec<(&'static str, Value)>) -> Script {
        Script {
            calls,
            replies: Vec::new(),
            offered: Vec::new(),
            system: String::new(),
        }
    }
}

impl ModelHost for Script {
    fn infer<'a>(
        &'a mut self,
        request: ModelRequest,
    ) -> LocalFuture<'a, Result<ModelResponse, String>> {
        Box::pin(async move {
            let messages = request.body["messages"].as_array().unwrap();
            self.system = messages[0]["content"].to_string();
            self.offered = request.body["tools"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|t| t["function"]["name"].as_str().map(String::from))
                .collect();
            let last = messages.last().unwrap();
            if last["role"] == "tool" {
                self.replies.push(last["content"].clone());
            }
            let done = self.replies.len();
            let message = match self.calls.get(done) {
                Some((name, args)) => json!({"role": "assistant", "content": null, "tool_calls": [
                    {"id": format!("call-{done}"), "type": "function",
                     "function": {"name": name, "arguments": args.to_string()}}]}),
                None => json!({"role": "assistant", "content": "Done."}),
            };
            Ok(ModelResponse {
                body: json!({"choices": [{"message": message}],
                    "usage": {"prompt_tokens": 1, "completion_tokens": 1}}),
            })
        })
    }
}

fn no_endpoint() -> Llm {
    Llm {
        api: "chat_completions".into(),
        reasoning_summary: None,
        base_url: "http://127.0.0.1:1/v1".into(),
        model: "scripted".into(),
        api_key: String::new(),
        temperature: None,
        trace: None,
    }
}

fn seeded(name: &str) -> (Case, PathBuf) {
    let cases = parse_cases();
    let case = cases.into_iter().find(|c| c.name == name).unwrap();
    // Tests run in parallel, and several converse about the same case.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = own_dir(&format!("{name}-{n}"));
    seed_conversation(&case, &root).unwrap();
    (case, root)
}

// The checks that fail over what the project looks like now, by kind.
fn failing(case: &Case, root: &Path) -> Vec<String> {
    let store = Store::load(&root.join(".jazyk/ds_main"));
    let gs = fixture_gen_settings(root).unwrap();
    case.checks
        .iter()
        .filter_map(|(kind, arg)| {
            check(case, (kind, arg), &store, &gs, 0).map(|why| format!("{kind}: {why}"))
        })
        .collect()
}

fn converse(name: &str, calls: Vec<(&'static str, Value)>) -> (Vec<String>, Script) {
    let (case, root) = seeded(name);
    let mut model = Script::new(calls);
    let (rounds, failed) = run_conversation(&no_endpoint(), &mut model, &case, &root, None);
    assert!(failed.is_none());
    assert_eq!(rounds as usize, model.calls.len() + 1);
    let left = failing(&case, &root);
    crate::vfs::remove_dir_all(&root).ok();
    (left, model)
}

fn snooze_code() -> [(&'static str, Value); 4] {
    [
        ("read_text_file", json!({"path": CODE})),
        (
            "write_text_file",
            json!({"path": CODE, "content": "const MINUTE = 60 * 1000;\nconst LEAD = 10 * MINUTE;\n\nfunction firesAt(eventStart) {\n  return eventStart - LEAD;\n}\n\nfunction snooze(firedAt, minutes = 5) {\n  return firedAt + Math.min(minutes, 60) * MINUTE;\n}\n\nmodule.exports = { firesAt, snooze };\n"}),
        ),
        ("read_text_file", json!({"path": TEST})),
        (
            "write_text_file",
            json!({"path": TEST, "old_text": "const { firesAt } = require('../src/reminders.js');\n", "content": "const { firesAt, snooze } = require('../src/reminders.js');\n\ntest('a snoozed reminder fires again', () => {\n  assert.strictEqual(snooze(0), 300000);\n  assert.strictEqual(snooze(0, 90), 3600000);\n});\n"}),
        ),
    ]
}

const SNOOZE: &str = "A person can snooze a reminder. It fires again 5 minutes later, or after \
                      the minutes the person names, and never more than 60 minutes later.";

// Every case can be won with the tools the serving offers, and the policy is the only
// thing that names the loop. Mirrors docs/benchmark/cases.md#conversation-cases.
#[test]
fn a_conversation_that_links_its_work_passes_every_check() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let mut calls = vec![
        ("read_document", json!({"path": DOC})),
        (
            "write_document",
            json!({"path": DOC, "old_text": "A reminder fires 10 minutes before its event starts.\n",
                "text": format!("A reminder fires 10 minutes before its event starts.\n\n## Snooze\n\n{SNOOZE}\n")}),
        ),
    ];
    calls.extend(snooze_code());
    calls.push((
        "sync",
        json!({"links": [{"intent": format!("{DOC}#snooze"), "files": [CODE],
            "tests": [{"path": TEST, "name": "a snoozed reminder fires again"}]}]}),
    ));
    let (left, model) = converse("feature-loop", calls);
    assert_eq!(left, Vec::<String>::new(), "{:?}", model.replies);
    assert!(model.system.contains("`sync`"), "{}", model.system);
    assert!(!model.system.contains("snooze"));
    for tool in ["trace", "sync", "write_document", "write_text_file"] {
        assert!(model.offered.iter().any(|t| t == tool), "{tool}");
    }

    let mut calls: Vec<(&'static str, Value)> = snooze_code().into();
    calls.push((
        "sync",
        json!({"suggestions": [{"section": format!("{DOC}#snooze"), "text": SNOOZE,
                "reason": "the code does it now"}],
            "links": [{"intent": format!("{DOC}#snooze"), "quote": "A person can snooze a reminder.",
                "files": [CODE], "tests": [{"path": TEST}]}]}),
    ));
    let (left, model) = converse("feature-loop-owned", calls);
    assert_eq!(left, Vec::<String>::new(), "{:?}", model.replies);

    let (left, model) = converse(
        "feature-loop-removal",
        vec![
            ("read_document", json!({"path": DOC})),
            (
                "write_document",
                json!({"path": DOC, "text": "",
                    "old_text": "\n## Snooze\n\nA person can snooze a reminder. It fires again 5 minutes later.\n"}),
            ),
            (
                "write_text_file",
                json!({"path": CODE, "content": "const LEAD = 10 * 60 * 1000;\n\nfunction firesAt(eventStart) {\n  return eventStart - LEAD;\n}\n\nmodule.exports = { firesAt };\n"}),
            ),
            (
                "write_text_file",
                json!({"path": TEST, "content": "const test = require('node:test');\nconst assert = require('node:assert');\nconst { firesAt } = require('../src/reminders.js');\n\ntest('a reminder fires 10 minutes before its event', () => {\n  assert.strictEqual(firesAt(600000), 0);\n});\n"}),
            ),
            (
                "sync",
                json!({"unlink": [format!("{DOC}#snooze")], "confirm": "change"}),
            ),
        ],
    );
    assert_eq!(left, Vec::<String>::new(), "{:?}", model.replies);
}

// The last step of a change to a document brings it into the graph, with no approval and
// before any skill is read. Mirrors docs/compiler/trace.md#compiling-the-change.
#[test]
fn a_conversation_compiles_its_own_change() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let sentence = "A reminder fires 5 minutes before its event starts.";
    let edited: Vec<(&'static str, Value)> = vec![
        ("read_document", json!({"path": DOC})),
        (
            "write_document",
            json!({"path": DOC, "old_text": "A reminder fires 10 minutes before its event starts.",
                "text": sentence}),
        ),
        ("read_text_file", json!({"path": CODE})),
        (
            "write_text_file",
            json!({"path": CODE, "old_text": "10 * MINUTE", "content": "5 * MINUTE"}),
        ),
        ("sync", json!({"confirm": "change"})),
    ];
    let (left, model) = converse("feature-loop-compile", edited.clone());
    assert_eq!(left.len(), 2, "{left:?}");
    let synced = model.replies.last().unwrap().as_str().unwrap();
    let synced: Value = serde_json::from_str(synced).unwrap();
    let section = format!("{DOC}#/reminders/lead-time");
    assert_eq!(synced["unread"]["sections"], json!([section]), "{synced}");

    let mut calls = edited;
    calls.push(("begin_goals", json!({"select": ["change"]})));
    let read = json!({"summary": "read the new lead time", "edits": [{
        "section": section, "coverage": "covered",
        "justification": "The one sentence of the section is a requirement.",
        "entities": [{"name": "Reminder", "quote": sentence}],
        "requirements": [{"statement": sentence, "quote": sentence, "entities": ["Reminder"]}],
    }]});
    calls.push(("done", read));
    let (left, model) = converse("feature-loop-compile", calls);
    assert_eq!(left, Vec::<String>::new(), "{:?}", model.replies);
    for tool in ["begin_goals", "done"] {
        assert!(model.offered.iter().any(|t| t == tool), "{tool}");
    }
}

// The checks tell a session that did nothing, and one that never linked its work.
#[test]
fn a_conversation_that_skips_a_part_fails_the_check_for_it() {
    let kinds = |left: &[String]| -> Vec<String> {
        left.iter()
            .map(|why| why.split(':').next().unwrap().to_string())
            .collect()
    };
    let (left, _) = converse("feature-loop", vec![]);
    assert_eq!(kinds(&left), ["commandPasses", "fileMatches", "linkTo"]);
    let (left, _) = converse("feature-loop-removal", vec![]);
    assert_eq!(
        kinds(&left),
        ["commandPasses", "fileMatches", "fileMatches"]
    );
    // The document is a person's: writing the file behind their back fails the case.
    let (case, root) = seeded("feature-loop-owned");
    let text = crate::vfs::read_to_string(root.join(DOC)).unwrap();
    crate::vfs::write(root.join(DOC), format!("{text}\n{SNOOZE}\n")).unwrap();
    let left = failing(&case, &root);
    assert!(kinds(&left).contains(&"fileMatches".to_string()));
    crate::vfs::remove_dir_all(&root).ok();
    // Code and text without a link between them.
    let (case, root) = seeded("feature-loop");
    crate::vfs::write(root.join(DOC), format!("{text}\n## Snooze\n\n{SNOOZE}\n")).unwrap();
    let left = failing(&case, &root);
    let missing = left.iter().find(|why| why.starts_with("linkTo")).unwrap();
    assert!(
        missing.contains("docs/reminders.md#/reminders/lead-time (current)"),
        "{missing}"
    );
    assert!(
        kinds(&left).contains(&"followUpCount".to_string()),
        "{left:?}"
    );
    crate::vfs::remove_dir_all(&root).ok();
}

// An agent with its own editor works in the sandbox project, and the loop tools of the
// benchmark serving act on it. Mirrors docs/benchmark/benchmark.md#agent-run-benchmarks.
#[test]
fn an_agent_performs_a_conversation_case_with_its_own_editor() {
    let home = own_dir("loop-agent-home");
    crate::vfs::create_dir_all(home.join(".jazyk")).unwrap();
    crate::vfs::write(
        home.join(crate::document_sets::CONFIG),
        "version = 1\n[[sets]]\nid = 'ds_home'\nname = 'Home'\ndocs = ['docs/**']\n",
    )
    .unwrap();
    let project = crate::document_sets::Workspace::load(&home)
        .unwrap()
        .resolve(Some("ds_home"))
        .unwrap();
    let out = project.out.clone();
    let server = McpServer::without_transcript(
        project,
        out,
        vec!["benchmark".into()],
        false,
        BridgeFlags::default(),
    );
    let call = |name: &str, args: Value| -> Value {
        let reply = server
            .handle("tools/call", &json!({"name": name, "arguments": args}))
            .unwrap();
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let refused = call("sync", json!({}));
    assert_eq!(refused["error"]["rule"], "no-open-case", "{refused}");

    let open = call("begin_case", json!({"case": "feature-loop"}));
    let request = open["request"].as_str().unwrap_or_default();
    assert!(request.contains("snooze"), "{open}");
    assert!(open["instructions"].as_str().unwrap().contains("`sync`"));
    let root = PathBuf::from(open["projectDir"].as_str().unwrap());
    let text = crate::vfs::read_to_string(root.join(DOC)).unwrap();
    crate::vfs::write(root.join(DOC), format!("{text}\n## Snooze\n\n{SNOOZE}\n")).unwrap();
    let traced = call("trace", json!({}));
    assert_eq!(traced["change"]["sections"], 1, "{traced}");
    let wrong = call("upsert_entity", json!({"name": "Reminder"}));
    assert_eq!(wrong["error"]["rule"], "wrong-toolset", "{wrong}");

    let scored = call("finish_case", json!({}));
    assert_eq!(scored["scored"]["tier"], "loop", "{scored}");
    assert_eq!(scored["scored"]["calls"], 1, "{scored}");
    assert_eq!(scored["scored"]["checks"], "1/4", "{scored}");
    assert!(!root.exists());
    crate::vfs::remove_dir_all(&home).ok();
}
