use super::*;
use crate::store::{Commit, EditPolicy, Op, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

mod changes;
mod given;
mod moves;
mod nested;
mod prose;
mod questions;
mod replies;
mod settled;
mod suggestions;
mod unread;
mod waiting;

const CONFIG: &str = "version = 1\n\n[[sets]]\nid = \"app\"\nname = \"App\"\ndocs = [\"docs/**/*.md\"]\nroots = [\"docs/product.md\"]\n";

const PRODUCT: &str = "# Calendar app

The app keeps events and reminds people of them.

## Reminders

A reminder fires ten minutes before the event.
A reminder names the title of the event.

## Attendees

The attendee editor expands a group into its members.
";

const DESIGN: &str = "# Architecture

The app has two modules.

## Calendar

`calendar/` owns reminders. See [reminders](product.md#reminders).
The calendar never imports the mail module.

## Mail

`src/mail/` sends invitations.
";

const REMINDERS: &str = "docs/product.md#/calendar-app/reminders";

// A small project with documents, code, and its own repository.
pub(crate) struct Sample {
    pub(crate) root: PathBuf,
}

impl Drop for Sample {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

impl Sample {
    fn bare(tag: &str) -> Sample {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "jazyk-trace-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::remove_dir_all(&root).ok();
        let sample = Sample { root };
        sample.write(".jazyk/jazyk.toml", CONFIG);
        sample.write("docs/product.md", PRODUCT);
        sample.write("docs/architecture.md", DESIGN);
        sample.write("src/calendar/reminders.py", "LEAD = 10\n");
        sample.write("src/calendar/attendees.py", "def expand(group): ...\n");
        sample.write("src/mail/invite.py", "def invite(): ...\n");
        sample.write("tests/test_reminders.py", "def test_lead(): ...\n");
        sample
    }

    // The same with everything committed, so the change starts empty.
    pub(crate) fn new(tag: &str) -> Sample {
        let sample = Sample::bare(tag);
        sample.git(&["init", "-q", "-b", "main"]);
        sample.commit("start");
        sample
    }

    pub(crate) fn write(&self, path: &str, text: &str) {
        let file = self.root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    pub(crate) fn edit(&self, path: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.root.join(path)).unwrap();
        assert!(text.contains(from), "{path} lacks {from:?}");
        self.write(path, &text.replace(from, to));
    }

    fn git(&self, args: &[&str]) -> String {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                // A checkout on Windows would change every line otherwise.
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8_lossy(&done.stdout).to_string()
    }

    pub(crate) fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
    }

    fn at(&self) -> At<'_> {
        At {
            root: &self.root,
            project: None,
            set: None,
            base: None,
            looks: true,
        }
    }

    pub(crate) fn sync(&self, args: Value) -> Value {
        sync::sync(&self.at(), &args, &crate::mcp::record_requirements).unwrap()
    }

    fn trace(&self, args: Value) -> Value {
        query::trace(&self.at(), &args).unwrap()
    }

    fn follow_ups(&self, args: Value) -> Value {
        lists::follow_ups(&self.at(), &args).unwrap()
    }

    // The ids of the change's follow-ups, or of the project's.
    fn open(&self, scope: &str) -> Vec<String> {
        ids(&self.follow_ups(json!({"scope": scope}))["items"])
    }

    fn out(&self) -> PathBuf {
        self.root.join(".jazyk/app")
    }

    fn link_files(&self) -> Vec<String> {
        let dir = self.out().join("gen/links");
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    // A requirement on one sentence of the reminders, bound to files as `bind` leaves it.
    pub(crate) fn bind(&self, sentence: &str, files: &[&str]) -> String {
        if Store::load(&self.out()).graph.entities.is_empty() {
            self.graph(vec![entity(
                "ent:reminder",
                "Reminder",
                &[("docs/product.md", "/calendar-app/reminders", sentence)],
            )]);
        }
        let v = self.sync(
            json!({"requirements": {"intent": REMINDERS, "quote": sentence,
            "statement": sentence, "entities": ["ent:reminder"]}}),
        );
        let req = v["ids"][0].as_str().unwrap().to_string();
        let gs = crate::gen::GenSettings::resolve(&self.project());
        let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
        let row: crate::gen::ReqRow = serde_json::from_value(json!({
            "entity": "ent:reminder",
            "files": files,
            "test": {"kind": "llm", "label": "review", "artifact": "", "name": "", "run": ""},
            "hashes": {
                "requirement": crate::model::hash_hex(sentence),
                "files": crate::gen::hash_implementing(&self.out(), &gs, &files),
                "test": "",
            },
        }))
        .unwrap();
        crate::gen::Ledger::update(&self.out(), |ledger| {
            ledger.requirements.insert(req.clone(), row);
            Ok(())
        })
        .unwrap();
        req
    }

    fn project(&self) -> crate::project::Project {
        crate::document_sets::Workspace::load(&self.root)
            .unwrap()
            .resolve(Some("app"))
            .unwrap()
    }

    // Record graph facts the way a chat does.
    pub(crate) fn graph(&self, ops: Vec<Op>) -> Store {
        let mut store = Store::load(&self.out());
        let (parsed, _) = crate::reconcile::parse_all(&self.project());
        let report = store.apply_with_docs(
            ops,
            &Commit {
                policy: EditPolicy::Open,
                ..Commit::store("chat-graph-edit")
            },
            &parsed,
        );
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
        store
    }
}

fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| i["id"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn one(ids: &[String], kind: &str) -> String {
    let found: Vec<&String> = ids
        .iter()
        .filter(|id| id.starts_with(&format!("f:{kind}:")))
        .collect();
    assert_eq!(found.len(), 1, "one {kind} in {ids:?}");
    found[0].clone()
}

fn entity(id: &str, name: &str, mentions: &[(&str, &str, &str)]) -> Op {
    Op::CreateEntity {
        id: id.into(),
        entity: crate::model::Entity {
            name: name.into(),
            mentions: mentions
                .iter()
                .map(|(doc, section, quote)| source(doc, section, quote))
                .collect(),
            ..Default::default()
        },
    }
}

// A finding as a check or a session files it.
fn finding(rule: &str, subjects: &[&str]) -> Op {
    let diagnostic = json!({
        "rule": rule, "subjects": subjects, "severity": "warning", "lifecycle": "open",
        "message": format!("{rule} of {}", subjects.join(", ")),
    });
    Op::ReportDiagnostic {
        id: format!(
            "diag:{rule}-{}",
            &crate::model::hash_hex(&subjects.join(" "))[..4]
        ),
        diagnostic: serde_json::from_value(diagnostic).unwrap(),
    }
}

fn source(doc: &str, section: &str, quote: &str) -> crate::model::SourceRef {
    crate::model::SourceRef {
        doc: doc.into(),
        section: section.into(),
        quote: quote.into(),
    }
}

// ---- links ----

#[test]
fn a_link_reads_current_until_one_of_its_sides_moves() {
    let s = Sample::new("status");
    let v = s.sync(json!({"links": [
        {"intent": "product.md#reminders", "files": ["src/calendar/reminders.py"],
         "tests": [{"path": "tests/test_reminders.py", "name": "test_lead", "result": "pass"}]},
    ]}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    assert!(v.get("rejected").is_none(), "{v}");
    let status = || {
        let v = s.trace(json!({"paths": ["src/calendar/reminders.py"]}));
        v["files"][0]["intent"][0]["status"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(status(), "current");
    s.commit("linked");

    // An edit of the code asks once whether both still agree, and an older one never.
    s.write("src/calendar/reminders.py", "LEAD = 10  # minutes\n");
    assert_eq!(status(), "code-changed");
    assert_eq!(
        s.open("change"),
        ["f:code-changed:src/calendar/reminders.py"]
    );
    s.commit("tidied");
    assert_eq!(status(), "code-changed");
    assert_eq!(s.open("project").len(), 2, "{:?}", s.open("project"));
    s.write("src/calendar/reminders.py", "LEAD = 10\n");
    s.commit("as it was");

    s.edit("docs/product.md", "ten minutes", "five minutes");
    assert_eq!(status(), "intent-changed");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["counts"], json!({"error": 0, "warning": 1, "info": 0}));
    assert_eq!(v["change"]["sections"], 1, "{v}");
    assert_eq!(
        v["items"][0]["excerpt"],
        "A reminder fires five minutes before the event."
    );

    // Nobody touched the code, so the change alone confirms nothing.
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    assert_eq!(status(), "intent-changed");

    // Both sides moved: the agent says they agree.
    s.write("src/calendar/reminders.py", "LEAD = 5\n");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["items"][0]["severity"], "info", "{v}");
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert_eq!(status(), "current");
    assert_eq!(s.open("change"), Vec::<String>::new());
}

#[test]
fn a_link_is_confirmed_by_its_id_its_anchor_or_its_follow_up() {
    let s = Sample::new("confirm");
    s.sync(json!({"links": {"intent": REMINDERS, "files": "src/calendar/reminders.py"}}));
    for (lead, by) in [
        ("five", "link"),
        ("six", "anchor"),
        ("seven", "follow-up"),
        ("eight", "short"),
    ] {
        let text = PRODUCT.replace("ten minutes", &format!("{lead} minutes"));
        s.write("docs/product.md", &text);
        let id = one(&s.open("change"), "intent-changed");
        let name = match by {
            "link" => id
                .rsplit_once("lnk:")
                .map(|(_, t)| format!("lnk:{t}"))
                .unwrap(),
            "anchor" => REMINDERS.to_string(),
            "short" => "product.md#reminders".to_string(),
            _ => id,
        };
        let v = s.sync(json!({"confirm": [name]}));
        assert_eq!(v["recorded"], json!({"confirmed": 1}), "{by}: {v}");
    }
}

// A confirmation covers whatever changed since the last one, and says which files had
// changed before this change already. So does the follow-up that asks for it, or an agent
// confirms an edit it never read (plans/sidecar-compilation.md, round 16).
// Mirrors docs/compiler/trace.md#confirming.
#[test]
fn a_confirmation_names_the_older_edits_it_covers() {
    let s = Sample::new("older-edits");
    let code = "src/calendar/reminders.py";
    s.sync(json!({"links": [{"intent": "product.md#reminders", "files": [code]}]}));
    s.commit("linked");
    s.write(code, "LEAD = 10  # minutes\n");
    s.commit("an edit that asked for nothing");

    let asked = std::cell::RefCell::new(String::new());
    let both = |was: &str, lead: &str, code_now: &str| {
        s.edit("docs/product.md", was, lead);
        s.write(code, code_now);
        let open = s.follow_ups(json!({"kinds": "intent-changed"}));
        *asked.borrow_mut() = open["items"][0]["do"].as_str().unwrap().to_string();
        let v = s.sync(json!({"confirm": "change"}));
        assert_eq!(v["recorded"]["confirmed"], 1, "{v}");
        v
    };
    let v = both("ten minutes", "five minutes", "LEAD = 5\n");
    let notes = v["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{v}");
    let note = notes[0].as_str().unwrap();
    let start = format!("{REMINDERS}: {code} had already changed before this change");
    assert!(note.starts_with(&start), "{note}");
    // Both name what the commit says it did.
    let said = "(\"an edit that asked for nothing\")";
    assert!(note.contains(said), "{note}");
    assert!(asked.borrow().contains(said), "{}", asked.borrow());
    // The command shows that one edit, and nothing from before somebody linked the file.
    let (_, command) = note.split_once("`git ").unwrap();
    let (command, _) = command.split_once('`').unwrap();
    let before = format!("an edit of {code} from before this change");
    assert!(
        asked.borrow().contains(&before) && asked.borrow().ends_with(&format!("`git {command}`")),
        "{}",
        asked.borrow()
    );
    let args: Vec<&str> = command.split(' ').collect();
    let shown = s.git(&args);
    assert_eq!(shown.matches("\ncommit ").count(), 0, "{shown}");
    assert!(
        shown.contains("an edit that asked for nothing") && shown.contains("+LEAD = 10  # minutes"),
        "{shown}"
    );

    // What the change itself recorded is no older edit, and neither is its own work.
    let v = both("five minutes", "four minutes", "LEAD = 4\n");
    assert!(v.get("notes").is_none(), "{v}");
    assert!(!asked.borrow().contains("git log"), "{}", asked.borrow());
    s.commit("four minutes");
    let v = both("four minutes", "three minutes", "LEAD = 3\n");
    assert!(v.get("notes").is_none(), "{v}");
    s.commit("three minutes");

    // A link can hold a state of the file no commit has. Then the whole history shows it.
    s.write(code, "LEAD = 3  # linked like this\n");
    s.sync(json!({"confirm": [REMINDERS]}));
    s.write(code, "LEAD = 3  # and committed like this\n");
    s.commit("after the link");
    let v = both("three minutes", "two minutes", "LEAD = 2\n");
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.contains("`git log -p ") && !note.contains(".."),
        "{note}"
    );
    // The subjects of a whole history would name edits somebody had read.
    assert!(!note.contains("(\""), "{note}");
}

#[test]
fn an_anchor_follows_text_that_moved() {
    let s = Sample::new("moved");
    s.sync(json!({"links": [
        {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]},
        {"intent": "product.md#attendees",
         "quote": "The attendee editor expands a group into its members.",
         "files": ["src/calendar/attendees.py"]},
    ]}));
    let before = s.link_files();
    s.commit("linked");
    // A renamed heading, and a sentence that went to another section.
    s.edit("docs/product.md", "## Reminders", "## Alerts");
    s.edit(
        "docs/product.md",
        "## Attendees\n\nThe attendee editor expands a group into its members.\n",
        "",
    );
    s.edit(
        "docs/product.md",
        "The app keeps events and reminds people of them.",
        "The app keeps events and reminds people of them.\nThe attendee editor expands a group into its members.",
    );
    let v = s.trace(json!({"paths": ["src/calendar"]}));
    let at: Vec<(&str, &str)> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["intent"][0]["section"].as_str().unwrap(),
                f["intent"][0]["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        at,
        [
            ("docs/product.md#/calendar-app", "current"),
            ("docs/product.md#/calendar-app/alerts", "current"),
        ]
    );
    // The next confirmation rewrites the anchors.
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 2}), "{v}");
    let after = s.link_files();
    assert_eq!(after.len(), 2);
    assert!(after.iter().all(|f| !before.contains(f)), "{after:?}");
    let v = s.trace(json!({"paths": ["product.md#alerts"]}));
    assert_eq!(
        v["documents"][0]["sections"][0]["links"][0]["status"],
        "current"
    );
}

