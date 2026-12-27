// Code and text that went somewhere else: what stands in for a file or a sentence that is
// gone, and what a ledger row says then. Mirrors docs/compiler/trace.md#status.
use super::*;

const FIRES: &str = "A reminder fires ten minutes before the event.";
const CODE: &str = "src/calendar/reminders.py";

fn remove(s: &Sample, path: &str) {
    std::fs::remove_file(s.root.join(path)).unwrap();
}

fn call(item: &Value) -> Value {
    let args = item["call"]["sync"].clone();
    assert!(args.is_object(), "no call in {item}");
    args
}

// Confirms a follow-up whose text changed alone. No ready call offers that.
fn confirm(s: &Sample, item: &Value) -> Value {
    assert!(item.get("call").is_none(), "{item}");
    s.sync(json!({"confirm": [item["id"]]}))
}

fn only(s: &Sample, scope: &str) -> Value {
    let v = s.follow_ups(json!({"scope": scope, "severity": "warning"}));
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{v}");
    items[0].clone()
}

// Whether nothing is left that somebody has to look at.
fn is_calm(s: &Sample) -> bool {
    s.follow_ups(json!({"severity": "warning"}))["items"] == json!([])
}

// ---- files ----

#[test]
fn a_file_that_became_a_folder_is_one_follow_up_with_its_files() {
    let s = Sample::new("split");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]},
        "components": {"component": "architecture.md#calendar", "paths": ["src/calendar/"]}}));
    s.commit("linked");
    remove(&s, CODE);
    s.write("src/calendar/reminders/lead.py", "LEAD = 5\n");
    s.write("src/calendar/reminders/fire.py", "def fire(): ...\n");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    // The text changed too, and the note says both at once.
    let item = only(&s, "change");
    let id = item["id"].as_str().unwrap();
    assert!(id.starts_with("f:code-gone:lnk:"), "{item}");
    let note = item["note"].as_str().unwrap();
    assert!(note.contains("changed") && note.contains(CODE), "{note}");
    assert_eq!(
        call(&item)["links"][0]["files"],
        json!([
            "src/calendar/reminders/fire.py",
            "src/calendar/reminders/lead.py"
        ]),
        "{item}"
    );
    let v = s.sync(call(&item));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    assert_eq!(v["followUps"]["counts"]["error"], 0, "{v}");
    assert_eq!(v["followUps"]["counts"]["warning"], 0, "{v}");
    assert_eq!(s.link_files().len(), 1);
}

#[test]
fn a_link_that_keeps_other_files_can_drop_the_gone_one() {
    let s = Sample::new("partly-gone");
    s.sync(json!({"links": {"intent": REMINDERS,
        "files": [CODE, "src/calendar/attendees.py"]}}));
    s.commit("linked");
    remove(&s, CODE);
    let item = only(&s, "change");
    let id = item["id"]
        .as_str()
        .unwrap()
        .trim_start_matches("f:code-gone:");
    assert_eq!(
        call(&item),
        json!({"unlink": [{"intent": id, "files": [CODE]}]}),
        "{item}"
    );
    let v = s.sync(call(&item));
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    let v = s.trace(json!({"paths": [REMINDERS]}));
    let link = &v["documents"][0]["sections"][0]["links"][0];
    assert_eq!(link["files"], json!(["src/calendar/attendees.py"]), "{v}");
    assert_eq!(link["status"], "current", "{v}");
}

#[test]
fn a_mapping_follows_its_file_into_a_folder() {
    let s = Sample::new("mapping-split");
    s.edit("docs/architecture.md", "`calendar/` owns", "It owns");
    s.sync(json!({"components": {"component": "architecture.md#calendar", "paths": [CODE]}}));
    s.commit("mapped");
    remove(&s, CODE);
    s.write("src/calendar/reminders/lead.py", "LEAD = 5\n");
    s.write("src/calendar/reminders/fire.py", "def fire(): ...\n");
    let v = s.follow_ups(json!({"kinds": ["stated-path-missing"]}));
    let item = &v["items"][0];
    assert_eq!(
        call(item)["components"][0]["paths"],
        json!(["src/calendar/reminders/"]),
        "{v}"
    );
    let v = s.sync(call(item));
    assert_eq!(v["recorded"], json!({"components": 1}), "{v}");
    // The path that matches nothing any more gives way, and the reply says so.
    assert!(v["notes"][0].as_str().unwrap().contains(CODE), "{v}");
    let v = s.trace(json!({"paths": ["src/calendar/reminders/lead.py"]}));
    assert_eq!(
        v["components"][0]["paths"],
        json!(["src/calendar/reminders/**"]),
        "{v}"
    );
}

