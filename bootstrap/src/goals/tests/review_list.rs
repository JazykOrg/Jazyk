// The list of statements that a batch of reviews reads.
// Mirrors docs/compiler/goals/review-entity.md#what-a-review-reads.
use super::*;
use crate::limits::{REVIEW_CLOSEST, REVIEW_LIST_CHARS, REVIEW_UNREAD_CHARS};

// An order with its statements, all of them read.
fn reviewed(statements: &[(String, String)]) -> Store {
    let mut store = Store::default();
    entity(&mut store, "ent:order", "Order", "What a customer buys.");
    for (id, text) in statements {
        state(&mut store, id, text, &["ent:order"]);
    }
    store.take_as_reviewed();
    store
}

fn entity(store: &mut Store, id: &str, name: &str, definition: &str) {
    let entity = Entity {
        name: name.into(),
        definition: Some(definition.into()),
        ..Default::default()
    };
    store.graph.entities.insert(id.into(), entity);
}

fn state(store: &mut Store, id: &str, text: &str, on: &[&str]) {
    let requirement = Requirement {
        statement: text.into(),
        entities: on.iter().map(|e| e.to_string()).collect(),
        ..Default::default()
    };
    store.graph.requirements.insert(id.into(), requirement);
}

// Statements that share no word with each other.
fn apart(count: usize) -> Vec<(String, String)> {
    let word =
        |at: usize, kind: &str| format!("{kind}{}", "xyzuvw".repeat(at % 3 + 1)) + &at.to_string();
    let text = |at: usize| format!("{} {} {}.", word(at, "q"), word(at, "k"), word(at, "j"));
    let all = (0..count).map(|at| (format!("req:far-{at:03}"), text(at)));
    all.collect()
}

fn list_of(store: &Store, entities: &[&str]) -> ReviewList {
    let entities: Vec<String> = entities.iter().map(|e| e.to_string()).collect();
    review_list(store, &entities)
}

fn marked(list: &ReviewList, unread: bool) -> Vec<&str> {
    let marked = list.statements.iter().filter(|s| s.unread == unread);
    marked.map(|s| s.id.as_str()).collect()
}

#[test]
fn an_unread_statement_brings_the_read_ones_closest_to_it() {
    let mut store = reviewed(&apart(90));
    for (at, days) in [("a", 14), ("b", 21)] {
        let text = format!("A hold on an order expires after {days} days.");
        state(&mut store, &format!("req:hold-{at}"), &text, &["ent:order"]);
    }
    store.take_as_reviewed();
    let text = "An order on hold expires after 30 days.";
    state(&mut store, "req:new", text, &["ent:order"]);
    let list = list_of(&store, &["ent:order"]);
    assert_eq!(marked(&list, true), ["req:new"]);
    assert_eq!(marked(&list, false).len(), REVIEW_CLOSEST);
    assert_eq!((list.all, list.later), (93, 0));
    // The three that belong together stand together.
    let at = |id: &str| list.statements.iter().position(|s| s.id == id).unwrap();
    let mut places = [at("req:hold-a"), at("req:hold-b"), at("req:new")];
    places.sort();
    assert_eq!(places[2] - places[0], 2);
}

#[test]
fn a_first_review_reads_every_statement() {
    let mut store = reviewed(&apart(90));
    store.take_as_reviewed();
    store.decisions.reviews.clear();
    let list = list_of(&store, &["ent:order"]);
    assert_eq!(marked(&list, true).len(), 90);
    assert!(marked(&list, false).is_empty());
}

// A definition that changed is compared with what the statements say about it.
#[test]
fn with_nothing_unread_the_definition_brings_its_closest_statements() {
    let mut statements = apart(60);
    let text = "A parcel leaves the warehouse in a crate.".to_string();
    statements.push(("req:parcel".into(), text));
    let mut store = reviewed(&statements);
    entity(
        &mut store,
        "ent:order",
        "Order",
        "The parcel that leaves the warehouse.",
    );
    let list = list_of(&store, &["ent:order"]);
    assert!(marked(&list, true).is_empty());
    let shown = marked(&list, false);
    assert_eq!(shown.len(), REVIEW_CLOSEST);
    assert!(shown.contains(&"req:parcel"));
}

#[test]
fn a_statement_on_two_entities_of_the_batch_is_in_the_list_once() {
    let mut store = reviewed(&apart(3));
    entity(&mut store, "ent:card", "Card", "What a customer pays with.");
    let both = ["ent:card", "ent:order"];
    state(&mut store, "req:pay", "A card pays for an order.", &both);
    store.take_as_reviewed();
    // The card's review has yet to read it. The order's has read it.
    let card = store.decisions.reviews.get_mut("ent:card").unwrap();
    card.read.clear();
    let list = list_of(&store, &["ent:order", "ent:card"]);
    assert_eq!(marked(&list, true), ["req:pay"]);
    assert_eq!(marked(&list, false).len(), 3);
    assert_eq!(list.all, 4);
    let shared = list.statements.iter().find(|s| s.id == "req:pay").unwrap();
    assert_eq!(shared.on, ["ent:order", "ent:card"]);
}

// A list has room for so much. The unread statements come first, and the rest of them waits.
#[test]
fn a_list_stays_within_its_room() {
    let filler = "and so on ".repeat(60);
    let long = |prefix: &str, count: usize| -> Vec<(String, String)> {
        let text = |at: usize| format!("{prefix} rule number {at} says {filler}.");
        let all = (0..count).map(|at| (format!("req:{prefix}-{at:03}"), text(at)));
        all.collect()
    };
    let mut store = reviewed(&long("old", 150));
    for (id, text) in long("new", 120) {
        state(&mut store, &id, &text, &["ent:order"]);
    }
    let list = list_of(&store, &["ent:order"]);
    let chars = |ids: &[&str]| -> usize {
        let line = |id: &&str| crate::context::chars(&listed_line(&store, id, &[])) + 3;
        ids.iter().map(line).sum()
    };
    let (unread, read) = (marked(&list, true), marked(&list, false));
    assert_eq!(list.later, 120 - unread.len());
    assert!(list.later > 0 && !read.is_empty());
    assert!(chars(&unread) <= REVIEW_UNREAD_CHARS);
    assert!(chars(&unread) + chars(&read) <= REVIEW_LIST_CHARS);
}