#[test]
fn a_reworded_sentence_offers_the_nearest_one() {
    let s = Sample::new("reworded");
    s.sync(json!({"links": {"intent": REMINDERS,
        "quote": "A reminder fires ten minutes before the event.",
        "files": ["src/calendar/reminders.py"]}}));
    s.commit("linked");
    // An edit beside the sentence leaves the link as it is.
    s.edit("docs/product.md", "names the title", "shows the title");
    let open = s.open("change");
    assert!(
        !open.iter().any(|id| id.contains("intent-changed")),
        "{open:?}"
    );
    s.edit("docs/product.md", "fires ten minutes", "rings ten minutes");
    let v = s.follow_ups(json!({"kinds": ["intent-changed"]}));
    let item = &v["items"][0];
    assert!(
        item["do"]
            .as_str()
            .unwrap()
            .contains("A reminder rings ten minutes before the event."),
        "{v}"
    );
    let id = item["id"].as_str().unwrap().to_string();
    let v = s.sync(json!({"confirm": [id]}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    let v = s.trace(json!({"paths": ["src/calendar/reminders.py"]}));
    assert_eq!(
        v["files"][0]["intent"][0]["quote"],
        "A reminder rings ten minutes before the event."
    );
    assert_eq!(v["files"][0]["intent"][0]["status"], "current");
}

// A sentence that grew around a quote is nearer to it than a short one with half its words.
#[test]
fn a_quote_reads_on_in_the_longer_sentence_that_took_it_in() {
    let quote = "`--days 14` sets the number of days.";
    let grown =
        "The option `--start 2026-06-30` sets the start day, `--days 14` sets the number of \
                 days, and `--location \"Room 2\"` limits the agenda to that location.";
    let among = [
        "The number of days is seven by default, and at least one.".to_string(),
        grown.to_string(),
    ];
    assert_eq!(super::version_of(quote, &among), Some(&among[1]));
    // Without it the short one stays the hint, and a stray word is none.
    assert_eq!(super::version_of(quote, &among[..1]), Some(&among[0]));
    let stray =
        ["The agenda lists the events of a number of rooms, one line per room.".to_string()];
    assert_eq!(super::version_of("The number is shown.", &stray), None);
}

#[test]
fn text_and_code_that_are_gone_are_errors_with_a_repair() {
    let s = Sample::new("gone");
    s.sync(json!({"links": [
        {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]},
        {"intent": "product.md#attendees", "files": ["src/calendar/attendees.py"]},
    ]}));
    s.commit("linked");
    std::fs::remove_file(s.root.join("src/calendar/reminders.py")).unwrap();
    let text = PRODUCT.split("## Attendees").next().unwrap().to_string();
    s.write("docs/product.md", &text);
    let open = s.open("change");
    let (code, intent) = (one(&open, "code-gone"), one(&open, "intent-gone"));
    // Neither can be confirmed.
    let v = s.sync(json!({"confirm": [code, intent]}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    assert_eq!(v["rejected"].as_array().unwrap().len(), 2, "{v}");
    assert!(v["rejected"][0]["repair"].is_string(), "{v}");
    // A new file takes the place of the one that is gone.
    s.write("src/calendar/alerts.py", "LEAD = 10\n# other\n");
    let v = s.sync(json!({
        "links": {"intent": REMINDERS, "files": ["src/calendar/alerts.py"]},
        "unlink": ["docs/product.md#/calendar-app/attendees"],
    }));
    assert_eq!(v["recorded"], json!({"links": 1, "unlinked": 1}), "{v}");
    assert_eq!(v["followUps"]["counts"]["error"], 0, "{v}");
    assert_eq!(s.link_files().len(), 1);
}

// Text that is gone is still a name, so one call drops every link that stood on it.
#[test]
fn text_that_is_gone_names_the_links_it_left() {
    let s = Sample::new("gone-name");
    let links = json!({"links": [
        {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]},
        {"intent": REMINDERS, "quote": "A reminder names the title of the event.",
            "files": ["src/calendar/attendees.py"]},
        {"intent": "product.md#attendees", "files": ["src/calendar/attendees.py"]},
    ]});
    s.sync(links);
    s.commit("links");
    s.edit(
        "docs/product.md",
        "## Reminders\n\nA reminder fires ten minutes before the event.\nA reminder names the title of the event.\n\n",
        "",
    );
    let open = s.open("change");
    assert_eq!(open.len(), 3, "{open:?}");
    // The other document still links to the section.
    one(&open, "broken-link");
    let v = s.sync(json!({"unlink": ["product.md#reminders"]}));
    assert!(v["rejected"].is_null(), "{v}");
    assert_eq!(v["recorded"]["unlinked"], 1);
    assert_eq!(s.link_files().len(), 1);
    // The other section still stands, and a name that never was one is refused.
    let v = s.sync(json!({"unlink": ["product.md#reminders"]}));
    assert_eq!(v["rejected"].as_array().unwrap().len(), 1, "{v}");
    std::fs::remove_file(s.root.join("docs/product.md")).unwrap();
    let v = s.sync(json!({"unlink": ["docs/product.md"]}));
    assert!(v["rejected"].is_null(), "{v}");
    assert!(s.link_files().is_empty());
}

#[test]
fn a_renamed_file_keeps_its_link() {
    let s = Sample::new("renamed");
    let code = "LEAD = 10\n\ndef fires_at(event):\n    return event.start - LEAD\n";
    s.write("src/calendar/reminders.py", code);
    s.sync(json!({"links": {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]}}));
    s.commit("linked");
    s.git(&["mv", "src/calendar/reminders.py", "src/calendar/alerts.py"]);
    let open = s.open("change");
    assert!(
        !open.iter().any(|id| id.starts_with("f:code-gone")),
        "{open:?}"
    );
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    let v = s.trace(json!({"paths": ["src/calendar/alerts.py"]}));
    assert_eq!(v["files"][0]["intent"][0]["status"], "current", "{v}");
}

// ---- sync ----

#[test]
fn a_wrong_item_comes_back_with_its_repair_and_the_others_are_recorded() {
    let s = Sample::new("rejected");
    let v = s.sync(json!({
        "links": [
            {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]},
            {"intent": "product.md#attendees", "files": ["src/calendar/attendes.py"]},
            {"intent": "product.md#attendants", "files": ["src/calendar/attendees.py"]},
            {"intent": "product.md#attendees", "file": "src/calendar/attendees.py"},
            {"intent": "product.md#attendees"},
        ],
        "link": [],
    }));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let rejected = v["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 5, "{v}");
    let repair = |item: &str| {
        rejected
            .iter()
            .find(|r| r["item"] == item)
            .unwrap_or_else(|| panic!("{item} in {v}"))["repair"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        repair("links[1]").contains("src/calendar/attendees.py"),
        "{v}"
    );
    assert!(
        repair("links[2]").contains("/calendar-app/attendees"),
        "{v}"
    );
    assert!(repair("links[3]").contains("files"), "{v}");
    assert!(repair("link").contains("links"), "{v}");
}

#[test]
fn a_dry_run_and_a_call_without_arguments_write_nothing() {
    let s = Sample::new("dry");
    let v = s.sync(json!({}));
    assert!(v.get("recorded").is_none(), "{v}");
    let v = s.sync(json!({
        "links": {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]},
        "components": {"component": "architecture.md#calendar", "paths": ["src/calendar"]},
        "dryRun": true,
    }));
    assert_eq!(
        v["wouldRecord"],
        json!({"components": 1, "links": 1}),
        "{v}"
    );
    assert!(v.get("recorded").is_none(), "{v}");
    let mut left = Vec::new();
    for entry in std::fs::read_dir(s.root.join(".jazyk")).unwrap().flatten() {
        left.push(entry.file_name().to_string_lossy().to_string());
    }
    assert_eq!(left, ["jazyk.toml"]);
}

#[test]
fn a_test_file_is_recorded_as_a_test() {
    let s = Sample::new("tests");
    s.sync(json!({"links": {"intent": REMINDERS,
        "files": ["src/calendar/reminders.py", "tests/test_reminders.py"]}}));
    let v = s.trace(json!({"paths": [REMINDERS]}));
    let link = &v["documents"][0]["sections"][0]["links"][0];
    assert_eq!(link["files"], json!(["src/calendar/reminders.py"]), "{v}");
    assert_eq!(
        link["tests"],
        json!([{"path": "tests/test_reminders.py"}]),
        "{v}"
    );
    // A result the agent reports joins the same test, and a failure is an error.
    let v = s.sync(json!({"links": {"intent": REMINDERS,
        "tests": [{"path": "tests/test_reminders.py", "result": "fail"}]}}));
    let v = &v["followUps"]["top"];
    assert!(
        ids(v).iter().any(|id| id.starts_with("f:failing-test:")),
        "{v}"
    );
}

// ---- the change ----

#[test]
fn the_change_is_what_the_branch_did() {
    let s = Sample::new("branch");
    s.git(&["checkout", "-q", "-b", "feature"]);
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.commit("the text");
    s.git(&["checkout", "-q", "main"]);
    s.write("src/calendar/other.py", "x = 1\n");
    s.commit("elsewhere");
    s.git(&["checkout", "-q", "feature"]);
    s.write("src/export/ics.py", "def ics(): ...\n");
    let v = s.trace(json!({}));
    assert_eq!(v["change"]["base"], "main", "{v}");
    assert_eq!(v["change"]["sections"], 1, "{v}");
    // The untracked file belongs to it, and what main did meanwhile does not.
    assert_eq!(v["change"]["files"], 1, "{v}");
    assert_eq!(v["files"][0]["path"], "src/export/ics.py");
    let against_itself = At {
        base: Some("HEAD"),
        ..s.at()
    };
    let v = query::trace(&against_itself, &json!({})).unwrap();
    assert_eq!(v["change"]["sections"], 0, "{v}");
    let unknown = At {
        base: Some("nowhere"),
        ..s.at()
    };
    assert_eq!(
        query::trace(&unknown, &json!({})).unwrap_err().rule,
        "unknown-base"
    );
}

#[test]
fn new_text_and_new_code_ask_to_be_linked() {
    let s = Sample::new("unlinked");
    s.write(
        "docs/product.md",
        &format!("{PRODUCT}\n## Snooze\n\nA person can snooze a reminder.\n"),
    );
    s.write("src/calendar/snooze.py", "def snooze(): ...\n");
    s.write("src/export/ics.py", "def ics(): ...\n");
    let open = s.open("change");
    assert_eq!(
        one(&open, "unimplemented"),
        "f:unimplemented:docs/product.md"
    );
    assert_eq!(
        one(&open, "unlinked-change"),
        "f:unlinked-change:src/calendar"
    );
    assert_eq!(one(&open, "unmapped-code"), "f:unmapped-code:src/export");
    let v = s.sync(json!({
        "links": [
            {"intent": "product.md#snooze", "files": ["src/calendar/snooze.py"]},
        ],
    }));
    let open = ids(&v["followUps"]["top"]);
    assert!(!open.iter().any(|id| id.contains("unlinked-change")), "{v}");
    assert!(!open.iter().any(|id| id.contains("unimplemented")), "{v}");
    one(&open, "unmapped-code");
    // Nobody has to map it: accepted, it stays away with whatever the folder gets.
    let v = lists::dismiss(
        &s.at(),
        &json!({"id": "f:unmapped-code:src/export", "reason": "a trial"}),
    )
    .unwrap();
    assert_eq!(v["dismissed"], "f:unmapped-code:src/export");
    assert_eq!(s.open("change"), [one(&s.open("change"), "untested")]);
    s.write("src/export/csv.py", "def csv(): ...\n");
    let open = s.open("change");
    assert!(!open.iter().any(|id| id.contains("src/export")), "{open:?}");
}

#[test]
fn a_dismissal_can_be_withdrawn_and_goes_with_its_follow_up() {
    let s = Sample::new("dismiss");
    s.sync(json!({"links": {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]}}));
    s.commit("linked");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let id = one(&s.open("change"), "intent-changed");
    let dismiss = |args: Value| lists::dismiss(&s.at(), &args);
    assert_eq!(
        dismiss(json!({"id": id})).unwrap_err().rule,
        "missing-argument"
    );
    dismiss(json!({"id": id, "reason": "the code reads the setting"})).unwrap();
    assert_eq!(s.open("change"), Vec::<String>::new());
    // The link still says that its text moved on.
    let v = s.trace(json!({"paths": [REMINDERS]}));
    assert_eq!(
        v["documents"][0]["sections"][0]["links"][0]["status"],
        "intent-changed"
    );
    dismiss(json!({"id": id, "undo": true})).unwrap();
    assert_eq!(s.open("change"), std::slice::from_ref(&id));
    assert_eq!(
        dismiss(json!({"id": id, "undo": true})).unwrap_err().rule,
        "unknown-follow-up"
    );
    // Once the follow-up is gone, the next sync drops the decision.
    dismiss(json!({"id": id, "reason": "for now"})).unwrap();
    let kept = s.out().join("graph/decisions/dismissed");
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1);
    s.sync(json!({"confirm": [REMINDERS]}));
    assert_eq!(std::fs::read_dir(&kept).map_or(0, |d| d.count()), 0);
}

