// Text normalization, search, and requirement neighbors.
use super::*;

#[test]
fn recorded_pair_survives_frontier_churn_and_is_reused_on_return() {
    let mut store = Store {
        out: own_dir("pair-retention"),
        ..Default::default()
    };
    let left = "req:reconciler-batching-s1d1";
    let right = "req:reconciler-goal-derivation-yra3";
    let left_text =
        "A session gets one batch of goals in one class, tier and kind with the same executor.";
    let right_text = "Goals identify a kind and class, and mandatory goals block convergence.";
    let requirement = |statement: &str| Requirement {
        statement: statement.into(),
        entities: vec!["ent:reconciler".into()],
        ..Default::default()
    };
    store
        .graph
        .entities
        .insert("ent:reconciler".into(), entity("Reconciler"));
    store
        .graph
        .requirements
        .insert(left.into(), requirement(left_text));
    store
        .graph
        .requirements
        .insert(right.into(), requirement(right_text));
    assert!(store
        .requirement_neighbors(left)
        .contains(&right.to_string()));
    let key = crate::goals::pair_target(left, right);
    let decision = PairDecision {
        verdict: "distinct".into(),
        statements: BTreeMap::from([
            (left.into(), super::super::v5::statement_hash(left_text)),
            (right.into(), super::super::v5::statement_hash(right_text)),
        ]),
    };
    store.decisions.pairs.insert(key.clone(), decision.clone());
    for index in 0..6 {
        for (tag, wording) in [("batch", left_text), ("goals", right_text)] {
            store.graph.requirements.insert(
                format!("req:frontier-{tag}-{index}"),
                requirement(&format!("{wording} Priority {index}.")),
            );
        }
    }
    store.graph.requirements.insert(
        "req:frontier-filler-a".into(),
        requirement("Captures audio."),
    );
    store.graph.requirements.insert(
        "req:frontier-filler-b".into(),
        requirement("Publishes diagrams."),
    );
    assert!(!store
        .pair_review_neighbors(left)
        .contains(&right.to_string()));
    assert!(!store
        .pair_review_neighbors(right)
        .contains(&left.to_string()));
    for id in [
        "req:reconciler-bubbling-3d89",
        "req:reconciler-batching-y9gw",
    ] {
        store.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: "The preview joins the next board.".into(),
                ..Default::default()
            },
        );
    }
    store.save();
    let report = store.apply(
        vec![Op::MergeRequirements {
            keep: "req:reconciler-bubbling-3d89".into(),
            absorb: "req:reconciler-batching-y9gw".into(),
            reason: "Both describe preview joining.".into(),
        }],
        &session(),
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    let mut store = Store::load(&store.out);
    assert_eq!(store.decisions.pairs.get(&key), Some(&decision));
    store
        .graph
        .requirements
        .retain(|id, _| !id.starts_with("req:frontier-"));
    assert!(store
        .requirement_neighbors(left)
        .contains(&right.to_string()));
    let mut rebuilt = ChangeRecord::new(0, 0, 0, CHANGE_REQ_REVISED, left, "decision");
    assert!(!store
        .pair_review_candidates(&rebuilt)
        .iter()
        .any(|(id, _)| id == right));
    rebuilt.via = "fields".into();
    assert!(store
        .pair_review_candidates(&rebuilt)
        .iter()
        .any(|(id, _)| id == right));
    crate::vfs::remove_dir_all(&store.out).unwrap();
}

