// What the reviews of an entity have read, and what makes the entity due for the next one.
// Mirrors docs/compiler/goals/review-entity.md#created-when.
use super::*;
use std::sync::Arc;

const ENTITIES: [(&str, &str); 2] = [("ent:order", "Order"), ("ent:payment", "Payment")];
const STATEMENTS: [(&str, &str, &[&str]); 3] = [
    (
        "req:hold",
        "An order on hold expires after 30 days.",
        &["ent:order"],
    ),
    (
        "req:pay",
        "An order is paid by card.",
        &["ent:order", "ent:payment"],
    ),
    (
        "req:retry",
        "A payment is tried three times.",
        &["ent:payment"],
    ),
];
const ORDER: &str = "g:review-entity:ent:order";
const PAYMENT: &str = "g:review-entity:ent:payment";

fn requirement(statement: &str, entities: &[&str]) -> Requirement {
    Requirement {
        statement: statement.into(),
        entities: entities.iter().map(|e| e.to_string()).collect(),
        provenance: Some(derived(entities)),
        ..Default::default()
    }
}

// Two entities and their statements, all of them reviewed.
fn reviewed() -> Store {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    for (id, name) in ENTITIES {
        store.graph.entities.insert(id.into(), entity(name));
    }
    for (id, statement, entities) in STATEMENTS {
        let requirement = requirement(statement, entities);
        store.graph.requirements.insert(id.into(), requirement);
    }
    store.take_as_reviewed();
    store.save();
    store
}

fn add(id: &str, statement: &str, entities: &[&str]) -> Op {
    Op::CreateRequirement {
        id: id.into(),
        requirement: requirement(statement, entities),
    }
}

fn update(id: &str, statement: Option<&str>, entities: Option<&[&str]>) -> Op {
    Op::UpdateRequirement {
        id: id.into(),
        statement: statement.map(String::from),
        entities: entities.map(|ids| ids.iter().map(|e| e.to_string()).collect()),
        source: None,
        provenance: None,
        edges: None,
        transition: None,
        clear_transition: false,
    }
}

fn reword(id: &str, text: &str) -> Op {
    update(id, Some(text), None)
}

fn land(store: &mut Store, ops: Vec<Op>, commit: &Commit) {
    let report = store.apply(ops, commit);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
}

// A session that read a document.
fn extract(store: &mut Store, ops: Vec<Op>) {
    land(store, ops, &session());
}

// The commit of a session that opened judgment goals on the store as it is now. It clears
// the records that they stand on.
fn judgment(store: &Store, goals: &[&str]) -> Commit {
    let goals: Vec<String> = goals.iter().map(|g| g.to_string()).collect();
    let mut commit = Commit::session(goals.clone(), 1, None);
    let targets = goals
        .iter()
        .filter_map(|g| g.strip_prefix("g:review-entity:"));
    let records = targets.flat_map(|id| store.status.change_ids(&[CHANGE_ENTITY], id));
    commit.progress = Some(CommitProgress {
        clear_records: records.collect(),
        ..Default::default()
    });
    let done = goals.into_iter().map(|goal| Resolved {
        goal,
        justification: "The definition fits and nothing conflicts.".into(),
        evidence: serde_json::json!({"definition": "current"}),
    });
    commit.resolved = done.collect();
    commit
}

fn judge(store: &mut Store, ops: Vec<Op>, goals: &[&str]) {
    let commit = judgment(store, goals);
    land(store, ops, &commit);
}

// The entities due for a review.
fn due(store: &Store) -> Vec<String> {
    let records = store.status.changes.iter();
    let records = records.filter(|c| c.kind == CHANGE_ENTITY);
    let mut due: Vec<String> = records.map(|c| c.subject.clone()).collect();
    due.sort();
    due
}

// The project as another checkout finds it.
fn checkout(store: &Store) -> Store {
    for local in ["derived", "local"] {
        crate::vfs::remove_dir_all(store.out.join(local)).ok();
    }
    Store::load(&store.out)
}

// The entities due there, each with what makes it due.
fn due_elsewhere(store: &Store) -> Vec<(String, String)> {
    let store = checkout(store);
    let why = |id: String| {
        let mut records = store.status.changes.iter();
        let record = records.find(|c| c.kind == CHANGE_ENTITY && c.subject == id);
        (id, record.unwrap().via.clone())
    };
    due(&store).into_iter().map(why).collect()
}

fn because(due: &[(&str, &str)]) -> Vec<(String, String)> {
    let due = due.iter();
    due.map(|(id, via)| (id.to_string(), via.to_string()))
        .collect()
}

#[test]
fn a_new_statement_makes_its_entities_due_and_nobody_else() {
    let mut store = reviewed();
    let note = add("req:note", "An order carries a note.", &["ent:order"]);
    extract(&mut store, vec![note]);
    assert_eq!(due(&store), ["ent:order"]);
    assert_eq!(store.unread_statements("ent:order"), ["req:note"]);
    assert!(store.unread_statements("ent:payment").is_empty());
    // The committed files say the same.
    assert_eq!(due_elsewhere(&store), because(&[("ent:order", "entities")]));
    assert_eq!(
        checkout(&store).unread_statements("ent:order"),
        ["req:note"]
    );
}

