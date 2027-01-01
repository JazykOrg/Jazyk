// Batching: estimates, localities, packing, and walls.
use super::*;

// The pair estimate follows the statements it will load, never a flat guess.
#[test]
fn rejudge_pair_estimate_follows_the_statements() {
    let mut s = Store::default();
    let mut req = |id: &str, statement: &str, n: usize| {
        s.graph.requirements.insert(
            id.into(),
            crate::model::Requirement {
                statement: statement.into(),
                entities: (0..n).map(|i| format!("ent:e{}", i)).collect(),
                ..Default::default()
            },
        );
    };
    req("req:a", "Short.", 1);
    req("req:b", "Also short.", 1);
    req(
        "req:c",
        &"A long statement about approvals and thresholds. ".repeat(8),
        4,
    );
    req(
        "req:d",
        &"Another long statement naming several entities and bands. ".repeat(8),
        4,
    );
    let g = |target: &str| Goal {
        id: format!("g:rejudge-pair:{}", target),
        kind: "rejudge-pair".into(),
        class: "compile".into(),
        mandatory: true,
        target: target.into(),
        unit: "pair".into(),
        change: serde_json::json!({}),
        cause: None,
        state: GoalState::Open,
        hints: Vec::new(),
    };
    let short = estimate(&s, &g("req:a~req:b"));
    let long = estimate(&s, &g("req:c~req:d"));
    assert!(long > short, "{} vs {}", long, short);
    assert!(long > 1_400, "{}", long);
}

// Ledger goals join through the component group root: the bind, generate, and
// verify goals of one component subtree share one locality, so they batch into
// one session. Mirrors docs/consumers/gen.md#grouping-by-component.
#[test]
fn ledger_goals_join_their_component_group() {
    let mut s = Store::default();
    for (id, parent) in [
        ("ent:sys", None),
        ("ent:svc", Some("ent:sys")),
        ("ent:svc-part", Some("ent:svc")),
    ] {
        s.graph.entities.insert(
            id.into(),
            Entity {
                name: id.into(),
                parent: parent.map(String::from),
                ..Default::default()
            },
        );
    }
    let goal = |kind: &str, target: &str, change: Value| Goal {
        id: format!("g:{}:{}", kind, target),
        kind: kind.into(),
        class: "compile".into(),
        mandatory: true,
        target: target.into(),
        unit: "entity".into(),
        change,
        cause: None,
        state: GoalState::Open,
        hints: Vec::new(),
    };
    let gen_part = goal("generate", "ent:svc-part", json!({"goal": "generate"}));
    let bind_part = goal("bind", "req:shop-9", json!({"entity": "ent:svc-part"}));
    let verify_svc = goal("verify", "req:shop-9", json!({"entity": "ent:svc"}));
    assert_eq!(locality_keys(&s, &gen_part)[0], "ent ent:svc");
    assert_eq!(locality_keys(&s, &bind_part)[0], "ent ent:svc");
    assert_eq!(locality_keys(&s, &verify_svc)[0], "ent ent:svc");
    // The system generates alone.
    let gen_sys = goal("generate", "ent:sys", json!({"goal": "generate"}));
    assert_eq!(locality_keys(&s, &gen_sys)[0], "ent ent:sys");
}

