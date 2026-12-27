// Links between documents that lead nowhere, and findings the text on disk no longer
// shows. Mirrors docs/compiler/trace.md#links-between-documents.
use super::*;
use std::collections::BTreeSet;

// A heading of the product document as a link names it.
fn product(anchor: &str) -> String {
    format!("docs/product.md#{anchor}")
}

fn broken(s: &Sample, scope: &str) -> Vec<Value> {
    let v = s.follow_ups(json!({"scope": scope, "kinds": ["broken-link"]}));
    v["items"].as_array().unwrap().clone()
}

fn only(s: &Sample) -> Value {
    let items = broken(s, "change");
    assert_eq!(items.len(), 1, "{items:?}");
    items[0].clone()
}

fn does(item: &Value) -> &str {
    item["do"].as_str().unwrap()
}

#[test]
fn a_removed_section_names_what_links_to_it() {
    let s = Sample::new("dead-heading");
    assert_eq!(broken(&s, "project"), Vec::<Value>::new());
    let text = "## Reminders\n\nA reminder fires ten minutes before the event.\nA reminder names the title of the event.\n\n";
    s.edit("docs/product.md", text, "");
    let item = only(&s);
    let id = format!("f:broken-link:{}", product("reminders"));
    assert_eq!(item["id"], id, "{item}");
    assert_eq!(item["severity"], "warning", "{item}");
    let note = item["note"].as_str().unwrap();
    assert!(
        note.contains("docs/architecture.md#/architecture/calendar"),
        "{note}"
    );
    assert!(
        item["excerpt"]
            .as_str()
            .unwrap()
            .contains("(product.md#reminders)"),
        "{item}"
    );
    // No other heading is near, so nothing is suggested.
    assert!(!does(&item).contains("docs/"), "{item}");
    s.edit(
        "docs/product.md",
        "## Attendees",
        &format!("{text}## Attendees"),
    );
    assert_eq!(broken(&s, "change"), Vec::<Value>::new());
}

#[test]
fn a_renamed_heading_and_a_moved_document_name_the_new_place() {
    let s = Sample::new("moved-text");
    s.edit("docs/product.md", "## Reminders", "## Alerts");
    let instead = format!("link {} instead", product("alerts"));
    assert!(does(&only(&s)).starts_with(&instead));
    s.edit(
        "docs/architecture.md",
        "product.md#reminders",
        "product.md#alerts",
    );
    assert_eq!(broken(&s, "change"), Vec::<Value>::new());
    s.commit("renamed");
    s.git(&["mv", "docs/product.md", "docs/app.md"]);
    let item = only(&s);
    assert_eq!(item["id"], "f:broken-link:docs/product.md", "{item}");
    assert!(
        does(&item).starts_with("link docs/app.md instead"),
        "{item}"
    );
    s.edit("docs/architecture.md", "product.md#alerts", "app.md#alerts");
    assert_eq!(broken(&s, "project"), Vec::<Value>::new());
}

#[test]
fn text_that_was_reworded_on_its_way_names_the_new_place_too() {
    let s = Sample::new("moved-reworded-text");
    s.edit("docs/product.md", "## Reminders", "## Alerts");
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let instead = format!("link {} instead", product("alerts"));
    assert!(does(&only(&s)).starts_with(&instead), "{}", only(&s));
    // A page that became a section of another one is found the same way.
    let s = Sample::new("moved-page");
    let quiet = "Nothing rings between ten in the evening and seven in the morning.";
    s.write("docs/quiet.md", &format!("# Quiet hours\n\n{quiet}\n"));
    s.edit("docs/architecture.md", "product.md#reminders", "quiet.md");
    s.write("src/calendar/quiet.py", "FROM, TO = 22, 7\n");
    s.commit("quiet hours");
    std::fs::remove_file(s.root.join("docs/quiet.md")).unwrap();
    s.edit(
        "docs/product.md",
        "## Attendees",
        &format!(
            "## At night\n\n{}\n\n## Attendees",
            quiet.replace("Nothing", "No reminder")
        ),
    );
    let instead = format!("link {} instead", product("at-night"));
    assert!(does(&only(&s)).starts_with(&instead), "{}", only(&s));
}

