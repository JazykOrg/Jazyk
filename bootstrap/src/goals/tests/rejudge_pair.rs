use super::*;

// ---- the pair degree cap ----

// One broad statement picked by twelve created requirements. Every partner shares the
// Gateway entity and two content tokens with the hub, and none with the other partners, so
// the hub is each partner's sole neighbor: twelve pairs on one requirement. Eleven partners
// add one word of their own, so they score the same. The hub says all of `req:p12`.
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
        let id = format!("req:p{:02}", i + 1);
        let statement = format!("The gateway {}.", w);
        s.graph.requirements.insert(id.clone(), req(&statement));
        let mut batch = store::RecordBatch::new(5);
        batch.push(0, store::CHANGE_REQ_CREATED, &id, "section", Value::Null);
        for r in batch.records() {
            s.status.record_change(r.clone());
        }
    }
    s.status.generation = 5;
    s
}

fn pair_id(p: &str) -> String {
    goal_id("rejudge-pair", &pair_target("req:hub", p))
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
        let plan = pair_plan(&s);
        let goal = plan.open.iter().find(|g| g.id == pair_id(partner)).unwrap();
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
    let found = |subjects: &[&str]| -> Diagnostic {
        serde_json::from_value(json!({
            "rule": "contradiction", "severity": "error", "lifecycle": "open",
            "subjects": subjects, "message": "They cannot all hold."}))
        .unwrap()
    };
    let said = |s: &Store| -> String {
        let plan = pair_plan(s);
        let goal = (plan.open.iter())
            .find(|g| g.id == pair_id("req:p12"))
            .unwrap();
        let mut said = goal
            .hints
            .iter()
            .filter(|h| h.starts_with("skill judgment"));
        said.next().unwrap().clone()
    };
    let findings = &mut s.graph.diagnostics;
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

// (a) Twelve partners open eight and wait four: the best score first, then by
// target; the hub's open degree is the cap; the hints carry the score and the
// waiting count per side. Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn a_requirement_picked_by_twelve_opens_eight_and_waits_four() {
    let s = fanned_store();
    let plan = pair_plan(&s);
    let open: Vec<&str> = plan.open.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(open.len(), limits::PAIRS_PER_REQUIREMENT_CAP, "{:?}", open);
    assert_eq!(
        plan.waiting.len(),
        4,
        "{:?}",
        plan.waiting.keys().collect::<Vec<_>>()
    );
    // The closest pair opens ahead of the others whatever its id says.
    assert!(open.contains(&pair_id("req:p12").as_str()), "{:?}", open);
    for p in ["req:p01", "req:p07"] {
        assert!(open.contains(&pair_id(p).as_str()), "{:?}", open);
    }
    for p in ["req:p08", "req:p09", "req:p10", "req:p11"] {
        let w = plan
            .waiting
            .get(&pair_id(p))
            .unwrap_or_else(|| panic!("{} waits", p));
        assert_eq!(w.score, 64);
        assert_eq!(w.full, vec!["req:hub".to_string()]);
        assert_eq!(w.cause.generation, 5);
    }
    let degree = plan
        .open
        .iter()
        .filter(|g| pair_members(&g.target).is_some_and(|(a, b)| a == "req:hub" || b == "req:hub"))
        .count();
    assert_eq!(degree, limits::PAIRS_PER_REQUIREMENT_CAP);
    let g = plan
        .open
        .iter()
        .find(|g| g.id == pair_id("req:p01"))
        .unwrap();
    assert!(
        g.hints
            .iter()
            .any(|h| h == "score 64; req:hub: 4 pair(s) waiting, req:p01: none waiting"),
        "{:?}",
        g.hints
    );
    let g12 = plan
        .open
        .iter()
        .find(|g| g.id == pair_id("req:p12"))
        .unwrap();
    assert!(
        g12.hints.iter().any(|h| h.starts_with("score 100;")),
        "{:?}",
        g12.hints
    );
    // The board lists the waiting pairs and explains one; none of them is a goal.
    let b = crate::board::Board::derive(
        &s,
        &crate::board::tests::project_for(&s),
        &crate::board::tests::control_auto(),
    );
    assert_eq!(b.waiting.len(), 4);
    assert!(b.goal(&pair_id("req:p08")).is_none());
    assert!(b.waiting_pair("req:hub~req:p08").is_some());
    let text = b
        .explain(&s, &pair_id("req:p08"))
        .expect("explains a waiting pair");
    assert!(text.contains("waiting under the cap"), "{}", text);
    assert!(text.contains("req:hub hold(s) 8 open pairs"), "{}", text);
    assert!(b.summary_line().contains("4 pair(s) waiting under the cap"));
}