// Node localities pack on into one batch until the budget is spent: two pair
// judgments over disjoint entity neighborhoods ride one session, since a
// locality is where a batch starts, not where it must end.
// Mirrors docs/compiler/reconciler.md#batching.
#[test]
fn pair_batches_fill_across_node_localities() {
    let mut s = Store::default();
    let text = "# T\n\nThe X serves the Y nightly. The X also names the Y nightly. The P serves the Q nightly. The P also names the Q nightly.\n";
    let mut coverage = BTreeMap::new();
    {
        let r = "/t";
        coverage.insert(
            r.to_string(),
            Coverage {
                state: "covered".into(),
                note: None,
                claimed_by: Some("g1".into()),
            },
        );
    }
    s.docs.insert(
        "t.md".into(),
        DocRecord {
            content_hash: hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage,
        },
    );
    let mention = |q: &str| crate::model::SourceRef {
        doc: "t.md".into(),
        section: "/t".into(),
        quote: q.into(),
    };
    for (id, name) in [
        ("ent:x", "X"),
        ("ent:y", "Y"),
        ("ent:p", "P"),
        ("ent:q", "Q"),
    ] {
        s.graph.entities.insert(
            id.into(),
            Entity {
                name: name.into(),
                mentions: vec![mention(name)],
                ..Default::default()
            },
        );
    }
    let req = |statement: &str, ents: &[&str], quote: &str| Requirement {
        statement: statement.into(),
        entities: ents.iter().map(|e| e.to_string()).collect(),
        sources: vec![mention(quote)],
        ..Default::default()
    };
    s.graph.requirements.insert(
        "req:t-1".into(),
        req(
            "The X serves the Y nightly.",
            &["ent:x", "ent:y"],
            "The X serves the Y nightly.",
        ),
    );
    s.graph.requirements.insert(
        "req:t-2".into(),
        req(
            "The X also names the Y nightly.",
            &["ent:x", "ent:y"],
            "The X also names the Y nightly.",
        ),
    );
    s.graph.requirements.insert(
        "req:t-3".into(),
        req(
            "The P serves the Q nightly.",
            &["ent:p", "ent:q"],
            "The P serves the Q nightly.",
        ),
    );
    s.graph.requirements.insert(
        "req:t-4".into(),
        req(
            "The P also names the Q nightly.",
            &["ent:p", "ent:q"],
            "The P also names the Q nightly.",
        ),
    );
    s.status.generation = 5;
    for rid in ["req:t-1", "req:t-3"] {
        record(
            &mut s,
            5,
            store::CHANGE_REQ_REVISED,
            rid,
            "fields",
            json!({}),
        );
    }
    let b = derive(&s);
    let pairs: Vec<&Goal> = b
        .goals
        .iter()
        .filter(|g| g.kind == "rejudge-pair")
        .collect();
    assert_eq!(
        pairs.len(),
        2,
        "{:?}",
        pairs.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    for g in &pairs {
        assert!(b.is_ready(&g.id), "{:?}", b.readiness.get(&g.id));
    }
    // Two neighborhoods (x,y and p,q), one batch.
    let localities = b.localities(&s, &pairs);
    assert_eq!(localities.len(), 2, "{:?}", localities);
    let judging: Vec<&Batch> = b.batches.iter().filter(|x| x.tier == Some(2)).collect();
    assert_eq!(judging.len(), 1, "{:?}", b.batches);
    assert_eq!(judging[0].goals.len(), 2);
}

// Criteria goals share batches, at most CRITERIA_GOALS_PER_BATCH to one, instead
// of one session per entity. Mirrors docs/compiler/reconciler.md#batching.
#[test]
fn criteria_goals_pack_up_to_the_cap() {
    let mut s = Store::default();
    for i in 0..6 {
        let eid = format!("ent:e{}", i);
        s.graph.entities.insert(
            eid.clone(),
            Entity {
                name: format!("E{}", i),
                ..Default::default()
            },
        );
        s.graph.requirements.insert(
            format!("req:r-{}", i),
            Requirement {
                statement: format!("The E{} answers within {} seconds.", i, i + 1),
                entities: vec![eid],
                ..Default::default()
            },
        );
    }
    let proj = Project {
        out: s.out.clone(),
        gen_deliverable: Some("product".into()),
        ..Default::default()
    };
    let b = Board::derive(&s, &proj, &control_released());
    let criteria: Vec<&Goal> = b
        .goals
        .iter()
        .filter(|g| g.kind == "derive-criteria")
        .collect();
    assert_eq!(
        criteria.len(),
        6,
        "{:?}",
        b.goals.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    let per_batch: Vec<usize> = b
        .batches
        .iter()
        .map(|bt| {
            bt.goals
                .iter()
                .filter(|id| id.starts_with("g:derive-criteria:"))
                .count()
        })
        .filter(|n| *n > 0)
        .collect();
    assert_eq!(per_batch.iter().sum::<usize>(), 6, "{:?}", b.batches);
    assert!(
        per_batch
            .iter()
            .all(|n| *n <= limits::CRITERIA_GOALS_PER_BATCH),
        "{:?}",
        per_batch
    );
    assert!(
        per_batch.iter().any(|n| *n > 1),
        "criteria goals never shared a batch: {:?}",
        per_batch
    );
}

// A pair batch charges each requirement once: one long statement picked by six
// others loads once, so its six pairs ride one session where charging both sides
// per pair would cut them in two. Mirrors docs/compiler/reconciler.md#batching.
#[test]
fn a_shared_side_is_charged_once_per_pair_batch() {
    let mut s = Store::default();
    let pad =
        " It holds under the nightly settlement rules for gold keys and silver locks.".repeat(6);
    s.graph.entities.insert(
        "ent:x".into(),
        Entity {
            name: "X".into(),
            ..Default::default()
        },
    );
    let req = |statement: String| Requirement {
        statement,
        entities: vec!["ent:x".into()],
        ..Default::default()
    };
    // Each pair shares two words no other statement carries, so no filter drops it.
    let words = [
        ("amber", "basil"),
        ("cedar", "dahlia"),
        ("elder", "fennel"),
        ("ginger", "hazel"),
        ("iris", "juniper"),
        ("kelp", "lotus"),
    ];
    let hub: Vec<String> = words.iter().map(|(a, b)| format!("{} {}", a, b)).collect();
    s.graph.requirements.insert(
        "req:t-0".into(),
        req(format!("The ledger weighs {}.{}", hub.join(", "), pad)),
    );
    for (i, (a, b)) in words.iter().enumerate() {
        s.graph.requirements.insert(
            format!("req:t-{}", i + 1),
            req(format!("The ledger weighs {} {} apart.{}", a, b, pad)),
        );
    }
    s.status.generation = 5;
    for i in 1..=words.len() {
        let id = format!("req:t-{i}");
        record(
            &mut s,
            5,
            store::CHANGE_REQ_REVISED,
            &id,
            "fields",
            json!({}),
        );
    }
    let b = derive(&s);
    let pairs: Vec<&Goal> = b
        .goals
        .iter()
        .filter(|g| g.kind == "rejudge-pair")
        .collect();
    assert_eq!(
        pairs.len(),
        6,
        "{:?}",
        pairs.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    let with_pairs: Vec<usize> = b
        .batches
        .iter()
        .map(|bt| {
            bt.goals
                .iter()
                .filter(|id| id.starts_with("g:rejudge-pair:"))
                .count()
        })
        .filter(|n| *n > 0)
        .collect();
    // Per pair both sides would be about 2.9k each, six pairs about 17k, past the
    // budget the judgment skill leaves; charged once, they fit one batch.
    assert_eq!(with_pairs, vec![6], "{:?}", with_pairs);
}

// Six entities owing criteria, each its own locality, pack on into one batch
// until the cap and spill the rest into the next: four, then two.
// Mirrors docs/compiler/reconciler.md#batching.
#[test]
fn six_criteria_goals_pack_as_four_and_two() {
    let mut s = Store::default();
    for i in 0..6 {
        let eid = format!("ent:e{}", i);
        s.graph.entities.insert(
            eid.clone(),
            Entity {
                name: format!("E{}", i),
                ..Default::default()
            },
        );
        s.graph.requirements.insert(
            format!("req:r-{}", i),
            Requirement {
                statement: format!("The E{} answers within {} seconds.", i, i + 1),
                entities: vec![eid],
                ..Default::default()
            },
        );
    }
    let proj = Project {
        out: s.out.clone(),
        gen_deliverable: Some("product".into()),
        ..Default::default()
    };
    let b = Board::derive(&s, &proj, &control_released());
    let per_batch: Vec<usize> = b
        .batches
        .iter()
        .map(|bt| {
            bt.goals
                .iter()
                .filter(|id| id.starts_with("g:derive-criteria:"))
                .count()
        })
        .filter(|n| *n > 0)
        .collect();
    assert_eq!(limits::CRITERIA_GOALS_PER_BATCH, 4);
    assert_eq!(per_batch, vec![4, 2], "{:?}", b.batches);
    // A batch of criteria goals holds nothing else.
    for bt in b.batches.iter().filter(|bt| {
        bt.goals
            .iter()
            .any(|id| id.starts_with("g:derive-criteria:"))
    }) {
        assert!(
            bt.goals
                .iter()
                .all(|id| id.starts_with("g:derive-criteria:")),
            "{:?}",
            bt
        );
    }
}

// Generation batches follow the leaf-first order over the relationships: the part
// a whole composes generates before the whole, whatever their ids.
// Mirrors docs/compiler/goals/generate.md#readiness.
#[test]
fn generate_batches_run_leaf_first() {
    let mut s = Store::default();
    for (eid, rid, crit) in [
        ("ent:a-order", "req:r-a", "crit:a-1"),
        ("ent:z-line", "req:r-z", "crit:z-1"),
    ] {
        s.graph.entities.insert(
            eid.into(),
            Entity {
                name: eid.into(),
                ..Default::default()
            },
        );
        s.graph.requirements.insert(
            rid.into(),
            Requirement {
                statement: format!("The {} answers.", eid),
                entities: vec![eid.into()],
                ..Default::default()
            },
        );
        s.graph.criteria.insert(
            crit.into(),
            Criterion {
                requirement: rid.into(),
                statement: format!("Asked once, the {} answers.", eid),
                kind: "positive".into(),
                ..Default::default()
            },
        );
    }
    s.graph.relationships.insert(
        "rel:a-order~z-line".into(),
        crate::model::Relationship {
            members: vec!["ent:a-order".into(), "ent:z-line".into()],
            contributions: vec![crate::model::Contribution {
                a: "ent:a-order".into(),
                b: "ent:z-line".into(),
                r#type: "composition".into(),
                cardinality: None,
                requirements: vec!["req:r-a".into()],
            }],
        },
    );
    let proj = Project {
        out: s.out.clone(),
        gen_deliverable: Some("product".into()),
        ..Default::default()
    };
    let control = Control {
        generate: "auto".into(),
        ..control_auto()
    };
    let b = Board::derive(&s, &proj, &control);
    let pos = |id: &str| {
        b.batches
            .iter()
            .position(|bt| bt.goals.iter().any(|g| g == id))
            .unwrap_or_else(|| panic!("{} unbatched: {:?}", id, b.batches))
    };
    assert!(
        pos("g:generate:ent:z-line") < pos("g:generate:ent:a-order"),
        "{:?}",
        b.batches
    );
}

// A ledger locality is a wall: the batch flushes before and after it, and its
// counters (size, sections, criteria, charged sides) start over. A pair never
// meets a wall (pairs are tier 2, the walled kinds tiers 0, 1, and 3), so the
// reset of charged sides has no pair to show it; what a wall does show is a
// component's Generate and Bind goals together, without the criteria goals of
// other localities. Those goals pack among themselves, where without the wall
// they would share the ledger batch. Mirrors docs/compiler/reconciler.md#batching.
#[test]
fn a_walled_locality_never_shares_a_batch() {
    let mut s = Store::default();
    // One requirement already carrying a criterion owes development and a bind,
    // but no criteria. Development starts first within its component locality.
    s.graph.entities.insert(
        "ent:g".into(),
        Entity {
            name: "G".into(),
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:r-g".into(),
        Requirement {
            statement: "The G answers within 9 seconds.".into(),
            entities: vec!["ent:g".into()],
            ..Default::default()
        },
    );
    s.graph.criteria.insert(
        "crit:g-1".into(),
        Criterion {
            requirement: "req:r-g".into(),
            statement: "A G asked once answers in 8 seconds.".into(),
            kind: "positive".into(),
            ..Default::default()
        },
    );
    for i in 0..6 {
        let eid = format!("ent:e{}", i);
        s.graph.entities.insert(
            eid.clone(),
            Entity {
                name: format!("E{}", i),
                ..Default::default()
            },
        );
        s.graph.requirements.insert(
            format!("req:r-{}", i),
            Requirement {
                statement: format!("The E{} answers within {} seconds.", i, i + 1),
                entities: vec![eid],
                ..Default::default()
            },
        );
    }
    let proj = Project {
        out: s.out.clone(),
        gen_deliverable: Some("product".into()),
        ..Default::default()
    };
    let control = Control {
        generate: "auto".into(),
        ..control_auto()
    };
    let b = Board::derive(&s, &proj, &control);
    assert!(
        b.is_ready("g:generate:ent:g"),
        "{:?}",
        b.readiness.get("g:generate:ent:g")
    );
    assert!(
        b.is_ready("g:bind:req:r-g"),
        "{:?}",
        b.readiness.get("g:bind:req:r-g")
    );
    let bind = b
        .batches
        .iter()
        .find(|bt| bt.goals.iter().any(|id| id == "g:bind:req:r-g"))
        .unwrap_or_else(|| panic!("{:?}", b.batches));
    assert_eq!(
        bind.goals,
        vec!["g:generate:ent:g".to_string(), "g:bind:req:r-g".to_string()],
        "{:?}",
        bind
    );
    for batch in b.batches.iter().filter(|batch| {
        batch
            .goals
            .iter()
            .any(|id| id.starts_with("g:derive-criteria:"))
    }) {
        assert!(
            batch
                .goals
                .iter()
                .all(|id| id.starts_with("g:derive-criteria:")),
            "{:?}",
            batch
        );
    }
    let per_batch: Vec<usize> = b
        .batches
        .iter()
        .map(|bt| {
            bt.goals
                .iter()
                .filter(|id| id.starts_with("g:derive-criteria:"))
                .count()
        })
        .filter(|n| *n > 0)
        .collect();
    assert_eq!(per_batch, vec![4, 2], "{:?}", b.batches);
}

// A pair that overflows its batch opens the next one charged in full: the side
// the spent batch held is loaded again by the fresh one. A hub paired with six
// spokes, sized so two pairs fill a batch with the hub and four would without
// it, goes three batches of two, never two and then four.
// Mirrors docs/compiler/reconciler.md#batching.
#[test]
fn an_overflowing_pair_recharges_in_full() {
    let judgment = crate::session::SKILLS
        .iter()
        .find(|(k, _)| *k == "judgment")
        .map(|(_, p)| p.len())
        .unwrap();
    let budget = limits::CONTEXT_BUDGET.saturating_sub(judgment).max(6_000);
    // A side costs 260 + statement + 90 per entity; a pair 700 plus its uncharged
    // sides. A spoke side is 1800 (a pair step of 2500); the hub side sits so
    // that two steps fit beside it and three do not, while four fit without it.
    let spoke_len = 1800 - 350;
    let hub_len = (budget - 6250) - 350;
    assert!(4 * 2500 <= budget, "{}", budget);
    let pad = " It holds under the nightly settlement rules for gold keys and silver locks.";
    let fill = |base: String, len: usize| -> String {
        let mut s = base;
        while s.len() < len {
            s.push_str(pad);
        }
        s.truncate(len);
        s
    };
    let mut s = Store::default();
    s.graph.entities.insert(
        "ent:x".into(),
        Entity {
            name: "X".into(),
            ..Default::default()
        },
    );
    let req = |statement: String| Requirement {
        statement,
        entities: vec!["ent:x".into()],
        ..Default::default()
    };
    // Each pair shares two words no other statement carries, so no filter drops it.
    let words = [
        ("amber", "basil"),
        ("cedar", "dahlia"),
        ("elder", "fennel"),
        ("ginger", "hazel"),
        ("iris", "juniper"),
        ("kelp", "lotus"),
    ];
    let hub: Vec<String> = words.iter().map(|(a, b)| format!("{} {}", a, b)).collect();
    s.graph.requirements.insert(
        "req:t-0".into(),
        req(fill(
            format!("The ledger weighs {}.", hub.join(", ")),
            hub_len,
        )),
    );
    for (i, (a, b)) in words.iter().enumerate() {
        s.graph.requirements.insert(
            format!("req:t-{}", i + 1),
            req(fill(
                format!("The ledger weighs {} {} apart.", a, b),
                spoke_len,
            )),
        );
    }
    s.status.generation = 5;
    for i in 1..=words.len() {
        let id = format!("req:t-{i}");
        record(
            &mut s,
            5,
            store::CHANGE_REQ_REVISED,
            &id,
            "fields",
            json!({}),
        );
    }
    let b = derive(&s);
    let pairs: Vec<&Goal> = b
        .goals
        .iter()
        .filter(|g| g.kind == "rejudge-pair")
        .collect();
    assert_eq!(
        pairs.len(),
        6,
        "{:?}",
        pairs.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
    for g in &pairs {
        assert_eq!(estimate(&s, g), 700 + (budget - 6250) + 1800, "{}", g.id);
    }
    let with_pairs: Vec<usize> = b
        .batches
        .iter()
        .map(|bt| {
            bt.goals
                .iter()
                .filter(|id| id.starts_with("g:rejudge-pair:"))
                .count()
        })
        .filter(|n| *n > 0)
        .collect();
    assert_eq!(with_pairs, vec![2, 2, 2], "{:?}", with_pairs);
}

#[test]
fn two_documents_never_share_a_batch() {
    let mut s = crate::derive::tests::showcase_store();
    s.status.generation = 3;
    let text = "# Other\n\nother body\n\n## Part\n\npart body\n";
    s.docs.insert(
        "other.md".into(),
        DocRecord {
            content_hash: hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: BTreeMap::new(),
        },
    );
    let b = derive(&s);
    let sections: Vec<&Goal> = b
        .goals
        .iter()
        .filter(|g| g.kind == "reconcile-section")
        .collect();
    assert!(sections.len() >= 5, "{}", sections.len());
    // The graph holds facts of shop.md, so it waits for no level.
    assert!(b.is_ready("g:reconcile-section:other.md#/other"));
    assert!(b.is_ready("g:reconcile-section:shop.md#/shop"));
    for batch in b.batches.iter().filter(|x| x.tier == Some(1)) {
        let docs: BTreeSet<String> = batch
            .goals
            .iter()
            .filter_map(|id| b.goal(id))
            .filter_map(|g| target_doc(&g.target))
            .collect();
        assert_eq!(docs.len(), 1, "{:?}", batch);
        assert!(batch.goals.len() <= 3, "{:?}", batch);
    }
}

// Documents that were read once and edited since, so none waits for another one.
fn edited(docs: &[(&str, String)]) -> Store {
    let mut s = Store::default();
    s.status.generation = 3;
    for (doc, text) in docs {
        let sections = crate::md::parse_sections(text);
        let mut coverage = BTreeMap::new();
        for (section, _) in sections.iter().filter(|(_, s)| s.kind != "code-block") {
            let mark = Coverage {
                state: "covered".into(),
                note: None,
                claimed_by: Some("g1".into()),
            };
            coverage.insert(section.clone(), mark);
            let place = format!("{doc}#{section}");
            let kind = store::CHANGE_SECTION_DIRTY;
            record(&mut s, 2, kind, &place, "section", json!({"changed": 1}));
        }
        let record = DocRecord {
            content_hash: hash_hex(text),
            sections,
            coverage,
        };
        s.docs.insert(doc.to_string(), record);
    }
    s
}

// A number of new sentences.
fn shelves(n: usize) -> String {
    (0..n)
        .map(|i| format!("Shelf {i} holds books.\n"))
        .collect()
}

// An agent in a conversation takes the documents of one edit in one batch while they are
// small together. Mirrors docs/frontends/mcp.md#one-batch-for-an-edit.
#[test]
fn small_batches_of_a_conversation_join() {
    let store = edited;
    let joined = |s: &Store, held: &[&str]| {
        let mut b = derive(s);
        let apart: Vec<String> = b.batches.iter().map(|b| b.id.clone()).collect();
        b.join_small(s, &held.iter().map(|id| id.to_string()).collect());
        let batches = b.batches.iter().map(|b| (b.id.clone(), b.goals.len()));
        (apart, batches.collect::<Vec<_>>(), b)
    };
    let docs = |sizes: &[usize]| -> Vec<(&'static str, String)> {
        let names = ["a.md", "b.md", "c.md"].into_iter().zip(sizes);
        names
            .map(|(doc, n)| (doc, format!("# T\n\n{}", shelves(*n))))
            .collect()
    };
    // The first batch keeps its id and says what it holds.
    let (apart, batches, b) = joined(&store(&docs(&[12, 13, 15])), &[]);
    assert_eq!(apart.len(), 3);
    assert_eq!(batches, [(apart[0].clone(), 3)]);
    assert_eq!(b.batches[0].locality, "doc a.md, doc b.md, doc c.md");
    // One sentence too many, and the last document stays apart.
    let (apart, batches, _) = joined(&store(&docs(&[12, 13, 16])), &[]);
    assert_eq!(batches, [(apart[0].clone(), 2), (apart[2].clone(), 1)]);
    // A batch that is not small joins nothing.
    let (_, batches, _) = joined(&store(&docs(&[41, 1, 1])), &[]);
    assert_eq!(batches.len(), 3);
    // Text somebody asked for joins no other text, and comes first.
    let s = store(&docs(&[12, 13, 15]));
    let mut control = Control {
        compile: "manual".into(),
        ..control_auto()
    };
    let asked = ("b.md".to_string(), s.docs["b.md"].content_hash.clone());
    control.released.compile.extend([asked]);
    let mut b = Board::derive(&s, &project_for(&s), &control);
    b.join_small(&s, &BTreeSet::new());
    let joined_docs = |b: &Board| -> Vec<String> {
        let batches = b.batches.iter();
        batches.map(|batch| batch.locality.clone()).collect()
    };
    assert_eq!(joined_docs(&b), ["doc b.md", "doc a.md", "doc c.md"]);
    // Neither does one with a goal the caller has open. The ones after it join.
    let held = "g:reconcile-section:a.md#/t";
    let (apart, batches, _) = joined(&store(&docs(&[12, 13, 15])), &[held]);
    assert_eq!(batches, [(apart[0].clone(), 1), (apart[1].clone(), 2)]);
    // Many sections and much text have limits of their own.
    let short = |n: usize| {
        (0..n)
            .map(|i| format!("## P{i}\n\n---\n\n"))
            .collect::<String>()
    };
    let sections = |n: usize| [("a.md", format!("# T\n\n{}", short(n)))];
    assert_eq!(joined(&store(&sections(12)), &[]).1.len(), 1);
    assert_eq!(joined(&store(&sections(13)), &[]).1.len(), 2);
    let long = format!("# T\n\n{} ends.\n", "a word ".repeat(1_700));
    let (_, batches, _) = joined(&store(&[("a.md", long.clone()), ("b.md", long)]), &[]);
    assert_eq!(batches.len(), 2);
}

// A session of a build takes along every batch that still fits, and a whole file counts as one
// sentence. Mirrors docs/compiler/reconciler.md#small-batches.
#[test]
fn a_build_joins_every_batch_that_still_fits() {
    let page = |n: usize| format!("# T\n\n{}", shelves(n));
    let pages = [("a.md", 12), ("b.md", 40), ("c.md", 13), ("d.md", 14)];
    let pages = pages.map(|(doc, n)| (doc, page(n)));
    let mut s = edited(&pages);
    // A page that is read links a file, and no requirement quotes the link.
    let read = edited(&[("read.md", page(1))]).docs.remove("read.md");
    s.docs.insert("read.md".into(), read.unwrap());
    let references = json!({"references": [{"doc": "read.md", "section": "/t"}]});
    let file = crate::model::Section {
        title: "x.json".into(),
        kind: "blob".into(),
        order: 0,
        parent: None,
        raw: references.to_string(),
        hash: "x".into(),
        lines: [0, 0],
        reflected: None,
    };
    let file = DocRecord {
        content_hash: "x".into(),
        sections: BTreeMap::from([("/".into(), file)]),
        coverage: BTreeMap::new(),
    };
    s.docs.insert("x.json".into(), file);
    let kind = store::CHANGE_SECTION_DIRTY;
    record(
        &mut s,
        1,
        kind,
        "x.json#/",
        "section",
        json!({"changed": 1}),
    );

    let mut b = derive(&s);
    let docs = |batches: &[Batch]| -> Vec<String> {
        let names = batches.iter().map(|b| b.locality.replace("doc ", ""));
        names.collect()
    };
    assert_eq!(docs(&b.batches), ["a.md", "b.md", "c.md", "d.md", "x.json"]);
    let join = |b: &Board, from: usize, in_build: bool, apart: &str| {
        let (first, others) = b.batches[from..].split_first().unwrap();
        let apart = |batch: &Batch| docs(std::slice::from_ref(batch)) == [apart];
        let (joined, left) = b.joined(&s, first, others.to_vec(), in_build, &apart);
        assert_eq!((&joined.id, joined.tier), (&first.id, first.tier));
        let goals = left.iter().chain([&joined]).map(|batch| batch.goals.len());
        assert_eq!(goals.sum::<usize>(), b.batches[from..].len());
        (docs(&[joined]).remove(0), docs(&left))
    };
    let left = |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
    let all = ("a.md, c.md, d.md, x.json".to_string(), left(&["b.md"]));
    assert_eq!(join(&b, 0, true, ""), all);
    // A conversation opens a whole file in a batch of its own.
    let all = ("a.md, c.md, d.md".to_string(), left(&["b.md", "x.json"]));
    assert_eq!(join(&b, 0, false, ""), all);
    // One that has to stay apart does not join, and takes nothing along.
    let others = ("a.md, d.md, x.json".to_string(), left(&["b.md", "c.md"]));
    assert_eq!(join(&b, 0, true, "c.md"), others);
    let alone = ("c.md".to_string(), left(&["d.md", "x.json"]));
    assert_eq!(join(&b, 2, true, "c.md"), alone);
    // One session has one executor.
    b.batches[3].executor = Some("other".into());
    let same = ("a.md, c.md, x.json".to_string(), left(&["b.md", "d.md"]));
    assert_eq!(join(&b, 0, true, ""), same);
}

#[test]
fn mixed_judgment_and_retrace_work_has_separate_commit_boundaries() {
    let mut store = settled_store();
    store.status.generation += 1;
    let generation = store.status.generation;
    let ids: Vec<String> = store.graph.entities.keys().cloned().collect();
    for id in ids {
        record(
            &mut store,
            generation,
            store::CHANGE_ENTITY,
            &id,
            "definition",
            json!({}),
        );
    }
    let reqs: Vec<String> = store.graph.requirements.keys().cloned().collect();
    for id in reqs {
        record(
            &mut store,
            generation,
            store::CHANGE_REQ_REVISED,
            &id,
            "fields",
            json!({}),
        );
    }
    let mut board = derive(&store);
    board.goals = [
        ("rejudge-pair", "req:a~req:b"),
        ("review-entity", "ent:a"),
        ("retrace", "view:a"),
        ("rejudge-pair", "req:c~req:d"),
    ]
    .into_iter()
    .map(|(kind, target)| Goal {
        id: format!("g:{kind}:{target}"),
        kind: kind.into(),
        target: target.into(),
        class: "compile".into(),
        mandatory: true,
        ..Default::default()
    })
    .collect();
    board.readiness = board
        .goals
        .iter()
        .map(|g| (g.id.clone(), Ready::Ready))
        .collect();
    let batches = board.form_batches(&store, &project_for(&store));
    assert_eq!(batches.len(), 3);
    for batch in &batches {
        let batch_kinds: BTreeSet<_> = batch
            .goals
            .iter()
            .map(|id| board.goal(id).unwrap().kind.as_str())
            .collect();
        assert_eq!(
            batch_kinds.len(),
            1,
            "mixed commit boundary: {:?}",
            batch_kinds
        );
    }
    assert!(
        batches.iter().any(|b| b.goals.len() == 2),
        "same-kind goals still batch"
    );
}

// Pairs batch by closeness, whatever their age. A looser batch never counts as newer than a
// closer one, so a review with newer evidence goes before both. At the same age the pairs go
// first. Mirrors docs/compiler/reconciler.md#batch-order.
#[test]
fn the_closest_pairs_go_first() {
    let mut store = Store::default();
    // One pair fills a batch.
    let long = "The till rings. ".repeat(3_000);
    for id in ["req:a", "req:b", "req:c", "req:d"] {
        let requirement = Requirement {
            statement: long.clone(),
            entities: vec!["ent:till".into()],
            ..Default::default()
        };
        store.graph.requirements.insert(id.into(), requirement);
    }
    let goals = [
        ("rejudge-pair", "req:a~req:b", 9, 60),
        ("rejudge-pair", "req:c~req:d", 3, 90),
        ("review-entity", "ent:till", 5, 0),
    ];
    let mut board = derive(&store);
    board.goals.clear();
    board.readiness.clear();
    board.closeness.clear();
    for (kind, target, age, score) in goals {
        let goal = Goal {
            id: format!("g:{kind}:{target}"),
            kind: kind.into(),
            target: target.into(),
            class: "compile".into(),
            mandatory: true,
            ..Default::default()
        };
        board.readiness.insert(goal.id.clone(), Ready::Ready);
        board.ages.insert(goal.id.clone(), age);
        if kind == "rejudge-pair" {
            board.closeness.insert(goal.id.clone(), score);
        }
        board.goals.push(goal);
    }
    let order = |board: &Board| -> Vec<String> {
        let batches = board.form_batches(&store, &project_for(&store));
        batches.iter().map(|b| b.goals.join(" ")).collect()
    };
    let (close, loose) = ("g:rejudge-pair:req:c~req:d", "g:rejudge-pair:req:a~req:b");
    let review = "g:review-entity:ent:till";
    assert_eq!(order(&board), [review, close, loose]);
    board.ages.insert(review.into(), 3);
    assert_eq!(order(&board), [close, loose, review]);
}