#[test]
fn a_heading_that_is_near_is_only_a_maybe() {
    let s = Sample::new("near-heading");
    s.edit(
        "docs/product.md",
        "## Reminders\n\nA reminder fires ten minutes before the event.\nA reminder names the title of the event.",
        "## Reminders and alarms\n\nA reminder fires at once.",
    );
    let maybe = |anchor: &str| format!("maybe {},", product(anchor));
    assert!(does(&only(&s)).contains(&maybe("reminders-and-alarms")));
    // The name is the one a link needs, without the punctuation and with the number.
    s.edit(
        "docs/product.md",
        "## Reminders and alarms",
        "## Notes\n\n### Reminder's rules\n\nNone.\n\n## Reminder's rules",
    );
    assert!(does(&only(&s)).contains(&maybe("reminders-rules-1")));
}

#[test]
fn an_anchor_that_leads_somewhere_is_no_finding() {
    let s = Sample::new("anchors");
    s.write("README.md", "# Read me\n");
    s.write(
        "docs/links.md",
        "# Links\n\n<a id=\"kept\"></a>\n\n\
         [One](#kept), [two](#top), [three](#notes-1), [four](product.md#L3), \
         [five](product.md#/calendar-app/reminders), [six](../README.md#nothing), \
         [seven](product.md), [eight](#a--b), [nine](https://example.com/x.md#y), \
         `[ten](gone.md)`, [eleven](#a-builds-log), [twelve](#graphnotesyaml), \
         and [thirteen](#a-builds-log-1).\n\n\
         ## Notes\n\n## A & B\n\n### Notes\n\n## A build's [log](product.md)\n\n\
         ### `graph/notes.yaml`\n\n### A *build's* log\n",
    );
    assert_eq!(broken(&s, "project"), Vec::<Value>::new());
    // A call can name a section by the same anchor.
    let links = |anchor: &str| format!("docs/links.md#{anchor}");
    let v = s.trace(json!({"paths": [links("graphnotesyaml")]}));
    let section = "/links/a-build-s-log-product-md/graph-notes-yaml";
    assert!(v.to_string().contains(section), "{v}");
    // One of its own document counts, and so does a third heading of that name.
    s.edit("docs/links.md", "(#top)", "(#bottom)");
    s.edit("docs/links.md", "(#notes-1)", "(#notes-2)");
    assert_eq!(
        ids(&json!(broken(&s, "change"))),
        ["bottom", "notes-2"].map(|a| format!("f:broken-link:{}", links(a)))
    );
}

#[test]
fn a_link_that_was_broken_before_counts_apart() {
    let s = Sample::new("old-dead");
    s.edit(
        "docs/architecture.md",
        "product.md#reminders",
        "product.md#snoozing",
    );
    s.commit("broken");
    let item = only(&s);
    assert_eq!(item["before"], true, "no code followed: {item}");
    s.write("src/mail/invite.py", "def invite(who): ...\n");
    s.commit("code");
    assert_eq!(broken(&s, "change"), Vec::<Value>::new());
    assert_eq!(broken(&s, "project").len(), 1);
    s.edit("docs/architecture.md", "never imports", "does not import");
    let item = only(&s);
    assert_eq!(item["before"], true, "{item}");
    // Somebody accepts it, and another link to the same place asks again.
    let id = item["id"].as_str().unwrap();
    lists::dismiss(&s.at(), &json!({"id": id, "reason": "planned"})).unwrap();
    assert_eq!(broken(&s, "change"), Vec::<Value>::new());
    s.edit(
        "docs/product.md",
        "of the event.",
        "of the event, see [snoozing](#snoozing).",
    );
    assert!(only(&s)["before"].is_null());
}

#[test]
fn a_finding_about_text_closes_when_the_text_is_repaired() {
    let s = Sample::new("stale-finding");
    let at = |section: &str| format!("docs/product.md#/calendar-app{section}");
    let long = "The app keeps every event of a person. ".repeat(200);
    s.edit(
        "docs/product.md",
        "The attendee editor",
        &format!("{long}\nThe attendee editor"),
    );
    s.graph(vec![
        finding("section-too-large", &[&at("/attendees")]),
        finding("section-too-large", &[&at("/reminders")]),
        finding("doc-too-large", &["docs/product.md#/calendar-app"]),
        finding("empty-file", &["docs/architecture.md"]),
        finding("broken-link", &["docs/architecture.md", "docs/gone.md"]),
        finding("missing-link", &["docs/architecture.md"]),
    ]);
    let kinds = |s: &Sample| -> Vec<String> {
        let v = s.follow_ups(json!({"scope": "project"}));
        let of = |i: &Value| Some(i["id"].as_str()?.strip_prefix("diag:")?.to_string());
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(of)
            .collect()
    };
    let open = kinds(&s);
    assert_eq!(open.len(), 2, "{open:?}");
    assert!(
        open.iter().any(|id| id.starts_with("missing-link")),
        "{open:?}"
    );
    s.edit("docs/product.md", &long, "");
    assert_eq!(kinds(&s).len(), 1);
}

