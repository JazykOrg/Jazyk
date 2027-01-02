// Who judged the pairs of statements that open findings tie.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
use super::*;
use crate::store::v5::statement_hash;
use std::sync::Arc;

const TEN: &str = "A cart holds ten items.";
const TWENTY: &str = "A cart holds twenty items.";
const GUEST: &str = "A guest keeps a cart for one day.";

// A cart whose statements every review has read.
fn reviewed() -> Store {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    store
        .graph
        .entities
        .insert("ent:cart".into(), entity("Cart"));
    for (id, statement) in [("req:a", TEN), ("req:b", TWENTY), ("req:c", GUEST)] {
        let requirement = Requirement {
            statement: statement.into(),
            entities: vec!["ent:cart".into()],
            ..Default::default()
        };
        store.graph.requirements.insert(id.into(), requirement);
    }
    store.take_as_reviewed();
    store.save();
    store
}

fn report(subjects: &[&str]) -> Op {
    Op::ReportDiagnostic {
        id: String::new(),
        diagnostic: diag("contradiction", subjects.to_vec()),
    }
}

fn reword(id: &str, statement: &str) -> Op {
    Op::UpdateRequirement {
        id: id.into(),
        statement: Some(statement.into()),
        entities: None,
        source: None,
        provenance: None,
        edges: None,
        transition: None,
        clear_transition: false,
    }
}

// The commit of a session that resolved one goal.
fn resolved(goal: &str, evidence: serde_json::Value) -> Commit {
    let mut commit = Commit::session(vec![goal.into()], 1, None);
    commit.resolved.push(Resolved {
        goal: goal.into(),
        justification: "Judged by the quotes of both.".into(),
        evidence,
    });
    commit
}

fn unjudged(store: &Store) -> Vec<String> {
    let pairs = store.unjudged_pairs().into_keys();
    pairs.map(|(a, b)| format!("{a}~{b}")).collect()
}

fn verdict(store: &Store, pair: &str) -> Option<String> {
    let decision = store.decisions.pairs.get(pair);
    decision.map(|decision| decision.verdict.clone())
}

#[test]
fn a_finding_ties_its_first_statement_to_each_other_one() {
    let mut store = reviewed();
    let findings = &mut store.graph.diagnostics;
    let all = vec!["req:c", "ent:cart", "req:b", "req:a"];
    findings.insert("diag:contradiction-1".into(), diag("contradiction", all));
    // One that names a single statement ties nothing, and another rule neither.
    let alone = diag("duplicate-requirement", vec!["req:b"]);
    findings.insert("diag:duplicate-requirement-1".into(), alone);
    let unclear = diag("ambiguity", vec!["req:b", "req:c"]);
    findings.insert("diag:ambiguity-1".into(), unclear);
    assert_eq!(unjudged(&store), ["req:a~req:b", "req:a~req:c"]);
    let closed = store.graph.diagnostics.get_mut("diag:contradiction-1");
    closed.unwrap().lifecycle = "resolved".into();
    assert!(unjudged(&store).is_empty());
}

// Whoever files a finding has read both statements.
#[test]
fn filing_a_finding_judges_its_pair() {
    let mut store = reviewed();
    store.apply(vec![report(&["req:a", "req:b"])], &session());
    assert_eq!(verdict(&store, "req:a~req:b").as_deref(), Some("diagnosed"));
    assert!(unjudged(&store).is_empty());
    let loaded = Store::load(&store.out);
    assert_eq!(
        loaded.decisions.pairs["req:a~req:b"].statements,
        BTreeMap::from([
            ("req:a".to_string(), statement_hash(TEN)),
            ("req:b".to_string(), statement_hash(TWENTY)),
        ])
    );
    assert!(unjudged(&loaded).is_empty());
}

#[test]
fn a_verdict_judges_the_pair_of_an_older_finding() {
    for (word, decision) in [("consistent", "consistent"), ("contradiction", "diagnosed")] {
        let mut store = reviewed();
        let tied = diag("contradiction", vec!["req:a", "req:b"]);
        store
            .graph
            .diagnostics
            .insert("diag:contradiction-1".into(), tied);
        assert_eq!(unjudged(&store), ["req:a~req:b"]);
        let evidence = serde_json::json!({ "verdict": word });
        store.apply(vec![], &resolved("g:rejudge-pair:req:a~req:b", evidence));
        assert!(unjudged(&store).is_empty(), "{word}");
        assert_eq!(verdict(&store, "req:a~req:b").as_deref(), Some(decision));
    }
}

