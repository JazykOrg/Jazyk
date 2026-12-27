// What the trace says of a change: edited code, tests that went away, text the graph has
// not read yet, and what a call offers or would do. Mirrors docs/compiler/trace.md#sync.
use super::*;

const CODE: &str = "src/calendar/reminders.py";
const EDITED: &str = "f:code-changed:src/calendar/reminders.py";

fn both_sections(s: &Sample) {
    let v = s.sync(json!({"links": [
        {"intent": REMINDERS, "files": ["src/calendar/reminders.py"],
         "tests": [{"path": "tests/test_reminders.py", "name": "test_lead", "result": "pass"}]},
        {"intent": "product.md#attendees",
         "files": ["src/calendar/reminders.py", "tests/test_reminders.py"]},
    ]}));
    assert!(v["rejected"].is_null(), "{v}");
    s.commit("linked");
}

fn first_test(s: &Sample) -> Value {
    let v = s.trace(json!({"paths": [REMINDERS]}));
    v["documents"][0]["sections"][0]["links"][0]["tests"][0].clone()
}

// ---- edited code ----

#[test]
fn an_edited_file_names_what_else_it_implements() {
    let s = Sample::new("edited");
    both_sections(&s);
    // A test alone leaves the link as it is.
    s.write("tests/test_reminders.py", "def test_lead(): pass\n");
    assert_eq!(s.open("change"), Vec::<String>::new());
    assert_eq!(first_test(&s).get("result"), None);

    s.write("src/calendar/reminders.py", "LEAD = 10  # minutes\n");
    let v = s.follow_ups(json!({}));
    assert_eq!(ids(&v["items"]), [EDITED], "{v}");
    let item = &v["items"][0];
    assert_eq!(item["severity"], "info");
    let note = item["note"].as_str().unwrap();
    assert!(
        note.contains(REMINDERS) && note.contains("/calendar-app/attendees"),
        "{note}"
    );
    let action = item["do"].as_str().unwrap();
    assert!(action.contains("run tests/test_reminders.py"), "{action}");
    // It asks for no record, so it carries no call, and the change confirms nothing.
    assert!(item.get("call").is_none(), "{v}");
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    assert!(s.follow_ups(json!({"severity": "warning"}))["items"]
        .as_array()
        .unwrap()
        .is_empty());
    // Whoever looked can say so by the file.
    let v = s.sync(json!({"confirm": ["src/calendar/reminders.py"]}));
    assert_eq!(v["recorded"], json!({"confirmed": 2}), "{v}");
    assert_eq!(v["confirmed"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(s.open("change"), Vec::<String>::new());
    // Confirming says that the linked tests pass.
    assert_eq!(first_test(&s)["result"], "pass");
}

#[test]
fn a_file_nothing_names_cannot_be_confirmed() {
    let s = Sample::new("edited-loose");
    let v = s.sync(json!({"confirm": ["src/mail/invite.py", "src/mail/nowhere.py"]}));
    assert_eq!(v["recorded"], json!({"confirmed": 0}), "{v}");
    let rejected = v["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 2, "{v}");
    assert!(
        rejected[0]["error"]
            .as_str()
            .unwrap()
            .contains("src/mail/invite.py"),
        "{v}"
    );
}

// ---- tests ----

#[test]
fn a_test_that_is_gone_is_a_warning_until_it_is_unlinked() {
    let s = Sample::new("test-gone");
    both_sections(&s);
    s.write("tests/test_reminders.py", "def test_fires_early(): ...\n");
    let v = s.follow_ups(json!({}));
    let item = &v["items"][0];
    let id = one(&ids(&v["items"]), "test-gone");
    assert_eq!(item["severity"], "warning", "{v}");
    assert!(
        item["note"]
            .as_str()
            .unwrap()
            .contains("tests/test_reminders.py::test_lead"),
        "{v}"
    );
    assert_eq!(first_test(&s)["result"], "gone");
    // A confirmation renews no test nobody can run.
    s.sync(json!({"confirm": [REMINDERS]}));
    assert_eq!(s.open("change"), std::slice::from_ref(&id));
    let v = s.sync(item["call"]["sync"].clone());
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    let open = s.open("change");
    assert!(!open.contains(&id), "{open:?}");
}

#[test]
fn a_test_is_recorded_by_a_name_its_file_has() {
    let s = Sample::new("test-names");
    let v = s.sync(json!({"links": {"intent": REMINDERS,
    "files": ["src/calendar/reminders.py"],
    "tests": [
        {"path": "tests/test_reminders.py", "name": "TestLead::test_lead[ten]", "result": "pass"},
        {"path": "tests/test_reminders.py", "name": "test_title", "result": "pass"},
    ]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let rejected = v["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 1, "{v}");
    assert_eq!(rejected[0]["item"], "links[0].tests[1]", "{v}");
    let v = s.trace(json!({"paths": [REMINDERS]}));
    assert_eq!(
        v["documents"][0]["sections"][0]["links"][0]["tests"],
        json!([{"path": "tests/test_reminders.py", "name": "TestLead::test_lead[ten]", "result": "pass"}]),
        "{v}"
    );
}

// ---- text and code ----

#[test]
fn a_link_whose_two_sides_are_gone_is_only_unlinked() {
    let s = Sample::new("both-gone");
    s.sync(json!({"links": {"intent": "product.md#attendees",
        "files": ["src/calendar/attendees.py"]}}));
    s.commit("linked");
    s.write(
        "docs/product.md",
        PRODUCT.split("## Attendees").next().unwrap(),
    );
    std::fs::remove_file(s.root.join("src/calendar/attendees.py")).unwrap();
    let v = s.follow_ups(json!({}));
    assert_eq!(
        v["counts"],
        json!({"error": 0, "warning": 0, "info": 1}),
        "{v}"
    );
    let v = s.sync(v["items"][0]["call"]["sync"].clone());
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    assert_eq!(s.open("change"), Vec::<String>::new());
}

// Text that went while its code changed is most often a removed feature.
#[test]
fn a_link_whose_text_is_gone_offers_to_go_once_its_code_changed() {
    let s = Sample::new("text-gone");
    s.sync(json!({"links": {"intent": "product.md#attendees",
        "files": ["src/calendar/attendees.py"]}}));
    s.commit("linked");
    s.write(
        "docs/product.md",
        PRODUCT.split("## Attendees").next().unwrap(),
    );
    let only = || {
        let v = s.follow_ups(json!({"kinds": ["intent-gone"]}));
        assert_eq!(v["items"].as_array().unwrap().len(), 1, "{v}");
        v["items"][0].clone()
    };
    // The code is as it was, so it still has to go or find its text.
    let item = only();
    assert_eq!(item["severity"], "error", "{item}");
    assert!(item.get("call").is_none(), "{item}");
    // An edit from before the change says nothing about it.
    s.write("docs/product.md", PRODUCT);
    s.write(
        "src/calendar/attendees.py",
        "def expand(group): ...  # all\n",
    );
    s.commit("tidied");
    s.write(
        "docs/product.md",
        PRODUCT.split("## Attendees").next().unwrap(),
    );
    assert!(only().get("call").is_none(), "{}", only());
    s.write("src/calendar/attendees.py", "# one attendee at a time\n");
    let item = only();
    assert_eq!(item["severity"], "error", "{item}");
    let note = item["note"].as_str().unwrap();
    assert!(
        note.contains("changed: src/calendar/attendees.py"),
        "{note}"
    );
    let v = s.sync(item["call"]["sync"].clone());
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    let v = s.follow_ups(json!({"kinds": ["intent-gone"]}));
    assert_eq!(v["items"], json!([]), "{v}");
}

#[test]
fn an_edited_section_shows_what_changed_and_what_the_graph_still_says() {
    let s = Sample::new("outdated");
    let fires = "A reminder fires ten minutes before the event.";
    let expands = "The attendee editor expands a group into its members.";
    s.graph(vec![entity(
        "ent:reminder",
        "Reminder",
        &[("docs/product.md", "/calendar-app/reminders", fires)],
    )]);
    let v = s.sync(json!({"requirements": [
        {"intent": REMINDERS, "quote": fires, "statement": "A reminder fires ten minutes early.",
         "entities": ["ent:reminder"]},
        {"intent": REMINDERS, "quote": "A reminder names the title of the event.",
         "statement": "A reminder names its event.", "entities": ["ent:reminder"]},
        {"intent": "product.md#attendees", "quote": expands,
         "statement": "The editor expands groups.", "entities": ["ent:reminder"]},
    ]}));
    assert_eq!(v["recorded"], json!({"requirements": 3}), "{v}");
    s.commit("known");

    // A query shows the fact it is about first.
    let v = s.trace(json!({"query": "names title"}));
    let section = &v["documents"][0]["sections"][0];
    assert_eq!(section["section"], REMINDERS, "{v}");
    let first = section["requirements"][0]["statement"].as_str().unwrap();
    assert_eq!(first, "A reminder names its event.", "{v}");
    let v = s.trace(json!({"query": "fax machine"}));
    assert!(v["note"].as_str().unwrap().contains("fax machine"), "{v}");

    s.edit("docs/product.md", "fires ten minutes", "fires five minutes");
    s.edit(
        "docs/product.md",
        &format!("## Attendees\n\n{expands}\n"),
        "",
    );
    let v = s.trace(json!({}));
    let section = &v["documents"][0]["sections"][0];
    assert_eq!(section["changed"], "edited", "{v}");
    assert_eq!(
        section["edits"],
        json!([{
            "was": fires,
            "now": "A reminder fires five minutes before the event.",
        }]),
        "{v}"
    );
    // The untouched sentence's fact is only counted.
    assert!(section.get("requirements").is_none(), "{v}");
    assert_eq!(section["moreRequirements"], 1, "{v}");
    assert_eq!(
        section["outdated"][0]["statement"], "A reminder fires ten minutes early.",
        "{v}"
    );
    assert_eq!(
        v["removed"][0]["section"], "docs/product.md#/calendar-app/attendees",
        "{v}"
    );
    assert_eq!(
        v["removed"][0]["requirements"][0]["statement"], "The editor expands groups.",
        "{v}"
    );
    // Asked by its name, the text that is gone answers too.
    let v = s.trace(json!({"paths": ["docs/product.md#/calendar-app/attendees"]}));
    assert_eq!(v["removed"].as_array().map(Vec::len), Some(1), "{v}");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["background"]["outdated"], 2, "{v}");
    assert!(v["background"]["note"].is_string(), "{v}");
    // That asks nothing of whoever records a step.
    let v = s.sync(json!({}));
    assert!(v.get("background").is_none(), "{v}");
}

#[test]
fn a_project_nobody_compiled_has_no_background() {
    let s = Sample::new("no-background");
    let v = s.sync(json!({}));
    assert!(v.get("background").is_none(), "{v}");
    // A question waits for a person there too.
    let v = s.sync(json!({"questions": {"intent": REMINDERS, "question": "At night too?"}}));
    assert!(v.get("background").is_none(), "{v}");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["background"]["human"], 1, "{v}");
}

// ---- older findings ----

#[test]
fn a_finding_that_was_open_before_counts_apart() {
    let s = Sample::new("before");
    let quote = "A reminder names the title of the event.";
    s.graph(vec![entity(
        "ent:reminder",
        "Reminder",
        &[("docs/product.md", "/calendar-app/reminders", quote)],
    )]);
    let requirement = |id: &str| Op::CreateRequirement {
        id: id.into(),
        requirement: crate::model::Requirement {
            statement: format!("A reminder names its event, says {id}."),
            sources: vec![source("docs/product.md", "/calendar-app/reminders", quote)],
            ..Default::default()
        },
    };
    s.graph(vec![requirement("req:old")]);
    s.commit("known");
    // The change works on the same section, and on nothing the finding is about.
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let v = s.follow_ups(json!({"kinds": ["unattached-requirement"]}));
    assert_eq!(v["items"][0]["before"], true, "{v}");
    assert_eq!(
        v["counts"],
        json!({"error": 0, "warning": 0, "info": 0, "before": 1}),
        "{v}"
    );
    // `sync` answers what a call left open, so it counts this one and does not repeat it.
    // Whoever starts on the section reads it with `trace`.
    let old = "f:unattached-requirement:req:old";
    let new_text = "f:unimplemented:docs/product.md";
    let v = s.sync(json!({}));
    assert_eq!(v["followUps"]["counts"]["before"], 1, "{v}");
    assert_eq!(ids(&v["followUps"]["top"]), [new_text], "{v}");
    assert!(v["followUps"].get("more").is_none(), "{v}");
    let v = s.trace(json!({}));
    assert_eq!(ids(&v["followUps"]["top"]), [new_text, old], "{v}");
    assert_eq!(v["followUps"]["top"][1]["before"], true, "{v}");
    // One of its own does count, and comes first.
    s.graph(vec![requirement("req:new")]);
    let v = s.follow_ups(json!({"kinds": ["unattached-requirement"]}));
    assert_eq!(
        ids(&v["items"]),
        [
            "f:unattached-requirement:req:new",
            "f:unattached-requirement:req:old"
        ],
        "{v}"
    );
    assert_eq!(v["counts"]["warning"], 1, "{v}");
}

// ---- offers ----

#[test]
fn a_stated_owner_is_offered_once() {
    let s = Sample::new("offers");
    s.edit(
        "docs/architecture.md",
        "## Mail\n",
        "## Export\n\n`src/export/` writes calendar files. See [mail](#mail).\n\n## Mail\n",
    );
    s.write("src/export/ics.py", "def ics(): ...\n");
    let v = s.follow_ups(json!({}));
    // Neither the section nor the path it states asks again.
    assert_eq!(ids(&v["items"]), ["f:unmapped-code:src/export"], "{v}");
    let v = s.sync(v["items"][0]["call"]["sync"].clone());
    assert_eq!(v["recorded"], json!({"components": 1}), "{v}");
    assert_eq!(s.open("change"), Vec::<String>::new());
}

#[test]
fn a_file_that_a_document_describes_has_its_owner_too() {
    let s = Sample::new("offers-file");
    s.edit(
        "docs/architecture.md",
        "## Mail\n",
        "## Digest\n\n`src/mail/digest.py` sums up the week.\n\n## Mail\n",
    );
    s.write("src/mail/digest.py", "def digest(): ...\n");
    let v = s.follow_ups(json!({}));
    let item = &v["items"][0];
    assert_eq!(item["id"], "f:unlinked-change:src/mail", "{v}");
    assert_eq!(
        item["call"]["sync"]["components"],
        json!([{"component": "docs/architecture.md#/architecture/digest",
                "paths": ["src/mail/digest.py"]}]),
        "{v}"
    );
    let v = s.trace(json!({"paths": ["src/mail/digest.py"]}));
    assert_eq!(
        v["files"][0]["namedIn"],
        json!(["docs/architecture.md#/architecture/digest"]),
        "{v}"
    );
}

#[test]
fn a_sentence_that_only_points_elsewhere_asks_for_no_code() {
    let s = Sample::new("pointers");
    s.edit(
        "docs/product.md",
        "## Attendees\n",
        "## More\n\nSee [the design](architecture.md#calendar). See also the notes below.\n\n## Attendees\n",
    );
    assert_eq!(s.open("change"), Vec::<String>::new());
}

// ---- dry runs ----

#[test]
fn a_dry_run_leaves_what_the_call_would_leave() {
    let s = Sample::new("dry-follow-ups");
    human(&s);
    let args = json!({
        "suggestions": {"section": "docs/product.md#/calendar-app/snooze",
            "text": "A person can snooze a reminder.", "reason": "support asks for it"},
        "links": {"intent": "docs/product.md#/calendar-app/snooze",
            "quote": "A person can snooze a reminder.", "files": ["src/calendar/reminders.py"]},
    });
    let mut dry = args.clone();
    dry["dryRun"] = json!(true);
    let would = s.sync(dry);
    assert!(would["rejected"].is_null(), "{would}");
    assert_eq!(would["wouldRecord"], json!({"links": 1, "suggestions": 1}));
    assert!(would.get("ids").is_none(), "{would}");
    one(&ids(&would["followUps"]["top"]), "pending-suggestion");
    assert!(s.link_files().is_empty());
    let did = s.sync(args);
    assert_eq!(did["recorded"], would["wouldRecord"]);
    assert_eq!(
        did["followUps"]["counts"], would["followUps"]["counts"],
        "{did}"
    );
}

#[test]
fn a_part_that_is_gone_changes_the_text_above_it() {
    let s = Sample::new("part-gone");
    let how = "\n### How\n\nThe calendar asks for them every minute.\n";
    let names = "A reminder names the title of the event.\n";
    s.edit("docs/product.md", names, &format!("{names}{how}"));
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    s.commit("linked");
    s.edit("docs/product.md", how, "");
    let v = s.follow_ups(json!({"kinds": ["intent-changed"]}));
    let item = &v["items"][0];
    assert_eq!(item["severity"], "warning", "{v}");
    assert!(item.get("before").is_none(), "{v}");
    // Nothing else of the page is touched.
    let v = s.sync(json!({"links": {"intent": "product.md#attendees", "files": [CODE]}}));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    s.write(CODE, "LEAD = 10  # minutes\n");
    let v = s.sync(json!({"confirm": "change"}));
    assert_eq!(v["confirmed"], json!([REMINDERS]), "{v}");
}
