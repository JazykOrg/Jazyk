// What a reply lists, what it only counts, and what it says when there is nothing.
// Mirrors docs/compiler/trace.md#trace-tool.
use super::*;

const CODE: &str = "src/calendar/reminders.py";

fn first_section(v: &Value) -> &Value {
    &v["documents"][0]["sections"][0]
}

// ---- text ----

#[test]
fn the_edits_of_a_section_start_with_what_changed() {
    let s = Sample::new("edits");
    s.edit(
        "docs/product.md",
        "ten minutes before the event.\nA reminder names the title of the event.",
        "five minutes before the event.\nA person can mute one. Muted reminders stay listed.",
    );
    let v = s.trace(json!({}));
    let section = first_section(&v);
    assert_eq!(
        section["edits"],
        json!([
            {"was": "A reminder fires ten minutes before the event.",
             "now": "A reminder fires five minutes before the event."},
            {"was": "A reminder names the title of the event."},
            {"now": "A person can mute one."},
        ]),
        "{v}"
    );
    assert_eq!(section["moreEdits"], 1, "{v}");
}

#[test]
fn a_whole_document_only_counts_its_requirements() {
    let s = Sample::new("counted");
    let quote = "A reminder names the title of the event.";
    s.graph(vec![entity(
        "ent:reminder",
        "Reminder",
        &[("docs/product.md", "/calendar-app/reminders", quote)],
    )]);
    s.sync(json!({"requirements": {"intent": REMINDERS, "quote": quote,
        "statement": "A reminder names its event.", "entities": ["ent:reminder"]}}));
    s.commit("known");
    let v = s.trace(json!({"paths": ["docs/product.md"]}));
    let sections = v["documents"][0]["sections"].as_array().unwrap();
    let one = sections.iter().find(|x| x["section"] == REMINDERS).unwrap();
    assert!(one.get("requirements").is_none(), "{v}");
    assert_eq!(one["moreRequirements"], 1, "{v}");
    let v = s.trace(json!({"paths": [REMINDERS]}));
    let one = first_section(&v);
    assert_eq!(
        one["requirements"][0]["statement"], "A reminder names its event.",
        "{v}"
    );
    assert!(one.get("moreRequirements").is_none(), "{v}");
}

#[test]
fn a_requirement_link_stands_where_its_sentences_do() {
    let s = Sample::new("stated-twice");
    let quote = "A reminder names the title of the event.";
    s.edit(
        "docs/architecture.md",
        "## Mail\n",
        &format!(
            "## Titles\n\n{quote}\n\n### Length\n\nA title is cut at forty letters.\n\n## Mail\n"
        ),
    );
    s.graph(vec![entity(
        "ent:reminder",
        "Reminder",
        &[("docs/product.md", "/calendar-app/reminders", quote)],
    )]);
    let v = s.sync(json!({"requirements": {"intent": REMINDERS, "quote": quote,
        "statement": quote, "entities": ["ent:reminder"]}}));
    let req = v["ids"][0].as_str().unwrap().to_string();
    s.graph(vec![Op::CreateRequirement {
        id: "req:twice".into(),
        requirement: crate::model::Requirement {
            statement: "The title comes first.".into(),
            entities: vec!["ent:reminder".into()],
            sources: vec![
                source("docs/product.md", "/calendar-app/reminders", quote),
                source("docs/architecture.md", "/architecture/titles", quote),
            ],
            ..Default::default()
        },
    }]);
    let v = s.sync(json!({"links": [
        {"intent": "req:twice", "files": [CODE]},
        {"intent": req, "files": [CODE]},
    ]}));
    assert_eq!(v["recorded"], json!({"links": 2}), "{v}");
    let held = |at: &str| {
        let v = s.trace(json!({"paths": [at]}));
        let sections = v["documents"][0]["sections"].as_array().unwrap().clone();
        let count = |x: &Value| x["links"].as_array().map_or(0, Vec::len);
        sections.iter().map(count).collect::<Vec<_>>()
    };
    assert_eq!(held(REMINDERS), [2]);
    // The section above carries the sentence, and the one below it does not.
    assert_eq!(held("architecture.md#titles"), [1, 0]);
}