#[test]
fn merging_requirements_preserves_survivor_verdict_and_reopens_absorbed_pair() {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    let keep = "req:a-survivor";
    let absorb = "req:z-absorb";
    let peer = "req:m-peer";
    let incoming = "req:n-incoming";
    let settled = "req:o-settled";
    let durable = "ent:durable";
    let evidence = "ent:evidence";
    let reporting = "ent:reporting";
    let keep_statement = "Save the event snapshot after validating its checksum.";
    let absorb_statement = "Persist the event snapshot once checksum validation succeeds.";
    let peer_statement = "Expose a saved event snapshot and its checksum in history.";
    let incoming_statement = "Display the event snapshot checksum when viewing it.";
    for (id, name) in [
        (durable, "Durability"),
        (evidence, "Evidence"),
        (reporting, "Reporting"),
    ] {
        store.graph.entities.insert(id.into(), entity(name));
    }
    for (id, statement, entities) in [
        (keep, keep_statement, vec![durable, evidence, reporting]),
        (absorb, absorb_statement, vec![durable, evidence, reporting]),
        (peer, peer_statement, vec![evidence]),
        (incoming, incoming_statement, vec![durable]),
        (
            settled,
            "Print the event snapshot checksum for inspections.",
            vec![reporting],
        ),
    ] {
        store.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: statement.into(),
                entities: entities.into_iter().map(String::from).collect(),
                ..Default::default()
            },
        );
    }
    for index in 0..6 {
        let entity_id = format!("ent:intake-{index}");
        store
            .graph
            .entities
            .insert(entity_id.clone(), entity("Intake"));
        store
            .graph
            .requirements
            .get_mut(keep)
            .unwrap()
            .entities
            .push(entity_id.clone());
        store.graph.requirements.insert(
            format!("req:intake-{index}"),
            Requirement {
                statement: format!("{keep_statement} Priority {index}."),
                entities: vec![entity_id],
                ..Default::default()
            },
        );
    }
    let decision = |left: &str, right: &str, verdict: &str| PairDecision {
        verdict: verdict.into(),
        statements: [left, right]
            .into_iter()
            .map(|id| {
                let statement = &store.graph.requirements[id].statement;
                (id.into(), super::super::v5::statement_hash(statement))
            })
            .collect(),
    };
    let survivor_decision = decision(keep, peer, "distinct");
    let absorbed_collision = decision(absorb, peer, "consistent");
    let absorbed_only = decision(absorb, incoming, "consistent");
    let absorbed_settled = decision(absorb, settled, "diagnosed");
    let accepted = decision(keep, settled, "consistent");
    let survivor_key = crate::goals::pair_target(keep, peer);
    let reopened_key = crate::goals::pair_target(keep, incoming);
    store.decisions.pairs.extend([
        (survivor_key.clone(), survivor_decision.clone()),
        (crate::goals::pair_target(absorb, peer), absorbed_collision),
        (crate::goals::pair_target(absorb, incoming), absorbed_only),
        (crate::goals::pair_target(absorb, settled), absorbed_settled),
    ]);
    assert!(store.pair_review_neighbors(peer).contains(&keep.into()));
    assert!(store.pair_review_neighbors(incoming).contains(&keep.into()));
    assert!(!store.pair_review_neighbors(keep).contains(&incoming.into()));
    store.save();
    let accepted_key = crate::goals::pair_target(keep, settled);
    let mut commit = session();
    commit.resolved.push(Resolved {
        goal: format!("g:rejudge-pair:{accepted_key}"),
        justification: "The saved snapshot can be printed for inspection.".into(),
        evidence: serde_json::json!({"verdict": "consistent"}),
    });
    let report = store.apply(
        vec![Op::MergeRequirements {
            keep: keep.into(),
            absorb: absorb.into(),
            reason: "The two statements express the same obligation.".into(),
        }],
        &commit,
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    store.project_decisions();
    assert!(!store.decisions.pairs.contains_key(&reopened_key));
    assert_eq!(store.decisions.pairs.get(&accepted_key), Some(&accepted));
    let store = Store::load(&store.out);
    assert_eq!(store.resolve_id(absorb), keep);
    assert_eq!(
        store.decisions.pairs.get(&survivor_key),
        Some(&survivor_decision)
    );
    assert!(!store.decisions.pairs.contains_key(&reopened_key));
    assert!(!store
        .decisions
        .pairs
        .values()
        .any(|decision| decision.statements.contains_key(absorb)));
    let review = |left: &str, right: &str| {
        store.status.changes.iter().any(|record| {
            record.subject == left
                && record.kind == CHANGE_REQ_REVISED
                && store
                    .pair_review_candidates(record)
                    .iter()
                    .any(|(partner, _)| partner == right)
        })
    };
    assert!(review(incoming, keep));
    assert!(!review(peer, keep) && !review(keep, peer));
    crate::vfs::remove_dir_all(&store.out).unwrap();
}

#[test]
fn accepted_unranked_pair_expires_after_an_endpoint_revision() {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    let left = "req:snapshot";
    let right = "req:history";
    let parent = "ent:store";
    let source = "ent:persistence";
    let mut declared = entity("Persistence");
    declared.parent = Some(parent.into());
    declared.provenance = Some(Provenance::Decree {
        author: "owner".into(),
        at: "now".into(),
        note: None,
    });
    store.graph.entities.insert(source.into(), declared);
    store.graph.entities.insert(parent.into(), entity("Store"));
    let statement = "Save a snapshot of the journal.";
    store.graph.requirements.insert(
        left.into(),
        Requirement {
            statement: statement.into(),
            entities: vec![source.into()],
            ..Default::default()
        },
    );
    store.graph.requirements.insert(
        right.into(),
        Requirement {
            statement: "Read recent history.".into(),
            ..Default::default()
        },
    );
    assert!(store.pair_review_neighbors(left).is_empty());
    store.save();
    let key = crate::goals::pair_target(left, right);
    let mut commit = session();
    commit.resolved.push(Resolved {
        goal: format!("g:rejudge-pair:{key}"),
        justification: "Reading history does not constrain saving snapshots.".into(),
        evidence: serde_json::json!({"verdict": "consistent"}),
    });
    store.apply(Vec::new(), &commit);
    let mut store = Store::load(&store.out);
    assert_eq!(store.decisions.pairs[&key].verdict, "consistent");
    let report = store.apply(
        vec![Op::RetractDecree {
            id: source.into(),
            reason: "Use its parent for persistence obligations.".into(),
        }],
        &session(),
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    let mut store = Store::load(&store.out);
    assert_eq!(store.graph.requirements[left].statement, statement);
    assert_eq!(store.graph.requirements[left].entities, [parent]);
    assert!(!store.decisions.pairs.contains_key(&key));

    commit.base = Some(std::sync::Arc::new(store.clone()));
    let report = store.apply(
        vec![Op::UpdateRequirement {
            id: right.into(),
            statement: Some("Keep history private until an administrator requests it.".into()),
            entities: None,
            source: None,
            provenance: None,
            edges: None,
            transition: None,
            clear_transition: false,
        }],
        &session(),
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    store.apply(Vec::new(), &commit);
    assert!(!Store::load(&store.out).decisions.pairs.contains_key(&key));
    crate::vfs::remove_dir_all(&store.out).unwrap();
}

#[test]
fn dormant_pairs_require_original_live_endpoints_and_statement_hashes() {
    let mut store = Store::default();
    let left = "req:old";
    let right = "req:partner";
    let unrelated = "req:unreviewed";
    let left_text = "Read current sources.";
    let right_text = "Save current decisions.";
    for (id, wording) in [
        (left, left_text),
        (right, right_text),
        (unrelated, "Read current sources for the audit."),
    ] {
        store.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: wording.into(),
                ..Default::default()
            },
        );
    }
    store
        .graph
        .entities
        .insert("ent:audit".into(), entity("Audit"));
    for id in [left, unrelated] {
        store
            .graph
            .requirements
            .get_mut(id)
            .unwrap()
            .entities
            .push("ent:audit".into());
    }
    assert!(store
        .pair_review_neighbors(left)
        .contains(&unrelated.into()));
    let key = crate::goals::pair_target(left, right);
    let decision = PairDecision {
        verdict: "consistent".into(),
        statements: BTreeMap::from([
            (left.into(), super::super::v5::statement_hash(left_text)),
            (right.into(), super::super::v5::statement_hash(right_text)),
        ]),
    };
    store.decisions.pairs.insert(key.clone(), decision.clone());
    store.project_decisions();
    assert_eq!(store.decisions.pairs.len(), 1);
    assert_eq!(store.decisions.pairs.get(&key), Some(&decision));
    store.graph.requirements.get_mut(left).unwrap().statement = "Discard current sources.".into();
    store.project_decisions();
    assert!(store.decisions.pairs.is_empty());
    store.graph.requirements.remove(left);
    store.graph.redirects.insert(left.into(), unrelated.into());
    store.decisions.pairs.insert(key, decision);
    store.project_decisions();
    assert!(store.decisions.pairs.is_empty());
}

