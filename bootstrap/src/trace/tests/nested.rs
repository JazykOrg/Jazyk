// A section and the subsections in it that have a link of their own.
// Mirrors docs/compiler/trace.md#links.
use super::*;

const APP: &str = "docs/product.md#/calendar-app";
const SNOOZE: &str = "docs/product.md#/calendar-app/snooze";
const CODE: &str = "src/calendar/snooze.py";

// What the links of some sections read, and the file each is stored in.
fn status(s: &Sample, at: &str) -> String {
    let v = s.trace(json!({"paths": [at]}));
    let sections = v["documents"][0]["sections"].as_array().unwrap();
    let there = sections.iter().find(|section| section["section"] == at);
    let there = there.unwrap_or_else(|| panic!("{at}: {v}"));
    let id = stored(s, at).anchor().id("app");
    let mut links = there["links"].as_array().unwrap().iter();
    let own = links.find(|l| l["id"] == json!(id));
    let own = own.unwrap_or_else(|| panic!("{id}: {v}"));
    own["status"].as_str().unwrap().to_string()
}

fn stored(s: &Sample, at: &str) -> crate::trace::Link {
    let links = items::load_links(&s.out()).0;
    let section = at.split_once('#').unwrap().1;
    let mut links = links.into_values();
    let link = links.find(|l| l.section.as_deref() == Some(section));
    link.unwrap_or_else(|| panic!("no link at {at}"))
}

fn link(s: &Sample, at: &str, file: &str) -> Value {
    let v = s.sync(json!({"links": {"intent": at, "files": [file, "tests/test_reminders.py"]}}));
    assert!(v.get("rejected").is_none(), "{v}");
    v
}

// The document with a link on its title, and a new section with a file of its own.
fn snoozing(tag: &str) -> Sample {
    let s = Sample::new(tag);
    link(&s, APP, "src/mail/invite.py");
    s.commit("linked");
    let text = std::fs::read_to_string(s.root.join("docs/product.md")).unwrap();
    let more = "\n## Snooze\n\nA person can snooze a reminder for five minutes.\n";
    s.write("docs/product.md", &format!("{text}{more}"));
    s.write(CODE, "SNOOZE = 5\n");
    s
}

#[test]
fn a_new_subsection_with_a_link_asks_nothing_of_the_one_around_it() {
    let s = snoozing("nested-new");
    let before = stored(&s, APP);
    assert_eq!(status(&s, APP), "intent-changed");
    let v = link(&s, SNOOZE, CODE);
    assert_eq!(v["followUps"]["counts"]["warning"], 0, "{v}");
    assert_eq!(v["followUps"]["top"], json!([]), "{v}");
    assert_eq!(status(&s, APP), "current");
    s.commit("Snooze");
    assert_eq!(status(&s, APP), "current");

    // A later edit there is for its own link to answer.
    s.edit("docs/product.md", "for five minutes", "for ten minutes");
    s.write(CODE, "SNOOZE = 10\n");
    assert_eq!(status(&s, APP), "current");
    assert_eq!(status(&s, SNOOZE), "intent-changed");
    s.sync(json!({"confirm": "change"}));
    assert_eq!(status(&s, SNOOZE), "current");
    assert_eq!(stored(&s, APP), before, "its file did not change");

    // What the section says itself is what its link stands for.
    s.edit("docs/product.md", "keeps events", "keeps all events");
    assert_eq!(status(&s, APP), "intent-changed");
    s.sync(json!({"confirm": [APP]}));
    assert_eq!(status(&s, APP), "current");
    s.edit("docs/product.md", "for ten minutes", "for nine minutes");
    assert_eq!(status(&s, APP), "current");
}

// Linking or unlinking a subsection says nothing about the text around it.
#[test]
fn a_link_stays_as_current_as_it_was() {
    let s = snoozing("nested-later");
    // Confirmed with the new section in it, which has no link yet.
    s.sync(json!({"confirm": [APP]}));
    assert_eq!(stored(&s, APP).own_hash, None);
    link(&s, SNOOZE, CODE);
    s.edit("docs/product.md", "for five minutes", "for ten minutes");
    assert_eq!(status(&s, APP), "current");
    // One more: the first one changed in the meantime.
    link(&s, REMINDERS, "src/calendar/reminders.py");
    s.edit(
        "docs/product.md",
        "ten minutes before",
        "five minutes before",
    );
    assert_eq!(status(&s, APP), "current");
    assert!(stored(&s, APP).own_hash.is_some());

    // Without its link the section around it answers for the text again, from here on.
    for at in [REMINDERS, SNOOZE] {
        s.sync(json!({"unlink": at}));
        assert_eq!(status(&s, APP), "current", "without {at}");
    }
    assert_eq!(stored(&s, APP).own_hash, None);
    s.edit("docs/product.md", "for ten minutes", "for nine minutes");
    assert_eq!(status(&s, APP), "intent-changed");

    // A link that was behind stays behind.
    link(&s, REMINDERS, "src/calendar/reminders.py");
    assert_eq!(status(&s, APP), "intent-changed");
}

// The document itself is a place too, and a renamed heading moves nothing.
#[test]
fn the_link_of_a_document_leaves_its_linked_sections_out() {
    let s = Sample::new("nested-document");
    link(&s, "docs/product.md", "src/mail/invite.py");
    link(&s, REMINDERS, "src/calendar/reminders.py");
    s.commit("linked");
    let status = || {
        let v = s.trace(json!({"paths": ["src/mail/invite.py"]}));
        v["files"][0]["intent"][0]["status"].clone()
    };
    s.edit("docs/product.md", "ten minutes", "five minutes");
    assert_eq!(status(), "current");
    s.edit("docs/product.md", "expands a group", "opens a group");
    assert_eq!(status(), "intent-changed");
}