// ---- nothing to say ----

#[test]
fn an_empty_change_says_where_to_look() {
    let s = Sample::new("empty");
    let v = s.trace(json!({}));
    assert!(
        v["change"]["note"].as_str().unwrap().contains("`base`"),
        "{v}"
    );
    // A branch has something to compare with, so nothing is what it did.
    s.git(&["checkout", "-q", "-b", "feature"]);
    let v = s.trace(json!({}));
    assert!(v["change"].get("note").is_none(), "{v}");
    s.git(&["checkout", "-q", "main"]);
    s.write(CODE, "LEAD = 5\n");
    let v = s.trace(json!({}));
    assert!(v["change"].get("note").is_none(), "{v}");
}

// The default branch was thousands of commits ahead of its upstream, and a trace there listed
// them all. Mirrors docs/compiler/trace.md#the-change.
#[test]
fn an_upstream_far_behind_is_no_base() {
    let s = Sample::new("far-upstream");
    let pushed = s.git(&["rev-parse", "HEAD"]);
    s.git(&["update-ref", "refs/remotes/origin/main", pushed.trim()]);
    for (key, value) in [
        ("remote.origin.url", "."),
        ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        ("branch.main.remote", "origin"),
        ("branch.main.merge", "refs/heads/main"),
    ] {
        s.git(&["config", key, value]);
    }
    s.write(CODE, "LEAD = 7\n");
    s.git(&["commit", "-q", "-am", "Not pushed"]);
    let change = |s: &Sample| s.trace(json!({}))["change"].clone();
    let seen = change(&s);
    assert_eq!(
        (&seen["base"], &seen["files"]),
        (&json!("origin/main"), &json!(1)),
        "{seen}"
    );
    for n in 0..crate::limits::UNPUSHED_COMMITS {
        s.git(&["commit", "-q", "--allow-empty", "-m", &format!("Step {n}")]);
    }
    let seen = change(&s);
    assert_eq!(
        (&seen["base"], &seen["files"]),
        (&json!("HEAD"), &json!(0)),
        "{seen}"
    );
    assert!(seen["note"].as_str().unwrap().contains("`base`"), "{seen}");
}

// The default branch of this machine was far ahead of the remote one, and every trace showed
// the whole distance. Mirrors docs/compiler/trace.md#the-change.
#[test]
fn a_branch_is_compared_with_the_nearer_default_branch() {
    let s = Sample::new("nearer-base");
    let pushed = s.git(&["rev-parse", "HEAD"]);
    s.git(&["update-ref", "refs/remotes/origin/main", pushed.trim()]);
    s.write(CODE, "LEAD = 7\n");
    s.git(&["add", "-A"]);
    s.git(&["commit", "-q", "-m", "Merged here, not pushed"]);
    s.git(&["checkout", "-q", "-b", "feature"]);
    s.write("src/mail.py", "SUBJECT = 1\n");
    let change = |s: &Sample| s.trace(json!({}))["change"].clone();
    let seen = change(&s);
    assert_eq!(
        (&seen["base"], &seen["files"]),
        (&json!("main"), &json!(1)),
        "{seen}"
    );
    // Once the remote has it, both forks are the same commit.
    let merged = s.git(&["rev-parse", "main"]);
    s.git(&["update-ref", "refs/remotes/origin/main", merged.trim()]);
    let seen = change(&s);
    assert_eq!(
        (&seen["base"], &seen["files"]),
        (&json!("origin/main"), &json!(1)),
        "{seen}"
    );
}

