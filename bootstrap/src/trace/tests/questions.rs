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
        action.starts_with("nothing for the agent") && action.contains(&id),
        "{v}"
    );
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
