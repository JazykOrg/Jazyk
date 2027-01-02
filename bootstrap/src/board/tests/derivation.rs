// Derivation, parked and failed entries, flip parking, and the derivation indices.
use super::*;

// A failed abstract-entity goal stands while the count grows by less than a
// fifth (docs/compiler/reconciler.md#parked-and-failed).
#[test]
fn failed_abstract_entity_stands_within_the_band() {
    let mk = |count: u64, generation: u64| Goal {
        id: "g:abstract-entity:ent:ines".into(),
        kind: "abstract-entity".into(),
        target: "ent:ines".into(),
        change: json!({"limits": [{"limit": "requirements-per-entity", "count": count, "soft": 50, "hard": 80, "level": "hard"}]}),
        cause: Some(crate::model::Cause {
            generation,
            mutation: 0,
            via: "limits".into(),
        }),
        ..Default::default()
    };
    let failed = mk(82, 60);
    assert!(failure_stands(&failed, &mk(82, 61)));
    assert!(failure_stands(&failed, &mk(95, 70)));
    assert!(!failure_stands(&failed, &mk(99, 70)));
    let other = Goal {
        kind: "review-entity".into(),
        ..mk(82, 60)
    };
    assert!(!failure_stands(
        &other,
        &Goal {
            kind: "review-entity".into(),
            ..mk(83, 61)
        }
    ));
}

// A declined fan-out goal stands while its candidates move: only the child count
// growing by a fifth, or a bump of the limits, reopens it.
// Mirrors docs/compiler/reconciler.md#parked-and-failed.
#[test]
fn failed_fan_out_stands_while_coupling_moves() {
    let mk = |count: u64, soft: u64, candidates: Value, generation: u64| Goal {
        id: "g:abstract-entity:ent:shop".into(),
        kind: "abstract-entity".into(),
        target: "ent:shop".into(),
        change: json!({"fan_out": count, "limit": {"soft": soft, "hard": 15}, "candidates": candidates}),
        cause: Some(crate::model::Cause {
            generation,
            mutation: 0,
            via: "limits".into(),
        }),
        ..Default::default()
    };
    let failed = mk(10, 9, json!([["ent:a", "ent:b"]]), 60);
    assert!(failure_stands(
        &failed,
        &mk(10, 9, json!([["ent:a", "ent:c"]]), 70)
    ));
    assert!(failure_stands(&failed, &mk(11, 9, json!([]), 71)));
    assert!(!failure_stands(&failed, &mk(12, 9, json!([]), 72)));
    assert!(!failure_stands(
        &failed,
        &mk(10, 8, json!([["ent:a", "ent:b"]]), 73)
    ));
}