#[test]
fn snapshot_pair_neighbors_preserve_ranks_and_include_sticky_partners() {
    let mut store = Store::default();
    let statements = [
        "archive blueprint",
        "capture document",
        "export fragment",
        "generate histogram",
        "inspect journal",
        "label manifest",
        "publish receipt",
    ];
    let requirement = |statement: String| Requirement {
        statement,
        entities: vec!["ent:shared".into()],
        ..Default::default()
    };
    store
        .graph
        .requirements
        .insert("req:subject".into(), requirement(statements.join(" ")));
    for (index, statement) in statements.into_iter().enumerate() {
        store
            .graph
            .requirements
            .insert(format!("req:{index}"), requirement(statement.into()));
    }
    store.graph.diagnostics.insert(
        "diag:sticky".into(),
        diag("contradiction", vec!["req:subject", "req:6"]),
    );
    let scoring = store.pair_scoring();
    assert_eq!(
        store.requirement_neighbors_scored_with("req:subject", &scoring),
        [0, 1, 2].map(|index| (100, format!("req:{index}")))
    );
    assert_eq!(
        store.pair_review_neighbors_with("req:subject", &scoring),
        [0, 1, 2, 6].map(|index| format!("req:{index}"))
    );
    assert_eq!(scoring.ranked_count(), 1);
    let before = crate::store::neighbors::PAIR_SCORINGS.get();
    store.add_findings();
    assert_eq!(crate::store::neighbors::PAIR_SCORINGS.get() - before, 1);
}

#[test]
fn normalize_statement_keeps_operators_signs_and_decimals() {
    assert_eq!(
        normalize_statement("The reply arrives, under 30 s."),
        "the reply arrives under 30 s"
    );
    assert_ne!(
        normalize_statement("latency > 30 s"),
        normalize_statement("latency < 30 s")
    );
    assert_ne!(
        normalize_statement("under 30 s"),
        normalize_statement("under 3.0 s")
    );
    assert_ne!(
        normalize_statement("an offset of -1"),
        normalize_statement("an offset of 1")
    );
    assert_eq!(
        normalize_statement("Read-only mode."),
        normalize_statement("read only mode")
    );
    assert_eq!(normalize_statement("on 2024-09-27"), "on 2024 09 27");
    assert_eq!(normalize_statement("x >= 5"), "x > = 5");
}

#[test]
fn search_tiers() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    s.graph.entities.insert(
        "ent:shopping-cart".into(),
        Entity {
            name: "Shopping Cart".into(),
            aliases: vec!["cart".into()],
            ..Default::default()
        },
    );
    s.graph.entities.insert(
        "ent:card".into(),
        Entity {
            name: "Credit Card".into(),
            ..Default::default()
        },
    );
    let hits = s.search("cart");
    assert_eq!(hits[0].0, "ent:shopping-cart");
    let hits2 = s.search("credit card");
    assert_eq!(hits2[0].0, "ent:card");
}

#[test]
fn requirement_neighbors_find_the_topic_cluster() {
    let mut s = Store::default();
    s.graph
        .entities
        .insert("ent:util".into(), entity("Sorting Algorithm CLI Utility"));
    let mk = |statement: &str| Requirement {
        statement: statement.into(),
        entities: vec!["ent:util".into()],
        sources: vec![mention("m.md", "/m", "q")],
        ..Default::default()
    };
    // The example-sort failure: three statements about reverse-order sorting were
    // never put side by side. Stemmed content-token overlap pairs them.
    s.graph.requirements.insert(
        "req:m-2".into(),
        mk("The system allows the -r argument, which reverses sorting order to descending."),
    );
    s.graph.requirements.insert(
        "req:m-3".into(),
        mk("The Sorting Algorithm CLI Utility keeps track of reverse order with `-r`."),
    );
    s.graph.requirements.insert("req:m-5".into(), mk("The Sorting Algorithm CLI Utility strips out whitespace before and after the current line."));
    s.graph.requirements.insert("req:m-8".into(), mk("The Sorting Algorithm CLI Utility sorts lines descending, or ascending if reverse order is set."));
    let n = s.requirement_neighbors("req:m-8");
    assert!(n.contains(&"req:m-2".to_string()), "{:?}", n);
    assert!(n.contains(&"req:m-3".to_string()), "{:?}", n);
    assert!(!n.contains(&"req:m-5".to_string()), "{:?}", n);
}

