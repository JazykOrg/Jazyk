use super::*;

// One broad statement of a gateway and twelve others. An older version left a finding
// between the broad one and each of the others, and nobody has judged them. The reviews of
// the gateway are done.
pub(crate) const HUB_WORDS: [&str; 12] = [
    "drops expired tokens",
    "logs refusals daily",
    "alerts operators hourly",
    "counts failures weekly",
    "throttles clients gently",
    "audits sessions yearly",
    "blocks replays silently",
    "signs receipts digitally",
    "rotates keys monthly",
    "caches verdicts briefly",
    "purges entries nightly",
    "rejects reports and metrics",
];

pub(crate) fn fanned_store() -> Store {
    let mut s = Store::default();
    s.graph.entities.insert(
        "ent:gw".into(),
        Entity {
            name: "Gateway".into(),
            ..Default::default()
        },
    );
    let req = |statement: &str| Requirement {
        statement: statement.into(),
        entities: vec!["ent:gw".into()],
        ..Default::default()
    };
    s.graph.requirements.insert(
        "req:hub".into(),
        req("The gateway rejects expired tokens, logs each refusal, alerts operators, counts failures, throttles clients, audits sessions, blocks replays, signs receipts, rotates keys, caches verdicts, purges stale entries, and reports metrics."),
    );
    for (i, w) in HUB_WORDS.iter().enumerate() {
        let partner = format!("req:p{:02}", i + 1);
        let statement = format!("The gateway {}.", w);
        s.graph
            .requirements
            .insert(partner.clone(), req(&statement));
        let id = format!("diag:contradiction-{:02}", i + 1);
        s.graph
            .diagnostics
            .insert(id, found(&["req:hub", &partner]));
    }
    s.take_as_reviewed();
    s.status.generation = 5;
    s
}

fn found(subjects: &[&str]) -> Diagnostic {
    serde_json::from_value(json!({
        "rule": "contradiction", "severity": "error", "lifecycle": "open",
        "subjects": subjects, "message": "They cannot all hold."}))
    .unwrap()
}

fn pair_id(p: &str) -> String {
    goal_id("rejudge-pair", &pair_target("req:hub", p))
}

fn derived(s: &Store) -> Vec<Goal> {
    RejudgePair.derive_goals(s, &gen_settings())
}

fn goal_on(s: &Store, partner: &str) -> Goal {
    let mut goals = derived(s).into_iter();
    goals.find(|g| g.id == pair_id(partner)).unwrap()
}

fn record(s: &mut Store, generation: u64, kind: &str, subject: &str) {
    let mut batch = store::RecordBatch::new(generation);
    batch.push(0, kind, subject, "quote", Value::Null);
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
}

// Every pair that an open finding ties is a goal until somebody judged it.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
#[test]
fn a_finding_that_nobody_judged_asks_for_its_pair() {
    let mut s = fanned_store();
    let goals = derived(&s);
    assert_eq!(goals.len(), HUB_WORDS.len());
    let goal = goal_on(&s, "req:p01");
    assert!(goal.mandatory);
    assert_eq!(
        goal.change,
        json!({"findings": ["diag:contradiction-01"], "changed": [],
            "shared": {"entity": "ent:gw"}})
    );
    // Nobody knows which commit left the finding.
    assert_eq!(goal.cause, None);
    s.out = std::env::temp_dir().join(format!("jazyk-tied-{}", crate::sys::process_id()));
    crate::vfs::remove_dir_all(&s.out).ok();
    let mut commit = store::Commit::session(vec![pair_id("req:p01")], 1, None);
    commit.resolved.push(Resolved {
        goal: pair_id("req:p01"),
        justification: "Rejecting a token is not dropping it.".into(),
        evidence: json!({"verdict": "contradiction"}),
    });
    s.apply(vec![], &commit);
    let goals = derived(&s);
    assert_eq!(goals.len(), HUB_WORDS.len() - 1);
    assert!(goals.iter().all(|g| g.id != pair_id("req:p01")));
    crate::vfs::remove_dir_all(&s.out).ok();
}

// The review of an entity judges the findings on it, so a pair beside it would ask twice.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
#[test]
fn a_pair_waits_for_no_review_of_its_entity() {
    let mut s = fanned_store();
    record(&mut s, 6, store::CHANGE_REQ_REVISED, "req:p01");
    record(&mut s, 6, store::CHANGE_ENTITY, "ent:gw");
    assert!(derived(&s).is_empty());
    s.status.changes.retain(|c| c.kind != store::CHANGE_ENTITY);
    // The goal names the side that changed, and its commit as the cause.
    let goal = goal_on(&s, "req:p01");
    assert_eq!(goal.change["changed"], json!(["req:p01"]));
    assert_eq!(goal.cause.as_ref().map(|c| c.generation), Some(6));
    let why = "tied by diag:contradiction-01; req:p01 changed in g6; shares ent:gw";
    assert_eq!(goal.hints[0], why);
    assert_eq!(goal_on(&s, "req:p02").change["changed"], json!([]));
}