#[test]
fn a_clean_store_derives_zero_goals() {
    let s = settled_store();
    let b = derive(&s);
    assert!(
        b.open_goals().is_empty(),
        "{:?}",
        b.open_goals().iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    let v = b.verdict();
    assert!(v.converged());
    assert_eq!(v.open, 0);
    assert!(
        v.blocked > 0,
        "the ledger goals ride as blocked on the generate release"
    );
    assert!(
        b.summary_line().starts_with("compile: 0 goals, "),
        "{}",
        b.summary_line()
    );
    assert!(b.batches.is_empty());
}

#[test]
fn a_source_diagram_waits_for_its_text_also_when_nobody_asked_for_it() {
    let mut store = settled_store();
    let text = "```plantuml\n@startuml\nCart --> Item\n@enduml\n```\n";
    let sections = crate::md::parse_sections(text);
    let section = sections
        .iter()
        .find(|(_, section)| section.kind == "diagram")
        .map(|(reference, _)| reference.clone())
        .expect("PlantUML section");
    let doc = "diagram.md";
    let hash = hash_hex(text);
    let mark = Coverage {
        state: "non-normative".into(),
        note: Some("Illustrates existing obligations".into()),
        claimed_by: Some("g3".into()),
    };
    let coverage = sections
        .keys()
        .filter(|reference| *reference != &section)
        .map(|reference| (reference.clone(), mark.clone()))
        .collect();
    store.docs.insert(
        doc.into(),
        DocRecord {
            content_hash: hash.clone(),
            sections,
            coverage,
        },
    );
    let extraction = format!("g:reconcile-section:{doc}#{section}");
    let diagram = format!("g:diagram-coverage:source:{doc}#{section}");
    let project = project_for(&store);
    let mut control = Control {
        compile: "manual".into(),
        ..control_auto()
    };

    let board = Board::derive(&store, &project, &control);
    assert!(board.unasked.contains(&extraction));
    assert!(board.is_ready(&extraction));
    assert!(board.goal(&diagram).expect("source review").mandatory);
    assert!(!board.is_ready(&diagram));

    control.released.compile.insert(doc.into(), hash);
    let board = Board::derive(&store, &project, &control);
    assert!(board.unasked.is_empty());
    assert!(board.is_ready(&extraction));
    assert!(!board.is_ready(&diagram));

    store
        .docs
        .get_mut(doc)
        .unwrap()
        .coverage
        .insert(section, mark);
    let board = Board::derive(&store, &project, &control);
    assert!(board.goal(&extraction).is_none());
    assert!(board.is_ready(&diagram));
}

#[test]
fn goals_keep_their_identity_across_two_derivations_of_one_record() {
    let mut s = settled_store();
    record(
        &mut s,
        7,
        store::CHANGE_ENTITY,
        "ent:order",
        "entities",
        json!({"requirements": ["req:shop-5"]}),
    );
    let a = derive(&s);
    let b = derive(&s);
    let ga = a.goal("g:review-entity:ent:order").expect("derived");
    let gb = b.goal("g:review-entity:ent:order").expect("derived again");
    assert_eq!(ga.change, gb.change);
    assert_eq!(ga.cause, gb.cause);
    assert_eq!(ga.cause.as_ref().map(|c| c.generation), Some(7));
    assert_eq!(a.records_of(&ga.id), b.records_of(&gb.id));
    assert_eq!(a.records_of(&ga.id).len(), 1);
    // A parked entry with the same change keeps the goal parked and first in line.
    s.status.parked.push(ParkedGoal::new(
        ga.clone(),
        "left open after its retry in session b7-1",
    ));
    let c = derive(&s);
    assert_eq!(
        c.parked_reasons.get(&ga.id).map(String::as_str),
        Some("left open after its retry in session b7-1")
    );
    assert!(c
        .explain(&s, &ga.id)
        .unwrap()
        .contains("parked: left open after its retry"));
    assert_eq!(
        c.goal_json(c.goal(&ga.id).unwrap())["parkedReason"],
        "left open after its retry in session b7-1"
    );
    assert_eq!(c.goal(&ga.id).unwrap().state, GoalState::Parked);
    assert!(c.dropped_parked.is_empty());
    assert_eq!(c.counts().parked, 1);
    assert_eq!(c.counts().open, 1);
}

// A read-only derivation never commits: Board::compute on a store whose documents
// changed on disk leaves the journal, the section trees, and the generation
// untouched while the board shows the dirty section's goal.
// Mirrors docs/compiler/reconciler.md#goal-derivation.
#[test]
fn compute_derives_from_changed_documents_without_writing() {
    let root = std::env::temp_dir().join(format!(
        "jazyk-board-compute-{}-{}",
        crate::sys::process_id(),
        crate::verify::now_iso().replace([':', '.'], "-")
    ));
    let docs = root.join("docs");
    crate::vfs::create_dir_all(&docs).unwrap();
    crate::vfs::write(docs.join("a.md"), "# A\n\nThe first body.\n").unwrap();
    let out = root.join(".jazyk");
    let proj = Project {
        root: root.clone(),
        out: out.clone(),
        docs_glob: vec!["docs/**/*.md".into()],
        ..Default::default()
    };
    // A build's alignment writes the trees once.
    let mut s = Store {
        out: out.clone(),
        ..Default::default()
    };
    let (parsed, _) = crate::reconcile::parse_all(&proj);
    assert!(parsed.contains_key("docs/a.md"), "{:?}", parsed.keys());
    s.sync_docs(&parsed);
    let generation = s.status.generation;
    let journal = |out: &Path| {
        crate::vfs::read_dir(crate::layout::journal_dir(out))
            .map(|d| d.count())
            .unwrap_or(0)
    };
    let entries = journal(&out);
    assert!(entries >= 1);
    // The document changes on disk; a read-only derivation sees it and writes nothing.
    crate::vfs::write(docs.join("a.md"), "# A\n\nThe second body.\n").unwrap();
    let b = Board::compute(&proj, &out);
    assert!(
        b.goals
            .iter()
            .any(|g| g.kind == "reconcile-section" && g.target == "docs/a.md#/a"),
        "{:?}",
        b.goals.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    assert_eq!(journal(&out), entries);
    let on_disk = Store::load(&out);
    assert_eq!(on_disk.status.generation, generation);
    assert!(on_disk.docs["docs/a.md"].sections["/a"]
        .raw
        .contains("The first body."));
    crate::vfs::remove_dir_all(&root).ok();
}

#[test]
fn obsolete_place_anchors_outcomes_leave_the_section_ready() {
    const ALIGNMENT: &str = "g:place-anchors:views.md";
    const RECONCILE: &str = "g:reconcile-section:views.md#/views";
    let mut s = Store::default();
    s.status.generation = 10;
    let text = "# Views\n\nThe gallery displays a table.\n";
    s.docs.insert(
        "views.md".into(),
        DocRecord {
            content_hash: hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: BTreeMap::new(),
        },
    );
    record(
        &mut s,
        10,
        store::CHANGE_SECTION_DIRTY,
        "views.md#/views",
        "section",
        json!({"added": 1}),
    );
    let archived = Goal {
        id: ALIGNMENT.into(),
        kind: "place-anchors".into(),
        class: "compile".into(),
        target: "views.md".into(),
        mandatory: true,
        unit: "document".into(),
        change: json!({
            "proposals": 1,
            "ops": {},
            "anchors": ["req:retired-view"],
        }),
        cause: Some(Cause {
            generation: 9,
            mutation: 0,
            via: "alignment".into(),
        }),
        ..Default::default()
    };
    s.status
        .parked
        .push(ParkedGoal::new(archived.clone(), "alignment retry ran out"));
    let b = derive(&s);
    assert!(b.goal(ALIGNMENT).is_none(), "{:?}", b.goal(ALIGNMENT));
    assert_eq!(b.dropped_parked, vec![ALIGNMENT]);
    assert!(b.is_ready(RECONCILE), "{:?}", b.readiness.get(RECONCILE));

    s.status.parked.clear();
    s.status.failed.push(FailedGoal {
        goal: archived,
        reason: "no candidate fits".into(),
    });
    let b = derive(&s);
    assert!(b.goal(ALIGNMENT).is_none(), "{:?}", b.goal(ALIGNMENT));
    assert_eq!(b.dropped_failed, vec![ALIGNMENT]);
    assert!(b.is_ready(RECONCILE), "{:?}", b.readiness.get(RECONCILE));
}

// A later session drew what an earlier one could not.
// Mirrors docs/compiler/reconciler.md#parked-and-failed.
#[test]
fn a_diagram_question_that_is_answered_leaves_no_failure() {
    let mut s = Store::default();
    for n in 0..4 {
        let entity = Entity {
            name: format!("Part {n}"),
            ..Default::default()
        };
        s.graph.entities.insert(format!("ent:part-{n}"), entity);
    }
    const QUESTION: &str = "g:diagram-coverage:structure:scope:public";
    let goal = derive(&s).goal(QUESTION).cloned().unwrap();
    s.status.failed.push(FailedGoal {
        goal,
        reason: "The documents do not say how the parts fit together".into(),
    });
    let b = derive(&s);
    assert!(b.dropped_failed.is_empty(), "{:?}", b.dropped_failed);
    let state = &b.goal(QUESTION).unwrap().state;
    assert!(matches!(state, GoalState::Failed { .. }), "{state:?}");
    let view = View {
        kind: "component".into(),
        members: s.graph.entities.keys().cloned().collect(),
        ..Default::default()
    };
    s.graph.views.insert("view:component/parts".into(), view);
    let b = derive(&s);
    assert!(b.goal(QUESTION).is_none());
    assert_eq!(b.dropped_failed, [QUESTION]);
}

// A failed place-anchors goal leaves its document undecided: the document's
// sections wait, and nothing else does. Mirrors
// docs/compiler/goals/place-anchors.md#readiness.
#[test]
fn a_failed_place_anchors_goal_blocks_its_own_sections_only() {
    let mut s = settled_store();
    let quote = "An order carries a total.";
    s.graph
        .entities
        .get_mut("ent:order")
        .unwrap()
        .mentions
        .push(SourceRef {
            doc: "shop.md".into(),
            section: "/shop/orders".into(),
            quote: quote.into(),
        });
    s.status.alignment.push(DocAlignment {
        doc: "shop.md".into(),
        changes: vec![],
        proposals: vec![AnchorProposal {
            anchor: "ent:order".into(),
            from: "shop.md#/shop/orders".into(),
            quote: quote.into(),
            excerpt: quote.into(),
            candidates: vec![AnchorCandidate {
                section: "shop.md#/shop/orders".into(),
                similarity: 0.8,
                quote_locates: false,
                nearest: None,
                excerpt: "An order carries a total and a currency.".into(),
            }],
        }],
    });
    record(
        &mut s,
        10,
        store::CHANGE_ALIGNMENT_PENDING,
        "shop.md",
        "alignment",
        json!({"proposals": 1}),
    );
    record(
        &mut s,
        10,
        store::CHANGE_SECTION_DIRTY,
        "shop.md#/shop/orders",
        "section",
        json!({"added": 1}),
    );
    record(
        &mut s,
        10,
        store::CHANGE_ENTITY,
        "ent:customer",
        "entities",
        json!({"requirement": "req:shop-1"}),
    );
    let b = derive(&s);
    assert!(
        !b.is_ready("g:review-entity:ent:customer"),
        "tier 0 and 1 run first"
    );
    let anchors = b
        .goal("g:place-anchors:shop.md")
        .expect("a current alignment proposal")
        .clone();
    s.status
        .parked
        .push(ParkedGoal::new(anchors.clone(), "alignment retry ran out"));
    let b = derive(&s);
    assert_eq!(b.goal(&anchors.id).unwrap().state, GoalState::Parked);
    assert!(b.dropped_parked.is_empty());
    assert!(!b.is_ready("g:reconcile-section:shop.md#/shop/orders"));
    s.status.parked.clear();
    s.status.failed.push(crate::model::FailedGoal {
        goal: anchors,
        reason: "no candidate fits".into(),
    });
    let b = derive(&s);
    assert!(matches!(
        b.goal("g:place-anchors:shop.md").map(|g| &g.state),
        Some(GoalState::Failed { .. })
    ));
    assert!(b.dropped_failed.is_empty());
    assert!(
        !b.is_ready("g:reconcile-section:shop.md#/shop/orders"),
        "{:?}",
        b.readiness.get("g:reconcile-section:shop.md#/shop/orders")
    );
    assert!(
        b.is_ready("g:review-entity:ent:customer"),
        "{:?}",
        b.readiness.get("g:review-entity:ent:customer")
    );
    assert!(!b.verdict().converged());
}

// A goal parked mid-build takes no batch, and its batch neighbors still run.
// Mirrors docs/compiler/reconciler.md#parked-and-failed.
#[test]
fn withholding_a_parked_goal_keeps_its_batch_neighbors() {
    let mut s = settled_store();
    record(
        &mut s,
        10,
        store::CHANGE_ENTITY,
        "ent:customer",
        "entities",
        json!({"requirement": "req:shop-1"}),
    );
    record(
        &mut s,
        10,
        store::CHANGE_ENTITY,
        "ent:order",
        "entities",
        json!({"requirement": "req:shop-2"}),
    );
    let mut b = derive(&s);
    let (a, o) = (
        "g:review-entity:ent:customer".to_string(),
        "g:review-entity:ent:order".to_string(),
    );
    assert!(
        b.batches.iter().flat_map(|bt| &bt.goals).any(|g| *g == a),
        "{:?}",
        b.batches
    );
    assert!(
        b.batches.iter().flat_map(|bt| &bt.goals).any(|g| *g == o),
        "{:?}",
        b.batches
    );
    b.withhold(&BTreeSet::from([a.clone()]), &s, &project_for(&s));
    let batched: Vec<&String> = b.batches.iter().flat_map(|bt| &bt.goals).collect();
    assert!(!batched.contains(&&a), "{:?}", b.batches);
    assert!(batched.contains(&&o), "{:?}", b.batches);
    assert!(!b.is_ready(&a));
}

// A pending flip ruling holds its pair blocked on a human: the verdict converges
// with the pair in the blocked count. Mirrors docs/compiler/compilation.md#convergence.
#[test]
fn a_pending_flip_ruling_rides_as_blocked_in_the_verdict() {
    let mut s = settled_store();
    let before = derive(&s).verdict();
    assert!(before.converged(), "{:?}", before);
    let flip = Goal {
        id: "g:review-entity:ent:customer".into(),
        kind: "review-entity".into(),
        class: "compile".into(),
        mandatory: true,
        target: "ent:customer".into(),
        unit: "entity".into(),
        change: json!({"unstable": "customer", "subject": "ent:customer"}),
        cause: Some(crate::model::Cause {
            generation: 2,
            mutation: 0,
            via: "flip-detection".into(),
        }),
        ..Default::default()
    };
    s.status.parked.push(flip.into());
    s.graph.diagnostics.insert(
        "diag:unstable-derivation-1".into(),
        unstable_ruling("ent:customer"),
    );
    let v = derive(&s).verdict();
    assert!(v.converged(), "{:?}", v);
    assert_eq!(v.blocked, before.blocked + 1, "{:?}", v);
}

// A goal parked by flip detection stays parked when it derives again: its parked
// change names the flip, never the goal's own records, so a change comparison
// would drop it at once. Mirrors docs/compiler/reconciler.md#flip-detection.
#[test]
fn a_flip_parked_goal_stays_parked_when_it_derives_again() {
    let mut s = settled_store();
    record(
        &mut s,
        10,
        store::CHANGE_ENTITY,
        "ent:customer",
        "entities",
        json!({"requirement": "req:shop-1"}),
    );
    let derived = derive(&s)
        .goal("g:review-entity:ent:customer")
        .cloned()
        .expect("the entity change derives a review");
    let mut flip = derived.clone();
    flip.change = json!({"unstable": "customer", "subject": "ent:customer"});
    flip.cause = Some(crate::model::Cause {
        generation: 40,
        mutation: 0,
        via: "flip-detection".into(),
    });
    s.status.parked.push(flip.clone().into());
    s.graph.diagnostics.insert(
        "diag:unstable-derivation-1".into(),
        unstable_ruling("ent:customer"),
    );
    let b = derive(&s);
    let g = b.goal(&flip.id).expect("the flip entry stands");
    assert_eq!(
        g.change, derived.change,
        "the goal keeps its derived change"
    );
    assert!(
        matches!(&g.state, GoalState::Blocked { on } if on.contains("ent:customer")),
        "{:?}",
        g.state
    );
    assert!(!b.dropped_parked.contains(&flip.id));
    assert!(b.batches.iter().all(|bt| !bt.goals.contains(&flip.id)));
}

// A store of two thousand entities and five thousand requirements recomputes its
// derived data, derives its board, and runs the checks in bounded time: the
// indices keep each linear in the graph where a scan per node would not be.
// Ignored in the normal run (the ledger goals over five thousand requirements
// alone take seconds in debug); `cargo test -- --ignored a_large_store` runs it.
// Mirrors docs/compiler/graph.md#derived-data.
// The indices a derivation builds (goal by id, open kinds, the records a goal
// stands on, the compile goals in a GC goal's cone) answer what the scans over
// the goals and the change records answered.
#[test]
fn derivation_indices_match_the_scans() {
    let mut synthetic = crate::derive::tests::synthetic_store(300, 700);
    let mut batch = RecordBatch::new(1);
    crate::derive::recompute(&mut synthetic, "g1", &mut batch);
    for r in batch.records() {
        synthetic.status.record_change(r.clone());
    }
    let mut settled = settled_store();
    record(
        &mut settled,
        10,
        store::CHANGE_SECTION_DIRTY,
        "shop.md#/shop/orders",
        "section",
        json!({"added": 1}),
    );
    record(
        &mut settled,
        10,
        store::CHANGE_ENTITY,
        "ent:order",
        "entities",
        json!({}),
    );
    let mut cones = 0;
    for s in [synthetic, settled] {
        let b = derive(&s);
        cones += b.goals.iter().filter(|g| g.class == "gc").count();
        let refs = Refs::build(&s);
        for g in &b.goals {
            assert!(std::ptr::eq(b.goal(&g.id).unwrap(), g));
            assert_eq!(
                b.open_kind_on(&g.kind, &g.target),
                b.open_goals()
                    .iter()
                    .any(|o| o.kind == g.kind && o.target == g.target)
            );
            let kinds = goals::record_kinds(&g.kind);
            let subjects: Vec<&str> = match goals::pair_members(&g.target) {
                Some((x, y)) => vec![x, y],
                None => vec![g.target.as_str()],
            };
            let scanned: Vec<String> = s
                .status
                .changes
                .iter()
                .filter(|c| {
                    kinds.contains(&c.kind.as_str()) && subjects.contains(&c.subject.as_str())
                })
                .map(|c| c.id.clone())
                .collect();
            assert_eq!(b.records_of(&g.id), scanned, "{}", g.id);
            if g.class == "gc" {
                let cone = cone_with(&s, &refs, &g.target);
                let scanned: Vec<String> = b
                    .goals
                    .iter()
                    .filter(|o| o.class == "compile" && is_open(o) && cone.holds_target(&o.target))
                    .map(|o| o.id.clone())
                    .collect();
                assert_eq!(b.cone_blockers(&g.id), scanned, "{}", g.id);
            }
        }
        assert!(b.goal("g:bind:req:nope").is_none());
        assert!(!b.open_kind_on("bind", "req:nope"));
    }
    assert!(cones > 0, "a GC goal walks a cone");
}

#[test]
#[ignore]
fn a_large_store_derives_and_checks_in_bounded_time() {
    let mut s = crate::derive::tests::synthetic_store(2000, 5000);
    let mut batch = RecordBatch::new(1);
    let started = std::time::Instant::now();
    crate::derive::recompute(&mut s, "g1", &mut batch);
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
    let recomputed = started.elapsed();
    let b = derive(&s);
    let derived = started.elapsed() - recomputed;
    let f = crate::reconcile::checks(&s, &project_for(&s));
    let checked = started.elapsed() - recomputed - derived;
    assert!(
        b.goals.iter().any(|g| g.class == "gc"),
        "a GC goal walks a cone"
    );
    assert!(!f.is_empty());
    eprintln!(
        "large store: recompute {:?}, derive {:?} ({} goals, {} batches), checks {:?}",
        recomputed,
        derived,
        b.goals.len(),
        b.batches.len(),
        checked
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "recompute {:?}, derive {:?}, checks {:?}",
        recomputed,
        derived,
        checked
    );
}

// A session of a build derives the kinds of goals it was given, and finds them as they stand on
// the whole board. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
#[test]
fn the_goals_of_some_kinds_are_the_ones_of_the_whole_board() {
    let mut s = crate::derive::tests::authored_showcase_store();
    let mut batch = RecordBatch::new(1);
    crate::derive::recompute(&mut s, "g1", &mut batch);
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
    let text = "# Shop\n\nThe shop sells books.\n";
    let page = DocRecord {
        content_hash: hash_hex(text),
        sections: crate::md::parse_sections(text),
        coverage: BTreeMap::new(),
    };
    s.docs.insert("shop.md".into(), page);
    s.status.generation = 3;
    // One goal is parked, so its state does not come from the derivation alone.
    let parked = derive(&s).open_goals()[0].clone();
    s.status
        .parked
        .push(ParkedGoal::new(parked.clone(), "left open"));
    let (project, control) = (project_for(&s), control_auto());
    let whole = Board::derive(&s, &project, &control);
    assert_eq!(whole.goal(&parked.id).unwrap().state, GoalState::Parked);
    let kinds: BTreeSet<&str> = whole.goals.iter().map(|g| g.kind.as_str()).collect();
    assert!(kinds.len() > 3, "{kinds:?}");
    let of = |board: &Board, kinds: &BTreeSet<&str>| -> Vec<Value> {
        let goals = board
            .goals
            .iter()
            .filter(|g| kinds.contains(g.kind.as_str()));
        let whole = |g: &Goal| {
            let (goal, open) = (serde_json::to_value(g).unwrap(), board.open(&g.id));
            json!({"goal": goal, "open": open, "records": board.records_of(&g.id)})
        };
        goals.map(whole).collect()
    };
    let pairs = kinds.iter().zip(kinds.iter().skip(1));
    let some = pairs.map(|(a, b)| BTreeSet::from([*a, *b]));
    for some in some.chain([kinds.clone()]) {
        let part = Board::derive_kinds(&s, &project, &control, &some);
        assert_eq!(part.goals.len(), of(&part, &some).len());
        assert_eq!(of(&part, &some), of(&whole, &some), "{some:?}");
    }
}

// The goals counted without the ledger are the board's own, the ledger's left out.
#[test]
fn the_goals_of_the_graph_are_the_ones_the_board_shows() {
    let mut s = settled_store();
    let requirements = json!({"requirements": ["req:shop-5"]});
    record(
        &mut s,
        7,
        store::CHANGE_ENTITY,
        "ent:order",
        "entities",
        requirements,
    );
    let board = Board::derive(&s, &project_for(&s), &control_released());
    let shown = |goals: &[Goal]| -> Vec<(String, GoalState)> {
        let graph = goals
            .iter()
            .filter(|g| !LEDGER_KINDS.contains(&g.kind.as_str()));
        graph.map(|g| (g.id.clone(), g.state.clone())).collect()
    };
    let counted = Board::graph_goals(&s, &project_for(&s));
    assert!(counted.iter().any(|g| g.id == "g:review-entity:ent:order"));
    assert_eq!(shown(&counted), shown(&board.goals));
    assert_eq!(shown(&counted).len(), counted.len());
}
