// What a link settles beside the ledger. Mirrors docs/compiler/trace.md#what-a-link-settles.
use super::*;
use crate::gen::{EntityGen, GenSettings, Ledger, ReqRow};
use crate::model::hash_hex;

const TITLE: &str = "A reminder names the title of the event.";
const LEAD: &str = "A reminder fires ten minutes before the event.";
const TITLED: &str = "A reminder names the title of its event.";
const TIMED: &str = "A reminder fires ten minutes before its event.";

// A project with a source selection, one entity, and two requirements nothing carries.
struct Bound {
    s: Sample,
    titled: String,
    timed: String,
}

impl Bound {
    fn new(tag: &str) -> Bound {
        let s = Sample::new(tag);
        s.edit(
            ".jazyk/jazyk.toml",
            "roots = ",
            "source = [\"src/**\", \"tests/**\"]\nroots = ",
        );
        s.graph(vec![entity(
            "ent:reminder",
            "Reminder",
            &[("docs/product.md", "/calendar-app/reminders", TITLE)],
        )]);
        let state = |quote: &str, statement: &str| {
            json!({"intent": "product.md#reminders", "quote": quote, "statement": statement,
                "entities": ["ent:reminder"]})
        };
        let v = s.sync(json!({"requirements": [state(TITLE, TITLED), state(LEAD, TIMED)]}));
        assert!(v.get("rejected").is_none(), "{v}");
        let store = Store::load(&s.out());
        let id = |statement: &str| {
            let found = store.graph.requirements.iter();
            let mut found = found.filter(|(_, r)| r.statement == statement);
            found.next().unwrap().0.clone()
        };
        Bound {
            titled: id(TITLED),
            timed: id(TIMED),
            s,
        }
    }

    fn store(&self) -> Store {
        Store::load(&self.s.out())
    }

    fn gs(&self) -> GenSettings {
        GenSettings::resolve(&self.s.project())
    }

    // The requirements that owe a bind, the entities that owe a generation, and those
    // that owe criteria.
    fn owed(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let (store, gs) = (self.store(), self.gs());
        let named = |rows: Vec<Value>, key: &str| {
            let mut names: Vec<String> = rows
                .iter()
                .map(|r| r[key].as_str().unwrap().to_string())
                .collect();
            names.sort();
            names
        };
        (
            named(crate::bind::pending(&store, &gs), "requirement"),
            named(crate::gen::pending(&store, &gs), "entity"),
            crate::goals::criteria_owed(&store, &gs)
                .into_keys()
                .collect(),
        )
    }

    fn status(&self, requirement: &str) -> Value {
        crate::verify::status_map(&self.store(), &self.gs())[requirement].clone()
    }

    // A row as `bind` leaves it, for the text and the files as they are now.
    fn row(&self, requirement: &str, files: &[&str], verdict: &str) {
        let (store, gs) = (self.store(), self.gs());
        let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
        let statement = &store.graph.requirements[requirement].statement;
        let row: ReqRow = serde_json::from_value(json!({
            "entity": "ent:reminder",
            "files": files,
            "test": {"kind": "programmatic", "label": "unit", "artifact": "tests/test_reminders.py",
                "name": "test_lead", "run": "true"},
            "hashes": {
                "requirement": hash_hex(statement),
                "files": crate::gen::hash_implementing(&self.s.out(), &gs, &files),
                "test": crate::gen::hash_file(&self.s.root.join("tests/test_reminders.py")),
            },
            "verdict": verdict,
            "lastRun": "2026-01-01T00:00:00Z",
        }))
        .unwrap();
        self.ledger(|ledger| {
            ledger.requirements.insert(requirement.to_string(), row);
        });
    }

    fn ledger(&self, change: impl FnOnce(&mut Ledger)) {
        Ledger::update(&self.s.out(), |ledger| {
            change(ledger);
            Ok(())
        })
        .unwrap();
    }

    fn link(&self, quote: Option<&str>, files: &[&str], result: Option<&str>) {
        let mut item = json!({"intent": "product.md#reminders", "files": files});
        if let Some(quote) = quote {
            item["quote"] = json!(quote);
        }
        if let Some(result) = result {
            item["tests"] = json!([{"path": "tests/test_reminders.py", "name": "test_lead",
                "result": result}]);
        }
        let v = self.s.sync(json!({"links": [item]}));
        assert!(v.get("rejected").is_none(), "{v}");
    }
}

fn none() -> (Vec<String>, Vec<String>, Vec<String>) {
    Default::default()
}