#[test]
fn requirement_neighbors_pair_on_shared_entities_alone() {
    let mut s = Store::default();
    s.graph
        .entities
        .insert("ent:reorder-point".into(), entity("Reorder point"));
    s.graph
        .entities
        .insert("ent:restock-task".into(), entity("Restock task"));
    let mk = |statement: &str, entities: &[&str]| Requirement {
        statement: statement.into(),
        entities: entities.iter().map(|e| e.to_string()).collect(),
        sources: vec![mention("m.md", "/m", "q")],
        ..Default::default()
    };
    // A glossary definition restating an inventory rule shares both entities
    // and, with their names out of the token pool, one other word ("triggers"
    // against "triggered"): two shared entities plus one token qualify the pair.
    s.graph.requirements.insert(
        "req:inv-3".into(),
        mk(
            "A Restock task is triggered when Stock falls below the Reorder point.",
            &["ent:reorder-point", "ent:restock-task"],
        ),
    );
    s.graph.requirements.insert(
        "req:glos-3".into(),
        mk(
            "The Reorder point is whatever level triggers a Restock task.",
            &["ent:reorder-point", "ent:restock-task"],
        ),
    );
    s.graph.requirements.insert(
        "req:other".into(),
        mk(
            "The Restock task queue drains nightly.",
            &["ent:restock-task"],
        ),
    );
    // Two shared entities and no word in common are what every statement of one
    // page shares: no pair (review-entity reads the entity's statements whole).
    s.graph.requirements.insert(
        "req:unrelated".into(),
        mk(
            "The Reorder point of a Restock task is set by hand.",
            &["ent:reorder-point", "ent:restock-task"],
        ),
    );
    let n = s.requirement_neighbors("req:glos-3");
    assert!(n.contains(&"req:inv-3".to_string()), "{:?}", n);
    assert!(!n.contains(&"req:other".to_string()), "{:?}", n);
    assert!(!n.contains(&"req:unrelated".to_string()), "{:?}", n);
}

// The example-org expenses shapes: an opening-paragraph sentence against a step
// below it sharing one entity and the verb stem pairs (expenses-5 against
// expenses-6), and so does a restated transition (expenses-1 against expenses-15).
// Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn requirement_neighbors_pair_intro_restatements_and_same_transitions() {
    let mut s = Store::default();
    seed_doc(
        &mut s,
        "expenses.md",
        "# Expenses\n\nAn employee files an expense claim.\n\n## The claim\n\nClaims are filed on form EX-12.\n\n## Steps\n\nFinance reimburses.\n",
    );
    let opening = s.opening_section("expenses.md").unwrap().to_string();
    let mut later: Vec<String> = s.docs["expenses.md"]
        .sections
        .iter()
        .filter(|(r, _)| **r != opening)
        .map(|(r, _)| r.clone())
        .collect();
    later.sort();
    assert_eq!(later.len(), 2, "{:?}", later);
    s.graph
        .entities
        .insert("ent:expense-claim".into(), entity("Expense claim"));
    s.graph
        .entities
        .insert("ent:employees".into(), entity("Employees"));
    s.graph
        .entities
        .insert("ent:expense-tool".into(), entity("Expense tool"));
    s.graph
        .entities
        .insert("ent:finance".into(), entity("Finance"));
    s.graph
        .entities
        .insert("ent:payroll".into(), entity("Payroll"));
    let mk = |statement: &str, entities: &[&str], section: &str| Requirement {
        statement: statement.into(),
        entities: entities.iter().map(|e| e.to_string()).collect(),
        sources: vec![mention("expenses.md", section, "q")],
        ..Default::default()
    };
    // expenses-5 ~ expenses-6: one shared entity, one shared token ("file").
    s.graph.requirements.insert(
        "req:expenses-5".into(),
        mk(
            "An employee who spends their own money on company business files an expense claim to be reimbursed.",
            &["ent:employees", "ent:expense-claim"],
            &opening,
        ),
    );
    s.graph.requirements.insert(
        "req:expenses-6".into(),
        mk(
            "Claims are filed on form EX-12 in the expense tool.",
            &["ent:expense-claim", "ent:expense-tool"],
            &later[0],
        ),
    );
    // The same shape between two later sections: one token is not enough.
    s.graph.requirements.insert(
        "req:expenses-9".into(),
        mk(
            "A claim is filed with a receipt for every line.",
            &["ent:expense-claim"],
            &later[1],
        ),
    );
    let n = s.requirement_neighbors("req:expenses-5");
    assert!(n.contains(&"req:expenses-6".to_string()), "{:?}", n);
    let n = s.requirement_neighbors("req:expenses-6");
    assert!(n.contains(&"req:expenses-5".to_string()), "{:?}", n);
    assert!(!n.contains(&"req:expenses-9".to_string()), "{:?}", n);
    // expenses-1 ~ expenses-15 as a transition pair alone: same subject, same from
    // and to, no shared token, one shared entity, different documents.
    let tr = |from: &str, to: &str| {
        Some(crate::model::Transition {
            subject: "ent:expense-claim".into(),
            from: from.into(),
            to: to.into(),
            trigger: None,
            guard: None,
        })
    };
    s.graph.requirements.insert(
        "req:expenses-1".into(),
        Requirement {
            transition: tr("approved", "reimbursed"),
            ..mk(
                "Finance pays it back.",
                &["ent:finance", "ent:expense-claim"],
                &later[1],
            )
        },
    );
    s.graph.requirements.insert(
        "req:policies-4".into(),
        Requirement {
            transition: tr("Approved", "Reimbursed"),
            sources: vec![mention("policies.md", "/policies", "q")],
            ..mk(
                "The next run settles the money owed.",
                &["ent:expense-claim", "ent:payroll"],
                &later[1],
            )
        },
    );
    s.graph.requirements.insert(
        "req:policies-5".into(),
        Requirement {
            transition: tr("approved", "rejected"),
            sources: vec![mention("policies.md", "/policies", "q")],
            ..mk(
                "A wrong total sends it back.",
                &["ent:expense-claim"],
                &later[1],
            )
        },
    );
    let n = s.requirement_neighbors("req:expenses-1");
    assert!(n.contains(&"req:policies-4".to_string()), "{:?}", n);
    assert!(!n.contains(&"req:policies-5".to_string()), "{:?}", n);
}