// Without an answer in time nobody knows the change. A project without git, a branch without
// new files, and text that nobody waits for would all be guesses.
// Mirrors docs/compiler/trace.md#the-change.
#[test]
fn an_answer_of_git_that_comes_too_late_is_refused() {
    use super::change::from_git::{in_time, read, read_old_docs, waiting};
    use crate::git::{Git, PATIENCE};
    let s = Sample::new("late-git");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let hasty = || Git::new(&s.root, std::time::Duration::ZERO);
    assert_eq!(read(&hasty(), None).unwrap_err().rule, "git-failed");
    assert_eq!(read(&hasty(), Some("main")).unwrap_err().rule, "git-failed");
    let patient = Git::new(&s.root, PATIENCE);
    let mut diff = read(&patient, None).unwrap().unwrap();
    assert_eq!(diff.paths.len(), 1);
    let any = |_: &str| true;
    let git = hasty();
    assert!(waiting(&git, &diff, any, any).is_none());
    assert_eq!(in_time(&git).unwrap_err().rule, "git-failed");
    let git = hasty();
    read_old_docs(&git, &mut diff, any);
    assert_eq!(in_time(&git).unwrap_err().rule, "git-failed");
    // A question that fails in time has its answer.
    assert_eq!(
        read(&patient, Some("nowhere")).unwrap_err().rule,
        "unknown-base"
    );
    assert!(in_time(&patient).is_ok());
    let bare = Sample::bare("late-git-none");
    assert!(read(&Git::new(&bare.root, PATIENCE), None)
        .unwrap()
        .is_none());
}