#[test]
fn a_search_for_candidates_says_when_there_are_none() {
    let s = Sample::new("no-candidates");
    s.write(
        "docs/notes.md",
        "# Notes\n\n## Tone\n\nThe app stays polite.\n",
    );
    let v = s.trace(json!({"paths": ["notes.md#tone"], "suggest": true}));
    assert!(v["note"].as_str().unwrap().contains("no candidate"), "{v}");
    let v = s.trace(json!({"paths": ["product.md#reminders"], "suggest": true}));
    assert!(v.get("note").is_none(), "{v}");
    assert!(first_section(&v)["candidates"].is_array(), "{v}");
}

// A reply without `intent` left an agent to guess whether something links to the file, and
// a word that it passed as a path was only refused (plans/sidecar-compilation.md, round 25).
#[test]
fn a_file_that_no_document_names_says_so() {
    let s = Sample::new("silent-file");
    let note = |s: &Sample, args: Value| {
        let v = s.trace(args);
        v["note"].as_str().map(str::to_string)
    };
    let said = note(&s, json!({"paths": ["src/"]})).unwrap();
    assert!(said.contains(CODE) && said.contains("`suggest`"), "{said}");
    // The change lists its missing links as follow-ups, and a test needs none.
    s.write("tests/test_mail.py", "def test_mail(): ...\n");
    s.write(CODE, "LEAD = 5\n");
    assert_eq!(note(&s, json!({})), None);
    assert_eq!(note(&s, json!({"paths": ["tests/test_mail.py"]})), None);
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    assert_eq!(note(&s, json!({"paths": [CODE]})), None);

    let why = query::trace(&s.at(), &json!({"paths": ["snooze button"]})).unwrap_err();
    assert_eq!(why.rule, "unknown-path");
    assert!(why.message.ends_with("go into `query`"), "{}", why.message);
}

// The chapter of a novel was asked for a test.
#[test]
fn a_link_of_prose_needs_no_test() {
    let s = Sample::new("prose-file");
    s.write("book/one.md", "# One\n\nThe rain came at ten.\n");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let link = |file: &str| json!({"links": {"intent": REMINDERS, "files": [file]}});
    s.sync(link("book/one.md"));
    let untested = |s: &Sample| {
        let open = s.open("change");
        open.iter().any(|id| id.starts_with("f:untested:"))
    };
    assert!(!untested(&s));
    s.sync(link(CODE));
    assert!(untested(&s));
}

#[test]
fn a_severity_counts_the_milder_ones() {
    let s = Sample::new("milder");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    s.commit("linked");
    s.write(CODE, "LEAD = 5\n");
    let v = s.follow_ups(json!({"severity": "warning"}));
    assert_eq!(v["items"], json!([]), "{v}");
    assert_eq!(v["milder"], 2, "{v}");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");
    assert!(v.get("milder").is_none(), "{v}");
}

#[test]
fn a_topic_brings_only_the_follow_ups_of_the_change() {
    let s = Sample::new("topic-open");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    std::fs::remove_file(s.root.join(CODE)).unwrap();
    s.commit("broken before");
    let v = s.trace(json!({"query": "reminder title"}));
    assert_eq!(first_section(&v)["section"], REMINDERS, "{v}");
    assert_eq!(v["followUps"]["counts"]["error"], 0, "{v}");
    assert!(v["followUps"].get("top").is_none(), "{v}");
    // The name of the section asks for all of them.
    let v = s.trace(json!({"paths": [REMINDERS]}));
    assert_eq!(v["followUps"]["counts"]["error"], 1, "{v}");
    // Neither of them is about the change, so no reply says that it is empty.
    assert!(v["change"].get("note").is_none(), "{v}");
    let v = s.trace(json!({}));
    let note = v["change"]["note"].as_str().unwrap();
    assert!(note.starts_with("nothing is uncommitted"), "{v}");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let v = s.trace(json!({"query": "reminder title"}));
    assert_eq!(v["followUps"]["counts"]["error"], 1, "{v}");
}

// ---- new text ----