// A close pair is mandatory and a looser one optional, unless a finding ties it. The looser
// one neither counts for the verdict nor holds a restructuring, and its batch comes last.
// Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn a_looser_pair_is_optional_and_holds_nothing() {
    let mut s = Store::default();
    for (id, name) in [("ent:till", "Till"), ("ent:drawer", "Drawer")] {
        let named = Entity {
            name: name.into(),
            ..Default::default()
        };
        s.graph.entities.insert(id.into(), named);
    }
    let both = ["ent:till", "ent:drawer"];
    for (id, statement) in [
        ("req:a", "Refunds close within seven days."),
        ("req:b", "Refunds close within nine days."),
        ("req:c", "Cashiers count coins nightly."),
        ("req:d", "Coins roll nightly into paper sleeves."),
    ] {
        let named = match id {
            "req:a" | "req:b" => &both[..1],
            _ => &both[1..],
        };
        s.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: statement.into(),
                entities: named.iter().map(|e| e.to_string()).collect(),
                ..Default::default()
            },
        );
        let mut batch = store::RecordBatch::new(5);
        batch.push(0, store::CHANGE_REQ_CREATED, id, "section", Value::Null);
        for r in batch.records() {
            s.status.record_change(r.clone());
        }
    }
    s.status.generation = 5;
    let (close, loose) = ("g:rejudge-pair:req:a~req:b", "g:rejudge-pair:req:c~req:d");
    let board = |s: &Store| {
        let project = crate::board::tests::project_for(s);
        crate::board::Board::derive(s, &project, &crate::board::tests::control_auto())
    };
    let b = board(&s);
    let mandatory = |b: &crate::board::Board, id: &str| b.goal(id).map(|g| g.mandatory);
    assert_eq!(mandatory(&b, close), Some(true));
    assert_eq!(mandatory(&b, loose), Some(false));
    let pairs = b.batches.iter().filter(|b| b.goals[0].contains("pair"));
    let pairs: Vec<_> = pairs.map(|b| b.goals.join(" ")).collect();
    assert_eq!(pairs, [close, loose]);
    // A finding on the looser pair makes its judgment due.
    let found = json!({"rule": "contradiction", "severity": "error", "lifecycle": "open",
        "subjects": ["req:c", "req:d"], "message": "Both cannot hold."});
    let found: Diagnostic = serde_json::from_value(found).unwrap();
    s.graph.diagnostics.insert("diag:c-1".into(), found);
    assert_eq!(mandatory(&board(&s), loose), Some(true));
}

// A pair that an older build parked leaves the board once it is no candidate any more.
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