#[test]
fn without_git_the_change_is_what_differs_from_the_last_sync() {
    let s = Sample::bare("no-git");
    let v = s.trace(json!({}));
    assert_eq!(v["change"]["base"], "last sync", "{v}");
    assert!(v["change"]["note"].is_string(), "{v}");
    assert_eq!(v["change"]["files"], 0, "{v}");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.write("src/calendar/reminders.py", "LEAD = 5\n");
    let v = s.trace(json!({}));
    assert!(v["change"].get("note").is_none(), "{v}");
    assert_eq!(v["change"]["sections"], 1, "{v}");
    assert_eq!(v["change"]["files"], 1, "{v}");
    // A sync closes what is linked, and the rest stays in the change.
    s.write("src/mail/digest.py", "def digest(): ...\n");
    let v = s.sync(json!({"links": {"intent": REMINDERS,
        "files": ["src/calendar/reminders.py"], "tests": ["tests/test_reminders.py"]}}));
    assert_eq!(v["change"]["files"], 2, "{v}");
    let v = s.trace(json!({}));
    assert_eq!(v["change"]["sections"], 0, "{v}");
    assert_eq!(v["change"]["files"], 1, "{v}");
    assert_eq!(v["files"][0]["path"], "src/mail/digest.py");
    let named = At {
        base: Some("main"),
        ..s.at()
    };
    assert_eq!(query::trace(&named, &json!({})).unwrap_err().rule, "no-git");
}

#[test]
fn a_look_that_leaves_no_trace_writes_nothing() {
    let s = Sample::bare("strict");
    let at = At {
        looks: false,
        ..s.at()
    };
    lists::all_follow_ups(&at, &json!({"severity": "warning"})).unwrap();
    assert!(!s.root.join(".jazyk/local").exists());
}

// ---- components ----

#[test]
fn a_component_owns_the_code_its_design_names() {
    let s = Sample::new("components");
    let open = s.open("project");
    assert_eq!(
        open,
        [
            "f:unmapped-component:docs/architecture.md#/architecture/calendar",
            "f:unmapped-component:docs/architecture.md#/architecture/mail",
        ]
    );
    let v = s.sync(json!({"components": [
        {"component": "architecture.md#calendar", "paths": ["src/calendar"]},
        {"component": "architecture.md#mail", "paths": ["src/mail/**"]},
    ]}));
    assert_eq!(v["recorded"], json!({"components": 2}), "{v}");
    assert_eq!(s.open("project"), Vec::<String>::new());
    // A change in mapped code needs no link of its own.
    s.write("src/calendar/ledger.py", "x = 1\n");
    assert_eq!(s.open("change"), Vec::<String>::new());
    let v = s.trace(json!({"paths": ["src/calendar/ledger.py"]}));
    assert_eq!(
        v["files"][0]["component"],
        "docs/architecture.md#/architecture/calendar"
    );
    let card = &v["components"][0];
    assert_eq!(card["name"], "Calendar", "{v}");
    assert_eq!(card["paths"], json!(["src/calendar/**"]), "{v}");
    // A mapping that matches nothing any more is a warning.
    std::fs::remove_dir_all(s.root.join("src/mail")).unwrap();
    one(&s.open("project"), "stated-path-missing");
    let v = s.sync(json!({"unlink": ["docs/architecture.md#/architecture/mail"]}));
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
}

#[test]
fn only_a_path_a_sentence_is_about_is_a_component() {
    let s = Sample::new("stated-paths");
    s.write("docs/examples/run.py", "print('hi')\n");
    s.write(
        "docs/architecture.md",
        "# Architecture\n\n## Files\n\n\
         An export copies `calendar/` and all pages below `docs/`.\n\
         `docs/old.md` was one of them.\n\n\
         ## Mail\n\nThe module that sends invitations lives in `src/mail/`.\n",
    );
    let stated = |s: &Sample| -> Vec<String> {
        let kinds = ["unmapped-component", "stated-path-missing"];
        let v = s.follow_ups(json!({"scope": "project", "kinds": kinds}));
        ids(&v["items"])
    };
    // The end of a path in passing, a folder of documents, and a document name no code.
    let mail = "f:unmapped-component:docs/architecture.md#/architecture/mail";
    assert_eq!(stated(&s), [mail]);
    s.edit(
        "docs/architecture.md",
        "`docs/old.md` was one of them.",
        "`docs/examples/walk.py` was one of them.",
    );
    let files = "f:stated-path-missing:docs/architecture.md#/architecture/files";
    assert_eq!(stated(&s), [files, mail]);
}

// A section about tests says where they are, and the folder is not its own.
// Mirrors docs/compiler/trace.md#stated-paths.
#[test]
fn a_section_about_tests_owns_no_code() {
    let s = Sample::new("stated-in-tests");
    s.write(
        "docs/invites.md",
        "# Invites\n\n## Tests\n\n\
         - `src/mail/`: an invite reaches its reader.\n\n\
         ### By hand\n\n- `src/calendar`: a guest answers.\n- `src/fax/`: nothing is sent.\n",
    );
    let kinds = ["unmapped-component", "stated-path-missing"];
    let v = s.follow_ups(json!({"scope": "docs/invites.md", "kinds": kinds}));
    assert_eq!(
        ids(&v["items"]),
        ["f:stated-path-missing:docs/invites.md#/invites/tests/by-hand"],
        "{v}"
    );
}