#[test]
fn new_sections_are_named_from_the_top_with_the_files_they_may_be_in() {
    let s = Sample::new("new-document");
    s.write(
        "docs/export.md",
        "# Export\n\nThe app writes calendars for other programs.\n\n\
         ## Format\n\nAn export is an iCalendar file.\n\n\
         ### Lines\n\nA line has at most 75 octets.\n\n\
         ## Range\n\nAn export covers one month.\n",
    );
    s.write("src/calendar/ics.py", "def ics(): ...\n");
    s.write("tests/test_ics.py", "def test_ics(): ...\n");
    let v = s.follow_ups(json!({"kinds": ["unimplemented"]}));
    let item = &v["items"][0];
    // The text under the title introduces the sections, and the lines belong to the format.
    let note = item["note"].as_str().unwrap();
    assert!(
        note.ends_with("/export/format with 1 below it, /export/range"),
        "{note}"
    );
    let (files, tests) = (["src/calendar/ics.py"], ["tests/test_ics.py"]);
    assert_eq!(
        item["call"]["sync"]["links"],
        json!([
            {"intent": "docs/export.md#/export/format", "files": files, "tests": tests},
            {"intent": "docs/export.md#/export/range", "files": files, "tests": tests},
        ]),
        "{v}"
    );
    assert!(item["do"].as_str().unwrap().contains("guess"), "{v}");
    let v = s.sync(item["call"]["sync"].clone());
    assert_eq!(v["recorded"], json!({"links": 2}), "{v}");
    let open = s.open("change");
    assert!(
        !open.iter().any(|id| id.contains("unimplemented")),
        "{open:?}"
    );
}

#[test]
fn new_text_may_be_in_the_code_the_section_already_has() {
    let s = Sample::new("more-text");
    let people = "docs/product.md#/calendar-app/attendees";
    s.bind("A reminder fires ten minutes before the event.", &[CODE]);
    s.sync(json!({"links": {"intent": people, "files": ["src/calendar/attendees.py"]}}));
    s.commit("bound");
    let names = "names the title of the event.";
    s.edit(
        "docs/product.md",
        names,
        &format!("{names}\nA snoozed reminder fires again after nine minutes."),
    );
    let offer = || {
        let v = s.follow_ups(json!({"kinds": ["unimplemented"]}));
        assert_eq!(v["items"].as_array().map(Vec::len), Some(1), "{v}");
        v["items"][0]["call"]["sync"]["links"].clone()
    };
    // The code of another edited text says nothing about this one.
    s.edit("docs/product.md", "into its members", "into its people");
    s.write("src/calendar/attendees.py", "PEOPLE = []\n");
    assert_eq!(offer(), Value::Null);
    // The call quotes what is new, so the link does not claim the rest of the section.
    s.write(CODE, "LEAD = 10\nSNOOZE = 9\n");
    let snoozes = "A snoozed reminder fires again after nine minutes.";
    assert_eq!(
        offer(),
        json!([{"intent": REMINDERS, "files": [CODE], "quote": snoozes}])
    );
}

#[test]
fn new_text_in_many_places_names_the_section() {
    let s = Sample::new("passages");
    s.edit(
        "docs/product.md",
        "## Attendees\n",
        "## Sounds\n\nA sound plays once.\nA person picks it.\nIt can be silent.\n\n## Attendees\n",
    );
    s.write("src/mail/invite.py", "def invite(who): ...\n");
    s.commit("sounds");
    s.write("src/calendar/sounds.py", "SOUND = 'bell'\n");
    let at = "docs/product.md#/calendar-app/sounds";
    let offer = || {
        let v = s.follow_ups(json!({"kinds": ["unimplemented"]}));
        v["items"][0]["call"]["sync"]["links"].clone()
    };
    let files = json!(["src/calendar/sounds.py"]);
    // Two sentences that follow each other are one passage.
    s.edit(
        "docs/product.md",
        "plays once.",
        "plays once.\nIt lasts a second.\nIt never loops.",
    );
    assert_eq!(
        offer(),
        json!([{"intent": at, "files": files, "quote": "It lasts a second. It never loops."}])
    );
    s.edit(
        "docs/product.md",
        "picks it.",
        "picks it.\nThe bell is the default.",
    );
    let v = offer();
    assert_eq!(v.as_array().map(Vec::len), Some(2), "{v}");
    assert_eq!(v[1]["quote"], "The bell is the default.", "{v}");
    s.edit(
        "docs/product.md",
        "be silent.",
        "be silent.\nA muted phone stays silent too.",
    );
    assert_eq!(offer(), json!([{"intent": at, "files": files}]));
}