// (c) A pinned pair opens even when its side is saturated: an open contradiction
// ties the hub to req:p11, which would otherwise wait, and the slot it takes
// sends req:p07 to waiting instead. Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn a_pinned_pair_opens_on_a_saturated_side() {
    let mut s = fanned_store();
    s.graph.diagnostics.insert(
        "diag:contradiction-1".into(),
        Diagnostic {
            goal: None,
            rule: "contradiction".into(),
            severity: "error".into(),
            subjects: vec!["req:hub".into(), "req:p11".into()],
            message: "cannot both hold".into(),
            reasoning: None,
            lifecycle: "open".into(),
            triage: None,
            prompt: None,
            answer: None,
            created: None,
            updated: None,
        },
    );
    let plan = pair_plan(&s);
    let open: Vec<&str> = plan.open.iter().map(|g| g.id.as_str()).collect();
    assert!(open.contains(&pair_id("req:p11").as_str()), "{:?}", open);
    assert!(open.contains(&pair_id("req:p12").as_str()), "{:?}", open);
    assert_eq!(open.len(), limits::PAIRS_PER_REQUIREMENT_CAP, "{:?}", open);
    assert!(plan.waiting.contains_key(&pair_id("req:p07")));
    assert!(!plan.waiting.contains_key(&pair_id("req:p11")));
    // A failed pair is pinned too and holds no slot: failing req:p08's pair
    // keeps it on the board without costing req:p07 its slot back.
    s.status.failed.push(FailedGoal {
        goal: plan
            .open
            .iter()
            .find(|g| g.id == pair_id("req:p01"))
            .cloned()
            .map(|mut g| {
                g.id = pair_id("req:p08");
                g.target = pair_target("req:hub", "req:p08");
                g
            })
            .unwrap(),
        reason: "undecidable".into(),
    });
    let plan = pair_plan(&s);
    let open: Vec<&str> = plan.open.iter().map(|g| g.id.as_str()).collect();
    assert!(open.contains(&pair_id("req:p08").as_str()), "{:?}", open);
    assert_eq!(
        open.len(),
        limits::PAIRS_PER_REQUIREMENT_CAP + 1,
        "{:?}",
        open
    );
    assert!(
        plan.waiting.contains_key(&pair_id("req:p07")),
        "{:?}",
        plan.waiting.keys()
    );
}

// (e) A judged partner derives no pair from the record that lists it; a new
// record on the same requirement starts with an empty `judged`, so the pair
// derives again with the new cause. Mirrors docs/compiler/graph.md#change-records.
#[test]
fn a_re_revised_requirement_starts_with_an_empty_judged_list() {
    let mut s = fanned_store();
    for c in s
        .status
        .changes
        .iter_mut()
        .filter(|c| c.subject == "req:p01")
    {
        c.add_judged("req:hub");
        c.add_judged("req:hub");
        assert_eq!(c.judged(), vec!["req:hub".to_string()]);
    }
    let plan = pair_plan(&s);
    assert!(plan.open.iter().all(|g| g.id != pair_id("req:p01")));
    assert!(!plan.waiting.contains_key(&pair_id("req:p01")));
    // The slot freed opens the next pair by score and target.
    assert!(plan.open.iter().any(|g| g.id == pair_id("req:p08")));
    // Revised again: the new record supersedes nothing of the created kind but
    // carries an empty list, and the pair derives from it with the new cause.
    let mut batch = store::RecordBatch::new(6);
    batch.push(
        0,
        store::CHANGE_REQ_REVISED,
        "req:p01",
        "fields",
        Value::Null,
    );
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
    let revised = s
        .status
        .changes
        .iter()
        .find(|c| c.kind == store::CHANGE_REQ_REVISED && c.subject == "req:p01")
        .unwrap();
    assert!(revised.judged().is_empty());
    let plan = pair_plan(&s);
    let g = plan
        .open
        .iter()
        .find(|g| g.id == pair_id("req:p01"))
        .expect("the pair derives again");
    assert_eq!(g.cause.as_ref().map(|c| c.generation), Some(6));
    assert_eq!(g.change["revised"], "req:p01");
    // A second revision supersedes the first record; its list is empty again.
    for c in s
        .status
        .changes
        .iter_mut()
        .filter(|c| c.subject == "req:p01")
    {
        c.add_judged("req:hub");
    }
    let mut batch = store::RecordBatch::new(7);
    batch.push(
        0,
        store::CHANGE_REQ_REVISED,
        "req:p01",
        "fields",
        Value::Null,
    );
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
    let revised: Vec<&ChangeRecord> = s
        .status
        .changes
        .iter()
        .filter(|c| c.kind == store::CHANGE_REQ_REVISED && c.subject == "req:p01")
        .collect();
    assert_eq!(revised.len(), 1);
    assert_eq!(revised[0].generation, 7);
    assert!(revised[0].judged().is_empty());
}