#[test]
fn a_link_takes_the_work_off_the_list_until_its_text_changes() {
    let b = Bound::new("settle");
    let mut both = vec![b.titled.clone(), b.timed.clone()];
    both.sort();
    let entity = vec!["ent:reminder".to_string()];
    let everything = (both, entity.clone(), entity.clone());
    assert_eq!(b.owed(), everything);
    assert_eq!(b.status(&b.titled)["status"], "missing");

    // A quote settles what it states and nothing else.
    b.link(Some(TITLE), &["src/calendar/reminders.py"], None);
    assert_eq!(b.owed(), (vec![b.timed.clone()], entity.clone(), entity));
    let v = b.status(&b.titled);
    assert_eq!(v["status"], "linked", "{v}");
    assert_eq!(v["reason"], "untested", "{v}");
    assert_eq!(v["files"], json!(["src/calendar/reminders.py"]), "{v}");

    // The section settles both, and the requirement answers with its closest link.
    b.link(None, &["src/calendar/attendees.py"], Some("pass"));
    assert_eq!(b.owed(), none());
    let v = b.status(&b.titled);
    assert_eq!(v["files"], json!(["src/calendar/reminders.py"]), "{v}");
    let v = b.status(&b.timed);
    assert_eq!(v["reason"], "tests-passed", "{v}");
    let (store, gs) = (b.store(), b.gs());
    assert!(crate::verify::pending(&store, &gs, None, None).is_empty());
    let all = crate::verify::pending(&store, &gs, Some("all"), None);
    assert!(all.iter().all(|r| r["status"] == "linked"), "{all:?}");

    // Changed code is still linked code. Changed text asks again.
    b.s.write(
        "src/calendar/attendees.py",
        "def expand(group): return []\n",
    );
    assert_eq!(b.owed(), none());
    b.s.edit("docs/product.md", "ten minutes", "five minutes");
    assert_eq!(b.owed().0, vec![b.timed.clone()]);
    b.s.edit("docs/product.md", "five minutes", "ten minutes");
    assert_eq!(b.owed(), none());
}

#[test]
fn a_test_an_agent_saw_fail_reads_failing() {
    let b = Bound::new("settle-fail");
    b.link(None, &["src/calendar/reminders.py"], Some("fail"));
    let v = b.status(&b.timed);
    assert_eq!(v["reason"], "test-failed", "{v}");
    let word = crate::verify::status_word("linked", "test-failed", false);
    assert_eq!(word, "failing");
    assert_eq!(
        crate::verify::status_word("linked", "untested", false),
        "linked"
    );
}

#[test]
fn a_generated_entity_owes_nothing_for_what_links_settle() {
    let b = Bound::new("settle-gen");
    let generated = |b: &Bound| {
        let store = b.store();
        let hash = crate::gen::fact_hash(&store, "ent:reminder");
        let entry: EntityGen = serde_json::from_value(json!({
            "factHash": hash,
            "requirements": crate::gen::reqs_of_sorted(&store, "ent:reminder"),
            "files": ["src/calendar/reminders.py"],
        }))
        .unwrap();
        b.ledger(|ledger| {
            ledger.entities.insert("reminder".into(), entry);
        });
    };
    b.row(&b.titled, &["src/calendar/reminders.py"], "pass");
    b.row(&b.timed, &["src/calendar/reminders.py"], "pass");
    generated(&b);
    assert_eq!(b.owed().1, Vec::<String>::new());

    // The document gains a sentence, and an agent writes the code and links it.
    let more = "A reminder repeats after five minutes.";
    b.s.edit("docs/product.md", TITLE, &format!("{TITLE}\n{more}"));
    let v = b.s.sync(
        json!({"requirements": {"intent": "product.md#reminders", "quote": more,
        "statement": "A reminder repeats after five minutes.", "entities": ["ent:reminder"]}}),
    );
    assert!(v.get("rejected").is_none(), "{v}");
    let owed = crate::gen::pending(&b.store(), &b.gs());
    assert_eq!(owed[0]["reason"], "changed", "{owed:?}");
    b.link(Some(more), &["src/calendar/attendees.py"], None);
    assert_eq!(b.owed().1, Vec::<String>::new());

    // A requirement nobody linked still counts.
    let last = "A reminder can be silenced.";
    b.s.edit("docs/product.md", more, &format!("{more}\n{last}"));
    b.s.sync(
        json!({"requirements": {"intent": "product.md#reminders", "quote": last,
        "statement": "A reminder can be silenced.", "entities": ["ent:reminder"]}}),
    );
    assert_eq!(b.owed().1, vec!["ent:reminder".to_string()]);
}