#[test]
fn a_changed_section_vouches_for_the_files_its_link_has() {
    let s = Sample::new("vouches");
    let title = "src/calendar/titles.py";
    s.write(title, "def title(event): ...\n");
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE, title]}}));
    s.commit("linked");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.write(CODE, "LEAD = 5\n");
    let v = s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    let note = v["notes"][0].as_str().unwrap();
    assert!(note.contains(title) && !note.contains(CODE), "{v}");
    // Asked once: the link holds the text as it is now.
    let v = s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE]}}));
    assert!(!v["notes"].to_string().contains("vouches"), "{v}");
    // A call that also confirms the link has answered for its other files.
    s.edit("docs/product.md", "five minutes", "six minutes");
    s.write(CODE, "LEAD = 6\n");
    let link = json!({"intent": REMINDERS, "files": [CODE]});
    for confirm in ["change", REMINDERS] {
        let v = s.sync(json!({"links": link, "confirm": [confirm], "dryRun": true}));
        assert!(!v["notes"].to_string().contains(title), "{confirm}: {v}");
    }
    let v = s.sync(json!({"links": link, "dryRun": true}));
    assert!(v["notes"].to_string().contains("vouches"), "{v}");
}

// ---- tests by name ----

#[test]
fn a_test_can_be_named_among_the_files() {
    let s = Sample::new("named-test");
    let test = "tests/test_reminders.py";
    let link = |files: Value| s.sync(json!({"links": {"intent": REMINDERS, "files": files}}));
    let tests = || {
        let v = s.trace(json!({"paths": [REMINDERS]}));
        first_section(&v)["links"][0]["tests"].clone()
    };
    let v = link(json!([CODE, format!("{test}::test_lead")]));
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    assert!(v.get("notes").is_none(), "{v}");
    assert_eq!(tests(), json!([{"path": test, "name": "test_lead"}]));
    // The file alone keeps the test the link names, and says how to add the new one.
    s.write(test, "def test_lead(): ...\n\ndef test_title(): ...\n");
    let v = link(json!([CODE, test]));
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.contains("test_lead") && note.contains(&format!("{test}::NAME")),
        "{v}"
    );
    assert_eq!(tests().as_array().unwrap().len(), 1);
    link(json!([format!("{test}::test_title")]));
    assert_eq!(tests().as_array().unwrap().len(), 2);
    let v = s.sync(json!({"unlink": {"intent": REMINDERS,
        "files": [format!("{test}::test_lead")]}}));
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    assert_eq!(tests(), json!([{"path": test, "name": "test_title"}]));
}

#[test]
fn a_whole_test_file_stays_when_one_of_its_tests_is_named() {
    let s = Sample::new("whole-tests");
    let test = "tests/test_reminders.py";
    let lead = format!("{test}::test_lead");
    let tests = || {
        let v = s.trace(json!({"paths": [REMINDERS]}));
        first_section(&v)["links"][0]["tests"].clone()
    };
    s.sync(json!({"links": {"intent": REMINDERS, "files": [CODE, test]}}));
    s.sync(json!({"links": {"intent": REMINDERS, "files": [lead]}}));
    let one = json!({"path": test, "name": "test_lead"});
    assert_eq!(tests(), json!([{"path": test}, one]));
    // Only `unlink` takes the rest away.
    s.sync(json!({"unlink": {"intent": REMINDERS, "tests": [test]}}));
    assert_eq!(tests(), json!([one]));
    // A name its file lacks is no reason to list the file.
    let none = format!("{test}::test_none");
    let v = s.sync(json!({"links": {"intent": REMINDERS, "tests": [none, lead]}}));
    assert_eq!(v["rejected"].as_array().map(Vec::len), Some(1), "{v}");
    assert_eq!(tests(), json!([one]));
}

