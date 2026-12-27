// Sentences that went from a linked section to another one: what becomes of the link that
// stayed, and which code the new place gets. Mirrors docs/compiler/trace.md#status and
// docs/compiler/trace.md#sync.
use super::*;

const CODE: &str = "src/calendar/reminders.py";
const TEST: &str = "tests/test_reminders.py";
const NAMES: &str = "A reminder names the title of the event.";
const TITLES: &str = "docs/product.md#/calendar-app/titles";
const ATTENDEES: &str = "docs/product.md#/calendar-app/attendees";
const EXPANDS: &str = "The attendee editor expands a group into its members.";

// The reminders linked to their code, or whatever else `intent` names.
fn linked(tag: &str, intent: &str) -> Sample {
    let s = Sample::new(tag);
    let v = s.sync(json!({"links": {"intent": intent, "files": [CODE, TEST]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    s.commit("linked");
    s
}

// The same for a text the test wrote itself. Code goes with it, so no text waits.
fn link_and_commit(s: &Sample, files: &[&str]) {
    s.sync(json!({"links": {"intent": REMINDERS, "files": files}}));
    s.write("src/calendar/notes.py", "NOTES = []\n");
    s.commit("linked");
}

// Take a sentence away from the reminders, and put a text at the end of the page.
fn give(s: &Sample, text: &str) {
    s.edit("docs/product.md", &format!("\n{NAMES}"), "");
    s.edit("docs/product.md", EXPANDS, &format!("{EXPANDS}{text}"));
}

fn items(s: &Sample, kind: &str) -> Vec<Value> {
    let v = s.follow_ups(json!({"kinds": [kind]}));
    v["items"].as_array().unwrap().clone()
}

// The one follow-up of a link's text, and how severe it is.
fn changed(s: &Sample) -> (Value, String) {
    let found = items(s, "intent-changed");
    assert_eq!(found.len(), 1, "{found:?}");
    let severity = found[0]["severity"].as_str().unwrap().to_string();
    (found[0].clone(), severity)
}

fn call(item: &Value) -> Value {
    item["call"]["sync"].clone()
}

#[test]
fn a_section_that_only_gave_text_away_is_confirmed_with_the_change() {
    let s = linked("gave", REMINDERS);
    give(&s, &format!("\n\n## Titles\n\n{NAMES}"));
    let (item, severity) = changed(&s);
    assert_eq!(severity, "info", "{item}");
    let note = item["note"].as_str().unwrap();
    assert!(
        note.starts_with(REMINDERS) && note.contains(TITLES) && note.contains(CODE),
        "{note}"
    );
    assert_eq!(
        call(&item),
        json!({"confirm": [item["id"]]})["confirm"][0]
            .as_str()
            .map(|id| json!({"confirm": [id.trim_start_matches("f:intent-changed:")]}))
            .unwrap()
    );

    // The new place gets the code of the old one, and nobody has to search for it.
    let taken = items(&s, "unimplemented");
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0]["id"], format!("f:unimplemented:{TITLES}"));
    assert_eq!(taken[0]["severity"], "info");
    assert_eq!(taken[0]["excerpt"], NAMES);
    let note = taken[0]["note"].as_str().unwrap();
    assert!(
        note.starts_with(TITLES) && note.contains(REMINDERS),
        "{note}"
    );
    assert_eq!(
        call(&taken[0]),
        json!({"links": [{"intent": TITLES, "files": [CODE, TEST]}]})
    );
    let v = s.trace(json!({"paths": [TITLES], "suggest": true}));
    let file = &v["documents"][0]["sections"][0]["candidates"][0];
    assert_eq!(file["file"], CODE, "{v}");
    assert_eq!(file["because"], "linked where its text stood", "{v}");

    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert_eq!(v["confirmed"], json!([REMINDERS]), "{v}");
    assert!(v.get("notes").is_none(), "{v}");
    let v = s.sync(call(&taken[0]));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    assert_eq!(s.open("change"), Vec::<String>::new());
}

#[test]
fn a_text_that_also_changed_is_no_gift() {
    // What else happened to the section, and whether the code still has to be looked at.
    let cases: [(&str, &str, &str); 4] = [
        (
            "new",
            "before the event.",
            "before the event.\nIt repeats once.",
        ),
        ("reworded", "ten minutes", "five minutes"),
        ("order", "The app keeps", "The app keeps"),
        ("code", "lead = 10", "lead = 5"),
    ];
    for (tag, from, to) in cases {
        let s = Sample::new(&format!("gave-{tag}"));
        // Three sentences and a block of code.
        s.edit(
            "docs/product.md",
            NAMES,
            &format!("A reminder rings twice.\n{NAMES}\n\n```toml\nlead = 10\n```"),
        );
        link_and_commit(&s, &[CODE]);
        give(&s, &format!("\n\n## Titles\n\n{NAMES}"));
        assert_eq!(changed(&s).1, "info", "{tag}");
        s.edit("docs/product.md", from, to);
        if tag == "order" {
            let rings = "A reminder rings twice.";
            let fires = "A reminder fires ten minutes before the event.";
            s.edit(
                "docs/product.md",
                &format!("{fires}\n{rings}"),
                &format!("{rings}\n{fires}"),
            );
        }
        let (item, severity) = changed(&s);
        assert_eq!(severity, "warning", "{tag}: {item}");
        assert!(item.get("call").is_none(), "{tag}: {item}");
        // `change` leaves it, and says so.
        let v = s.sync(json!({"confirm": "change"}));
        assert_eq!(v["recorded"], json!({"confirmed": 0}), "{tag}: {v}");
        let note = v["notes"][0].as_str().unwrap();
        assert!(
            note.contains(&format!("left {REMINDERS}:")),
            "{tag}: {note}"
        );
    }
}

#[test]
fn text_that_stands_nowhere_any_more_was_not_given_away() {
    let s = linked("gave-half", REMINDERS);
    s.edit(
        "docs/product.md",
        "ten minutes before the event.\n",
        "ten minutes before the event.\nIt rings twice.\n",
    );
    s.sync(json!({"confirm": [REMINDERS]}));
    s.commit("rings");
    give(&s, &format!("\n\n## Titles\n\n{NAMES}"));
    assert_eq!(changed(&s).1, "info");
    s.edit("docs/product.md", "It rings twice.\n", "");
    assert_eq!(changed(&s).1, "warning");
    // Neither is text whose link nobody had confirmed.
    let s = linked("gave-older", REMINDERS);
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.write(CODE, "LEAD = 5\n");
    s.commit("both sides, and nobody confirmed the link");
    give(&s, &format!("\n\n## Titles\n\n{NAMES}"));
    assert_eq!(changed(&s).1, "warning");
}

#[test]
fn a_document_can_give_text_away_inside_itself() {
    let s = linked("gave-inside", "docs/product.md");
    s.edit("docs/product.md", &format!("\n{NAMES}"), "");
    s.edit("docs/product.md", EXPANDS, &format!("{EXPANDS}\n{NAMES}"));
    let (item, severity) = changed(&s);
    assert_eq!(severity, "info", "{item}");
    assert!(item["note"].as_str().unwrap().contains(ATTENDEES), "{item}");
    // The link stands for the whole page, so the sentence is covered where it is now.
    assert_eq!(items(&s, "unimplemented"), Vec::<Value>::new());
    // A heading can say something too.
    s.edit(
        "docs/product.md",
        "## Attendees",
        "## Attendees, at most 50",
    );
    assert_eq!(changed(&s).1, "warning");
}

#[test]
fn a_part_that_moved_to_another_page_leaves_its_whole_as_it_was() {
    let s = Sample::new("gave-part");
    let how = "### How\n\nThe calendar asks for them every minute.\n\n```py\nask(60)\n```\n";
    s.edit(
        "docs/product.md",
        &format!("{NAMES}\n"),
        &format!("{NAMES}\n\n{how}"),
    );
    link_and_commit(&s, &[CODE]);
    s.edit("docs/product.md", &format!("\n{how}"), "");
    s.write(
        "docs/clock.md",
        &format!("# Clock\n\n{}", how.replace("###", "##")),
    );
    let (item, severity) = changed(&s);
    assert_eq!(severity, "info", "{item}");
    assert!(
        item["note"]
            .as_str()
            .unwrap()
            .contains("docs/clock.md#/clock/how"),
        "{item}"
    );
}

// The reminders go: most of their text to a page of its own, and one sentence to a section
// that stood there before.
fn split_up(tag: &str) -> Sample {
    let s = Sample::new(tag);
    let fires = "A reminder fires ten minutes before the event.";
    let rings = "It rings on every device of that person until somebody answers it.";
    s.edit("docs/product.md", fires, &format!("{fires}\n{rings}"));
    link_and_commit(&s, &[CODE, TEST]);
    let section = format!("## Reminders\n\n{fires}\n{rings}\n{NAMES}\n\n");
    s.edit("docs/product.md", &section, "");
    s.edit("docs/product.md", EXPANDS, &format!("{EXPANDS}\n{NAMES}"));
    s.write("docs/alarms.md", &format!("# Alarms\n\n{fires}\n{rings}\n"));
    s
}

#[test]
fn text_of_a_section_that_is_gone_brings_its_code_along() {
    let s = split_up("gave-gone");
    let taken = items(&s, "unimplemented");
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0]["id"], format!("f:unimplemented:{ATTENDEES}"));
    let note = taken[0]["note"].as_str().unwrap();
    assert!(note.contains(REMINDERS), "{note}");
    // The section says other things too, so the link quotes what came.
    let link = json!({"intent": ATTENDEES, "quote": NAMES, "files": [CODE, TEST]});
    assert_eq!(call(&taken[0]), json!({"links": [link]}));

    // The link follows the rest of the text, and is still the one that names the code.
    let (item, severity) = changed(&s);
    assert_eq!(severity, "warning", "{item}");
    let v = s.sync(json!({"confirm": [item["id"]]}));
    assert_eq!(v["confirmed"], json!(["docs/alarms.md#/alarms"]), "{v}");
    assert_eq!(items(&s, "unimplemented"), taken);
    s.sync(call(&taken[0]));
    assert_eq!(items(&s, "unimplemented"), Vec::<Value>::new());
}