#[test]
fn a_review_has_read_the_statements_as_they_stood() {
    let mut store = reviewed();
    let note = add("req:note", "An order carries a note.", &["ent:order"]);
    extract(&mut store, vec![note]);
    judge(&mut store, vec![], &[ORDER]);
    assert!(due(&store).is_empty());
    assert!(store.unread_statements("ent:order").is_empty());
    assert!(due_elsewhere(&store).is_empty());

    // A changed statement is unread on every entity it is on, and the others stay read.
    let changed = reword("req:pay", "An order is paid in advance.");
    extract(&mut store, vec![changed]);
    assert_eq!(due(&store), ["ent:order", "ent:payment"]);
    for entity in ["ent:order", "ent:payment"] {
        assert_eq!(store.unread_statements(entity), ["req:pay"]);
    }
    // A comma changes nothing.
    judge(&mut store, vec![], &[ORDER]);
    assert_eq!(due(&store), ["ent:payment"]);
    judge(&mut store, vec![], &[PAYMENT]);
    let comma = reword("req:pay", "An order, is paid in advance");
    extract(&mut store, vec![comma]);
    assert!(due(&store).is_empty());
}

// What another commit brought in while the batch was open was not on the list.
#[test]
fn a_statement_that_came_in_meanwhile_stays_unread() {
    let mut store = reviewed();
    let note = add("req:note", "An order carries a note.", &["ent:order"]);
    extract(&mut store, vec![note]);
    let mut review = judgment(&store, &[ORDER]);
    review.base = Some(Arc::new(store.clone()));
    let meanwhile = vec![
        add("req:gift", "An order can be a gift.", &["ent:order"]),
        reword("req:hold", "An order on hold never expires."),
    ];
    extract(&mut store, meanwhile);
    land(&mut store, vec![], &review);
    assert_eq!(
        store.unread_statements("ent:order"),
        ["req:gift", "req:hold"]
    );
    assert_eq!(due(&store), ["ent:order"]);
}

#[test]
fn a_statement_that_left_makes_its_entity_due() {
    let mut store = reviewed();
    let gone = Op::DeleteRequirement {
        id: "req:hold".into(),
        reason: "The document says it no more.".into(),
    };
    extract(&mut store, vec![gone]);
    assert_eq!(due(&store), ["ent:order"]);
    let why = because(&[("ent:order", "requirements")]);
    assert_eq!(due_elsewhere(&store), why);

    judge(&mut store, vec![], &[ORDER]);
    let moved = update("req:retry", None, Some(&["ent:order"]));
    extract(&mut store, vec![moved]);
    assert_eq!(due(&store), ["ent:order", "ent:payment"]);
    let why = [("ent:order", "entities"), ("ent:payment", "requirements")];
    assert_eq!(due_elsewhere(&store), because(&why));
}

// Another source, another parent, and a new child leave every statement as it was read.
#[test]
fn what_changes_no_statement_opens_no_review() {
    let mut store = reviewed();
    seed_doc(&mut store, "t.md", "# T\n\nCards pay for an order.\n");
    let source = Op::AddRequirementSource {
        id: "req:pay".into(),
        source: mention("t.md", "/t", "Cards pay for an order."),
    };
    extract(&mut store, vec![source]);
    let mut under = entity("Retry");
    under.parent = Some("ent:payment".into());
    let child = Op::CreateEntity {
        id: "ent:retry".into(),
        entity: under,
    };
    extract(&mut store, vec![child]);
    // Nobody has reviewed the new entity itself.
    assert_eq!(due(&store), ["ent:retry"]);
    extract(&mut store, vec![move_to("ent:order", "ent:payment")]);
    assert_eq!(due(&store), ["ent:retry"]);
}

// Who read one of two merged statements has read the survivor.
#[test]
fn a_merge_carries_what_was_read() {
    let mut store = reviewed();
    let twin = add(
        "req:zz",
        "Cards pay for an order.",
        &["ent:order", "ent:payment"],
    );
    extract(&mut store, vec![twin]);
    judge(&mut store, vec![], &[ORDER, PAYMENT]);
    let merge = Op::MergeRequirements {
        keep: "req:zz".into(),
        absorb: "req:pay".into(),
        reason: "Both say that a card pays for the order.".into(),
    };
    judge(&mut store, vec![merge], &[ORDER]);
    assert!(!store.graph.requirements.contains_key("req:pay"));
    assert!(store.unread_statements("ent:order").is_empty());
    assert!(store.unread_statements("ent:payment").is_empty());
    assert!(due(&store).is_empty());
    assert!(due_elsewhere(&store).is_empty());
}

// An entity that a judgment made out of another one is not read from the start, and its own
// facts come from a session that read the statements.
#[test]
fn a_grouping_takes_over_what_was_read_of_its_statements() {
    let mut store = reviewed();
    let group = vec![
        create("ent:hold", "Hold"),
        update("req:hold", None, Some(&["ent:hold"])),
    ];
    judge(&mut store, group, &["g:abstract-entity:ent:order"]);
    assert!(store.unread_statements("ent:hold").is_empty());
    assert!(due(&store).is_empty());
}