#[test]
fn a_link_says_what_it_keeps() {
    let s = Sample::new("keeps");
    let test = "tests/test_reminders.py";
    let mail = "src/mail/invite.py";
    let link = |files: Value| {
        let v = s.sync(json!({"links": {"intent": REMINDERS, "files": files}}));
        v["notes"].clone()
    };
    assert_eq!(
        link(json!([CODE, format!("{test}::test_lead")])),
        json!(null)
    );
    let place = "docs/product.md#/calendar-app/reminders";
    assert_eq!(
        link(json!([mail])),
        json!([format!(
            "{place} keeps what its link already named: {CODE}, {test}::test_lead"
        )])
    );
    // Whoever names all of it needs no word.
    let all = json!([CODE, mail, format!("{test}::test_lead")]);
    assert_eq!(link(all), json!(null));
    // A changed text asks about the code nobody named, and says the rest once.
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let notes = link(json!([CODE]));
    assert_eq!(notes.as_array().map(Vec::len), Some(2), "{notes}");
    assert!(notes[0]
        .as_str()
        .unwrap()
        .contains(&format!("vouches for {mail}")));
    assert!(
        notes[1]
            .as_str()
            .unwrap()
            .ends_with(": tests/test_reminders.py::test_lead"),
        "{notes}"
    );
}

#[test]
fn notes_about_edited_files_share_one_entry() {
    let s = Sample::new("edited-files");
    let (code, mail) = (CODE, "src/mail/invite.py");
    s.sync(json!({"links": [
        {"intent": REMINDERS, "files": [code, "tests/test_reminders.py"]},
        {"intent": "product.md#attendees", "files": [mail]},
    ]}));
    s.commit("linked");
    s.write(code, "LEAD = 10  # minutes\n");
    let top = |v: Value| v["followUps"]["top"].clone();
    // One edited file is named by its id.
    let v = top(s.trace(json!({})));
    assert_eq!(ids(&v), [format!("f:code-changed:{code}")]);
    // It asks for nothing, so a reply to a record leaves it out.
    let v = s.sync(json!({}));
    let nothing = json!({"error": 0, "warning": 0, "info": 0});
    assert_eq!(v["followUps"], json!({"counts": nothing, "top": []}), "{v}");
    s.write(mail, "# Sends the invitation.\n");
    s.edit("docs/architecture.md", "two modules", "three modules");
    let v = s.trace(json!({}));
    let list = ids(&top(v.clone()));
    assert_eq!(list.last().unwrap(), "f:code-changed", "{v}");
    assert_eq!(
        list.iter().filter(|id| id.contains("code-changed")).count(),
        1
    );
    let one = top(v.clone()).as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        one["note"],
        format!(
            "edited files that also implement other text: {code} \
             (docs/product.md#/calendar-app/reminders), {mail} \
             (docs/product.md#/calendar-app/attendees)"
        )
    );
    assert!(one["do"]
        .as_str()
        .unwrap()
        .contains("tests/test_reminders.py"));
    // Both count, and the full list names each of them.
    let counts = &v["followUps"]["counts"];
    let counted = counts["warning"].as_u64().unwrap() + counts["info"].as_u64().unwrap();
    assert_eq!(counted, list.len() as u64 + 1, "{v}");
    assert!(v["followUps"].get("more").is_none(), "{v}");
    let all = s.open("change");
    assert_eq!(
        all.iter().filter(|id| id.contains("code-changed")).count(),
        2
    );
}

// ---- components ----