#[test]
fn new_text_beside_what_came_is_one_follow_up() {
    let s = linked("gave-new", REMINDERS);
    give(
        &s,
        &format!("\n\n## Titles\n\n{NAMES}\nA title has at most 80 letters."),
    );
    let found = items(&s, "unimplemented");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["id"], "f:unimplemented:docs/product.md");
    assert_eq!(found[0]["severity"], "warning");
}

#[test]
fn a_long_list_of_files_is_no_call() {
    let s = Sample::new("gave-many");
    let files: Vec<String> = (0..12)
        .map(|n| format!("src/calendar/part{n}.py"))
        .collect();
    for path in &files {
        s.write(path, "PART = 1\n");
    }
    s.sync(json!({"links": {"intent": REMINDERS, "files": files}}));
    s.commit("linked");
    give(&s, &format!("\n\n## Titles\n\n{NAMES}"));
    let found = items(&s, "unimplemented");
    assert!(found[0].get("call").is_none(), "{found:?}");
    let action = found[0]["do"].as_str().unwrap();
    assert!(action.contains("linked where the text stood"), "{action}");
}

#[test]
fn a_link_lists_what_it_keeps_up_to_ten_names() {
    let s = Sample::new("keeps-ten");
    let files: Vec<String> = (0..6).map(|n| format!("src/calendar/part{n}.py")).collect();
    for path in &files {
        s.write(path, "PART = 1\n");
    }
    s.sync(json!({"links": {"intent": REMINDERS, "files": files}}));
    let v = s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    let note = v["notes"][0].as_str().unwrap();
    assert!(files.iter().all(|f| note.contains(f.as_str())), "{note}");
}

// ---- text somebody committed ----

#[test]
fn text_that_moved_in_a_commit_waits_for_its_links() {
    let s = linked("gave-waits", REMINDERS);
    give(&s, &format!("\n\n## Titles\n\n{NAMES}"));
    s.commit("Titles have a section");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"]["waiting"], 2, "{v}");
    assert_eq!(
        v["counts"],
        json!({"error": 0, "warning": 0, "info": 0, "before": 2})
    );
    let taken = items(&s, "unimplemented");
    s.sync(json!({"confirm": "change", "links": call(&taken[0])["links"]}));
    s.commit("The links say so");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["change"].get("waiting"), None, "{v}");
}