// A person confirms what an entity is. Nobody compared the new sentence with the others.
#[test]
fn a_statement_that_a_person_wrote_is_unread() {
    let mut store = reviewed();
    let wording = reword("req:hold", "An order on hold expires after 14 days.");
    land(&mut store, vec![wording], &Commit::store("decree"));
    assert_eq!(due(&store), ["ent:order"]);
    assert_eq!(store.unread_statements("ent:order"), ["req:hold"]);
}

// The record of an older version hashes the entity with all its statements. It counts for
// everything while that hash matches, and for nothing afterwards.
#[test]
fn a_record_of_an_older_version_counts_while_its_hash_matches() {
    let store = reviewed();
    let folder = crate::layout::decisions_dir(&store.out, "reviews");
    let older = |id: &str, facts: &str| {
        let file = crate::vfs::read_dir(&folder).unwrap().flatten();
        let mut file = file.map(|entry| entry.path()).filter(|path| {
            let text = crate::vfs::read_to_string(path).unwrap();
            text.contains(&format!("id: {id}\n"))
        });
        let text = format!("id: {id}\nfacts: {facts}\n");
        crate::vfs::write(file.next().unwrap(), text).unwrap();
    };
    let hash = crate::store::v5::entity_fact_hash(&store, "ent:order");
    older("ent:order", &hash);
    older("ent:payment", "0123456789abcdef");
    let loaded = checkout(&store);
    assert!(loaded.unread_statements("ent:order").is_empty());
    assert_eq!(
        loaded.unread_statements("ent:payment"),
        ["req:pay", "req:retry"]
    );
    let why = because(&[("ent:payment", "decision")]);
    assert_eq!(due_elsewhere(&loaded), why);
}

// A review shows what its list has room for. The goal stays due for the rest.
#[test]
fn a_long_list_is_read_in_parts() {
    let mut store = reviewed();
    let filler = "and so on ".repeat(60);
    let count = crate::limits::REVIEW_UNREAD_CHARS / filler.len() + 20;
    let long = (0..count).map(|at| {
        let statement = format!("Order rule number {at} says {filler}.");
        add(&format!("req:long-{at:03}"), &statement, &["ent:order"])
    });
    extract(&mut store, long.collect());
    assert_eq!(store.unread_statements("ent:order").len(), count);
    judge(&mut store, vec![], &[ORDER]);
    let left = store.unread_statements("ent:order").len();
    assert!((1..count / 2).contains(&left), "{left} of {count}");
    assert_eq!(due(&store), ["ent:order"]);
    assert_eq!(due_elsewhere(&store), because(&[("ent:order", "entities")]));
    judge(&mut store, vec![], &[ORDER]);
    assert!(store.unread_statements("ent:order").is_empty());
    assert!(due(&store).is_empty());
}

// The record of a written statement names the commit that later goals have as their cause. It
// stands until every review that owes a reading had it, and until somebody judged the findings
// that tie it. Mirrors docs/compiler/graph.md#change-records.
#[test]
fn the_record_of_a_statement_stands_until_its_readers_are_done() {
    let mut store = reviewed();
    let fee = add(
        "req:fee",
        "A card costs a fee.",
        &["ent:order", "ent:payment"],
    );
    extract(&mut store, vec![fee]);
    let stands = |store: &Store| store.status.has_change(CHANGE_REQ_CREATED, "req:fee");
    assert!(stands(&store));
    judge(&mut store, vec![], &[ORDER]);
    assert!(stands(&store));
    // A finding that came in while the review was open. Its session judged nothing about it.
    let tied = diag("contradiction", vec!["req:fee", "req:pay"]);
    let findings = &mut store.graph.diagnostics;
    findings.insert("diag:contradiction-1".into(), tied);
    judge(&mut store, vec![], &[PAYMENT]);
    assert!(stands(&store));
    let mut verdict = judgment(&store, &["g:rejudge-pair:req:fee~req:pay"]);
    verdict.resolved[0].evidence = serde_json::json!({"verdict": "contradiction"});
    land(&mut store, vec![], &verdict);
    assert!(!stands(&store));
}

// A statement that makes one entity a part of another says where the part belongs. A review
// sets the parent, also when a judgment typed the edge.
#[test]
fn a_new_composition_makes_both_ends_due() {
    let mut store = reviewed();
    let whole = Op::UpdateRequirement {
        id: "req:pay".into(),
        statement: None,
        entities: None,
        source: None,
        provenance: None,
        edges: Some(vec![ReqEdge {
            a: "ent:order".into(),
            b: "ent:payment".into(),
            rel_type: Some("composition".into()),
            cardinality: None,
        }]),
        transition: None,
        clear_transition: false,
    };
    judge(&mut store, vec![whole], &["g:declare-edges:req:pay"]);
    assert_eq!(due(&store), ["ent:order", "ent:payment"]);
    assert!(store.unread_statements("ent:payment").is_empty());
}
