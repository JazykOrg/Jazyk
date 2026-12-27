// What an agent leaves for a person. Mirrors docs/compiler/trace.md#questions-in-sync.
use super::*;

const ASKED: &str = "Should a reminder of a cancelled event still fire?";

fn ask(question: &str) -> Value {
    json!({"questions": {"intent": "product.md#reminders", "question": question,
        "reason": "The document only says when a reminder fires."}})
}

fn asked(s: &Sample) -> Vec<(String, crate::model::Diagnostic)> {
    let graph = Store::load(&s.out()).graph;
    let found = graph.diagnostics.into_iter();
    found.filter(|(_, d)| d.rule == QUESTION).collect()
}

#[test]
fn a_question_waits_for_a_person_and_stops_nobody() {
    let s = Sample::new("question");
    let v = s.sync(ask(ASKED));
    assert_eq!(v["recorded"], json!({"questions": 1}), "{v}");
    let id = v["ids"][0].as_str().unwrap().to_string();
    assert!(id.starts_with("diag:question"), "{v}");
    let item = &v["followUps"]["top"][0];
    assert_eq!(item["id"], json!(id), "{v}");
    assert_eq!(item["severity"], "info", "{v}");
    assert_eq!(item["note"], ASKED, "{v}");
    let action = item["do"].as_str().unwrap();
    assert!(
        action.starts_with("name it in your last message") && action.contains(&id),
        "{v}"
    );
    assert!(item.get("answer").is_none(), "{v}");
    // It is listed under its own rule, and the section shows it too.
    let v = s.follow_ups(json!({"kinds": ["question"], "scope": REMINDERS}));
    assert_eq!(ids(&v["items"]), std::slice::from_ref(&id), "{v}");
    let (_, d) = &asked(&s)[0];
    assert_eq!(d.subjects, [REMINDERS]);
    assert!(d.reasoning.as_deref().unwrap().contains("only says when"));

    // A person answers it like every other question.
    let store = Store::load(&s.out());
    let goals = crate::board::Board::graph_goals(&store, &s.project());
    assert_eq!(
        goals.iter().filter(|g| g.kind == "answer").count(),
        1,
        "{:?}",
        goals.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    // Accepting it as it is leaves the lists.
    let gone = lists::dismiss(&s.at(), &json!({"id": id, "reason": "no such events"})).unwrap();
    assert_eq!(gone["dismissed"], json!(id));
    assert_eq!(s.open("change"), Vec::<String>::new());
}

// The graph tools write the document set into their ids.
// Mirrors docs/compiler/follow-ups.md#dismissing.
#[test]
fn an_id_with_the_name_of_its_set_is_the_same_id() {
    let s = Sample::new("set-in-id");
    let v = s.sync(ask(ASKED));
    let id = v["ids"][0].as_str().unwrap();
    let set = World::load(&s.at()).unwrap().sets[0].id.clone();
    let named = crate::webapi::sets::qualify(id, &set);
    assert_ne!(named, id);
    lists::dismiss(&s.at(), &json!({"id": named, "reason": "no such events"})).unwrap();
    assert_eq!(s.open("change"), Vec::<String>::new());
    lists::dismiss(&s.at(), &json!({"id": named, "undo": true})).unwrap();
    assert_eq!(s.open("change"), [id]);
}

#[test]
fn a_question_whose_section_is_gone_says_so_and_stays() {
    let s = Sample::new("question-gone");
    s.sync(ask(ASKED));
    s.commit("asked");
    let (above, below) = PRODUCT.split_once("## Reminders").unwrap();
    let (_, below) = below.split_once("## Attendees").unwrap();
    s.write("docs/product.md", &format!("{above}## Attendees{below}"));
    let v = s.follow_ups(json!({"scope": "project", "kinds": ["question"]}));
    let (note, action) = (&v["items"][0]["note"], &v["items"][0]["do"]);
    let note = note.as_str().unwrap();
    assert!(note.starts_with(ASKED), "{note}");
    assert!(note.contains(REMINDERS) && note.contains("gone"), "{note}");
    let action = action.as_str().unwrap();
    assert!(action.starts_with("dismiss this id when"), "{action}");
    assert_eq!(asked(&s)[0].1.lifecycle, "open");
}

#[test]
fn a_question_goes_along_with_its_section() {
    // Under another title, or as it was called but on a page of its own.
    for (title, page) in [
        ("Alerts", "docs/product.md"),
        ("Reminders", "docs/reminders.md"),
    ] {
        let s = Sample::new("question-moved");
        let id = s.sync(ask(ASKED))["ids"][0].clone();
        s.commit("asked");
        let (above, rest) = PRODUCT.split_once("## Reminders").unwrap();
        let (text, below) = rest.split_once("## Attendees").unwrap();
        let text = text.replace("ten minutes", "five minutes");
        let there = if page == "docs/product.md" {
            s.write(page, &format!("{above}## {title}{text}## Attendees{below}"));
            "docs/product.md#/calendar-app/alerts"
        } else {
            s.write("docs/product.md", &format!("{above}## Attendees{below}"));
            s.write(page, &format!("# {title}{text}"));
            "docs/reminders.md#/reminders"
        };
        // Looking says nothing is gone, and writes nothing.
        let v = s.follow_ups(json!({"scope": "project", "kinds": ["question"]}));
        assert_eq!(v["items"][0]["note"], ASKED, "{v}");
        s.sync(json!({}));
        s.sync(json!({"confirm": "change", "dryRun": true}));
        assert_eq!(asked(&s)[0].1.subjects, [REMINDERS]);
        // The next call that writes takes the question along, under its id.
        s.sync(json!({"links": {"intent": "product.md#attendees",
            "files": ["src/calendar/attendees.py"]}}));
        let found = asked(&s);
        assert_eq!(found.len(), 1);
        let (now, d) = &found[0];
        assert_eq!(json!(now), id);
        assert_eq!(d.subjects, [there]);
        assert_eq!((d.lifecycle.as_str(), d.message.as_str()), ("open", ASKED));
    }
}

fn reply(s: &Sample, id: &str, text: &str) -> Value {
    let said = crate::answer::Reply::Text(text.into());
    crate::answer::answer(&s.project(), &s.out(), id, said, None).unwrap()
}

#[test]
fn an_answer_waits_for_the_next_agent() {
    let s = Sample::new("answered");
    let id = s.sync(ask(ASKED))["ids"][0].as_str().unwrap().to_string();
    s.commit("asked");
    let v = s.trace(json!({}));
    assert!(v.get("answered").is_none(), "{v}");
    // No session starts, and a person can still say it better.
    let v = reply(&s, &id, "Yes.");
    assert_eq!(v["status"], "handled", "{v}");
    assert!(v["note"].as_str().unwrap().contains("next agent"), "{v}");
    let text = "No, a cancelled event is silent.";
    reply(&s, &id, text);
    s.commit("answered");

    // Every first look counts it, wherever the agent works, and the list shows it.
    s.edit("docs/product.md", "expands a group", "expands each group");
    for v in [s.trace(json!({})), s.sync(json!({}))] {
        assert_eq!(v["answered"], 1, "{v}");
    }
    let v = s.follow_ups(json!({}));
    assert_eq!(ids(&v["answers"]), [id.as_str()], "{v}");
    assert_eq!(v["answers"][0]["answer"], text, "{v}");
    assert!(!ids(&v["items"]).contains(&id), "{v}");
    assert_eq!(v["counts"]["before"], Value::Null, "{v}");
    let elsewhere = v["elsewhere"].as_u64().unwrap();
    // A list that asks for something else leaves it out, and counts it.
    for args in [
        json!({"kinds": ["unimplemented"]}),
        json!({"severity": "error"}),
    ] {
        let v = s.follow_ups(args);
        assert!(v.get("answers").is_none(), "{v}");
        assert_eq!(v["elsewhere"], elsewhere + 1, "{v}");
    }
    let v = s.trace(json!({"query": "group"}));
    assert!(v.get("answered").is_none(), "{v}");
    let v = s.follow_ups(json!({"scope": "project", "kinds": ["question"]}));
    let item = &v["items"][0];
    assert_eq!(item["severity"], "warning", "{v}");
    assert_eq!(item["note"], ASKED, "{v}");
    assert_eq!(item["answer"], text, "{v}");
    let action = item["do"].as_str().unwrap();
    assert!(
        action.contains("answer") && action.contains("dismiss"),
        "{v}"
    );
    // The section it is about shows it too, and then nothing is counted elsewhere.
    s.edit("docs/product.md", "ten minutes", "five minutes");
    let v = s.follow_ups(json!({}));
    assert!(ids(&v["items"]).contains(&id), "{v}");
    assert!(v.get("answers").is_none(), "{v}");
    assert!(s.trace(json!({})).get("answered").is_none());

    // Whoever acted on it dismisses it, and that settles the question.
    let done = json!({"id": id, "reason": "the document says so now"});
    lists::dismiss(&s.at(), &done).unwrap();
    let (_, d) = &asked(&s)[0];
    assert_eq!((d.lifecycle.as_str(), &d.triage), ("resolved", &None));
    let v = s.follow_ups(json!({"scope": "project", "kinds": ["question"]}));
    assert_eq!(v["items"], json!([]), "{v}");
}

// A session of its own works on the reply to another finding, so nobody else has to.
#[test]
fn an_answer_a_session_works_on_asks_for_nothing() {
    let s = Sample::new("answer-session");
    let mut found = finding("naming-mismatch", &[REMINDERS]);
    let Op::ReportDiagnostic { id, diagnostic } = &mut found else {
        unreachable!()
    };
    diagnostic.prompt = Some(crate::model::DiagnosticPrompt {
        question: "Which name is right?".into(),
        options: Vec::new(),
        freeform: true,
    });
    let id = id.clone();
    s.graph(vec![found]);
    let v = reply(&s, &id, "The first.");
    assert_eq!(v["status"], "handling", "{v}");
    let listed = || {
        let v = s.follow_ups(json!({"scope": "project", "kinds": ["naming-mismatch"]}));
        v["items"][0].clone()
    };
    assert!(listed().get("answer").is_none(), "{}", listed());
    crate::answer::record_outcome(&s.out(), &id, &Err("no model".into()));
    assert_eq!(listed()["answer"], "The first.", "{}", listed());
    assert_eq!(listed()["severity"], "warning", "{}", listed());
}

#[test]
fn a_section_holds_several_questions_and_each_once() {
    let s = Sample::new("questions");
    let first = s.sync(ask(ASKED))["ids"][0].clone();
    // Asked again with other line breaks it is the same one.
    let again = s.sync(ask(&ASKED.replace(" still", "\n  still")));
    assert_eq!(again["ids"][0], first, "{again}");
    let other = s.sync(ask("Does a reminder repeat?"));
    assert_ne!(other["ids"][0], first, "{other}");
    let mut messages: Vec<String> = asked(&s).into_iter().map(|(_, d)| d.message).collect();
    messages.sort();
    assert_eq!(messages, ["Does a reminder repeat?", ASKED]);
    // A list says what to do with one of them, and not again for the next.
    let v = s.follow_ups(json!({"kinds": ["question"]}));
    let says: Vec<bool> = [0, 1].map(|n| v["items"][n].get("do").is_some()).into();
    assert_eq!(says, [true, false], "{v}");
}

#[test]
fn a_question_needs_a_section_and_a_text() {
    let s = Sample::new("question-wrong");
    let v = s.sync(json!({"questions": [
        {"intent": "product.md#reminder", "question": ASKED},
        {"intent": "product.md#reminders"},
        {"intent": "product.md#reminders", "question": ASKED, "why": "it matters"},
    ]}));
    let rejected = v["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 3, "{v}");
    let repair = rejected[0]["repair"].as_str().unwrap();
    assert!(repair.contains("/calendar-app/reminders"), "{v}");
    assert!(asked(&s).is_empty());
    // A dry run only counts it.
    let mut dry = ask(ASKED);
    dry["dryRun"] = json!(true);
    let v = s.sync(dry);
    assert_eq!(v["wouldRecord"], json!({"questions": 1}), "{v}");
    assert!(v.get("ids").is_none(), "{v}");
    assert!(asked(&s).is_empty());
}
