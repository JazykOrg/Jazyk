// Links and follow-ups in the editor. Mirrors docs/frontends/lsp.md#capabilities.
use super::*;
use crate::trace::tests::Sample;
use std::time::{Duration, Instant};

const DOC: &str = "docs/product.md";
const CODE: &str = "src/calendar/reminders.py";
const TEST: &str = "tests/test_reminders.py";
const LEAD: &str = "A reminder fires ten minutes before the event.";

struct Editor {
    s: Sample,
    lsp: Lsp,
    said: Vec<Value>,
}

impl Editor {
    fn new(s: Sample) -> Editor {
        let project = crate::project::Project::load(&s.root);
        let gen = GenSettings::resolve(&project);
        let mut e = Editor {
            lsp: Lsp::new(s.root.clone(), s.root.join(".jazyk"), gen),
            said: Vec::new(),
            s,
        };
        let can = json!({"codeLens": {"refreshSupport": true}});
        e.tell("initialize", json!({"capabilities": {"workspace": can}}));
        e
    }

    // One message, and everything the server says until its reads are done.
    fn tell(&mut self, method: &str, params: Value) -> Value {
        let mut out = Vec::new();
        self.lsp.handle(
            json!({"id": 1, "method": method, "params": params}),
            &mut out,
        );
        let since = Instant::now();
        let (_events, silent) = std::sync::mpsc::channel::<()>();
        loop {
            self.lsp.follow(&mut out);
            if !self.lsp.is_reading() {
                break;
            }
            assert!(
                since.elapsed() < Duration::from_secs(60),
                "the read never ended"
            );
            assert!(matches!(self.lsp.wait(&silent), Ok(None)));
        }
        let mut from = std::io::BufReader::new(&out[..]);
        let mut reply = Value::Null;
        while let Some(m) = crate::jsonrpc::read_message(&mut from) {
            if m["id"] == 1 {
                reply = m["result"].clone();
            } else {
                self.said.push(m);
            }
        }
        reply
    }

    fn uri(&self, path: &str) -> String {
        self.lsp.doc_to_uri(path)
    }

    fn open(&mut self, path: &str) {
        let text = std::fs::read_to_string(self.s.root.join(path)).unwrap();
        let doc = json!({"uri": self.uri(path), "text": text});
        self.tell("textDocument/didOpen", json!({"textDocument": doc}));
    }

    fn save(&mut self, path: &str) {
        self.open(path);
        let doc = json!({"uri": self.uri(path)});
        self.tell("textDocument/didSave", json!({"textDocument": doc}));
    }

    fn ask(&mut self, method: &str, path: &str, line: usize, character: usize) -> Value {
        let at = json!({"line": line, "character": character});
        let doc = json!({"uri": self.uri(path)});
        self.tell(
            &format!("textDocument/{method}"),
            json!({"textDocument": doc, "position": at, "range": {"start": at, "end": at}}),
        )
    }

    fn run(&mut self, command: &str, argument: Value) -> Value {
        self.tell(
            "workspace/executeCommand",
            json!({"command": command, "arguments": [argument]}),
        )
    }

    // The follow-ups last published for a file: kind, first line, severity.
    fn marks(&self, path: &str) -> Vec<(String, u64, u64)> {
        let uri = self.uri(path);
        let last = self
            .said
            .iter()
            .rfind(|m| m["params"]["uri"] == uri.as_str() && m["params"]["diagnostics"].is_array());
        last.into_iter()
            .flat_map(|m| m["params"]["diagnostics"].as_array().unwrap())
            .filter(|d| d["data"]["jazykFollowUp"].is_string())
            .map(|d| {
                (
                    d["code"].as_str().unwrap().to_string(),
                    d["range"]["start"]["line"].as_u64().unwrap(),
                    d["severity"].as_u64().unwrap(),
                )
            })
            .collect()
    }