#[test]
fn a_new_file_says_which_component_it_belongs_to() {
    let s = Sample::new("new-file");
    s.sync(
        json!({"components": {"component": "architecture.md#calendar",
        "paths": ["src/calendar/"]}}),
    );
    s.commit("mapped");
    assert!(s.sync(json!({})).get("newFiles").is_none());
    s.write("src/calendar/snooze.py", "def snooze(): ...\n");
    s.write("tests/test_snooze.py", "def test_snooze(): ...\n");
    s.write("src/mail/reply.py", "def reply(): ...\n");
    s.write(CODE, "LEAD = 10  # minutes\n");
    // A test, an edited file, and a file nobody owns are not in it.
    assert_eq!(
        s.sync(json!({}))["newFiles"],
        json!([{"component": "docs/architecture.md#/architecture/calendar",
            "files": ["src/calendar/snooze.py"]}])
    );
}

#[test]
fn a_design_section_can_be_the_component() {
    let s = Sample::new("own-component");
    s.sync(
        json!({"components": {"component": "architecture.md#calendar",
        "paths": ["src/calendar/"]}}),
    );
    let calendar = "docs/architecture.md#/architecture/calendar";
    let v = s.trace(json!({"paths": ["architecture.md#calendar"]}));
    assert_eq!(first_section(&v)["components"], json!([calendar]), "{v}");
    assert_eq!(v["components"][0]["component"], calendar, "{v}");
    assert!(v.get("moreComponents").is_none(), "{v}");
}

#[test]
fn a_reply_describes_few_components_and_counts_the_rest() {
    let s = Sample::new("many-components");
    let mut text = String::from("# Parts\n");
    let mut parts = Vec::new();
    for n in 0..7 {
        text.push_str(&format!("\n## Part {n}\n\nIt does job {n}.\n"));
        s.write(&format!("src/part{n}/main.py"), "x = 1\n");
        parts.push(json!({"component": format!("parts.md#part-{n}"),
            "paths": [format!("src/part{n}/")]}));
    }
    s.write("docs/parts.md", &text);
    let v = s.sync(json!({"components": parts}));
    assert_eq!(v["recorded"], json!({"components": 7}), "{v}");
    let v = s.trace(json!({"paths": ["src"]}));
    assert_eq!(v["components"].as_array().unwrap().len(), 5, "{v}");
    assert_eq!(v["moreComponents"], 2, "{v}");
}

#[test]
fn a_path_belongs_to_the_section_that_states_it() {
    let s = Sample::new("path-owner");
    s.edit(
        "docs/architecture.md",
        "## Mail\n",
        "## Digests\n\n`src/digests/` renders the week the Calendar hands over.\n\n\
         ## Storage\n\n`src/storage/` holds the Ledger.\n\n## Mail\n",
    );
    s.write("src/digests/week.py", "def week(): ...\n");
    s.write("src/storage/rows.py", "def rows(): ...\n");
    s.graph(vec![
        entity(
            "ent:calendar",
            "Calendar",
            &[(
                "docs/architecture.md",
                "/architecture/calendar",
                "The calendar never imports the mail module.",
            )],
        ),
        entity(
            "ent:ledger",
            "Ledger",
            &[(
                "docs/architecture.md",
                "/architecture/storage",
                "`src/storage/` holds the Ledger.",
            )],
        ),
    ]);
    let v = s.follow_ups(json!({"kinds": ["unmapped-code"]}));
    let owner = |folder: &str| {
        let items = v["items"].as_array().unwrap();
        let id = format!("f:unmapped-code:{folder}");
        let item = items.iter().find(|i| i["id"] == id.as_str()).unwrap();
        item["call"]["sync"]["components"][0]["component"].clone()
    };
    // The Calendar only takes part in the sentence, and the Ledger is what the path holds.
    assert_eq!(
        owner("src/digests"),
        "docs/architecture.md#/architecture/digests",
        "{v}"
    );
    assert_eq!(owner("src/storage"), "ent:ledger", "{v}");
}