// A changed side is judged again by the review of its entity, which lists the finding.
#[test]
fn a_review_that_lets_a_finding_stand_judges_its_pair() {
    let mut store = reviewed();
    store.apply(vec![report(&["req:a", "req:b"])], &session());
    let finding = store.graph.diagnostics.keys().next().unwrap().clone();
    store.apply(
        vec![reword("req:a", "A cart holds five items.")],
        &session(),
    );
    assert_eq!(verdict(&store, "req:a~req:b"), None);
    assert_eq!(unjudged(&store), ["req:a~req:b"]);
    assert!(store.status.has_change(CHANGE_ENTITY, "ent:cart"));

    let stands = serde_json::json!({"definition": "current",
        "diagnostics": [{"id": finding, "verdict": "stands"}]});
    store.apply(vec![], &resolved("g:review-entity:ent:cart", stands));
    assert_eq!(verdict(&store, "req:a~req:b").as_deref(), Some("diagnosed"));
    assert!(unjudged(&store).is_empty());
}

// Punctuation and case change nothing that was judged.
#[test]
fn a_decision_outlives_a_comma() {
    let mut store = reviewed();
    store.apply(vec![report(&["req:a", "req:b"])], &session());
    store.apply(vec![reword("req:a", "A cart, holds ten items")], &session());
    assert!(unjudged(&store).is_empty());
}

// Older versions kept a decision for every pair they compared. Only the ones that
// something would ask again stay. Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
#[test]
fn a_decision_that_nothing_asks_for_leaves_the_graph() {
    let mut store = reviewed();
    let decision = |a: (&str, &str), b: (&str, &str), verdict: &str| PairDecision {
        verdict: verdict.into(),
        statements: BTreeMap::from([a, b].map(|(id, text)| (id.into(), statement_hash(text)))),
    };
    let (a, b, c) = (("req:a", TEN), ("req:b", TWENTY), ("req:c", GUEST));
    let pairs = &mut store.decisions.pairs;
    pairs.insert("req:a~req:b".into(), decision(a, b, "consistent"));
    pairs.insert("req:a~req:c".into(), decision(a, c, "distinct"));
    pairs.insert("req:b~req:c".into(), decision(b, c, "diagnosed"));
    store.save();
    let tied = diag("contradiction", vec!["req:b", "req:c"]);
    let mut store = Store::load(&store.out);
    store
        .graph
        .diagnostics
        .insert("diag:contradiction-1".into(), tied);
    store.apply(vec![], &session());
    let store = Store::load(&store.out);
    let kept: Vec<&String> = store.decisions.pairs.keys().collect();
    assert_eq!(kept, ["req:a~req:c", "req:b~req:c"]);
}

// A decision names its exact pair: it ends with a changed, a deleted, and a merged side.
#[test]
fn a_decision_needs_both_statements_as_they_were_judged() {
    let judged = || {
        let mut store = reviewed();
        store.apply(vec![report(&["req:a", "req:b"])], &session());
        assert!(store.is_judged("req:a", "req:b") && store.is_judged("req:b", "req:a"));
        store
    };
    let mut store = judged();
    store.graph.requirements.get_mut("req:b").unwrap().statement = GUEST.into();
    assert!(!store.is_judged("req:a", "req:b"));
    store.project_decisions();
    assert!(store.decisions.pairs.is_empty());

    let mut store = judged();
    store.graph.requirements.remove("req:b");
    let redirects = &mut store.graph.redirects;
    redirects.insert("req:b".into(), "req:c".into());
    assert!(!store.is_judged("req:a", "req:b"));
    store.project_decisions();
    assert!(store.decisions.pairs.is_empty());
}