// A statement whose counterpart was deleted keeps the finding until somebody settles it.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
#[test]
fn the_survivor_of_a_finding_is_judged_alone() {
    let mut s = fanned_store();
    s.graph.requirements.remove("req:p01");
    s.graph.redirects.insert("req:p01".into(), String::new());
    let mut batch = store::RecordBatch::new(6);
    let detail = json!({"deleted": ["req:p01"], "diagnostic": "diag:contradiction-01"});
    batch.push(0, store::CHANGE_NODE_DELETED, "req:hub", "subjects", detail);
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
    let goal = goal_on(&s, "req:p01");
    assert!(goal.mandatory);
    assert_eq!(goal.change["survivor"], "req:hub");
    assert_eq!(goal.change["deleted"], json!(["req:p01"]));
    assert!(goal.hints.contains(&"load req:hub".to_string()));
    // A settled finding asks nothing.
    let finding = s.graph.diagnostics.get_mut("diag:contradiction-01");
    finding.unwrap().lifecycle = "resolved".into();
    assert!(derived(&s).iter().all(|g| g.id != pair_id("req:p01")));
}

// A pair names the open question about the text one of its sides is quoted from, and only
// that one. Mirrors docs/compiler/goals/rejudge-pair.md#hints.
#[test]
fn a_pair_names_the_open_question_about_its_text() {
    let mut s = fanned_store();
    let quoted = s.graph.requirements.get_mut("req:p12").unwrap();
    quoted.sources = vec![SourceRef {
        doc: "gateway.md".into(),
        section: "/gateway/reports".into(),
        quote: "rejects reports and metrics".into(),
    }];
    let question = |subject: &str| -> Diagnostic {
        serde_json::from_value(json!({
            "rule": "question", "severity": "info", "lifecycle": "open",
            "subjects": [subject], "message": format!("What about {subject}?")}))
        .unwrap()
    };
    for (id, subject) in [
        ("diag:question-1", "gateway.md#/gateway/reports"),
        ("diag:question-2", "gateway.md#/gateway/keys"),
    ] {
        s.graph.diagnostics.insert(id.into(), question(subject));
    }
    let asked = |partner: &str| -> Vec<String> {
        let goal = goal_on(&s, partner);
        let named = goal.hints.iter().filter(|h| h.contains("question"));
        named.cloned().collect()
    };
    let hints = asked("req:p12");
    assert_eq!(hints.len(), 1, "{hints:?}");
    assert!(hints[0].contains("diag:question-1 about gateway.md#/gateway/reports"));
    assert!(hints[0].contains("What about gateway.md#/gateway/reports?"));
    assert!(asked("req:p01").is_empty());
}

// A finding on the pair carries the verdict. One that names a third statement too leaves the
// pair a consistent verdict. Mirrors docs/compiler/goals/rejudge-pair.md#hints.
#[test]
fn a_pair_says_what_a_finding_on_it_means_for_the_verdict() {
    let mut s = fanned_store();
    let said = |s: &Store| -> String {
        let goal = goal_on(s, "req:p12");
        let mut said = goal
            .hints
            .iter()
            .filter(|h| h.starts_with("skill judgment"));
        said.next().unwrap().clone()
    };
    let findings = &mut s.graph.diagnostics;
    findings.clear();
    findings.insert(
        "diag:contradiction-1".into(),
        found(&["req:hub", "req:p12", "req:p01"]),
    );
    let hint = said(&s);
    let named = "diag:contradiction-1 stands on the pair and names another statement";
    assert!(hint.contains(named), "{hint}");
    assert!(hint.contains("consistent is right"), "{hint}");
    let findings = &mut s.graph.diagnostics;
    findings.insert(
        "diag:contradiction-2".into(),
        found(&["req:hub", "req:p12", "ent:gateway"]),
    );
    let hint = said(&s);
    assert!(
        hint.contains("consistent is wrong while it stands"),
        "{hint}"
    );
}

// A pair that an older build parked leaves the board once no finding ties it any more.
// Mirrors docs/compiler/reconciler.md#parked-and-failed.
#[test]
fn a_parked_pair_leaves_with_its_finding() {
    let mut s = fanned_store();
    let parked = |partner: &str| -> Goal {
        Goal {
            id: pair_id(partner),
            kind: "rejudge-pair".into(),
            class: "compile".into(),
            mandatory: true,
            target: pair_target("req:hub", partner),
            state: GoalState::Parked,
            ..Default::default()
        }
    };
    s.status.parked = vec![parked("req:p11").into(), parked("req:gone").into()];
    let apart = Requirement {
        statement: "Nobody reads this.".into(),
        entities: vec!["ent:gw".into()],
        ..Default::default()
    };
    s.graph.requirements.insert("req:gone".into(), apart);
    let project = crate::board::tests::project_for(&s);
    let b = crate::board::Board::derive(&s, &project, &crate::board::tests::control_auto());
    let held = b.goal(&pair_id("req:p11")).map(|g| g.state.clone());
    assert!(matches!(held, Some(GoalState::Parked)), "{held:?}");
    assert!(b.goal(&pair_id("req:gone")).is_none());
}