// An agent added a sentence to a long page, and its compile was the first that measured the
// page (plans/sidecar-compilation.md, round 25).
#[test]
fn text_that_was_too_large_before_is_older_than_the_change() {
    let s = Sample::new("large-before");
    let large = |s: &Sample| {
        s.graph(vec![finding(
            "section-too-large",
            &["docs/product.md#/calendar-app/attendees"],
        )]);
        let v = s.follow_ups(json!({}));
        let mut items = v["items"].as_array().unwrap().iter();
        let id = "diag:section-too-large";
        let item = items.find(|i| i["id"].as_str().unwrap().starts_with(id));
        item.unwrap().clone()
    };
    let long = "The app keeps every event of a person. ".repeat(200);
    let editor = "The attendee editor";
    s.edit("docs/product.md", editor, &format!("{long}\n{editor}"));
    let item = large(&s);
    assert!(item["before"].is_null(), "{item}");
    // The note says all of it.
    assert!(item.get("do").is_none(), "{item}");

    let s = Sample::new("large-since");
    s.edit("docs/product.md", editor, &format!("{long}\n{editor}"));
    s.commit("everything about events");
    s.edit("docs/product.md", editor, "The editor for attendees");
    let item = large(&s);
    assert_eq!(item["before"], true, "{item}");
}

// A finding of a check leaves with its condition, before the next build says so in the
// graph. What a session judged stays, and so does a pair it named under a rule that a check
// has too. Mirrors docs/compiler/follow-ups.md#findings-and-goals.
#[test]
fn a_repaired_finding_leaves_before_the_next_build() {
    let s = Sample::new("repaired");
    let sentence = "A reminder fires ten minutes before the event.";
    let place = ("docs/product.md", "/calendar-app/reminders", sentence);
    s.graph(vec![
        entity("ent:reminder", "Reminder", &[place]),
        entity("ent:event", "Event", &[place]),
        finding("unused-entity", &["ent:reminder"]),
        finding("unused-entity", &["ent:event"]),
        finding("lint", &["ent:reminder"]),
        finding("duplicate-requirement", &["ent:reminder", "ent:event"]),
        // Nothing files this rule any more.
        finding("unplaced-behavior", &["ent:event"]),
    ]);
    // What the list says of the findings, by their messages.
    let open = || {
        let v = s.follow_ups(json!({"scope": "project"}));
        let items = v["items"].as_array().unwrap().iter();
        let stored = items.filter(|i| i["id"].as_str().unwrap().starts_with("diag:"));
        let notes = stored.map(|i| i["note"].as_str().unwrap().to_string());
        notes.collect::<BTreeSet<String>>()
    };
    let mut expected = BTreeSet::from(
        [
            "duplicate-requirement of ent:reminder, ent:event",
            "lint of ent:reminder",
            "unused-entity of ent:event",
            "unused-entity of ent:reminder",
        ]
        .map(String::from),
    );
    assert_eq!(open(), expected);
    // A requirement names one of them.
    s.sync(
        json!({"requirements": {"intent": REMINDERS, "quote": sentence,
        "statement": sentence, "entities": ["ent:reminder"]}}),
    );
    expected.remove("unused-entity of ent:reminder");
    assert_eq!(open(), expected);
    // The graph still holds the finding, and the next build resolves it.
    let mut store = Store::load(&s.out());
    let held = |store: &Store| {
        let all = store.graph.diagnostics.values();
        all.filter(|d| d.rule == "unused-entity" && d.lifecycle == "open")
            .count()
    };
    assert_eq!(held(&store), 2);
    let found = crate::reconcile::checks(&store, &s.project());
    store.reconcile_check_diags(found);
    assert_eq!(held(&store), 1);
}