// A build makes what git ignores, and three dots leave folders out. Neither is a lost path.
// Mirrors docs/compiler/trace.md#stated-paths.
#[test]
fn a_stated_path_can_be_ignored_or_shortened() {
    let s = Sample::new("stated-ignored");
    s.write(".gitignore", "/src/build/\n*.pyc\n");
    s.write(
        "docs/building.md",
        "# Building\n\n\
         The pages are cached in `src/build/pages`, and `src/build/` is never committed.\n\
         `src/mail/invite.pyc` comes from a run.\n\
         The lead is set in `src/.../reminders.py`.\n\
         The fonts lie in `src/fonts/`, and `src/.../fonts.py` loads them.\n",
    );
    s.commit("building");
    let v = s.follow_ups(json!({"all": true, "kinds": ["stated-path-missing"]}));
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{v}");
    let note = items[0]["note"].as_str().unwrap();
    assert!(note.ends_with(": src/.../fonts.py, src/fonts/"), "{note}");
}

// A component that owns all code answers for every edit.
#[test]
fn the_folder_of_all_code_is_no_component() {
    let s = Sample::new("all-code");
    s.write(
        "docs/architecture.md",
        "# Architecture\n\nThe code lives under `src/`.\n\n\
         ## Mail\n\nThe module that sends invitations lives in `src/mail/`.\n",
    );
    let mapped = |s: &Sample| {
        let v = s.follow_ups(json!({"scope": "project", "kinds": ["unmapped-component"]}));
        ids(&v["items"])
    };
    let mail = "f:unmapped-component:docs/architecture.md#/architecture/mail";
    assert_eq!(mapped(&s), [mail]);
    // It is a part once other code stands beside it.
    s.write("tools/release.sh", "echo released\n");
    assert_eq!(mapped(&s).len(), 2);
}

#[test]
fn a_section_mapping_becomes_the_entity_of_its_name() {
    let s = Sample::new("entity");
    s.sync(json!({"components":
        {"component": "architecture.md#calendar", "paths": ["src/calendar"]}}));
    s.graph(vec![entity(
        "ent:calendar",
        "Calendar",
        &[(
            "docs/architecture.md",
            "/architecture/calendar",
            "The calendar never imports the mail module.",
        )],
    )]);
    let v = s.trace(json!({"paths": ["src/calendar/reminders.py"]}));
    assert_eq!(v["files"][0]["component"], "ent:calendar", "{v}");
    // The mapping covers the section named after it, and no other.
    let v = s.trace(json!({"paths": ["architecture.md"]}));
    let covered: Vec<&Value> = v["documents"][0]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|at| !at["coveredBy"].is_null())
        .map(|at| &at["section"])
        .collect();
    assert_eq!(
        covered,
        ["docs/architecture.md#/architecture/calendar"],
        "{v}"
    );
    let v = s.trace(json!({"paths": ["ent:calendar"]}));
    assert_eq!(v["components"][0]["component"], "ent:calendar", "{v}");
    assert!(
        v["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "src/calendar/reminders.py"),
        "{v}"
    );
}

// A page gave quiet hours a module of their own. The graph knew them as a concept only, and
// the mapping went to that concept (plans/sidecar-compilation.md, round 16).
#[test]
fn a_concept_does_not_answer_for_the_module_of_its_name() {
    let s = Sample::new("concept");
    let concept = entity(
        "ent:mail",
        "Mail",
        &[(
            "docs/product.md",
            "/calendar-app/reminders",
            "A reminder fires ten minutes before the event.",
        )],
    );
    s.graph(vec![concept]);
    let section = "docs/architecture.md#/architecture/mail";
    let open = s.open("project");
    assert!(
        open.contains(&format!("f:unmapped-component:{section}")),
        "{open:?}"
    );
    s.sync(json!({"components": {"component": "architecture.md#mail", "paths": ["src/mail"]}}));
    let owner = |s: &Sample| {
        let v = s.trace(json!({"paths": ["src/mail/invite.py"]}));
        v["files"][0]["component"].clone()
    };
    assert_eq!(owner(&s), section);
    let module = entity(
        "ent:mail-module",
        "Mail module",
        &[(
            "docs/architecture.md",
            "/architecture/mail",
            "`src/mail/` sends invitations.",
        )],
    );
    s.graph(vec![module]);
    assert_eq!(owner(&s), "ent:mail-module");
    // Its section, its name, and its id are one component with one mapping.
    for name in ["architecture.md#mail", "Mail", "ent:mail-module"] {
        s.sync(json!({"components": {"component": name, "paths": ["src/mail/**"]}}));
    }
    let v = s.trace(json!({"paths": ["ent:mail-module"]}));
    assert_eq!(v["components"].as_array().unwrap().len(), 1, "{v}");
    let v = s.sync(json!({"unlink": ["ent:mail-module"]}));
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    assert_eq!(owner(&s), Value::Null);
}

// Text that moves under a new heading brings its requirements along. They say nothing about
// what the heading names. Mirrors docs/compiler/trace.md#components.
#[test]
fn a_section_that_only_got_sentences_is_not_read_yet() {
    let s = Sample::new("moved-concept");
    let sentence = "A reminder names the title of the event.";
    let place = ("docs/product.md", "/calendar-app/reminders", sentence);
    s.graph(vec![entity("ent:titles", "Titles", &[place])]);
    s.sync(
        json!({"requirements": {"intent": REMINDERS, "quote": sentence,
        "statement": sentence, "entities": ["ent:titles"]}}),
    );
    s.commit("a concept with a requirement");
    s.edit("docs/product.md", &format!("{sentence}\n"), "");
    let text = std::fs::read_to_string(s.root.join("docs/architecture.md")).unwrap();
    s.write(
        "docs/architecture.md",
        &format!("{text}\n## Titles\n\n{sentence}\n"),
    );
    s.write("src/titles/show.py", "def show(event): ...\n");
    let section = "docs/architecture.md#/architecture/titles";
    s.sync(json!({"components": {"component": section, "paths": ["src/titles"]}}));
    // The next graph edit takes the text in. The requirement stands there from then on, with
    // the entity whose name is the heading.
    let place = (
        "docs/architecture.md",
        "/architecture",
        "The app has two modules.",
    );
    let store = s.graph(vec![entity("ent:app", "App", &[place])]);
    let mut sources = store.graph.requirements.values().flat_map(|r| &r.sources);
    assert!(
        sources.any(|at| at.section == "/architecture/titles"),
        "{:?}",
        store.graph.requirements
    );
    let v = s.trace(json!({"paths": ["src/titles/show.py"]}));
    assert_eq!(v["files"][0]["component"], section, "{v}");
}

#[test]
fn a_denied_dependency_is_found_in_the_import_lines() {
    let s = Sample::new("rule");
    s.sync(json!({"components": [
        {"component": "architecture.md#calendar", "paths": ["src/calendar"]},
        {"component": "architecture.md#mail", "paths": ["src/mail"]},
    ]}));
    s.commit("mapped");
    // The other way round nothing denies it.
    s.write(
        "src/mail/invite.py",
        "from src.calendar.reminders import LEAD\n",
    );
    s.write(
        "src/calendar/reminders.py",
        "LEAD = 10  # src.mail is no import here\n",
    );
    assert_eq!(s.open("change"), Vec::<String>::new());
    s.write(
        "src/calendar/reminders.py",
        "from src.mail.invite import invite\nLEAD = 10\n",
    );
    let v = s.follow_ups(json!({}));
    let id = one(&ids(&v["items"]), "dependency-rule");
    assert!(id.contains("src/calendar/reminders.py"), "{id}");
    assert!(
        v["items"][0]["note"]
            .as_str()
            .unwrap()
            .contains("The calendar never imports the mail module."),
        "{v}"
    );
}

// ---- the graph ----