// The survivor of a merge keeps its own judgments. What was judged about the absorbed
// statement is open for the survivor. Mirrors docs/compiler/graph.md#what-needs-building.
#[test]
fn a_merge_leaves_the_judgments_of_the_survivor_alone() {
    let mut store = reviewed();
    let twin = Requirement {
        statement: "Ten items fit into a cart.".into(),
        entities: vec!["ent:cart".into()],
        ..Default::default()
    };
    store.graph.requirements.insert("req:z".into(), twin);
    store.take_as_reviewed();
    store.apply(
        vec![report(&["req:a", "req:b"]), report(&["req:c", "req:z"])],
        &session(),
    );
    assert!(unjudged(&store).is_empty());
    let merge = Op::MergeRequirements {
        keep: "req:a".into(),
        absorb: "req:z".into(),
        reason: "Both say that ten items fit.".into(),
    };
    let report = store.apply(vec![merge], &session());
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    let store = Store::load(&store.out);
    assert_eq!(store.resolve_id("req:z"), "req:a");
    let kept: Vec<&String> = store.decisions.pairs.keys().collect();
    assert_eq!(kept, ["req:a~req:b"]);
    assert_eq!(unjudged(&store), ["req:a~req:c"]);
}

// A merge ends the finding that has nothing else left to say.
// Mirrors docs/compiler/model/diagnostic.md#lifecycle-and-triage.
#[test]
fn a_merge_ends_the_finding_that_tied_its_statements() {
    let mut store = reviewed();
    let example = Criterion {
        requirement: "req:a".into(),
        statement: "An eleventh item is refused.".into(),
        ..Default::default()
    };
    store.graph.criteria.insert("crit:a-1".into(), example);
    for (id, rule, subjects) in [
        ("diag:1", "duplicate-requirement", vec!["req:a", "req:b"]),
        (
            "diag:2",
            "contradiction",
            vec!["ent:cart", "req:a", "req:b"],
        ),
        ("diag:3", "contradiction", vec!["req:a", "req:b", "req:c"]),
        (
            "diag:4",
            "contradiction",
            vec!["crit:a-1", "req:a", "req:b"],
        ),
        ("diag:5", "ambiguity", vec!["req:a", "req:b"]),
    ] {
        let finding = diag(rule, subjects);
        store.graph.diagnostics.insert(id.into(), finding);
    }
    let mut absorb = |id: &str| -> Vec<String> {
        let merge = Op::MergeRequirements {
            keep: "req:a".into(),
            absorb: id.into(),
            reason: "They say the same.".into(),
        };
        store.apply(vec![merge], &session());
        let entry = journal_entry(&store, store.status.generation);
        let ops = entry.mutations.iter().skip(1).map(|op| op["id"].as_str());
        ops.map(|id| id.unwrap().to_string()).collect()
    };
    assert_eq!(absorb("req:b"), ["diag:1", "diag:2"]);
    assert_eq!(absorb("req:c"), ["diag:3"]);
    let findings = Store::load(&store.out).graph.diagnostics;
    let open = findings.iter().filter(|(_, d)| d.lifecycle == "open");
    let open: Vec<&str> = open.map(|(id, _)| id.as_str()).collect();
    assert_eq!(open, ["diag:4", "diag:5"]);
}

// A session judged what it read. A statement that another commit changed since is open.
#[test]
fn a_verdict_on_a_statement_that_changed_meanwhile_is_not_written() {
    let mut store = reviewed();
    let tied = diag("contradiction", vec!["req:a", "req:b"]);
    store
        .graph
        .diagnostics
        .insert("diag:contradiction-1".into(), tied);
    store.save();
    let evidence = serde_json::json!({"verdict": "contradiction"});
    let mut commit = resolved("g:rejudge-pair:req:a~req:b", evidence);
    commit.base = Some(Arc::new(store.clone()));
    store.apply(
        vec![reword("req:b", "A cart holds five items.")],
        &session(),
    );
    store.apply(vec![], &commit);
    assert!(store.decisions.pairs.is_empty());
    assert_eq!(unjudged(&store), ["req:a~req:b"]);
}

// Two statements count as compared when the reviews of one entity read both as they are.
#[test]
fn the_reviews_of_an_entity_compared_what_they_read() {
    let mut store = reviewed();
    assert!(store.were_compared("req:a", "req:b"));
    let review = store.decisions.reviews.get_mut("ent:cart").unwrap();
    review.read.remove("req:b");
    assert!(!store.were_compared("req:a", "req:b"));
    assert!(store.were_compared("req:a", "req:c"));
}
