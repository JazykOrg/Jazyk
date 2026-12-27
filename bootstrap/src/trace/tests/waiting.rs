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

// The sections of the change and the ones that wait, and what its note says of them.
fn standing(s: &Sample) -> (Value, String) {
    let change = s.follow_ups(json!({}))["change"].clone();
    let note = change["note"].as_str().unwrap_or_default().to_string();
    (json!([change["sections"], change["waiting"]]), note)
}

// A commit of text and of the links confirmed for it is no text that somebody left for
// later, whatever becomes of the code.
#[test]
fn text_that_its_links_answer_for_waits_no_more() {
    let s = written("waiting-answered");
    s.sync(json!({"confirm": [REMINDERS]}));
    assert_eq!(standing(&s).0, json!([0, 1]), "the new section has no link");
    s.sync(json!({"links": {"intent": "docs/product.md#/calendar-app/snooze", "files": [CODE]}}));
    s.commit("The code did all of it before");
    let (counted, note) = standing(&s);
    assert_eq!(counted, json!([0, null]), "{note}");
    assert!(!note.contains("no code followed"), "{note}");

    // The next change begins at the last commit: what it edits is all it shows.
    s.write(CODE, "LEAD = 5\nSNOOZE = 5\n");
    assert_eq!(standing(&s).0, json!([0, null]));
    s.edit("docs/product.md", "for five minutes", "for ten minutes");
    let v = s.trace(json!({}));
    let sections = v["documents"][0]["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 1, "{v}");
    let shown = &sections[0];
    assert_eq!(shown["changed"], "edited", "{v}");
    let edits = shown["edits"].as_array().unwrap();
    assert_eq!(edits.len(), 1, "{v}");
    let was = edits[0]["was"].as_str().unwrap();
    assert!(was.ends_with("a reminder for five minutes."), "{was}");
}

// Nothing can follow a sentence that only points somewhere, and what somebody accepted is
// done. The decision holds as long as the commits would count.
#[test]
fn text_that_asks_for_nothing_does_not_wait() {
    let intro = "The app keeps events and reminds people of them.\n";
    let points = format!("{intro}\nSee [the design](architecture.md).\n");
    let s = Sample::new("waiting-pointer");
    s.edit("docs/product.md", intro, &points);
    s.commit("Point at the design");
    assert_eq!(standing(&s).0, json!([0, null]));
    // A link that leads nowhere is open, until somebody accepts it.
    s.edit("docs/product.md", "(architecture.md)", "(design.md)");
    s.commit("Point at the new design");
    assert_eq!(standing(&s).0, json!([0, 1]));
    let v = s.follow_ups(json!({}));
    let id = v["items"][0]["id"].as_str().unwrap();
    assert_eq!(id, "f:broken-link:docs/design.md");
    lists::dismiss(&s.at(), &json!({"id": id, "reason": "somebody writes it"})).unwrap();
    assert_eq!(standing(&s).0, json!([0, null]));

    let s = written("waiting-accepted");
    s.sync(json!({"confirm": [REMINDERS]}));
    let id = "f:unimplemented:docs/product.md";
    lists::dismiss(&s.at(), &json!({"id": id, "reason": "planned for spring"})).unwrap();
    for _ in 0..2 {
        assert_eq!(standing(&s).0, json!([0, null]));
        s.sync(json!({}));
    }
    // More text asks again, for all of it.
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    s.write(
        "docs/product.md",
        &format!("{text}The app says how often.\n"),
    );
    s.commit("Say how often");
    assert_eq!(standing(&s).0, json!([0, 1]));
}

// Sentences that went to another section are answered for there. A removal alone waits,
// unless somebody confirmed the whole section without it.
#[test]
fn text_the_commits_took_away_waits_until_a_link_says_otherwise() {
    const NAMES: &str = "A reminder names the title of the event.\n";
    let quoted = |s: &Sample| {
        let quote = "A reminder fires ten minutes before the event.";
        s.sync(json!({"links": {"intent": REMINDERS, "quote": quote, "files": [CODE]}}));
        s.commit("linked");
    };
    let s = Sample::new("waiting-moved");
    quoted(&s);
    let text = PRODUCT.replace(NAMES, "");
    s.write("docs/product.md", &format!("{text}\n## Content\n\n{NAMES}"));
    s.sync(json!({"links": {"intent": "docs/product.md#/calendar-app/content", "files": [CODE]}}));
    s.commit("Say apart what a reminder contains");
    let (counted, note) = standing(&s);
    assert_eq!(counted, json!([0, null]));
    assert!(!note.contains("no code followed"), "{note}");

    let s = Sample::new("waiting-removed");
    quoted(&s);
    s.edit("docs/product.md", NAMES, "");
    s.commit("Reminders name no title");
    let (counted, note) = standing(&s);
    assert_eq!(counted, json!([0, 1]));
    assert!(note.contains("Reminders name no title"), "{note}");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    s.commit("The code never did");
    assert_eq!(standing(&s).0, json!([0, null]));

    // A whole section: its text is gone for good, or another one has it.
    let attendees = "\n## Attendees\n\nThe attendee editor expands a group into its members.\n";
    let s = Sample::new("waiting-section");
    s.edit("docs/product.md", attendees, "");
    s.commit("No groups");
    let (counted, note) = standing(&s);
    assert_eq!(counted, json!([0, 0]));
    assert!(note.contains("removed text"), "{note}");
    let s = Sample::new("waiting-renamed");
    s.edit("docs/product.md", "## Attendees", "## Groups");
    s.commit("Say what it is about");
    assert_eq!(standing(&s).0, json!([0, null]));
    // Reworded on its way it is the text of its new section.
    s.sync(json!({"links": {"intent": "docs/product.md#/calendar-app/groups", "files": [CODE]}}));
    s.edit(
        "docs/product.md",
        "\n## Groups\n\nThe attendee editor expands a group into its members.\n",
        "",
    );
    let page = "# Groups\n\nThe attendee editor expands a group into all of its members.\n";
    s.write("docs/groups.md", page);
    s.sync(json!({"links": {"intent": "docs/groups.md#/groups", "files": [CODE]}}));
    s.commit("Give groups a page");
    assert_eq!(standing(&s).0, json!([0, null]));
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