// Mirrors docs/compiler/reconciler.md#pairs: two transitions of one subject with
// different ends are siblings of one machine and never pair; the same ends pair.
#[test]
fn sibling_transitions_of_one_machine_never_pair() {
    let mut s = Store::default();
    s.graph
        .entities
        .insert("ent:application".into(), entity("Application"));
    let mk = |st: &str, from: &str, to: &str| Requirement {
        statement: st.into(),
        entities: vec!["ent:application".into()],
        transition: Some(Transition {
            subject: "ent:application".into(),
            from: from.into(),
            to: to.into(),
            trigger: None,
            guard: None,
        }),
        sources: vec![mention("hiring.md", "/moving", "q")],
        ..Default::default()
    };
    s.graph.requirements.insert(
        "req:h-1".into(),
        mk(
            "An Application moves from applied to screened when the recruiter reviews it.",
            "applied",
            "screened",
        ),
    );
    s.graph.requirements.insert(
        "req:h-2".into(),
        mk(
            "An Application moves from applied to rejected when the recruiter declines it.",
            "applied",
            "rejected",
        ),
    );
    s.graph.requirements.insert(
        "req:h-3".into(),
        mk(
            "The recruiter moves an Application from applied to screened after reviewing it.",
            "applied",
            "screened",
        ),
    );
    let n = s.requirement_neighbors("req:h-1");
    assert!(!n.contains(&"req:h-2".to_string()), "{:?}", n);
    assert!(n.contains(&"req:h-3".to_string()), "{:?}", n);
}

// Two long statements that share two words by chance are no pair, and two short ones that
// share as many are. Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn a_pair_says_much_of_the_same() {
    let mut s = Store::default();
    let mk = |statement: &str| Requirement {
        statement: statement.into(),
        entities: vec!["ent:ledger".into()],
        sources: vec![mention("ledger.md", "/rows", "q")],
        ..Default::default()
    };
    for (id, statement) in [
        ("req:long-1", "An auditor downloads yearly totals as a signed spreadsheet before the March deadline."),
        ("req:long-2", "A cashier who closes a drawer compares counted coins with yearly totals and notes any gap."),
        ("req:short-1", "Refunds close within seven days."),
        ("req:short-2", "Refunds close within nine days."),
    ] {
        s.graph.requirements.insert(id.into(), mk(statement));
    }
    assert!(s.requirement_neighbors("req:long-1").is_empty());
    let short = s.requirement_neighbors_scored("req:short-1");
    assert_eq!(short.len(), 1, "{short:?}");
    assert_eq!(short[0].1, "req:short-2");
    assert!(short[0].0 > 50, "{short:?}");
}

// The erp operation bullets: six statements of one entity sharing "supports" and
// "operation" pair on nothing, and the two that set a new password still pair on it.
// Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn entity_boilerplate_never_counts_as_a_shared_token() {
    let mut s = Store::default();
    s.graph
        .entities
        .insert("ent:um".into(), entity("User Management"));
    s.graph
        .entities
        .insert("ent:ua".into(), entity("User Account"));
    let mk = |statement: &str| Requirement {
        statement: statement.into(),
        entities: vec!["ent:um".into(), "ent:ua".into()],
        sources: vec![mention("user.md", "/ops", "q")],
        ..Default::default()
    };
    for (id, st) in [
        ("req:u-1", "The user management system supports an `authenticateUser` operation that authenticates a user with a username and password."),
        ("req:u-2", "The user management system supports a `passwordChange` operation that changes the password of the caller's own account."),
        ("req:u-3", "The user management system supports a `createUser` operation that creates a new user account."),
        ("req:u-4", "The user management system supports an `updateUser` operation that updates an existing user account."),
        ("req:u-5", "The user management system supports a `deleteUser` operation that deletes a user account."),
        ("req:u-6", "The user management system supports a `passwordReset` operation that resets the password of a user account."),
    ] {
        s.graph.requirements.insert(id.into(), mk(st));
    }
    let bp = s.pair_boilerplate(
        &s.graph.requirements["req:u-3"],
        &s.graph.requirements["req:u-5"],
    );
    assert!(
        bp.contains("support") && bp.contains("operation"),
        "{:?}",
        bp
    );
    assert!(!bp.contains("password"), "{:?}", bp);
    let n = s.requirement_neighbors("req:u-3");
    assert!(n.is_empty(), "{:?}", n);
    let n = s.requirement_neighbors("req:u-2");
    assert_eq!(n, vec!["req:u-6".to_string()]);
}