#[test]
fn a_requirement_joins_the_trace_of_its_section() {
    let s = Sample::new("requirements");
    s.graph(vec![entity(
        "ent:reminder",
        "Reminder",
        &[(
            "docs/product.md",
            "/calendar-app/reminders",
            "A reminder fires ten minutes before the event.",
        )],
    )]);
    let v = s.sync(json!({"requirements": [
        {"intent": "product.md#reminders",
         "quote": "A reminder fires ten minutes before the event.",
         "statement": "A reminder fires ten minutes before its event starts.",
         "entities": ["ent:reminder"]},
        {"intent": "product.md#nowhere", "quote": "Nothing says this.",
         "statement": "Nothing.", "entities": ["ent:reminder"]},
    ]}));
    assert_eq!(v["recorded"], json!({"requirements": 1}), "{v}");
    assert_eq!(v["rejected"].as_array().unwrap().len(), 1, "{v}");
    let req = v["ids"][0].as_str().unwrap().to_string();
    let v = s.sync(json!({"links": {"intent": req, "files": ["src/calendar/reminders.py"]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let v = s.trace(json!({"paths": ["product.md#reminders"]}));
    let section = &v["documents"][0]["sections"][0];
    assert_eq!(section["requirements"][0]["id"], json!(req), "{v}");
    assert_eq!(section["links"][0]["requirement"], json!(req), "{v}");
    // The link covers the sentence the requirement quotes, and not the other one.
    assert_eq!(section["unlinkedSentences"], 1, "{v}");
    // Deleting it leaves the link standing for nothing, and says what it was.
    s.graph(vec![Op::DeleteRequirement {
        id: req.clone(),
        reason: "merged into the design".into(),
    }]);
    let v = s.follow_ups(json!({"kinds": ["intent-gone"], "scope": "project"}));
    let note = v["items"][0]["note"].as_str().unwrap_or_default();
    assert!(
        note.contains("A reminder fires ten minutes before its event starts."),
        "{v}"
    );
}

#[test]
fn a_row_of_the_ledger_reads_as_a_link() {
    let s = Sample::new("ledger");
    let files = ["src/calendar/reminders.py"];
    let req = s.bind("A reminder names the title of the event.", &files);
    let v = s.trace(json!({"paths": ["src/calendar/reminders.py"]}));
    let intent = &v["files"][0]["intent"][0];
    assert_eq!(intent["requirement"], json!(req), "{v}");
    assert_eq!(intent["section"], REMINDERS, "{v}");
    // Its code changed: a note, and nobody has to answer it.
    s.commit("bound");
    s.write("src/calendar/reminders.py", "LEAD = 10  # minutes\n");
    let edited = "f:code-changed:src/calendar/reminders.py".to_string();
    assert_eq!(s.open("change"), std::slice::from_ref(&edited));
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    // Whoever looked can say so all the same, and gets a link beside the row.
    let v = s.sync(json!({"confirm": [edited]}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert_eq!(v["confirmed"], json!([REMINDERS]), "{v}");
    let v = s.trace(json!({"paths": ["src/calendar/reminders.py"]}));
    let intent = v["files"][0]["intent"].as_array().unwrap();
    assert_eq!(intent.len(), 1, "{v}");
    assert_eq!(intent[0]["status"], "current", "{v}");
    assert!(intent[0]["link"].is_string(), "{v}");
    // The row itself stays as the ledger wrote it.
    let ledger = crate::gen::Ledger::load(&s.out());
    assert_eq!(ledger.requirements[&req].files, files);
    // By its id it can be confirmed too.
    s.sync(json!({"unlink": [intent[0]["link"]]}));
    let v = s.sync(json!({"confirm": [req]}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
}

// ---- meters ----

// Mirrors docs/frontends/cli.md#meters.
#[test]
fn the_meters_count_links_by_what_they_need() {
    let s = Sample::new("meters");
    human(&s);
    let read = || meters(&s.at()).unwrap();
    let v = read();
    // Six sections say something, and nobody compiled them.
    assert_eq!(
        v["extraction"],
        json!({"percent": 0, "covered": 0, "total": 6}),
        "{v}"
    );
    assert_eq!(
        v["links"],
        json!({"current": 0, "review": 0, "broken": 0, "suggested": 0})
    );
    s.sync(json!({
        "links": [
            {"intent": "product.md#reminders", "files": ["src/calendar/reminders.py"]},
            {"intent": "product.md#attendees", "files": ["src/calendar/attendees.py"]},
            {"intent": "architecture.md#mail", "files": ["src/mail/invite.py"]},
            {"intent": "docs/product.md#/calendar-app/snooze",
             "quote": "A person can snooze a reminder.", "files": ["tests/test_reminders.py"]},
        ],
        "suggestions": {"section": "docs/product.md#/calendar-app/snooze",
            "text": "A person can snooze a reminder.", "reason": "support asks for it"},
    }));
    s.write(
        "src/calendar/attendees.py",
        "def expand(group, depth): ...\n",
    );
    std::fs::remove_file(s.root.join("src/mail/invite.py")).unwrap();
    // Code that changed alone asks nobody for anything.
    let v = read();
    assert_eq!(
        v["links"],
        json!({"current": 2, "review": 0, "broken": 1, "suggested": 1}),
        "{v}"
    );
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let v = read();
    assert_eq!(
        v["links"],
        json!({"current": 1, "review": 1, "broken": 1, "suggested": 1}),
        "{v}"
    );
    assert_eq!(v["person"]["suggestions"], 1, "{v}");
    assert_eq!(v["person"]["questions"], 0, "{v}");
    // The follow-ups are the ones the whole list has.
    assert_eq!(
        v["followUps"],
        s.follow_ups(json!({"scope": "project"}))["counts"]
    );
}

// The backlog counts each goal once. The optional ones stand apart, so the same numbers
// come from every command. Mirrors docs/frontends/cli.md#meters.
#[test]
fn the_backlog_counts_optional_goals_apart() {
    let s = Sample::new("optional");
    let backlog = || meters(&s.at()).unwrap()["backlog"].clone();
    let none = json!({"judgment": 0, "restructuring": 0, "optional": 0});
    assert_eq!(backlog(), none);
    let place = (
        "docs/product.md",
        "/calendar-app/reminders",
        "A reminder names the title of the event.",
    );
    // One child more than an entity should have.
    let mut ops = vec![entity("ent:event", "Event", &[place])];
    for n in 0..=crate::limits::CHILDREN_PER_ENTITY_SOFT {
        let mut op = entity(&format!("ent:part-{n}"), &format!("Part {n}"), &[place]);
        if let Op::CreateEntity { entity, .. } = &mut op {
            entity.parent = Some("ent:event".into());
        }
        ops.push(op);
    }
    let store = s.graph(ops);
    let goals = crate::board::Board::graph_goals(&store, &s.project());
    let count = |mandatory: bool, tiers: [Option<u8>; 2]| {
        let of = goals.iter().filter(|g| g.mandatory == mandatory);
        of.filter(|g| tiers.contains(&crate::goals::tier(&g.kind)))
            .count()
    };
    let v = backlog();
    assert_eq!(v["judgment"], count(true, [Some(2), Some(3)]), "{v}");
    assert_eq!(
        (&v["restructuring"], &v["optional"]),
        (&json!(0), &json!(1))
    );
    assert!(v["judgment"].as_u64().unwrap() > 0, "{v}");
    assert_eq!(count(false, [None, Some(2)]), 1);
}

// ---- candidates ----

#[test]
fn history_and_names_suggest_what_belongs_together() {
    let s = Sample::new("candidates");
    s.edit("docs/product.md", "expands a group", "expands each group");
    s.write("src/people/groups.py", "GROUPS = {}\n");
    s.commit("groups");
    let v = s.trace(json!({"paths": ["docs/product.md"], "suggest": true}));
    let sections = v["documents"][0]["sections"].as_array().unwrap();
    let of = |title: &str| {
        sections
            .iter()
            .find(|x| x["title"] == title)
            .unwrap_or_else(|| panic!("{title} in {v}"))["candidates"]
            .clone()
    };
    assert_eq!(
        of("Reminders")[0]["file"],
        "src/calendar/reminders.py",
        "{v}"
    );
    let attendees: Vec<String> = of("Attendees")
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["file"].as_str().unwrap().to_string())
        .collect();
    assert!(
        attendees.contains(&"src/people/groups.py".to_string()),
        "{v}"
    );
    let v = s.trace(json!({"paths": ["src/people/groups.py"], "suggest": true}));
    assert_eq!(
        v["files"][0]["candidates"][0]["section"], "docs/product.md#/calendar-app/attendees",
        "{v}"
    );
}

// What the first look at an unlinked section offers, with the reason for each.
fn offered(v: &Value, key: &str) -> Vec<(String, String)> {
    let text = |c: &Value, key: &str| c[key].as_str().unwrap().to_string();
    v["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| (text(c, key), text(c, "because")))
        .collect()
}

#[test]
fn the_names_a_section_writes_suggest_the_files_that_contain_them() {
    let s = Sample::new("candidate-names");
    for n in 0..5 {
        s.write(&format!("src/part{n}.py"), "STATUS = 'draft-event'\n");
    }
    s.write("src/limits.py", "TOO_LONG = 'title-too-long'\n");
    s.write("src/checks.py", "raise Finding('title-too-long')\n");
    s.write("tests/test_checks.py", "assert 'title-too-long'\n");
    s.edit(
        "docs/product.md",
        "The attendee editor",
        "A title over eighty characters is a `title-too-long` finding, and a\n`draft-event` has none. `invite.py` sends the rest.\n\nThe attendee editor",
    );
    s.commit("everything at once, and then some more");
    let section = |v: &Value| v["documents"][0]["sections"][0].clone();
    let at = "docs/product.md#/calendar-app/attendees";
    let v = s.trace(json!({"paths": [at], "suggest": true}));
    let found = offered(&section(&v), "file");
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let contains = "it contains `title-too-long`";
    assert_eq!(
        found,
        [
            pair("src/mail/invite.py", "the section names it"),
            pair("src/calendar/attendees.py", "its name says \"attendees\""),
            pair("src/checks.py", contains),
            pair("src/limits.py", contains),
        ],
        "{v}"
    );
    // `draft-event` stands in too many files to say anything about one of them.
    let v = s.trace(json!({"paths": ["src/checks.py"], "suggest": true}));
    assert_eq!(
        offered(&v["files"][0], "section")[0],
        pair(at, "the section names `title-too-long`, which it contains"),
        "{v}"
    );
}

// A heading is a name in code too, in the ways code writes one.
#[test]
fn the_heading_of_a_section_suggests_the_files_that_write_it() {
    let s = Sample::new("candidate-titles");
    s.edit(
        "docs/product.md",
        "\n## Attendees",
        "\n## Quiet hours\n\nNothing fires at night.\n\n## Attendees",
    );
    s.commit("the text");
    for (path, text) in [
        ("src/people/config.py", "def load(quiet_hours): ...\n"),
        ("src/people/view.js", "const quietHours = 1\n"),
        ("src/people/other.py", "# quiet, for hours\n"),
    ] {
        s.write(path, text);
        s.commit("some code");
    }
    let at = "docs/product.md#/calendar-app/quiet-hours";
    let v = s.trace(json!({"paths": [at], "suggest": true}));
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        offered(&v["documents"][0]["sections"][0], "file")[..2],
        [
            pair("src/people/config.py", "it contains `quiet_hours`"),
            pair("src/people/view.js", "it contains `quietHours`"),
        ],
        "{v}"
    );
    let v = s.trace(json!({"paths": ["src/people/view.js"], "suggest": true}));
    let (section, because) = &offered(&v["files"][0], "section")[0];
    assert_eq!(section, at, "{v}");
    assert!(because.contains("`quietHours`"), "{v}");
    // One word of a heading says nothing.
    let v = s.trace(json!({"paths": ["src/people/other.py"], "suggest": true}));
    let found = offered(&v["files"][0], "section");
    assert!(
        !found.iter().any(|(at, _)| at.ends_with("/quiet-hours")),
        "{v}"
    );
}

#[test]
fn a_small_change_suggests_what_it_edited() {
    let s = Sample::new("candidate-change");
    s.edit(
        "docs/product.md",
        "\n## Attendees",
        "\n## Quiet hours\n\nNothing fires at night.\n\n## Attendees",
    );
    s.write("src/calendar/night.py", "NIGHT = (22, 7)\n");
    s.edit("src/calendar/reminders.py", "LEAD = 10", "LEAD = 15");
    s.write("tests/test_night.py", "def test_night(): ...\n");
    let at = "docs/product.md#/calendar-app/quiet-hours";
    let of = |paths: Value| {
        let v = s.trace(json!({"paths": paths, "suggest": true}));
        offered(&v["documents"][0]["sections"][0], "file")
    };
    let because = "this change edited both".to_string();
    assert_eq!(
        of(json!([at])),
        [
            ("src/calendar/night.py".to_string(), because.clone()),
            ("src/calendar/reminders.py".to_string(), because.clone()),
        ]
    );
    let v = s.trace(json!({"paths": ["src/calendar/night.py"], "suggest": true}));
    assert_eq!(
        offered(&v["files"][0], "section"),
        [(at.to_string(), because)],
        "{v}"
    );
    // What a link names already is no candidate for the rest of the section.
    s.edit(
        "docs/product.md",
        "Nothing fires at night.",
        "Nothing fires at night.\nNight starts at ten.",
    );
    s.sync(
        json!({"links": [{"intent": at, "quote": "Nothing fires at night.",
                               "files": ["src/calendar/night.py"]}]}),
    );
    let left: Vec<String> = of(json!([at])).into_iter().map(|(f, _)| f).collect();
    assert_eq!(left, ["src/calendar/reminders.py"]);
}

#[test]
fn a_topic_finds_sections_and_a_wrong_path_says_so() {
    let s = Sample::new("query");
    s.sync(json!({"links": {"intent": "product.md#attendees",
        "files": ["src/calendar/attendees.py"]}}));
    let v = s.trace(json!({"query": "expands a group"}));
    let first = &v["documents"][0]["sections"][0];
    assert_eq!(
        *first,
        json!({
            "section": "docs/product.md#/calendar-app/attendees",
            "title": "Attendees",
            "says": ["The attendee editor expands a group into its members."],
            "files": ["src/calendar/attendees.py"],
        }),
        "{v}"
    );
    assert!(v["note"].is_null(), "{v}");
    // Another form of a word finds it too, and a word nobody wrote is named.
    let v = s.trace(json!({"query": "groups, expanded by fax"}));
    let section = &v["documents"][0]["sections"][0]["section"];
    assert_eq!(*section, first["section"], "{v}");
    assert!(v["note"].as_str().unwrap().ends_with(": fax"), "{v}");
    let refused = |path: &str| query::trace(&s.at(), &json!({ "paths": [path] })).unwrap_err();
    let e = refused("src/calender");
    assert_eq!(e.rule, "unknown-path");
    assert!(
        e.message.ends_with("project: did you mean src/calendar/?"),
        "{}",
        e.message
    );
    let e = refused("product.md#nobody-wrote-this");
    assert!(
        e.message.contains("of this project: name one of: "),
        "{}",
        e.message
    );
    let v = s.trace(json!({"paths": ["src/mail", "src/calender/reminders.py"]}));
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert_eq!(v["unknown"][0]["path"], "src/calender/reminders.py", "{v}");
    assert!(
        v["unknown"][0]["repair"]
            .as_str()
            .unwrap()
            .contains("src/calendar/reminders.py"),
        "{v}"
    );
}

// The end of a path is enough when only one file or folder has it.
// Mirrors docs/compiler/trace.md#trace-tool.
#[test]
fn the_end_of_a_path_names_the_one_file_that_has_it() {
    let s = Sample::new("path-end");
    let v = s.trace(json!({"paths": ["attendees.py", "mail"]}));
    assert!(v["unknown"].is_null(), "{v}");
    let files: Vec<&Value> = v["files"].as_array().unwrap().iter().collect();
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        ["src/calendar/attendees.py", "src/mail/invite.py"],
        "{v}"
    );
    let link = json!({"links": {"intent": "product.md#attendees", "files": ["attendees.py"]}});
    let v = s.sync(link);
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");

    // Two files with the name: the caller chooses.
    s.write("src/mail/attendees.py", "def guests(): ...\n");
    let v = s.trace(json!({"paths": ["attendees.py", "invite.py"]}));
    assert_eq!(
        v["unknown"],
        json!([{"path": "attendees.py",
            "repair": "name one of: src/calendar/attendees.py, src/mail/attendees.py"}]),
        "{v}"
    );
}

// Sentences that say the same thing differently have to stand side by side, in the order
// somebody reads them.
#[test]
fn a_topic_shows_every_sentence_that_says_it() {
    let s = Sample::new("topic-sentences");
    s.edit(
        "docs/product.md",
        "The attendee editor",
        "A group expands on a click, e.g. in the editor.\nNobody pays for it.\nThe attendee editor",
    );
    let v = s.trace(json!({"query": "group expands"}));
    assert_eq!(
        v["documents"][0]["sections"][0]["says"],
        json!([
            "A group expands on a click, e.g. in the editor.",
            "The attendee editor expands a group into its members.",
        ]),
        "{v}"
    );
}

#[test]
fn a_design_section_names_the_product_section_it_elaborates() {
    let s = Sample::new("refines");
    let v = s.trace(json!({"paths": ["architecture.md#calendar"]}));
    assert_eq!(
        v["documents"][0]["sections"][0]["refines"],
        json!([REMINDERS]),
        "{v}"
    );
    s.sync(json!({"refines": {"from": "architecture.md#mail", "to": "product.md#attendees"}}));
    let v = s.trace(json!({"paths": ["product.md#attendees"]}));
    assert_eq!(
        v["documents"][0]["sections"][0]["refinedBy"],
        json!(["docs/architecture.md#/architecture/mail"]),
        "{v}"
    );
    // A relation implements nothing.
    assert_eq!(s.open("change"), Vec::<String>::new());
}

// ---- several sets ----

#[test]
fn one_call_covers_the_documents_of_several_sets() {
    let s = Sample::new("sets");
    s.write(
        ".jazyk/jazyk.toml",
        "version = 1\n\n[[sets]]\nid = \"app\"\nname = \"App\"\ndocs = [\"docs/product.md\"]\n\n[[sets]]\nid = \"design\"\nname = \"Design\"\ndocs = [\"docs/architecture.md\"]\n",
    );
    let v = s.sync(json!({
        "links": {"intent": REMINDERS, "files": ["src/calendar/reminders.py"]},
        "components": {"component": "architecture.md#calendar", "paths": ["src/calendar"]},
    }));
    assert_eq!(v["recorded"], json!({"components": 1, "links": 1}), "{v}");
    assert_eq!(s.link_files().len(), 1);
    let mapped = s.root.join(".jazyk/design/gen/components");
    assert_eq!(std::fs::read_dir(mapped).unwrap().count(), 1);
    let v = s.trace(json!({"paths": ["src/calendar/reminders.py"]}));
    assert_eq!(v["files"][0]["intent"][0]["status"], "current", "{v}");
    assert_eq!(
        v["files"][0]["component"],
        "docs/architecture.md#/architecture/calendar"
    );
    // One set alone.
    let narrow = At {
        set: Some("design"),
        ..s.at()
    };
    let v = query::trace(&narrow, &json!({"paths": ["src/calendar/reminders.py"]})).unwrap();
    assert!(v["files"][0].get("intent").is_none(), "{v}");
}

// ---- authority ----

fn human(s: &Sample) {
    s.write(
        ".jazyk/jazyk.toml",
        &format!(
            "{CONFIG}\n[[sets.authority_paths]]\npaths = [\"docs/product.md\"]\nauthority = \"human\"\n"
        ),
    );
    s.commit("people own the product");
}

#[test]
fn a_suggestion_waits_for_its_person() {
    let s = Sample::new("suggestion");
    human(&s);
    let v = s.trace(json!({"paths": ["docs"]}));
    let owners: Vec<(&str, &Value)> = v["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["path"].as_str().unwrap(), &d["authority"]))
        .collect();
    assert_eq!(
        owners,
        [
            ("docs/architecture.md", &Value::Null),
            ("docs/product.md", &json!("human"))
        ]
    );
    s.write("src/calendar/snooze.py", "def snooze(): ...\n");
    let v = s.sync(json!({
        "suggestions": {"section": "docs/product.md#/calendar-app/snooze",
            "text": "A person can snooze a reminder.", "reason": "support asks for it"},
        "links": {"intent": "docs/product.md#/calendar-app/snooze",
            "quote": "A person can snooze a reminder.", "files": ["src/calendar/snooze.py"]},
    }));
    assert_eq!(v["recorded"], json!({"links": 1, "suggestions": 1}), "{v}");
    let diag = v["ids"][0].as_str().unwrap().to_string();
    // A link can stand on the whole section before anybody accepted it.
    s.write("src/calendar/snooze_ui.py", "def button(): ...\n");
    let v = s.sync(json!({"links": {"intent": "product.md#snooze",
        "files": ["src/calendar/snooze_ui.py"]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    // The document stays as it is, and the link says what it stands on.
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    assert_eq!(text, PRODUCT);
    let v = s.trace(json!({"paths": ["src/calendar/snooze_ui.py"]}));
    assert_eq!(v["files"][0]["intent"][0]["status"], "suggested", "{v}");
    let v = s.trace(json!({"paths": ["src/calendar/snooze.py"]}));
    assert_eq!(v["files"][0]["intent"][0]["status"], "suggested", "{v}");
    let open = s.open("change");
    assert_eq!(
        one(&open, "pending-suggestion"),
        format!("f:pending-suggestion:{diag}")
    );
    // The diagnostic itself is not a second follow-up.
    assert!(!open.contains(&diag), "{open:?}");

    // Accepted: the text lands and the link stands on the document.
    let v = crate::answer::answer(
        &s.project(),
        &s.out(),
        &diag,
        crate::answer::Reply::Choice(0),
        None,
    )
    .unwrap();
    assert_eq!(v["status"], "applied", "{v}");
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    assert!(
        text.contains("## Snooze\n\nA person can snooze a reminder.\n"),
        "{text}"
    );
    for file in ["src/calendar/snooze.py", "src/calendar/snooze_ui.py"] {
        let v = s.trace(json!({"paths": [file]}));
        assert_eq!(v["files"][0]["intent"][0]["status"], "current", "{v}");
        assert_eq!(
            v["files"][0]["intent"][0]["section"],
            "docs/product.md#/calendar-app/snooze"
        );
    }
    let open = s.open("change");
    assert!(!open.iter().any(|id| id.contains("suggestion")), "{open:?}");
}

#[test]
fn a_rejected_suggestion_leaves_its_code_without_a_reason() {
    let s = Sample::new("rejected-suggestion");
    human(&s);
    let suggest = |text: &str| {
        s.sync(json!({
            "suggestions": {"section": "product.md#reminders", "text": text, "reason": "r"},
            "links": {"intent": REMINDERS, "quote": text, "files": ["src/calendar/reminders.py"]},
        }))
    };
    let first = suggest("A reminder can repeat.")["ids"][0].clone();
    // A second one for the same section replaces the first while nobody answered.
    let v = suggest("A reminder can repeat daily.");
    assert_eq!(v["ids"][0], first, "{v}");
    let v = crate::answer::answer(
        &s.project(),
        &s.out(),
        first.as_str().unwrap(),
        crate::answer::Reply::Choice(1),
        None,
    )
    .unwrap();
    assert_eq!(v["status"], "applied", "{v}");
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    assert_eq!(text, PRODUCT);
    let store = Store::load(&s.out());
    assert_eq!(
        store.graph.diagnostics[first.as_str().unwrap()].lifecycle,
        "resolved"
    );
    let open = s.open("change");
    assert!(
        open.iter().any(|id| id.starts_with("f:rejected-intent:")),
        "{open:?}"
    );
}

#[test]
fn text_an_agent_wrote_for_a_person_asks_for_a_review() {
    let s = Sample::new("authored");
    human(&s);
    s.edit("docs/product.md", "ten minutes", "five minutes");
    // Asked once per text.
    let v = s.sync(json!({}));
    assert_eq!(v["authoredBy"]["sections"], json!([REMINDERS]), "{v}");
    assert!(s.sync(json!({})).get("authoredBy").is_none());
    let v = s.sync(json!({"authored": [REMINDERS, "architecture.md#mail"]}));
    assert_eq!(v["recorded"], json!({"authored": 1}), "{v}");
    assert_eq!(v["rejected"].as_array().unwrap().len(), 1, "{v}");
    let id = format!("f:review-intent:{REMINDERS}");
    assert!(s.open("change").contains(&id));
    // A person who edits it has read it.
    s.edit("docs/product.md", "five minutes", "six minutes");
    assert!(!s.open("change").contains(&id));
    s.sync(json!({"confirm": "change"}));
    assert_eq!(s.link_files(), Vec::<String>::new());
}

// ---- helpers of the module ----

#[test]
fn a_moved_checkout_is_named_in_every_reply() {
    let s = Sample::new("root");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"]["root"], json!(s.root.to_string_lossy()));
    assert!(Path::new(v["change"]["root"].as_str().unwrap()).is_dir());
}

// The ids of the links or mappings a sample holds.
pub(crate) fn ids_of(s: &Sample, what: &str) -> Vec<String> {
    let (links, mappings) = (
        items::load_links(&s.out()).0,
        items::load_mappings(&s.out()).0,
    );
    match what {
        "links" => links.into_keys().collect(),
        _ => mappings.into_keys().collect(),
    }
}

// A topic of many sections comes in pages, and a section that says it plainly stands
// before one that only holds the words.
#[test]
fn the_sections_of_a_topic_come_best_first_and_in_pages() {
    let s = Sample::new("topic-pages");
    let mut text = String::from("# Notes\n");
    for n in 0..10 {
        text.push_str(&format!(
            "\n## Note {n}\n\nThe ledger closes.\n\nNobody rounds it.\n"
        ));
    }
    text.push_str("\n## Rounding\n\nThe ledger rounds down.\n");
    s.write("docs/notes.md", &text);
    let first = s.trace(json!({"query": "ledger rounds"}));
    let sections = first["documents"][0]["sections"].as_array().unwrap();
    assert_eq!(sections.len(), crate::limits::TRACE_MATCHES, "{first}");
    assert_eq!(sections[0]["section"], "docs/notes.md#/notes/rounding");
    assert_eq!(first["more"], json!({"sections": 3, "files": 0}), "{first}");
    let rest = s.trace(json!({"query": "ledger rounds", "cursor": first["cursor"]}));
    let rest = rest["documents"][0]["sections"].as_array().unwrap();
    assert_eq!(rest.len(), 3);
    assert!(rest.iter().all(|r| !sections.contains(r)));
}
