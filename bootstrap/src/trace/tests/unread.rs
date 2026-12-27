// What the change left out of the graph.
// Mirrors docs/compiler/trace.md#compiling-the-change.
use super::*;

const TITLE: &str = "docs/product.md#/calendar-app";

#[test]
fn a_change_names_its_sections_that_nobody_read() {
    let s = Sample::new("unread");
    assert!(s.sync(json!({})).get("unread").is_none());
    s.write("src/calendar/reminders.py", "LEAD = 5\n");
    assert!(s.sync(json!({})).get("unread").is_none());

    s.edit("docs/product.md", "ten minutes", "five minutes");
    let v = s.sync(json!({}));
    assert_eq!(v["unread"]["count"], 1, "{v}");
    assert_eq!(v["unread"]["sections"], json!([REMINDERS]), "{v}");
    let call = json!({"begin_goals": {"select": ["change"]}});
    assert_eq!(v["unread"]["call"], call, "{v}");
    // The backlog of the project is nobody's question here.
    assert_eq!(s.follow_ups(json!({}))["unread"], v["unread"]);
    for scope in ["project", "docs/product.md"] {
        let v = s.follow_ups(json!({"scope": scope}));
        assert!(v.get("unread").is_none(), "{v}");
    }
    // It is no follow-up: these two say that the new text and its file have no link.
    assert_eq!(v["followUps"]["counts"]["warning"], 2, "{v}");

    // A sentence under the title of a document is not the document.
    s.edit("docs/product.md", "keeps events", "keeps all events");
    let v = s.sync(json!({}));
    assert_eq!(v["unread"]["sections"], json!([TITLE, REMINDERS]), "{v}");
}

#[test]
fn a_long_change_names_ten_sections() {
    let s = Sample::new("unread-many");
    let sections: String = (0..12)
        .map(|n| format!("## Part {n}\n\nPart {n} opens a door.\n\n"))
        .collect();
    s.write("docs/doors.md", &format!("# Doors\n\n{sections}"));
    let v = s.sync(json!({}));
    assert_eq!(v["unread"]["count"], 12, "{v}");
    let named = v["unread"]["sections"].as_array().unwrap();
    assert_eq!(named.len(), crate::limits::UNREAD_IN_REPLY, "{v}");
}

#[test]
fn text_the_graph_has_read_is_not_named() {
    let s = Sample::new("unread-read");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let read = Op::SetCoverage {
        doc: "docs/product.md".into(),
        section: "/calendar-app/reminders".into(),
        state: "covered".into(),
        note: None,
    };
    s.graph(vec![read]);
    let v = s.sync(json!({}));
    assert!(v.get("unread").is_none(), "{v}");
}

// An agent compiles after it synced, and without git the sync ends the change.
#[test]
fn without_git_a_sync_keeps_what_nobody_read() {
    let s = Sample::bare("unread-bare");
    s.trace(json!({}));
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let links = json!({"links": [{"intent": REMINDERS, "files": ["src/calendar/reminders.py"],
        "tests": ["tests/test_reminders.py"]}]});
    assert_eq!(s.sync(links.clone())["unread"]["count"], 1);
    let v = s.sync(links.clone());
    assert_eq!(v["change"]["sections"], 0, "{v}");
    assert_eq!(v["unread"]["sections"], json!([REMINDERS]), "{v}");
    let world = World::load(&s.at()).unwrap();
    let selected = world.select(&["change".to_string()]).unwrap();
    assert_eq!(selected.len(), 1, "{selected:?}");

    let read = Op::SetCoverage {
        doc: "docs/product.md".into(),
        section: "/calendar-app/reminders".into(),
        state: "covered".into(),
        note: None,
    };
    s.graph(vec![read]);
    let v = s.sync(links);
    assert!(v.get("unread").is_none(), "{v}");
    let world = World::load(&s.at()).unwrap();
    let selected = world.select(&["change".to_string()]).unwrap();
    assert!(selected.is_empty(), "{selected:?}");
}

// The sentences of each selected section, by the section's name.
fn asked(s: &Sample) -> Vec<(String, Vec<String>)> {
    let world = World::load(&s.at()).unwrap();
    let items = world.select(&["change".to_string()]).unwrap();
    let one = |i: &crate::selection::Item| (i.label(), i.only.clone().unwrap_or_default());
    items.iter().map(one).collect()
}

// A section can say much that nobody has read, and the change wrote one sentence of it.
#[test]
fn a_change_selects_the_sentences_it_wrote() {
    let s = Sample::new("unread-own");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let fires = "A reminder fires five minutes before the event.".to_string();
    assert_eq!(asked(&s), [(REMINDERS.to_string(), vec![fires])]);
}

// A person wrote and committed the text. Whoever links it has read it, so it is theirs to
// compile, and until then the reply names it.
// Mirrors docs/compiler/trace.md#compiling-the-change.
#[test]
fn text_of_a_commit_belongs_to_the_change_that_links_it() {
    let s = Sample::new("unread-implemented");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    s.commit("Remind later");
    assert_eq!(asked(&s), []);
    let world = World::load(&s.at()).unwrap();
    let why = world.empty_change();
    assert!(
        why.contains("select it by name") && why.contains(REMINDERS),
        "{why}"
    );
    assert!(s.sync(json!({})).get("unread").is_none());

    s.write("src/calendar/reminders.py", "LEAD = 5\n");
    let v = s.sync(
        json!({"links": [{"intent": REMINDERS, "files": ["src/calendar/reminders.py"],
        "tests": ["tests/test_reminders.py"]}]}),
    );
    assert_eq!(v["unread"]["sections"], json!([REMINDERS]), "{v}");
    let fires = "A reminder fires five minutes before the event.".to_string();
    assert_eq!(asked(&s), [(REMINDERS.to_string(), vec![fires])]);
}

// A call has to say which graph it means when the project has several.
#[test]
fn the_call_names_the_set_of_a_project_with_several() {
    let s = Sample::new("unread-sets");
    let set = |id: &str, doc: &str| {
        format!("\n[[sets]]\nid = \"{id}\"\nname = \"{id}\"\ndocs = [\"docs/{doc}.md\"]\n")
    };
    let sets = [set("app", "product"), set("design", "architecture")];
    s.write(
        ".jazyk/jazyk.toml",
        &format!("version = 1\n{}", sets.concat()),
    );
    s.commit("two sets");
    s.edit("docs/architecture.md", "two modules", "three modules");
    let call = json!({"begin_goals": {"select": ["change"], "setId": "design"}});
    assert_eq!(s.sync(json!({}))["unread"]["call"], call);
    let named = At {
        set: Some("design"),
        ..s.at()
    };
    let v = sync::sync(&named, &json!({}), &crate::mcp::record_requirements).unwrap();
    assert_eq!(v["unread"]["call"], call, "{v}");
    let v = s.follow_ups(json!({}));
    assert_eq!(v["unread"]["count"], 1, "{v}");
}