// The qwen pair flood: requirements sharing only the hub entity need three shared
// tokens, a pair sharing any other entity still needs two, and a graph whose
// entities never meet has no hub. Mirrors docs/compiler/reconciler.md#pairs.
#[test]
fn requirement_neighbors_discount_the_hub() {
    let mut s = Store::default();
    for (id, name) in [
        ("ent:order", "Order"),
        ("ent:customer", "Customer"),
        ("ent:shipment", "Shipment"),
        ("ent:payment", "Payment"),
    ] {
        s.graph.entities.insert(id.into(), entity(name));
    }
    let mk = |statement: &str, entities: &[&str]| Requirement {
        statement: statement.into(),
        entities: entities.iter().map(|e| e.to_string()).collect(),
        sources: vec![mention("m.md", "/m", "q")],
        ..Default::default()
    };
    // ent:order meets three peers; every other entity meets one.
    s.graph.requirements.insert(
        "req:o-1".into(),
        mk(
            "The Customer places an Order; the tool records the total and the date.",
            &["ent:order", "ent:customer"],
        ),
    );
    s.graph.requirements.insert(
        "req:o-2".into(),
        mk(
            "An Order ships in one Shipment; the carrier is noted.",
            &["ent:order", "ent:shipment"],
        ),
    );
    s.graph.requirements.insert(
        "req:o-3".into(),
        mk(
            "An Order is paid by one Payment; the receipt is kept.",
            &["ent:order", "ent:payment"],
        ),
    );
    assert_eq!(s.hub_entity().as_deref(), Some("ent:order"));
    // Two generic tokens over the hub alone ("tool", "record"): not a pair.
    s.graph.requirements.insert(
        "req:o-4".into(),
        mk("The tool records every Order change.", &["ent:order"]),
    );
    // Three shared tokens over the hub alone: still a pair.
    s.graph.requirements.insert(
        "req:o-5".into(),
        mk(
            "The tool records the date of an Order total.",
            &["ent:order"],
        ),
    );
    // Two shared tokens over a non-hub entity: a pair as before.
    s.graph.requirements.insert(
        "req:c-1".into(),
        mk(
            "A Customer who places nothing records no total.",
            &["ent:customer"],
        ),
    );
    let n = s.requirement_neighbors("req:o-1");
    assert!(!n.contains(&"req:o-4".to_string()), "{:?}", n);
    assert!(n.contains(&"req:o-5".to_string()), "{:?}", n);
    assert!(n.contains(&"req:c-1".to_string()), "{:?}", n);
    // A graph of one entity, or of tied peers, names no hub.
    let mut lone = Store::default();
    lone.graph
        .entities
        .insert("ent:util".into(), entity("Util"));
    lone.graph
        .requirements
        .insert("req:u-1".into(), mk("Util sorts.", &["ent:util"]));
    assert_eq!(lone.hub_entity(), None);
}
#[test]
fn snapshot_pair_inputs_preserve_neighbor_scores_order_and_sticky_partners() {
    let mut store = Store::default();
    let statements = [
        "archive blueprint",
        "capture document",
        "export fragment",
        "generate histogram",
        "inspect journal",
        "label manifest",
        "publish receipt",
    ];
    let requirement = |statement: String| Requirement {
        statement,
        entities: vec!["ent:shared".into()],
        ..Default::default()
    };
    store
        .graph
        .requirements
        .insert("req:subject".into(), requirement(statements.join(" ")));
    for (index, statement) in statements.iter().enumerate().rev() {
        store
            .graph
            .requirements
            .insert(format!("req:{index}"), requirement((*statement).into()));
    }
    store.graph.diagnostics.insert(
        "diag:sticky".into(),
        diag("contradiction", vec!["req:subject", "req:6"]),
    );

    let scoring = store.pair_scoring();
    for id in store.graph.requirements.keys() {
        assert_eq!(
            store.requirement_neighbors_scored_with(id, &scoring),
            store.requirement_neighbors_scored(id)
        );
        assert_eq!(
            store.pair_review_neighbors_with(id, &scoring),
            store.pair_review_neighbors(id)
        );
    }
    assert_eq!(
        store.requirement_neighbors_scored_with("req:subject", &scoring),
        [0, 1, 2].map(|index| (100, format!("req:{index}")))
    );
    assert_eq!(
        store.pair_review_neighbors_with("req:subject", &scoring),
        [0, 1, 2, 6].map(|index| format!("req:{index}"))
    );

    let scorings = crate::store::neighbors::PAIR_SCORINGS.with(|count| count.get());
    store.add_findings();
    assert_eq!(
        crate::store::neighbors::PAIR_SCORINGS.with(|count| count.get()) - scorings,
        1
    );

    let scorings = crate::store::neighbors::PAIR_SCORINGS.get();
    crate::store::with_pair_scoring_reuse(|| {
        let before = store.pair_scoring();
        assert_eq!(
            store
                .pair_review_neighbors_with("req:subject", &before)
                .len(),
            4
        );
        // A different committed generation uses the same ranking. Sticky partners
        // still come from the current diagnostic state.
        let mut committed = store.clone();
        committed.status.generation += 1;
        committed.graph.diagnostics.clear();
        let after = committed.pair_scoring();
        assert_eq!(
            committed.pair_review_neighbors_with("req:subject", &after),
            [0, 1, 2].map(|index| format!("req:{index}"))
        );
        assert_eq!(crate::store::neighbors::PAIR_SCORINGS.get() - scorings, 1);
    });
    store.pair_scoring();
    assert_eq!(crate::store::neighbors::PAIR_SCORINGS.get() - scorings, 2);
}

