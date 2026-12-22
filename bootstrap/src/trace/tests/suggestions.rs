// Text an agent suggests for a document a person owns, and the code that does it already.
// Mirrors docs/compiler/authority.md#suggestions.
use super::*;

const CODE: &str = "src/calendar/reminders.py";
const DAILY: &str = "A reminder can repeat daily.";

// A project whose person owns the product document, with its reminders linked to code.
fn owned(tag: &str) -> Sample {
    let s = Sample::new(tag);
    human(&s);
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    s.commit("linked");
    s
}

fn suggest(s: &Sample, text: &str) -> (String, Value) {
    let item = json!({"section": REMINDERS, "text": text, "reason": "support asks for it"});
    let v = s.sync(json!({"suggestions": item}));
    (v["ids"][0].as_str().unwrap().to_string(), v)
}

fn answer(s: &Sample, id: &str, choice: usize) {
    let reply = crate::answer::Reply::Choice(choice);
    let v = crate::answer::answer(&s.project(), &s.out(), id, reply, None).unwrap();
    assert_eq!(v["status"], "applied", "{v}");
}

// How each link of a file stands, by the text it quotes.
fn stands(s: &Sample, file: &str) -> Vec<(String, String)> {
    let v = s.trace(json!({"paths": [file]}));
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let intent = v["files"][0]["intent"].as_array().unwrap();
    let mut all: Vec<_> = intent
        .iter()
        .map(|i| (text(&i["quote"]), text(&i["status"])))
        .collect();
    all.sort();
    all
}

fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn code_is_linked_to_a_suggestion_by_its_id() {
    let s = owned("suggestion-id");
    let (id, v) = suggest(&s, DAILY);
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.contains("goes after \"A reminder names the title of the event.\"")
            && note.contains(&format!("name {id} as the intent")),
        "{note}"
    );
    let message = Store::load(&s.out()).graph.diagnostics[&id].message.clone();
    assert!(
        message.contains("after \"A reminder names the title of the event.\"")
            && message.contains(DAILY)
            && message.contains("support asks for it"),
        "{message}"
    );
    s.write(CODE, "LEAD = 10\nDAILY = True\n");
    let v = s.sync(json!({"links": {"intent": id, "files": [CODE]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    assert!(v.get("notes").is_none(), "{v}");
    let waits = pairs(&[("", "code-changed"), (DAILY, "suggested")]);
    assert_eq!(stands(&s, CODE), waits);
    s.sync(json!({"confirm": REMINDERS}));
    s.commit("implemented");

    // The new text has a link of its own, so the section's link stays as it was.
    answer(&s, &id, 0);
    let lands = pairs(&[("", "current"), (DAILY, "current")]);
    assert_eq!(stands(&s, CODE), lands);
    let open = s.open("change");
    let settled = |f: &String| !f.contains("intent-changed") && !f.contains("suggestion");
    assert!(open.iter().all(settled), "{open:?}");
    // Its id names the link still, and no text.
    let v = s.sync(json!({"links": {"intent": id, "files": [CODE]}}));
    let why = &v["rejected"][0];
    assert!(why["error"].as_str().unwrap().contains("answered"), "{v}");
    assert!(why["repair"].as_str().unwrap().contains(REMINDERS), "{v}");
    let v = s.sync(json!({"unlink": id}));
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
}

#[test]
fn text_that_lands_without_code_asks_for_a_look() {
    let s = owned("suggestion-bare");
    let (id, _) = suggest(&s, DAILY);
    s.commit("suggested");
    answer(&s, &id, 0);
    assert_eq!(stands(&s, CODE), pairs(&[("", "intent-changed")]));
    // So does text whose section nobody had confirmed as it was before.
    let s = owned("suggestion-stale");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let (id, _) = suggest(&s, DAILY);
    s.sync(json!({"links": {"intent": id, "files": ["src/calendar/attendees.py"]}}));
    answer(&s, &id, 0);
    assert_eq!(stands(&s, CODE), pairs(&[("", "intent-changed")]));
}

#[test]
fn a_confirmed_section_says_nothing_about_a_waiting_text() {
    let s = owned("suggestion-beside");
    let (id, _) = suggest(&s, DAILY);
    s.write(CODE, "LEAD = 10\nDAILY = True\n");
    let v = s.sync(json!({"confirm": CODE}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.contains(&format!("the link of {REMINDERS} says nothing")) && note.contains(&id),
        "{note}"
    );
    // The follow-up offers the link, and taking the offer settles it.
    let v = s.follow_ups(json!({"kinds": ["pending-suggestion"]}));
    let call = v["items"][0]["call"]["sync"].clone();
    assert_eq!(
        call,
        json!({"links": [{"intent": id, "files": [CODE]}]}),
        "{v}"
    );
    assert_eq!(s.sync(call)["recorded"], json!({"links": 1}));
    let v = s.sync(json!({"confirm": CODE}));
    assert!(v.get("notes").is_none(), "{v}");
    let v = s.follow_ups(json!({"kinds": ["pending-suggestion"]}));
    assert_eq!(v["counts"]["info"], 1, "{v}");
    assert!(v["items"][0].get("call").is_none(), "{v}");
}

#[test]
fn a_suggestion_refuses_what_it_does_not_understand() {
    let s = owned("suggestion-keys");
    // The sentence as a person reads it, across the lines of the document.
    s.edit("docs/product.md", "ten minutes", "ten\nminutes");
    s.commit("wrapped");
    let old = "A reminder fires ten minutes before the event.";
    let dry = |item: Value| {
        let v = s.sync(json!({"suggestions": item, "dryRun": true}));
        let note = v["notes"][0].as_str().map(str::to_string);
        note.ok_or_else(|| v["rejected"][0].clone())
    };
    for key in ["old_text", "oldText", "quote"] {
        let new = "A reminder fires an hour before the event.";
        let note = dry(json!({"section": REMINDERS, "text": new, key: old})).unwrap();
        assert_eq!(
            note,
            format!("the text suggested for {REMINDERS} replaces \"{old}\"")
        );
    }
    let note = dry(json!({"section": REMINDERS, "text": "", "old_text": old})).unwrap();
    assert!(note.contains("takes this out"), "{note}");
    let why = dry(json!({"section": REMINDERS, "text": DAILY, "replaces": old})).unwrap_err();
    assert!(why["error"].as_str().unwrap().contains("`replaces`"));
    assert!(why["repair"].as_str().unwrap().contains("old_text"));
    let why = dry(json!({"section": REMINDERS, "reason": "r"})).unwrap_err();
    assert!(why["repair"].as_str().unwrap().contains("old_text"));
    let near = "A reminder fires twenty minutes before the event.";
    let why = dry(json!({"section": REMINDERS, "text": DAILY, "old_text": near})).unwrap_err();
    assert!(why["error"].as_str().unwrap().contains("`old_text`"));
    assert!(why["repair"].as_str().unwrap().contains(old), "{why}");
    assert!(Store::load(&s.out()).graph.diagnostics.is_empty());
}

#[test]
fn a_suggested_text_wraps_where_its_document_does() {
    let s = owned("suggestion-width");
    let wrapped = "\
The app reminds a person of an event before it starts, and it shows the
title of the event and the minutes that are left in the same window as
the agenda of the day. A person who shares a calendar sees the events of
the others too, each in the color of its calendar, and can hide the ones
that matter to nobody else. The app keeps all of this on the device and
sends nothing to a server.
";
    let was = "The app keeps events and reminds people of them.\n";
    s.edit("docs/product.md", was, wrapped);
    s.commit("wrapped");
    let long =
        "A person can turn the reminders of one event off, and the event stays on the agenda.";
    let (id, _) = suggest(&s, long);
    let store = Store::load(&s.out());
    let options = &store.graph.diagnostics[&id]
        .prompt
        .as_ref()
        .unwrap()
        .options;
    let new = &options[0].edit.as_ref().unwrap().new_text;
    let lines =
        "A person can turn the reminders of one event off, and the event stays on\nthe agenda.";
    assert!(new.ends_with(&format!("\n\n{lines}")), "{new}");
    s.sync(json!({"links": {"intent": id, "files": [CODE]}}));
    answer(&s, &id, 0);
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    assert!(text.contains(lines), "{text}");
    assert_eq!(stands(&s, CODE)[1].1, "current");
}

#[test]
fn a_new_section_and_a_text_that_goes_have_ids_too() {
    let s = owned("suggestion-section");
    let snooze = "docs/product.md#/calendar-app/snooze";
    let v = s.sync(json!({"suggestions": [
        {"section": snooze, "text": "A person can snooze a reminder.", "reason": "r"},
        {"section": REMINDERS, "text": "", "reason": "r",
         "old_text": "A reminder names the title of the event."},
    ]}));
    let id = |i: usize| v["ids"][i].as_str().unwrap().to_string();
    let store = Store::load(&s.out());
    let said = |i: usize| store.graph.diagnostics[&id(i)].message.clone();
    assert!(said(0).starts_with(&format!("a new section {snooze} could say")));
    assert!(said(1).starts_with(&format!("{REMINDERS} could lose")));
    s.write("src/calendar/snooze.py", "def snooze(): ...\n");
    let files = json!(["src/calendar/snooze.py"]);
    let v = s.sync(json!({"links": [
        {"intent": id(0), "files": files},
        {"intent": id(1), "files": files},
        {"intent": "diag:doc-suggestion-none", "files": files},
    ]}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let why = |i: usize| v["rejected"][i]["error"].as_str().unwrap().to_string();
    assert!(why(0).contains("only takes text out"), "{v}");
    assert!(why(1).contains("no suggestion"), "{v}");
    answer(&s, &id(0), 0);
    let lands = pairs(&[("", "current")]);
    assert_eq!(stands(&s, "src/calendar/snooze.py"), lands);
}
