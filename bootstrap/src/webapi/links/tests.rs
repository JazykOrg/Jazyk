// The routes a page calls for links, follow-ups, and proposals.
// Mirrors docs/frontends/gui.md#links-and-follow-ups.
use crate::model::{Criterion, Entity, Provenance, Requirement, SourceRef};
use crate::store::Op;
use crate::trace::tests::Sample;
use serde_json::{json, Value};
use std::path::Path;

const LEAD: &str = "A reminder fires ten minutes before the event.";

fn ask(root: &Path, method: &str, path: &str, body: Value) -> (u64, Value) {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let reply = crate::webapi::dispatch::request_at(root, method, path, &body);
    let mut reply: Value = serde_json::from_str(&reply).unwrap();
    (reply["status"].as_u64().unwrap(), reply["body"].take())
}

fn ids(list: &Value) -> Vec<&str> {
    let items = list.as_array().into_iter().flatten();
    items.filter_map(|i| i["id"].as_str()).collect()
}

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else {
        std::fs::copy(from, to).unwrap();
    }
}

// One entity, its requirement, and a criterion no document states yet.
fn state(s: &Sample) {
    let at = || SourceRef {
        doc: "docs/product.md".into(),
        section: "/calendar-app/reminders".into(),
        quote: LEAD.into(),
    };
    s.graph(vec![
        Op::CreateEntity {
            id: "ent:reminder".into(),
            entity: Entity {
                name: "Reminder".into(),
                mentions: vec![at()],
                ..Default::default()
            },
        },
        Op::CreateRequirement {
            id: "req:lead".into(),
            requirement: Requirement {
                statement: LEAD.into(),
                entities: vec!["ent:reminder".into()],
                sources: vec![at()],
                ..Default::default()
            },
        },
    ]);
    s.graph(vec![Op::CreateCriterion {
        id: String::new(),
        criterion: Criterion {
            requirement: "req:lead".into(),
            statement: "An event at 10:00 has its reminder at 09:50.".into(),
            kind: "positive".into(),
            provenance: Some(Provenance::Derived {
                from: vec!["req:lead".into()],
                reasoning: "ten minutes before".into(),
            }),
            ..Default::default()
        },
    }]);
}

#[test]
fn a_page_links_code_and_answers_follow_ups() {
    let s = Sample::new("web-links");
    let link = json!({"links": [
        {"intent": "product.md#reminders", "files": ["src/calendar/reminders.py"]}
    ]});
    let (status, v) = ask(&s.root, "POST", "/api/links", link);
    assert_eq!((status, &v["recorded"]), (200, &json!({"links": 1})), "{v}");
    s.commit("linked");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.write("src/mail/outbox.py", "QUEUE = []\n");

    let (status, v) = ask(&s.root, "GET", "/api/follow-ups", Value::Null);
    assert_eq!(status, 200);
    let open = ids(&v["items"]);
    let changed = open
        .iter()
        .find(|id| id.starts_with("f:intent-changed:lnk:"));
    let changed = changed.unwrap_or_else(|| panic!("{v}")).to_string();
    assert!(open.contains(&"f:unlinked-change:src/mail"), "{v}");
    let narrow = "/api/follow-ups?scope=project&kind=unlinked-change&kind=untested&limit=1";
    let (_, v) = ask(&s.root, "GET", narrow, Value::Null);
    assert_eq!(ids(&v["items"]), ["f:unlinked-change:src/mail"], "{v}");

    let both = "/api/links?path=docs/product.md%23reminders&path=src/calendar/reminders.py";
    let (_, v) = ask(&s.root, "GET", both, Value::Null);
    assert_eq!(
        v["documents"][0]["sections"][0]["links"][0]["status"],
        "intent-changed"
    );
    assert_eq!(v["files"][0]["path"], "src/calendar/reminders.py", "{v}");
    let (_, v) = ask(
        &s.root,
        "GET",
        "/api/links?query=reminder&suggest=true",
        Value::Null,
    );
    assert!(v["documents"].is_array(), "{v}");

    let (status, v) = ask(
        &s.root,
        "POST",
        "/api/follow-ups/dismiss",
        json!({"id": changed}),
    );
    assert_eq!(status, 400, "a reason is required: {v}");
    assert!(v["error"].is_string(), "{v}");
    let (status, v) = ask(&s.root, "POST", "/api/links", json!({"confirm": [changed]}));
    assert_eq!(
        (status, &v["recorded"]),
        (200, &json!({"confirmed": 1})),
        "{v}"
    );
    let accept = json!({"id": "f:unlinked-change:src/mail", "reason": "a spike"});
    let (status, v) = ask(&s.root, "POST", "/api/follow-ups/dismiss", accept);
    assert_eq!((status, &v["reason"]), (200, &json!("a spike")), "{v}");
    let (_, v) = ask(&s.root, "GET", "/api/follow-ups", Value::Null);
    assert!(
        !ids(&v["items"]).contains(&"f:unlinked-change:src/mail"),
        "{v}"
    );
    assert_eq!(
        ask(&s.root, "GET", "/api/links?path=nowhere.md", Value::Null).0,
        400
    );
}

#[test]
fn a_page_undoes_a_graph_edit() {
    let s = Sample::new("web-revert");
    state(&s);
    let fact = json!({"requirements": [{"intent": "product.md#reminders",
        "quote": "A reminder names the title of the event.",
        "statement": "A reminder names the title.", "entities": ["ent:app::reminder"]}]});
    let (_, v) = ask(&s.root, "POST", "/api/links", fact);
    assert_eq!(v["recorded"]["requirements"], 1, "{v}");
    // The API's ids name their set.
    let made = v["ids"][0].as_str().unwrap().to_string();
    assert!(made.starts_with("req:app::"), "{v}");
    let generation = crate::store::read_generation(&s.root.join(".jazyk/app"));
    let undo = json!({"generation": generation});
    let (status, v) = ask(&s.root, "POST", "/api/graph/revert", undo.clone());
    assert_eq!((status, &v["reverted"]), (200, &json!(generation)), "{v}");
    let held = |id: &str| {
        let store = crate::store::Store::load(&s.root.join(".jazyk/app"));
        store.graph.requirements.contains_key(id)
    };
    assert!(!held(&made.replace("app::", "")));
    assert_eq!(ask(&s.root, "POST", "/api/graph/revert", json!({})).0, 400);
}