#[test]
fn checkpoint_pair_scoring_rejects_changed_rank_inputs_at_the_same_generation() {
    let mut baseline = Store::default();
    baseline
        .graph
        .entities
        .insert("ent:queue".into(), entity("Queue"));
    baseline
        .graph
        .entities
        .insert("ent:replacement".into(), entity("Dispatch"));
    let text =
        "# Queue\n\nDispatch requests reliably.\n\n## Steps\n\nDispatch requests promptly.\n";
    baseline.docs.insert(
        "queue.md".into(),
        DocRecord {
            sections: crate::md::parse_sections(text),
            ..Default::default()
        },
    );
    for (id, section, statement) in [
        ("req:a", "/queue", "Dispatch requests reliably."),
        ("req:b", "/queue/steps", "Dispatch requests promptly."),
    ] {
        baseline.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: statement.into(),
                entities: vec!["ent:queue".into()],
                sources: vec![mention("queue.md", section, statement)],
                transition: Some(Transition {
                    subject: "ent:queue".into(),
                    from: "Idle".into(),
                    to: "Running".into(),
                    trigger: None,
                    guard: None,
                }),
                ..Default::default()
            },
        );
    }
    let changes: [(&str, fn(&mut Store)); 6] = [
        ("statement", |store| {
            store.graph.requirements.get_mut("req:b").unwrap().statement =
                "Audit cancelled requests.".into();
        }),
        ("entity reference", |store| {
            store.graph.requirements.get_mut("req:b").unwrap().entities =
                vec!["ent:replacement".into()];
        }),
        ("entity alias", |store| {
            store.graph.entities.get_mut("ent:queue").unwrap().aliases =
                vec!["Dispatch requests".into()];
        }),
        ("redirect", |store| {
            store
                .graph
                .redirects
                .insert("ent:queue".into(), "ent:replacement".into());
        }),
        ("transition", |store| {
            store
                .graph
                .requirements
                .get_mut("req:b")
                .unwrap()
                .transition
                .as_mut()
                .unwrap()
                .to = "Failed".into();
        }),
        ("first source placement", |store| {
            store
                .docs
                .get_mut("queue.md")
                .unwrap()
                .sections
                .get_mut("/queue/steps")
                .unwrap()
                .order += 1;
        }),
    ];
    for (change, update) in changes {
        let mut changed = baseline.clone();
        update(&mut changed);
        let expected = changed.requirement_neighbors_scored("req:a");
        let scorings = crate::store::neighbors::PAIR_SCORINGS.get();
        crate::store::with_pair_scoring_reuse(|| {
            assert!(!baseline.requirement_neighbors_scored("req:a").is_empty());
            assert_eq!(
                changed.requirement_neighbors_scored("req:a"),
                expected,
                "{change}"
            );
            assert_eq!(
                crate::store::neighbors::PAIR_SCORINGS.get() - scorings,
                2,
                "{change}"
            );
        });
    }
}

// The quote checks of one pass keep each section's text, and answer every quote the way
// the plain check does: wrapped lines hold, an empty quote holds nowhere, and a section
// nobody knows is not a stale one.
#[test]
fn kept_section_texts_answer_like_the_plain_check() {
    let raw = "## Cart\n\nA cart holds\n  one item.\n";
    let docs = BTreeMap::from([(
        "shop.md".to_string(),
        DocRecord {
            sections: crate::md::parse_sections(raw),
            ..Default::default()
        },
    )]);
    let section = docs["shop.md"].sections.keys().next().unwrap().clone();
    let held = &docs["shop.md"].sections[&section].raw;
    let checks = super::super::neighbors::QuoteChecks::new(&docs);
    let source = |section: &str, quote: &str| SourceRef {
        doc: "shop.md".into(),
        section: section.into(),
        quote: quote.into(),
    };
    for quote in [
        "A cart holds one item.",
        "holds\n one",
        "two items",
        "",
        "  ",
    ] {
        let source = source(&section, quote);
        let plain = text_contains(held, quote);
        assert_eq!(checks.holds(&source), plain, "{quote:?}");
        assert_eq!(checks.stale(&source), !plain, "{quote:?}");
    }
    let elsewhere = source("/nowhere", "A cart holds one item.");
    assert!(!checks.holds(&elsewhere) && !checks.stale(&elsewhere));
}