#[test]
fn a_mapping_takes_the_folder_when_git_saw_one_part_move() {
    let s = Sample::new("mapping-git-split");
    s.edit("docs/architecture.md", "`calendar/` owns", "It owns");
    s.sync(json!({"components": {"component": "architecture.md#calendar", "paths": [CODE]}}));
    s.commit("mapped");
    std::fs::create_dir_all(s.root.join("src/calendar/reminders")).unwrap();
    s.git(&["mv", CODE, "src/calendar/reminders/fire.py"]);
    s.write("src/calendar/reminders/lead.py", "LEAD = 5\n");
    let v = s.follow_ups(json!({"kinds": ["stated-path-missing"]}));
    assert_eq!(
        call(&v["items"][0])["components"][0]["paths"],
        json!(["src/calendar/reminders/"]),
        "{v}"
    );
}

#[test]
fn a_mapping_follows_its_folder_into_a_file() {
    let s = Sample::new("mapping-joined");
    s.write("src/calendar/leads/lead.py", "LEAD = 10\n");
    s.write("src/calendar/leads/fire.py", "def fire(): ...\n");
    s.sync(
        json!({"components": {"component": "architecture.md#calendar",
        "paths": ["src/calendar/leads/"]}}),
    );
    s.commit("mapped");
    std::fs::remove_dir_all(s.root.join("src/calendar/leads")).unwrap();
    s.write("src/calendar/leads.py", "LEAD = 5\n\ndef fire(): ...\n");
    let v = s.follow_ups(json!({"kinds": ["stated-path-missing"]}));
    assert_eq!(
        call(&v["items"][0])["components"][0]["paths"],
        json!(["src/calendar/leads.py"]),
        "{v}"
    );
}

// ---- the text of the ledger ----

// The first sentence of the reminders bound to their code, and committed.
fn bound(tag: &str) -> (Sample, String) {
    let s = Sample::new(tag);
    let req = s.bind(FIRES, &[CODE]);
    s.commit("bound");
    assert_eq!(s.open("change"), Vec::<String>::new());
    (s, req)
}

#[test]
fn a_reworded_sentence_of_the_ledger_is_answered_once() {
    let (s, _) = bound("row-reworded");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let item = only(&s, "change");
    assert_eq!(
        item["id"],
        format!("f:intent-changed:{REMINDERS}"),
        "{item}"
    );
    // The graph still says the old sentence, so the reply shows the new one.
    assert_eq!(
        item["excerpt"], "A reminder fires five minutes before the event.",
        "{item}"
    );
    let v = confirm(&s, &item);
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert_eq!(v["confirmed"], json!([REMINDERS]), "{v}");
    assert!(is_calm(&s), "{:?}", s.open("change"));
    // The link stands on the text, which the next compile reads again.
    let v = s.trace(json!({"paths": [CODE]}));
    let intent = v["files"][0]["intent"].as_array().unwrap();
    let link = intent.iter().find(|i| i["link"].is_string()).unwrap();
    assert_eq!(link["status"], "current", "{v}");
    assert_eq!(
        link["quote"], "A reminder fires five minutes before the event.",
        "{v}"
    );
}

#[test]
fn the_change_answers_a_row_whose_text_and_code_it_edited() {
    let (s, _) = bound("row-both");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.write(CODE, "LEAD = 5\n");
    let v = s.follow_ups(json!({}));
    let id = format!("f:intent-changed:{REMINDERS}");
    assert_eq!(ids(&v["items"]), [id.as_str()], "{v}");
    assert_eq!(v["items"][0]["severity"], "info", "{v}");
    // Text and code both changed, so confirming is the likely step.
    assert_eq!(call(&v["items"][0]), json!({"confirm": [id]}), "{v}");
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert!(is_calm(&s), "{:?}", s.open("change"));
}