#[test]
fn a_person_answers_a_document_from_a_page() {
    let s = Sample::new("web-proposals");
    state(&s);
    let (status, v) = ask(&s.root, "GET", "/api/proposals", Value::Null);
    let one =
        json!({"documents": [{"document": "docs/product.md", "proposals": 1, "criteria": 1}]});
    assert_eq!((status, &v), (200, &one));
    let draft = "/api/proposals?document=docs/product.md";
    let (_, v) = ask(&s.root, "GET", draft, Value::Null);
    let first = &v["proposals"][0];
    assert_eq!(first["section"], "docs/product.md#/calendar-app/reminders");
    assert!(first["subjects"][0]
        .as_str()
        .unwrap()
        .starts_with("crit:app::"));

    assert_eq!(
        ask(
            &s.root,
            "POST",
            "/api/proposals",
            json!({"document": "x.md"})
        )
        .0,
        400
    );
    let nothing = json!({"document": "docs/architecture.md", "decision": "accept"});
    assert_eq!(ask(&s.root, "POST", "/api/proposals", nothing).0, 404);
    let yes = json!({"document": "docs/product.md", "decision": "accept"});
    let (status, v) = ask(&s.root, "POST", "/api/proposals", yes);
    assert_eq!(
        (status, v["answered"].as_array().unwrap().len()),
        (200, 1),
        "{v}"
    );
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    assert!(
        text.contains("An event at 10:00 has its reminder at 09:50."),
        "{text}"
    );
}

#[test]
fn a_proposal_of_several_sets_names_its_set() {
    let s = Sample::new("web-sets");
    state(&s);
    let config = std::fs::read_to_string(s.root.join(".jazyk/jazyk.toml")).unwrap();
    let second = "\n[[sets]]\nid = \"copy\"\nname = \"Copy\"\ndocs = [\"docs/product.md\"]\n";
    s.write(".jazyk/jazyk.toml", &(config + second));
    let (from, to) = (s.root.join(".jazyk/app"), s.root.join(".jazyk/copy"));
    copy(&from.join("graph"), &to.join("graph"));
    copy(&from.join("store.yaml"), &to.join("store.yaml"));
    let (_, v) = ask(&s.root, "GET", "/api/proposals", Value::Null);
    let sets: Vec<&str> = v["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["setId"].as_str().unwrap())
        .collect();
    assert_eq!(sets, ["app", "copy"], "{v}");
    let mut yes = json!({"document": "docs/product.md", "decision": "retract"});
    let (status, v) = ask(&s.root, "POST", "/api/proposals", yes.clone());
    assert_eq!(status, 400);
    assert!(v["error"].as_str().unwrap().contains("app, copy"), "{v}");
    yes["setId"] = json!("copy");
    let (status, v) = ask(&s.root, "POST", "/api/proposals", yes);
    assert_eq!(status, 200, "{v}");
    assert!(
        v["answered"][0]
            .as_str()
            .unwrap()
            .starts_with("diag:copy::"),
        "{v}"
    );
    let (_, v) = ask(&s.root, "GET", "/api/sets/copy/proposals", Value::Null);
    assert_eq!(v["documents"], json!([]));
    let (_, v) = ask(&s.root, "GET", "/api/proposals?setId=app", Value::Null);
    assert_eq!(v["documents"].as_array().unwrap().len(), 1, "{v}");
}

// A tab holds its project in memory and has no git: the change starts at the first look
// and then at every sync. Mirrors docs/frontends/wasm.md#links-and-follow-ups.
#[test]
fn a_tab_links_without_git() {
    let files = [
        (
            ".jazyk/jazyk.toml",
            "version = 1\n\n[[sets]]\nid = \"app\"\nname = \"App\"\ndocs = [\"docs/**/*.md\"]\n",
        ),
        ("docs/a.md", "# Notes\n\nA note has a title.\n"),
        ("src/note.js", "export const title = \"\";\n"),
    ];
    let files: std::collections::BTreeMap<String, Vec<u8>> = files
        .into_iter()
        .map(|(path, text)| (path.to_string(), text.as_bytes().to_vec()))
        .collect();
    let _tab = crate::vfs::Scope::enter(&files);
    let root = Path::new("/project");
    let (status, v) = ask(root, "GET", "/api/follow-ups", Value::Null);
    assert_eq!((status, &v["items"]), (200, &json!([])), "{v}");
    assert!(
        v["change"]["note"].is_string(),
        "the first look says so: {v}"
    );
    crate::vfs::write(
        "/project/docs/a.md",
        "# Notes\n\nA note has a title and a date.\n",
    )
    .unwrap();
    let (_, v) = ask(root, "GET", "/api/follow-ups", Value::Null);
    assert_eq!(ids(&v["items"]), ["f:unimplemented:docs/a.md"], "{v}");
    let link = json!({"links": [{"intent": "a.md#notes", "files": ["src/note.js"]}]});
    let (_, v) = ask(root, "POST", "/api/links", link);
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    assert_eq!(v["change"]["base"], "last sync", "{v}");
    let (status, v) = ask(root, "GET", "/api/links?base=main", Value::Null);
    assert_eq!(status, 400, "{v}");
}