// The neighbors of one requirement by one scan over the graph, over text: the reference the
// numbered index is checked against.
fn ranked_by_scan(store: &Store, rid: &str) -> Vec<(usize, String)> {
    let Some(req) = store.graph.requirements.get(rid) else {
        return Vec::new();
    };
    let norm = crate::derive::normalize_state;
    let words = |r: &Requirement| -> BTreeSet<String> {
        let words = store.content_token_words(&r.statement, &r.entities, content_stem);
        words.into_iter().map(|(stem, _)| stem).collect()
    };
    let entities = |r: &Requirement| -> BTreeSet<String> {
        let ids = r.entities.iter().map(|e| store.resolve_id(e).to_string());
        ids.collect()
    };
    let said: BTreeMap<&String, BTreeSet<String>> = (store.graph.requirements.iter())
        .map(|(id, r)| (id, words(r)))
        .collect();
    let boilerplate = |entity: &String| -> BTreeSet<String> {
        let naming: Vec<&BTreeSet<String>> = (store.graph.requirements.iter())
            .filter(|(_, r)| entities(r).contains(entity))
            .map(|(id, _)| &said[id])
            .collect();
        let all: BTreeSet<&String> = naming.iter().flat_map(|words| words.iter()).collect();
        let shared = all.into_iter().filter(|word| {
            let n = naming.iter().filter(|words| words.contains(*word)).count();
            n >= 4 && n * 2 >= naming.len()
        });
        shared.cloned().collect()
    };
    // The rarer a word is among the statements, the more it weighs.
    let weigh = |word: &String| -> u64 {
        let carried = said.values().filter(|words| words.contains(word)).count();
        let halvings =
            |n: usize| std::iter::successors(Some(n), |n| Some(n / 2)).take_while(|n| *n > 1);
        1 + halvings(said.len().max(1000)).count() as u64 - halvings(carried).count() as u64
    };
    let place = |r: &Requirement| {
        let source = r.sources.first()?;
        let opening = store.opening_section(&source.doc)?;
        let order = store.docs[&source.doc].sections.get(&source.section)?.order;
        Some((source.doc.clone(), source.section == opening, order))
    };
    let hub = store.hub_entity();
    let mine = entities(req);
    let mut scored: Vec<(usize, &String)> = Vec::new();
    for (oid, other) in &store.graph.requirements {
        let theirs = entities(other);
        let both: BTreeSet<&String> = theirs.intersection(&mine).collect();
        if oid == rid || both.is_empty() {
            continue;
        }
        let dropped: BTreeSet<String> = both.iter().flat_map(|e| boilerplate(e)).collect();
        let left = |id: &String| -> BTreeSet<&String> {
            said[id].iter().filter(|w| !dropped.contains(*w)).collect()
        };
        let (a, b) = (left(&rid.to_string()), left(oid));
        let weight = |words: &BTreeSet<&String>| words.iter().map(|w| weigh(w)).sum::<u64>();
        let lighter = weight(&a).min(weight(&b));
        let common: BTreeSet<&String> = a.intersection(&b).copied().collect();
        let part = match lighter {
            0 => 0,
            _ => (weight(&common) * 100 + lighter / 2) / lighter,
        };
        let shared = common.len();
        let hub_shared = hub.as_ref().is_some_and(|hub| both.contains(hub));
        let shared_entities = both.len() - usize::from(hub_shared);
        let bar = if hub_shared && shared_entities == 0 {
            3
        } else {
            2
        };
        let same_transition = match (&req.transition, &other.transition) {
            (Some(a), Some(b)) => {
                let same_subject = store.resolve_id(&a.subject) == store.resolve_id(&b.subject);
                let same =
                    same_subject && norm(&a.from) == norm(&b.from) && norm(&a.to) == norm(&b.to);
                if same_subject && !same {
                    continue;
                }
                same
            }
            _ => false,
        };
        let intro = match (place(req), place(other)) {
            (Some((a, opens, at)), Some((b, other_opens, other_at))) if a == b => {
                (opens && other_at > at) || (other_opens && at > other_at)
            }
            _ => false,
        };
        let enough = shared >= bar
            || (shared_entities >= 2 && shared >= 1)
            || same_transition
            || (intro && shared >= 1);
        let score = part as usize
            + usize::from(same_transition) * 50
            + usize::from(intro) * 10
            + usize::from(shared_entities >= 2) * 10;
        if enough && score >= 40 {
            scored.push((score, oid));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let best = scored.into_iter().take(3);
    best.map(|(score, id)| (score, id.clone())).collect()
}

// Graphs of every shape the scorer has a rule for: aliases and redirects, a hub, shared
// boilerplate, restated and sibling transitions, and openings that restate later sections.
#[test]
fn the_numbered_index_ranks_as_a_scan_of_the_text_does() {
    let mut seed = 7u64;
    let mut pick = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n
    };
    let vocabulary = [
        "queue",
        "retries",
        "message",
        "messages",
        "deliver",
        "delivered",
        "sorting",
        "sorts",
        "window",
        "banner",
        "closes",
        "opens",
        "every",
        "the",
        "30",
        "7",
        "archive",
        "archived",
        "refund",
        "refunds",
        "supports",
        "operation",
        "label",
        "labels",
        "notify",
    ];
    for round in 0..12 {
        let mut store = Store::default();
        let entities = 2 + pick(7);
        for e in 0..entities {
            let mut node = entity(vocabulary[pick(vocabulary.len())]);
            if pick(3) == 0 {
                node.aliases.push(vocabulary[pick(vocabulary.len())].into());
            }
            store.graph.entities.insert(format!("ent:e{e}"), node);
        }
        store
            .graph
            .redirects
            .insert("ent:old".into(), "ent:e0".into());
        let text = "# One\n\nOpens.\n\n## Two\n\nLater.\n\n## Three\n\nLast.\n";
        for doc in ["a.md", "b.md"] {
            let sections = crate::md::parse_sections(text);
            let record = DocRecord {
                sections,
                ..Default::default()
            };
            store.docs.insert(doc.into(), record);
        }
        for r in 0..60 {
            let words: Vec<&str> = (0..3 + pick(6))
                .map(|_| vocabulary[pick(vocabulary.len())])
                .collect();
            let mut requirement = Requirement {
                statement: words.join(" "),
                ..Default::default()
            };
            requirement.entities = (0..1 + pick(3))
                .map(|_| match pick(9) {
                    0 => "ent:old".to_string(),
                    1 => "ent:gone".to_string(),
                    _ => format!("ent:e{}", pick(entities)),
                })
                .collect();
            if pick(4) == 0 {
                let states = ["open", "Open", "closed", "held"];
                requirement.transition = Some(Transition {
                    subject: requirement.entities[0].clone(),
                    from: states[pick(4)].into(),
                    to: states[pick(4)].into(),
                    trigger: None,
                    guard: None,
                });
            }
            requirement.sources = (0..pick(3))
                .map(|_| SourceRef {
                    doc: ["a.md", "b.md", "gone.md"][pick(3)].into(),
                    section: ["/one", "/one/two", "/one/three", "/gone"][pick(4)].into(),
                    quote: "quote".into(),
                })
                .collect();
            store
                .graph
                .requirements
                .insert(format!("req:r{r}"), requirement);
        }
        let scoring = store.pair_scoring();
        for id in store.graph.requirements.keys() {
            assert_eq!(
                store.requirement_neighbors_scored_with(id, &scoring),
                ranked_by_scan(&store, id),
                "round {round}, {id}"
            );
        }
        assert!(store
            .requirement_neighbors_scored_with("req:gone", &scoring)
            .is_empty());
    }
}