#[test]
fn a_link_of_the_section_speaks_for_the_row() {
    let (s, _) = bound("row-section");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.write(CODE, "LEAD = 5\n");
    let v = s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let open = s.open("change");
    assert_eq!(open, [one(&open, "untested")], "{v}");
    // The text moves on again: one follow-up, the link's.
    s.edit("docs/product.md", "five minutes", "six minutes");
    let open = s.open("change");
    assert!(one(&open, "intent-changed").contains(":lnk:"), "{open:?}");
}

#[test]
fn a_removed_sentence_asks_a_row_for_its_code_only() {
    let (s, req) = bound("row-removed");
    s.edit("docs/product.md", &format!("{FIRES}\n"), "");
    // The neighbor of the sentence stood there before, so it is no successor.
    let item = only(&s, "change");
    assert_eq!(item["id"], format!("f:intent-gone:{REMINDERS}"), "{item}");
    assert_eq!(item["severity"], "error", "{item}");
    assert!(item.get("call").is_none(), "{item}");
    let v = s.sync(json!({"confirm": [req]}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    assert_eq!(v["rejected"].as_array().unwrap().len(), 1, "{v}");
    // The code went too, or changed: the next compile drops the rest.
    s.write(CODE, "TITLE = 'event'\n");
    assert_eq!(s.open("change"), Vec::<String>::new());
    remove(&s, CODE);
    assert_eq!(s.open("change"), Vec::<String>::new());
}

#[test]
fn a_link_on_a_requirement_moves_to_the_text_that_replaced_it() {
    let (s, req) = bound("requirement-reworded");
    s.sync(json!({"links": {"intent": req, "files": [CODE]}}));
    s.commit("linked");
    let before = s.link_files();
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let item = only(&s, "change");
    let action = item["do"].as_str().unwrap();
    assert!(action.contains("five minutes before the event"), "{item}");
    let v = confirm(&s, &item);
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert!(is_calm(&s), "{:?}", s.open("change"));
    let after = s.link_files();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_ne!(before, after);
    // A sentence nobody wrote anew has no successor, so there is nothing to confirm.
    s.commit("moved");
    s.edit(
        "docs/product.md",
        "A reminder fires five minutes before the event.\n",
        "",
    );
    let item = only(&s, "change");
    assert!(item.get("call").is_none(), "{item}");
}

const TITLE: &str = "A reminder names the title of the event.";

#[test]
fn a_section_speaks_once_for_all_its_rows() {
    let s = Sample::new("rows-grouped");
    let fires = s.bind(FIRES, &[CODE]);
    let titled = s.bind(TITLE, &["src/calendar/attendees.py"]);
    s.commit("bound");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.edit("docs/product.md", "names the title", "shows the title");
    let item = only(&s, "change");
    assert_eq!(
        item["id"],
        format!("f:intent-changed:{REMINDERS}"),
        "{item}"
    );
    let note = item["note"].as_str().unwrap();
    assert!(
        note.contains("2 of its requirements") && note.contains("attendees.py"),
        "{note}"
    );
    // The code of one followed, and the change can answer for that one alone.
    s.write(CODE, "LEAD = 5\n");
    let item = only(&s, "change");
    let note = item["note"].as_str().unwrap();
    assert!(note.contains("1 of its requirements"), "{note}");
    assert!(!note.contains(CODE), "{note}");
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    // The id of the follow-up means the rows it speaks for, and no link beside them.
    let v = s.sync(json!({"links": {"intent": "product.md#attendees",
        "files": ["src/calendar/attendees.py"]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let item = only(&s, "change");
    let v = confirm(&s, &item);
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert!(is_calm(&s), "{:?}", s.open("change"));
    let v = s.sync(json!({"confirm": [item["id"]]}));
    assert!(
        v["rejected"][0]["error"]
            .as_str()
            .unwrap()
            .contains("no open follow-up"),
        "{v}"
    );
    let ledger = crate::gen::Ledger::load(&s.out());
    assert!(ledger.requirements.contains_key(&fires) && ledger.requirements.contains_key(&titled));
}

#[test]
fn a_section_confirms_the_rows_that_wait() {
    let s = Sample::new("rows-by-section");
    s.bind(FIRES, &[CODE]);
    s.bind(TITLE, &["src/calendar/attendees.py"]);
    s.commit("bound");
    // Nothing waits, so nothing is recorded.
    let v = s.sync(json!({"confirm": [REMINDERS]}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    assert!(v.get("rejected").is_none(), "{v}");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let v = s.sync(json!({"confirm": ["product.md#reminders"]}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert_eq!(s.link_files().len(), 1);
    // The ledger keeps its rows, and says so instead of calling the section unlinked.
    s.sync(json!({"unlink": [REMINDERS]}));
    let v = s.sync(json!({"unlink": [REMINDERS]}));
    let error = v["rejected"][0]["error"].as_str().unwrap();
    assert!(error.contains("bound through the ledger"), "{v}");
}

#[test]
fn a_file_that_is_gone_is_one_follow_up_for_all_its_rows() {
    let s = Sample::new("rows-file-gone");
    s.bind(FIRES, &[CODE]);
    s.bind(TITLE, &[CODE, "src/calendar/attendees.py"]);
    s.commit("bound");
    remove(&s, CODE);
    s.write("src/calendar/reminders/lead.py", "LEAD = 10\nSNOOZE = 5\n");
    s.write("src/calendar/reminders/title.py", "TITLE = 'event'\n");
    let v = s.follow_ups(json!({"kinds": ["code-gone"]}));
    assert_eq!(ids(&v["items"]), [format!("f:code-gone:{CODE}")], "{v}");
    let item = &v["items"][0];
    assert!(item["note"].as_str().unwrap().contains(REMINDERS), "{v}");
    assert_eq!(
        call(item),
        json!({"links": [{"intent": REMINDERS, "files":
            ["src/calendar/reminders/lead.py", "src/calendar/reminders/title.py"]}]}),
        "{v}"
    );
    let v = s.sync(call(item));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let v = s.follow_ups(json!({"scope": "project", "kinds": ["code-gone"]}));
    assert_eq!(v["items"], json!([]), "{v}");
}

#[test]
fn a_row_follows_a_file_git_saw_move() {
    let s = Sample::new("rows-moved");
    s.write(CODE, &"LEAD = 10\n".repeat(20));
    let req = s.bind(FIRES, &[CODE]);
    s.commit("bound");
    let to = "src/calendar/lead_time.py";
    std::fs::rename(s.root.join(CODE), s.root.join(to)).unwrap();
    s.git(&["add", "-A"]);
    let v = s.trace(json!({"paths": [to]}));
    assert_eq!(v["files"][0]["intent"][0]["status"], "current", "{v}");
    assert_eq!(
        s.follow_ups(json!({"kinds": ["code-gone"]}))["items"],
        json!([])
    );
    // An edit after the move is an edit of the code.
    s.write(to, &format!("{}SNOOZE = 5\n", "LEAD = 10\n".repeat(20)));
    s.git(&["add", "-A"]);
    let v = s.trace(json!({"paths": [to]}));
    assert_eq!(v["files"][0]["intent"][0]["status"], "code-changed", "{v}");
    // Confirming the change records where the file is now.
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    let v = s.trace(json!({"paths": [req]}));
    let link = &v["documents"][0]["sections"][0]["links"][0];
    assert_eq!(link["files"], json!([to]), "{v}");
}

// ---- text ----

// The reminders on a page of their own, in slightly other words.
const PAGE: &str = "# Reminders

A reminder fires ten minutes before its event.
A reminder names the title of the event.
";
const THERE: &str = "docs/reminders.md#/reminders";

// Take the section away from its page, whatever becomes of its text.
fn drop_section(s: &Sample) {
    let (above, below) = PRODUCT.split_once("## Reminders").unwrap();
    let (_, below) = below.split_once("## Attendees").unwrap();
    s.write("docs/product.md", &format!("{above}## Attendees{below}"));
}

fn changed_text(s: &Sample) -> Value {
    let v = s.follow_ups(json!({"kinds": ["intent-changed", "intent-gone"]}));
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{v}");
    items[0].clone()
}

#[test]
fn a_link_follows_text_that_was_reworded_on_its_way() {
    for quote in [None, Some(FIRES)] {
        let s = Sample::new("moved-reworded");
        let mut link = json!({"intent": REMINDERS, "files": [CODE]});
        if let Some(quote) = quote {
            link["quote"] = json!(quote);
        }
        s.sync(json!({ "links": link }));
        s.commit("linked");
        drop_section(&s);
        s.write("docs/reminders.md", PAGE);

        // The code still has to be looked at, and the note says where the text went.
        let item = changed_text(&s);
        assert_eq!(item["severity"], "warning", "{item}");
        let note = item["note"].as_str().unwrap();
        let both = format!("{THERE} (was {REMINDERS})");
        assert!(note.starts_with(&both), "{note}");
        let v = s.trace(json!({}));
        assert!(v.get("removed").is_none(), "{v}");
        assert_eq!(status_at(&s), "intent-changed");

        // Whoever looked confirms it, and the link stands there from then on.
        let v = confirm(&s, &item);
        assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
        assert_eq!(v["confirmed"], json!([THERE]), "{v}");
        assert_eq!(status_at(&s), "current");
        assert_eq!(s.link_files().len(), 1, "{:?}", s.link_files());
        let v = s.follow_ups(json!({"kinds": ["intent-changed", "intent-gone"]}));
        assert_eq!(v["items"], json!([]), "{v}");
    }
}

fn status_at(s: &Sample) -> String {
    let v = s.trace(json!({"paths": ["docs/reminders.md"]}));
    let link = &v["documents"][0]["sections"][0]["links"][0];
    link["status"].as_str().unwrap_or_default().to_string()
}

#[test]
fn a_requirement_whose_section_moved_reads_at_the_new_place() {
    for title in ["Reminders", "Alerts"] {
        let (s, req) = bound("requirement-moved");
        s.sync(json!({"links": {"intent": req, "files": [CODE]}}));
        s.commit("linked");
        drop_section(&s);
        let page = PAGE.replace("# Reminders", &format!("# {title}"));
        s.write("docs/reminders.md", &page);
        let there = format!("docs/reminders.md#/{}", title.to_lowercase());
        let item = changed_text(&s);
        let note = item["note"].as_str().unwrap();
        assert!(note.starts_with(&there), "{item}");
        let action = item["do"].as_str().unwrap();
        assert!(action.contains("ten minutes before its event"), "{item}");
        // The next compile takes the requirement along, under its old title and under another
        // one. Nothing is left where it was.
        let v = s.trace(json!({}));
        assert!(v.get("removed").is_none(), "{v}");
        let v = confirm(&s, &item);
        assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
        assert_eq!(status_at(&s), "current");
    }
}

// Two sections say the sentence in other words, so the next compile asks where its
// requirement belongs. The reply says where most of the text is.
#[test]
fn a_removed_section_names_the_one_that_holds_its_text_now() {
    let (s, req) = bound("requirement-asked");
    drop_section(&s);
    let page = PAGE.replace("# Reminders", "# Alerts");
    let twice = "\n## Summary\n\nA reminder fires ten minutes before an event.\n";
    s.write("docs/reminders.md", &format!("{page}{twice}"));
    let v = s.trace(json!({}));
    let removed = &v["removed"][0];
    assert_eq!(removed["section"], REMINDERS, "{v}");
    assert_eq!(removed["now"], "docs/reminders.md#/alerts", "{v}");
    assert_eq!(ids(&removed["requirements"]), [req], "{v}");
}

#[test]
fn a_row_of_the_ledger_follows_its_section_too() {
    let (s, _) = bound("row-moved");
    drop_section(&s);
    s.write("docs/reminders.md", PAGE);
    let item = changed_text(&s);
    assert_eq!(item["id"], format!("f:intent-changed:{THERE}"), "{item}");
    let v = confirm(&s, &item);
    assert_eq!(v["recorded"], json!({"confirmed": 1}), "{v}");
    assert_eq!(status_at(&s), "current");
}

#[test]
fn text_that_only_resembles_what_went_is_no_place_for_it() {
    let s = Sample::new("moved-nowhere");
    // The other page said it before already, and only its last line is new.
    s.write("docs/reminders.md", PAGE);
    s.write("src/calendar/notes.py", "NOTES = []\n");
    s.commit("notes");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    s.commit("linked");
    drop_section(&s);
    s.write(
        "docs/reminders.md",
        &format!("{PAGE}It is quiet at night.\n"),
    );
    let item = changed_text(&s);
    assert!(
        item["id"].as_str().unwrap().contains("intent-gone"),
        "{item}"
    );
    // Neither is a page the sentences are scattered over.
    s.commit("gone");
    let s = Sample::new("moved-scattered");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    s.commit("linked");
    drop_section(&s);
    let (fires, title) = PAGE.trim_end().rsplit_once('\n').unwrap();
    let (_, fires) = fires.rsplit_once('\n').unwrap();
    let filler = "Nobody has written down yet how this part of the calendar should work.\n        Whoever builds it first asks the people who are going to use it every day.\n        Their answers belong on this page, before anybody writes a line of code.\n";
    s.write(
        "docs/ideas.md",
        &format!("# Ideas\n\n{filler}\n## When\n\n{fires}\n\n## Words\n\n{title}\n"),
    );
    let item = changed_text(&s);
    assert!(
        item["id"].as_str().unwrap().contains("intent-gone"),
        "{item}"
    );
}

// ---- sentences ----

const NAMES: &str = "A reminder names the title of the event.";
const ATTENDEES: &str = "docs/product.md#/calendar-app/attendees";
const EXPANDS: &str = "The attendee editor expands a group into its members.";

// The sections of a reply, by their references.
fn sections(v: &Value) -> std::collections::BTreeMap<String, Value> {
    let docs = v["documents"].as_array().unwrap().iter();
    docs.flat_map(|d| d["sections"].as_array().unwrap())
        .map(|x| (x["section"].as_str().unwrap().to_string(), x.clone()))
        .collect()
}

fn excerpts(s: &Sample) -> Vec<(String, Value)> {
    let v = s.follow_ups(json!({"kinds": ["intent-changed"]}));
    let items = v["items"].as_array().unwrap().iter();
    items
        .map(|i| {
            let note = i["note"].as_str().unwrap();
            let place = note.split(' ').next().unwrap();
            (place.to_string(), i["excerpt"].clone())
        })
        .collect()
}

fn both_linked(s: &Sample) {
    s.sync(json!({"links": [
        {"intent": REMINDERS, "files": [CODE]},
        {"intent": ATTENDEES, "files": ["src/calendar/attendees.py"]},
    ]}));
    s.commit("linked");
}

#[test]
fn a_sentence_that_moved_names_the_other_section() {
    let s = Sample::new("sentence-moved");
    let req = s.bind(NAMES, &[CODE]);
    both_linked(&s);
    s.edit("docs/product.md", &format!("\n{NAMES}"), "");
    s.edit("docs/product.md", EXPANDS, &format!("{EXPANDS}\n{NAMES}"));
    let v = s.trace(json!({}));
    assert_eq!(v["change"]["sections"], 2, "{v}");
    let found = sections(&v);
    let (left, came) = (&found[REMINDERS], &found[ATTENDEES]);
    assert_eq!(
        left["edits"],
        json!([{"was": NAMES, "to": ATTENDEES}]),
        "{v}"
    );
    assert_eq!(
        came["edits"],
        json!([{"now": NAMES, "from": REMINDERS}]),
        "{v}"
    );
    // What the graph says about it stands beside it, and the follow-up shows it.
    assert_eq!(ids(&came["requirements"]), [req], "{v}");
    assert_eq!(
        excerpts(&s),
        [
            (ATTENDEES.to_string(), json!(NAMES)),
            (REMINDERS.to_string(), Value::Null),
        ]
    );
    // It is no new text, so nobody has to say which code it is in.
    let v = s.follow_ups(json!({"kinds": ["unimplemented"]}));
    assert_eq!(v["items"], json!([]), "{v}");
}

#[test]
fn headings_that_trade_their_texts_are_both_changed() {
    let s = Sample::new("traded");
    both_linked(&s);
    s.edit("docs/product.md", "## Reminders", "## Other");
    s.edit("docs/product.md", "## Attendees", "## Reminders");
    s.edit("docs/product.md", "## Other", "## Attendees");
    let v = s.trace(json!({}));
    assert_eq!(v["change"]["sections"], 2, "{v}");
    let found = sections(&v);
    assert_eq!(
        found[REMINDERS]["edits"][2],
        json!({"now": EXPANDS, "from": ATTENDEES}),
        "{v}"
    );
    assert_eq!(found[ATTENDEES]["moreEdits"], Value::Null, "{v}");
    let said = excerpts(&s);
    assert!(
        said.contains(&(REMINDERS.to_string(), json!(EXPANDS))),
        "{said:?}"
    );
    assert!(
        said.contains(&(ATTENDEES.to_string(), json!(FIRES))),
        "{said:?}"
    );
}

#[test]
fn a_copy_under_another_heading_is_new_text() {
    let s = Sample::new("copied");
    both_linked(&s);
    // The whole text under a new heading, and one sentence of it in a section that stands.
    s.edit(
        "docs/product.md",
        &format!("{EXPANDS}\n"),
        &format!("{EXPANDS}\n{NAMES}\n\n## Digests\n\n{FIRES}\n{NAMES}\n"),
    );
    let v = s.trace(json!({}));
    let found = sections(&v);
    let digests = &found["docs/product.md#/calendar-app/digests"];
    assert_eq!(digests["changed"], "added", "{v}");
    assert!(digests.get("edits").is_none(), "{v}");
    assert_eq!(found[ATTENDEES]["edits"], json!([{"now": NAMES}]), "{v}");
    assert!(!found.contains_key(REMINDERS), "{v}");
    let v = s.follow_ups(json!({"kinds": ["unimplemented"]}));
    let note = v["items"][0]["note"].as_str().unwrap();
    assert!(note.contains("/calendar-app/digests"), "{v}");
}

#[test]
fn a_section_in_front_of_its_namesake_changes_no_other() {
    let s = Sample::new("namesake");
    let notes = |text: &str| format!("\n## Notes\n\n{text}\n\n### Why\n\nBecause of {text}\n");
    let text = format!("{PRODUCT}{}", notes("The old one."));
    s.write("docs/product.md", &text);
    s.write("src/calendar/notes.py", "NOTES = []\n");
    s.commit("one");
    let text = format!("{PRODUCT}{}{}", notes("A new one."), notes("The old one."));
    s.write("docs/product.md", &text);
    let v = s.trace(json!({}));
    let found = sections(&v);
    let first = "docs/product.md#/calendar-app/notes";
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        [first, &format!("{first}/why")],
        "{v}"
    );
    assert_eq!(
        found[first]["edits"],
        json!([
            {"was": "The old one.", "to": format!("{first}-2")},
            {"now": "A new one."},
        ]),
        "{v}"
    );
}

#[test]
fn a_new_section_is_compared_with_the_one_it_took_over() {
    let s = Sample::new("carried");
    drop_section(&s);
    s.write("docs/reminders.md", &format!("{PAGE}{EXPANDS}\n"));
    s.edit("docs/product.md", EXPANDS, "Groups come later.");
    let v = s.trace(json!({}));
    let found = sections(&v);
    assert_eq!(found[THERE]["changed"], "added", "{v}");
    assert_eq!(
        found[THERE]["edits"],
        json!([
            {"was": FIRES, "now": "A reminder fires ten minutes before its event."},
            {"now": EXPANDS, "from": ATTENDEES},
        ]),
        "{v}"
    );
    assert_eq!(
        found[ATTENDEES]["edits"][0],
        json!({"was": EXPANDS, "to": THERE}),
        "{v}"
    );
}

#[test]
fn without_git_a_moved_sentence_says_where_it_came_from() {
    let s = Sample::bare("moved-no-git");
    s.trace(json!({}));
    s.edit("docs/product.md", &format!("\n{NAMES}"), "");
    s.edit("docs/product.md", EXPANDS, &format!("{EXPANDS}\n{NAMES}"));
    let v = s.trace(json!({}));
    let found = sections(&v);
    assert_eq!(
        found[ATTENDEES]["edits"],
        json!([{"now": NAMES, "from": REMINDERS}]),
        "{v}"
    );
    // Nobody kept the sentences that left.
    assert!(found[REMINDERS].get("edits").is_none(), "{v}");
}
