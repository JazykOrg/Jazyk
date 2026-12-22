// Text somebody committed before the change, which no code followed yet.
// Mirrors docs/compiler/trace.md#waiting-text.
use super::*;

const CODE: &str = "src/calendar/reminders.py";
const SNOOZE: &str = "\n## Snooze\n\nA person can snooze a reminder for five minutes.\n";

// A project with linked reminders whose person then changed that text and added a section,
// in a commit of its own.
fn written(tag: &str) -> Sample {
    let s = Sample::new(tag);
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE],
        "tests": "tests/test_reminders.py"}}));
    s.commit("linked");
    // Only the graph changed here, so what stands before it is no text that waits.
    assert_eq!(s.follow_ups(json!({}))["change"]["sections"], 0);
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    s.write("docs/product.md", &format!("{text}{SNOOZE}"));
    s.commit("Remind later, and let a person snooze");
    s
}

fn older(v: &Value) -> Vec<(String, bool)> {
    let items = v["items"].as_array().unwrap();
    items
        .iter()
        .map(|i| {
            (
                i["id"].as_str().unwrap().split(':').nth(1).unwrap().into(),
                i["before"] == true,
            )
        })
        .collect()
}

#[test]
fn text_waits_until_code_follows_it() {
    let s = written("waiting");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"]["base"], "HEAD");
    assert_eq!(v["change"]["waiting"], 2, "{v}");
    let note = v["change"]["note"].as_str().unwrap();
    assert!(
        note.contains("no code followed yet") && note.contains("Remind later, and let a person"),
        "{note}"
    );
    assert_eq!(
        older(&v),
        [
            ("intent-changed".into(), true),
            ("unimplemented".into(), true)
        ],
        "{v}"
    );
    let counts = json!({"error": 0, "warning": 0, "info": 0, "before": 2});
    assert_eq!(v["counts"], counts);
    // How the project stands does not depend on which change opened an item.
    assert_eq!(meters(&s.at()).unwrap()["followUps"]["warning"], 2);
    let changed = &v["items"][0];
    assert_eq!(changed["severity"], "warning");
    assert_eq!(
        changed["excerpt"],
        "A reminder fires five minutes before the event."
    );
    // `trace` without a path shows the same text.
    let v = s.trace(json!({}));
    let sections = v["documents"][0]["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 2, "{v}");

    // A commit with neither text nor code leaves it waiting.
    s.write("notes.txt", "x\n");
    s.commit("a note");
    assert_eq!(s.follow_ups(json!({}))["counts"], counts);

    // The code follows: the change edited both sides and can say that they agree.
    s.write(CODE, "LEAD = 5\n");
    let v = s.sync(json!({"confirm": "change",
        "links": {"intent": "docs/product.md#/calendar-app/snooze", "files": [CODE]}}));
    assert_eq!(v["recorded"], json!({"confirmed": 1, "links": 1}), "{v}");
    assert!(
        s.open("change")
            .iter()
            .all(|id| !id.contains("intent-changed") && !id.contains("unimplemented")),
        "{:?}",
        s.open("change")
    );
    s.commit("Remind five minutes before");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"]["sections"], 0, "{v}");
}

#[test]
fn a_change_answers_for_its_own_text_alone() {
    let s = written("waiting-own");
    human(&s);
    s.commit("The product document is written by hand");
    // Nobody asks who wrote what somebody committed.
    let v = s.sync(json!({}));
    assert!(v.get("authoredBy").is_none(), "{v}");
    s.edit("docs/architecture.md", "two modules", "three modules");
    s.edit("docs/product.md", "a group into", "a group of people into");
    let v = s.sync(json!({}));
    assert_eq!(
        v["authoredBy"]["sections"],
        json!(["docs/product.md#/calendar-app/attendees"]),
        "{v}"
    );
    // The change's own comes first, in both replies.
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"]["sections"], 2, "{v}");
    assert_eq!(v["change"]["waiting"], 2, "{v}");
    let own: Vec<bool> = older(&v).into_iter().map(|(_, before)| before).collect();
    assert!(own.is_sorted() && !own[0] && own[own.len() - 1], "{v}");
    let v = s.trace(json!({}));
    let first = &v["documents"][0]["sections"][0];
    assert_eq!(first["section"], "docs/architecture.md#/architecture");
    let product = &v["documents"][1]["sections"];
    assert_eq!(product[0]["title"], "Attendees", "{v}");
    assert_eq!(product[1]["title"], "Reminders", "{v}");
}

#[test]
fn waiting_text_ends_at_code_and_at_a_named_base() {
    let s = written("waiting-ends");
    let sections = |base: Option<&str>| {
        let at = At { base, ..s.at() };
        let change = lists::follow_ups(&at, &json!({})).unwrap()["change"].clone();
        json!([change["sections"], change["waiting"]])
    };
    assert_eq!(sections(None), json!([0, 2]));
    assert_eq!(sections(Some("HEAD")), json!([0, null]));
    assert_eq!(sections(Some("HEAD~1")), json!([2, null]));
    s.write("tests/test_mail.py", "def test_mail(): ...\n");
    s.commit("Test the mail");
    assert_eq!(sections(None), json!([0, null]));
    // The linked text still says that it changed, also after an edit of its code that
    // nobody made for it.
    let stands = |note: &str| {
        let v = s.follow_ups(json!({"scope": "project", "kinds": "intent-changed"}));
        let item = &v["items"][0];
        assert_eq!(item["severity"], "warning", "{v}");
        assert!(item["note"].as_str().unwrap().contains(note), "{v}");
        assert!(item.get("excerpt").is_none(), "which sentence is new: {v}");
    };
    stands("its code did not");
    s.write(CODE, "LEAD = 10  # minutes\n");
    s.commit("Say what it counts");
    stands("nobody confirmed that they agree");
}

#[test]
fn a_project_that_starts_with_its_documents_has_all_of_them_waiting() {
    let s = Sample::bare("waiting-first");
    std::fs::remove_dir_all(s.root.join("src")).unwrap();
    std::fs::remove_dir_all(s.root.join("tests")).unwrap();
    s.git(&["init", "-q", "-b", "main"]);
    s.commit("What the app does");
    // No code yet, so no code could follow.
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"]["sections"], 0, "{v}");
    s.write(CODE, "LEAD = 10\n");
    let v = s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    assert_eq!(v["change"]["waiting"], 6, "{v}");
    let waiting: Vec<_> = older(&s.follow_ups(json!({"kinds": "unimplemented"})));
    assert_eq!(waiting.len(), 2, "one for each document");
    assert!(waiting.iter().all(|(_, before)| *before));
}