#[test]
fn a_run_judges_the_files_of_the_link_where_the_row_names_none() {
    let b = Bound::new("settle-run");
    b.row(&b.timed, &[], "fail");
    assert_eq!(b.status(&b.timed)["status"], "unimplemented");
    b.link(None, &["src/calendar/reminders.py"], None);
    let v = b.status(&b.timed);
    assert_eq!(
        (&v["status"], &v["reason"]),
        (&json!("unverified"), &json!("linked")),
        "{v}"
    );
    let owed = crate::verify::pending(&b.store(), &b.gs(), None, None);
    assert_eq!(owed.len(), 1, "{owed:?}");

    // The run records what it judged, so another failure is a finding, not a loop.
    let (store, gs) = (b.store(), b.gs());
    crate::verify::mark(&store, &b.timed, "fail", None, None, Some(1), &gs).unwrap();
    let row = Ledger::load(&b.s.out()).requirements[&b.timed].clone();
    assert_eq!(row.files, vec!["src/calendar/reminders.py".to_string()]);
    assert_eq!(b.status(&b.timed)["status"], "failing");
    assert!(crate::verify::pending(&store, &gs, None, None).is_empty());
    crate::verify::mark(&store, &b.timed, "pass", None, None, Some(0), &gs).unwrap();
    assert_eq!(b.status(&b.timed)["status"], "verified");
}

#[test]
fn a_row_nobody_keeps_current_gives_way_to_a_link() {
    let b = Bound::new("settle-stale");
    b.row(&b.timed, &["src/calendar/reminders.py"], "pass");
    b.ledger(|ledger| {
        let row = ledger.requirements.get_mut(&b.timed).unwrap();
        row.hashes.requirement = hash_hex("A reminder fires an hour before its event.");
    });
    assert_eq!(b.status(&b.timed)["status"], "stale-requirement");
    b.link(None, &["src/calendar/reminders.py"], None);
    assert_eq!(b.status(&b.timed)["status"], "linked");
    assert_eq!(b.owed(), none());
}

#[test]
fn a_test_the_ledger_ran_shows_that_run() {
    let b = Bound::new("settle-ledger");
    b.row(&b.timed, &["src/calendar/reminders.py"], "fail");
    b.link(None, &["src/calendar/reminders.py"], Some("pass"));
    let test = || {
        let v = b.s.trace(json!({"paths": ["product.md#reminders"]}));
        let links = &v["documents"][0]["sections"][0]["links"];
        let link = links
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l.get("id").is_some());
        link.unwrap()["tests"][0].clone()
    };
    let v = test();
    assert_eq!(
        (&v["result"], &v["source"]),
        (&json!("fail"), &json!("jazyk")),
        "{v}"
    );
    assert!(b
        .s
        .open("project")
        .iter()
        .any(|id| id.starts_with("f:failing-test:")));

    // What Jazyk ran says nothing about code that changed since.
    b.s.write("src/calendar/reminders.py", "LEAD = 10  # minutes\n");
    let v = test();
    assert_eq!(
        (&v["result"], v.get("source")),
        (&json!("pass"), None),
        "{v}"
    );
}

#[test]
fn a_linked_file_is_claimed_and_a_mapped_one_is_not() {
    let b = Bound::new("settle-claims");
    let unclaimed = || crate::bind::unclaimed(&b.s.project(), &b.store(), &b.gs());
    let all = unclaimed();
    assert!(
        all.contains(&"src/calendar/reminders.py".to_string()),
        "{all:?}"
    );
    b.link(None, &["src/calendar/reminders.py"], Some("pass"));
    b.s.sync(json!({"components": {"component": "ent:reminder", "paths": ["src/mail/**"]}}));
    let left = unclaimed();
    assert!(
        !left.contains(&"src/calendar/reminders.py".to_string()),
        "{left:?}"
    );
    assert!(
        !left.contains(&"tests/test_reminders.py".to_string()),
        "{left:?}"
    );
    assert!(left.contains(&"src/mail/invite.py".to_string()), "{left:?}");
}

// Two sets can select one document. The link lives in the first, and settles the
// requirements of both.
#[test]
fn a_link_settles_requirements_of_every_set_that_reads_its_document() {
    let b = Bound::new("settle-sets");
    let config = std::fs::read_to_string(b.s.root.join(".jazyk/jazyk.toml")).unwrap();
    b.s.write(
        ".jazyk/jazyk.toml",
        &config.replace(
            "[[sets]]\n",
            "[[sets]]\nid = \"first\"\nname = \"First\"\ndocs = [\"docs/product.md\"]\n\n[[sets]]\n",
        ),
    );
    b.link(None, &["src/calendar/reminders.py"], None);
    let first = b.s.root.join(".jazyk/first/gen/links");
    assert_eq!(std::fs::read_dir(first).unwrap().count(), 1);
    assert!(b.s.link_files().is_empty());
    assert_eq!(b.owed(), none());
}