    fn lenses(&mut self, path: &str) -> Vec<(u64, String)> {
        let all = self.ask("codeLens", path, 0, 0);
        all.as_array()
            .unwrap()
            .iter()
            .filter(|l| l["command"]["command"] == "jazyk.openLink")
            .map(|l| {
                (
                    l["range"]["start"]["line"].as_u64().unwrap(),
                    l["command"]["title"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    fn asked(&self, method: &str) -> usize {
        self.said.iter().filter(|m| m["method"] == method).count()
    }
}

// The section and one of its sentences linked, a component mapped, all of it committed.
fn linked(tag: &str) -> Editor {
    let s = Sample::new(tag);
    let v = s.sync(json!({
        "links": [
            {"intent": "product.md#reminders", "files": [CODE],
                "tests": [{"path": TEST, "name": "test_lead", "result": "pass"}]},
            {"intent": "product.md#attendees", "files": ["src/calendar/attendees.py"],
                "quote": "The attendee editor expands a group into its members."},
        ],
        "components": [{"component": "architecture.md#calendar", "paths": ["src/calendar/**"]}],
    }));
    assert!(v.get("rejected").is_none(), "{v}");
    s.commit("linked");
    Editor::new(s)
}

fn mark(kind: &str, line: u64, severity: u64) -> (String, u64, u64) {
    (kind.to_string(), line, severity)
}

#[test]
fn both_sides_of_a_link_lead_to_the_other() {
    let mut e = linked("lsp-links");
    e.open(DOC);
    assert_eq!(
        e.lenses(DOC),
        vec![
            (4, "⇄ reminders.py, test_reminders.py".to_string()),
            (11, "⇄ attendees.py".to_string()),
        ]
    );
    e.open(CODE);
    assert_eq!(
        e.lenses(CODE),
        vec![
            (0, "implements docs/product.md › Reminders".to_string()),
            (0, "part of Calendar".to_string()),
        ]
    );
    e.open(TEST);
    assert_eq!(
        e.lenses(TEST),
        vec![(0, "tests docs/product.md › Reminders".to_string())]
    );

    // The heading, and a line of the section below it.
    for line in [4, 6] {
        let found = e.ask("implementation", DOC, line, 3);
        let uris: Vec<&str> = found
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["uri"].as_str().unwrap())
            .collect();
        assert_eq!(uris, [e.uri(CODE), e.uri(TEST)], "line {line}");
    }
    assert_eq!(e.ask("implementation", DOC, 2, 3), Value::Null);

    let card = e.ask("hover", DOC, 4, 3);
    let card = card["contents"]["value"].as_str().unwrap();
    assert!(
        card.starts_with("**docs/product.md › Reminders** · current"),
        "{card}"
    );
    // Nobody but the agent saw the test run.
    assert!(
        card.contains("#L1) · `test_lead` · reported pass"),
        "{card}"
    );
    assert!(
        card.contains("part of **Calendar** (`src/calendar/**`)"),
        "{card}"
    );
    let card = e.ask("hover", CODE, 0, 0);
    let card = card["contents"]["value"].as_str().unwrap();
    assert!(
        card.starts_with("- implements [docs/product.md › Reminders]("),
        "{card}"
    );
    assert!(card.contains(&format!("{DOC}#L5)")), "{card}");

    let links = crate::trace::tests::ids_of(&e.s, "links");
    let id = links.iter().find(|id| id.contains("reminders")).unwrap();
    let opened = e.run("jazyk.openLink", json!({"link": id, "side": "code"}));
    assert_eq!(opened["uri"], e.uri(CODE).as_str());
    let opened = e.run("jazyk.openLink", json!({"link": id, "side": "intent"}));
    assert_eq!(opened["uri"], e.uri(DOC).as_str());
    let shown = e.said.last().unwrap();
    assert_eq!(shown["method"], "window/showDocument");
    assert_eq!(shown["params"]["selection"]["start"]["line"], 4);
    let part = json!({"link": "docs/architecture.md#/architecture/calendar", "side": "intent"});
    assert_eq!(
        e.run("jazyk.openLink", part)["uri"],
        e.uri("docs/architecture.md").as_str()
    );
    assert!(e.run("jazyk.openLink", json!({"link": "lnk:none"}))["error"].is_string());
}

#[test]
fn a_follow_up_shows_on_both_sides_until_somebody_confirms() {
    let mut e = linked("lsp-marks");
    e.open(CODE);
    assert_eq!(e.marks(CODE), []);
    e.s.edit(DOC, "ten minutes", "five minutes");
    e.save(DOC);
    // The excerpt is the changed sentence, two lines below the heading.
    assert_eq!(e.marks(DOC), [mark("intent-changed", 6, 2)]);
    assert_eq!(e.marks(CODE), [mark("intent-changed", 0, 2)]);
    assert!(e.lenses(DOC)[0].1.ends_with(" · intent-changed"));
    assert!(e.asked("workspace/codeLens/refresh") > 0);
    assert_eq!(e.asked("workspace/inlayHint/refresh"), 0);

    for (path, line) in [(DOC, 6), (CODE, 0)] {
        let actions = e.ask("codeAction", path, line, 0);
        assert_eq!(actions.as_array().unwrap().len(), 1, "{actions}");
        assert_eq!(actions[0]["title"], "The code still matches");
    }
    assert_eq!(e.ask("codeAction", DOC, 0, 0), json!([]));
    let action = e.ask("codeAction", DOC, 6, 0)[0]["command"].clone();
    let reply = e.run("jazyk.confirmLink", action["arguments"][0].clone());
    assert_eq!(reply["recorded"]["confirmed"], 1, "{reply}");
    assert_eq!(e.marks(DOC), []);
    assert_eq!(e.marks(CODE), []);
}

// A link to a heading that is gone shows where it stands. The one to a document that is
// gone is checked while somebody types, so it shows once.
#[test]
fn a_dead_link_shows_where_it_stands() {
    let mut e = Editor::new(Sample::new("lsp-dead-link"));
    let design = "docs/architecture.md";
    e.open(design);
    assert_eq!(e.marks(design), []);
    e.s.edit(DOC, "## Reminders", "## Alerts");
    e.save(DOC);
    assert_eq!(e.marks(design), [mark("broken-link", 6, 2)]);
    std::fs::remove_file(e.s.root.join(DOC)).unwrap();
    e.save(design);
    assert_eq!(e.marks(design), []);
    let uri = e.uri(design);
    let said = e
        .said
        .iter()
        .rfind(|m| m["params"]["uri"] == uri.as_str() && m["params"]["diagnostics"].is_array());
    let found = said.unwrap()["params"]["diagnostics"].as_array().unwrap();
    let dead = found.iter().filter(|d| d["code"] == "broken-link");
    assert_eq!(dead.count(), 1, "{found:?}");
}

// What only the ledger binds shows at its code, and the document shows its requirement.
#[test]
fn a_bound_requirement_shows_at_its_code() {
    let s = Sample::new("lsp-rows");
    s.bind(LEAD, &[CODE]);
    s.commit("bound");
    let mut e = Editor::new(s);
    e.open(CODE);
    let implements = "implements docs/product.md › Reminders";
    assert_eq!(e.lenses(CODE), vec![(0, implements.to_string())]);
    e.open(DOC);
    assert_eq!(e.lenses(DOC), vec![]);
    e.s.edit(DOC, "ten minutes", "five minutes");
    e.save(DOC);
    assert_eq!(
        e.lenses(CODE),
        vec![(0, format!("{implements} · intent-changed"))]
    );
    assert_eq!(e.marks(DOC), [mark("intent-changed", 6, 2)]);
    let action = e.ask("codeAction", CODE, 0, 0)[0]["command"].clone();
    assert_eq!(action["title"], "The code still matches");
    let reply = e.run("jazyk.confirmLink", action["arguments"][0].clone());
    assert_eq!(reply["recorded"]["confirmed"], 1, "{reply}");
    assert_eq!(e.marks(CODE), [mark("untested", 0, 3)]);
}

#[test]
fn a_person_closes_a_review_with_one_click() {
    let mut e = linked("lsp-review");
    e.s.edit(
        ".jazyk/jazyk.toml",
        "roots = ",
        "authority = \"human\"\nroots = ",
    );
    let said = "A reminder can be snoozed.";
    e.s.edit(DOC, LEAD, &format!("{LEAD}\n{said}"));
    let v = e
        .s
        .sync(json!({"authored": ["product.md#reminders"], "confirm": ["product.md#reminders"]}));
    assert!(v.get("rejected").is_none(), "{v}");
    e.save(DOC);
    assert_eq!(e.marks(DOC), [mark("review-intent", 7, 3)]);
    let action = e.ask("codeAction", DOC, 7, 0)[0]["command"].clone();
    assert_eq!(action["title"], "Reviewed");
    let other = e.run(
        "jazyk.dismissFollowUp",
        json!({"id": "f:unimplemented:docs/product.md"}),
    );
    assert!(other["error"].is_string(), "{other}");
    let reply = e.run("jazyk.dismissFollowUp", action["arguments"][0].clone());
    assert_eq!(reply["reason"], "reviewed", "{reply}");
    assert_eq!(e.marks(DOC), []);
}

#[test]
fn a_mark_follows_its_sentence_in_the_open_text() {
    let mut e = linked("lsp-anchor");
    e.s.edit(DOC, "ten minutes", "five minutes");
    e.save(DOC);
    let text = std::fs::read_to_string(e.s.root.join(DOC)).unwrap();
    let change = |text: String| json!([{"text": text}]);
    let doc = json!({"uri": e.uri(DOC)});
    let moved = change(text.replace("## Reminders", "One line more.\n\n## Reminders"));
    e.tell(
        "textDocument/didChange",
        json!({"textDocument": doc, "contentChanges": moved}),
    );
    assert_eq!(e.marks(DOC), [mark("intent-changed", 8, 2)]);
    // Without the sentence it sits on the heading, and without the section it goes.
    let bare = change(text.replace("A reminder fires five minutes before the event.", ""));
    e.tell(
        "textDocument/didChange",
        json!({"textDocument": doc, "contentChanges": bare}),
    );
    assert_eq!(e.marks(DOC), [mark("intent-changed", 4, 2)]);
    let gone = change("# Calendar app\n".into());
    e.tell(
        "textDocument/didChange",
        json!({"textDocument": doc, "contentChanges": gone}),
    );
    assert_eq!(e.marks(DOC), []);
}
