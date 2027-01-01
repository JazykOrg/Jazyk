use super::*;

fn concept_store() -> Store {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    seed_doc(
        &mut s,
        "a.md",
        "# A\nThe background is blue. Use #1E40AF for it.\n",
    );
    seed_doc(&mut s, "b.md", "# B\nThe background uses #1E40AF.\n");
    s.graph
        .entities
        .insert("ent:cart".into(), Entity::default());
    s
}
fn concept() -> Requirement {
    let mut r = seeded_req("a.md", "The background uses #1E40AF.");
    r.sources = vec![mention(
        "a.md",
        "/a",
        "The background is blue. Use #1E40AF for it.",
    )];
    r
}

#[test]
fn requirement_sources_union_on_retry_and_preserve_statement_hash() {
    let mut s = concept_store();
    let mut r = concept();
    s.graph
        .requirements
        .insert("req:background".into(), r.clone());
    let hash = v5::statement_hash(&r.statement);
    let before = v5::entity_fact_hash(&s, "ent:cart");
    r.sources = vec![mention("b.md", "/b", "The background uses #1E40AF.")];
    let report = s.apply(
        vec![Op::CreateRequirement {
            id: "req:retry".into(),
            requirement: r.clone(),
        }],
        &session(),
    );
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(s.graph.requirements.len(), 1);
    assert_eq!(s.graph.requirements["req:background"].sources.len(), 2);
    assert_eq!(
        hash,
        v5::statement_hash(&s.graph.requirements["req:background"].statement)
    );
    assert_ne!(before, v5::entity_fact_hash(&s, "ent:cart"));
    s.apply(
        vec![Op::CreateRequirement {
            id: "req:retry".into(),
            requirement: r,
        }],
        &session(),
    );
    assert_eq!(s.graph.requirements["req:background"].sources.len(), 2);
}

#[test]
fn update_requirement_replaces_section_sources_in_the_first_matching_slot() {
    const ID: &str = "req:background";
    let mut s = concept_store();
    seed_doc(
        &mut s,
        "a.md",
        concat!(
            "# A\nThe background is blue. Use #1E40AF for it.\n",
            "The background color is #1E40AF.\n",
            "Set the background to #1E40AF.\n\n",
            "## Preview\nThe preview background uses #1E40AF.\n\n",
            "## Print\nThe print background uses #1E40AF.\n",
        ),
    );
    seed_doc(
        &mut s,
        "b.md",
        "# A\nThe background uses #1E40AF.\nThe palette sets the background to #1E40AF.\n",
    );

    let prefix = mention("b.md", "/a", "The background uses #1E40AF.");
    let preview = mention("a.md", "/a/preview", "The preview background uses #1E40AF.");
    let mut requirement = concept();
    requirement.sources.insert(0, prefix.clone());
    requirement.sources.extend([
        preview.clone(),
        mention("a.md", "/a", "The background color is #1E40AF."),
    ]);
    assert!(requirement.sources.iter().all(|src| s.quote_locates(
        &src.doc,
        &src.section,
        &src.quote
    )));
    let report = s.apply(
        vec![Op::CreateRequirement {
            id: ID.into(),
            requirement,
        }],
        &session(),
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    let mut s = Store::load(&s.out);

    let replacement = mention("a.md", "/a", "Set the background to #1E40AF.");
    let print = mention("a.md", "/a/print", "The print background uses #1E40AF.");
    let replaced = vec![prefix, replacement.clone(), preview];
    let mut appended = replaced.clone();
    appended.push(print.clone());
    let primary = mention("b.md", "/a", "The palette sets the background to #1E40AF.");
    let mut primary_replaced = appended.clone();
    primary_replaced[0] = primary.clone();
    for (step, source, expected) in [
        (
            "replace and coalesce",
            replacement.clone(),
            replaced.clone(),
        ),
        ("retry the exact source", replacement, replaced),
        ("append a new section", print, appended),
        ("replace the primary source", primary, primary_replaced),
    ] {
        assert!(s.quote_locates(&source.doc, &source.section, &source.quote));
        let report = s.apply(
            vec![Op::UpdateRequirement {
                id: ID.into(),
                statement: None,
                entities: None,
                edges: None,
                transition: None,
                clear_transition: false,
                source: Some(source),
                provenance: None,
            }],
            &session(),
        );
        assert!(report.skipped.is_empty(), "{step}: {:?}", report.skipped);
        s = Store::load(&s.out);
        assert_eq!(s.graph.requirements[ID].sources, expected, "{step}");
    }
}

#[test]
fn requirement_partial_source_removal_preserves_concept_until_last_location() {
    let mut s = concept_store();
    let mut r = concept();
    let a = r.sources[0].clone();
    let b = mention("b.md", "/b", "The background uses #1E40AF.");
    r.sources.push(b.clone());
    s.graph.requirements.insert("req:background".into(), r);
    s.apply(
        vec![Op::RemoveRequirementSource {
            id: "req:background".into(),
            source: a,
            reason: "sentence removed".into(),
        }],
        &session(),
    );
    assert_eq!(
        s.graph.requirements["req:background"].sources,
        vec![b.clone()]
    );
    s.apply(
        vec![Op::RemoveRequirementSource {
            id: "req:background".into(),
            source: b,
            reason: "last sentence removed".into(),
        }],
        &session(),
    );
    assert!(!s.graph.requirements.contains_key("req:background"));
}

#[test]
fn requirement_each_location_participates_in_staleness_and_sweep() {
    let mut s = concept_store();
    let mut r = concept();
    r.sources
        .push(mention("b.md", "/b", "The background uses #1E40AF."));
    s.graph.requirements.insert("req:background".into(), r);
    s.docs
        .get_mut("b.md")
        .unwrap()
        .sections
        .get_mut("/b")
        .unwrap()
        .raw = "The background is red.".into();
    assert_eq!(s.stale_extras("b.md").0, vec!["req:background"]);
    let goals = crate::goals::kind("reconcile-section")
        .unwrap()
        .derive_goals(&s, &crate::gen::GenSettings::from_out(&s.out));
    let scopes: Vec<_> = goals
        .iter()
        .map(crate::tools::GoalScope::from_goal)
        .collect();
    assert!(scopes
        .iter()
        .any(|g| g.doc.as_deref() == Some("b.md")
            && g.stale_anchors.contains(&"req:background".into())));
    assert!(!scopes
        .iter()
        .any(|g| g.doc.as_deref() == Some("a.md")
            && g.stale_anchors.contains(&"req:background".into())));

    s.docs.remove("b.md");
    s.gc();
    assert_eq!(s.graph.requirements["req:background"].sources.len(), 1);
    let back = Store::load(&s.out);
    assert_eq!(back.graph.requirements["req:background"].sources.len(), 1);
}

#[test]
fn requirement_duplicate_merge_redirects_and_reparents_criteria() {
    let mut s = concept_store();
    s.graph.requirements.insert("req:a".into(), concept());
    let mut b = concept();
    b.sources = vec![mention("b.md", "/b", "The background uses #1E40AF.")];
    s.graph.requirements.insert("req:b".into(), b);
    s.graph.criteria.insert(
        "crit:b".into(),
        Criterion {
            requirement: "req:b".into(),
            statement: "The rendered pixel is #1E40AF.".into(),
            provenance: Some(Provenance::Derived {
                from: vec!["req:b".into()],
                reasoning: "observable color".into(),
            }),
            ..Default::default()
        },
    );
    let report = s.apply(
        vec![Op::MergeRequirements {
            keep: "req:a".into(),
            absorb: "req:b".into(),
            reason: "same color obligation".into(),
        }],
        &session(),
    );
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(s.resolve_id("req:b"), "req:a");
    assert_eq!(s.graph.requirements["req:a"].sources.len(), 2);
    assert_eq!(s.graph.criteria["crit:b"].requirement, "req:a");
}

#[test]
fn requirement_merge_preserves_word_only_exclusions() {
    let mut s = concept_store();
    s.graph.requirements.insert("req:kept".into(), concept());
    s.graph.requirements.insert("req:detail".into(), concept());
    let mut absorbed = concept();
    absorbed.sources = vec![mention("b.md", "/b", "The background uses #1E40AF.")];
    absorbed.entities = vec!["ent:old-palette".into()];
    s.graph.requirements.insert("req:absorbed".into(), absorbed);
    s.redirect("ent:old-palette", "ent:palette");
    s.redirect("req:old", "req:absorbed");

    let cases: [(&str, &[&str], &[&str]); 6] = [
        (
            "ent:background",
            &["req:absorbed", "req:detail"],
            &["req:detail", "req:kept"],
        ),
        ("ent:keeper-only", &["req:kept"], &["req:kept"]),
        ("ent:both", &["req:absorbed", "req:kept"], &["req:kept"]),
        ("ent:cart", &["req:absorbed", "req:detail"], &["req:detail"]),
        ("ent:palette", &["req:detail", "req:kept"], &["req:detail"]),
        (
            "ent:unrelated",
            &["req:detail", "req:old"],
            &["req:detail", "req:old"],
        ),
    ];
    for &(id, before, _) in &cases {
        let mut e = entity(id.strip_prefix("ent:").unwrap());
        e.not_about = before.iter().map(|rid| (*rid).into()).collect();
        s.graph.entities.insert(id.into(), e);
    }
    assert_eq!(
        crate::goals::unreferenced_statements(&s, "ent:background"),
        vec![("req:kept".to_string(), concept().statement)]
    );

    let report = s.apply(
        vec![Op::MergeRequirements {
            keep: "req:kept".into(),
            absorb: "req:absorbed".into(),
            reason: "same color obligation".into(),
        }],
        &session(),
    );
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert!(!report.touched_entities.contains("ent:background"));

    let persisted = Store::load(&s.out);
    for store in [&s, &persisted] {
        for &(id, _, expected) in &cases {
            assert_eq!(
                store.graph.entities[id].not_about.as_slice(),
                expected,
                "{id}"
            );
        }
        assert!(crate::goals::unreferenced_statements(store, "ent:background").is_empty());
    }
}

#[test]
fn requirement_v5_single_source_loads_and_serializes_only_sources() {
    let r: Requirement = serde_norway::from_str("statement: Color is blue\nentities: []\nsource: {doc: a.md, section: /a, quote: Color is blue}\n").unwrap();
    assert_eq!(r.sources.len(), 1);
    let yaml = serde_norway::to_string(&r).unwrap();
    assert!(yaml.contains("sources:"));
    assert!(!yaml.contains("\nsource:"));
    assert_eq!(STORE_VERSION, 7);
    assert!(readable_version(6));
    assert!(!readable_version(5));
}

#[test]
fn requirement_consolidation_gc_derives_a_cluster() {
    let mut s = concept_store();
    s.graph.requirements.insert("req:a".into(), concept());
    s.graph.requirements.insert("req:b".into(), concept());
    let goals = crate::goals::kind("consolidate-requirements")
        .unwrap()
        .derive_goals(&s, &crate::gen::GenSettings::from_out(&s.out));
    assert_eq!(goals.len(), 1);
    assert!(!goals[0].mandatory);
    assert_eq!(goals[0].class, "gc");
    assert_eq!(goals[0].change["requirements"].as_array().unwrap().len(), 2);
}

#[test]
fn requirement_consolidation_hard_limit_and_dirty_second_source_block_readiness() {
    let mut s = concept_store();
    let mut r = concept();
    r.sources
        .push(mention("b.md", "/b", "The background uses #1E40AF."));
    for i in 0..crate::limits::REQUIREMENT_CLUSTER_HARD {
        s.graph
            .requirements
            .insert(format!("req:color-{}", i), r.clone());
    }
    let goals = crate::goals::kind("consolidate-requirements")
        .unwrap()
        .derive_goals(&s, &crate::gen::GenSettings::from_out(&s.out));
    assert!(goals[0].mandatory);
    let mut batch = RecordBatch::new(1);
    batch.push(
        0,
        CHANGE_SECTION_DIRTY,
        "b.md#/b",
        "section",
        serde_json::json!({"doc":"b.md", "section":"/b"}),
    );
    for record in batch.records() {
        s.status.record_change(record.clone());
    }
    let project = crate::project::Project {
        out: s.out.clone(),
        ..Default::default()
    };
    let board = crate::board::Board::derive(&s, &project, &crate::control::Control::default());
    assert!(!crate::goals::kind("consolidate-requirements")
        .unwrap()
        .ready(&goals[0], &board)
        .is_ready());
}

#[test]
fn requirement_obligation_edit_invalidates_review_hash_without_source_edit() {
    let mut s = concept_store();
    s.graph.requirements.insert("req:color".into(), concept());
    let hash = v5::entity_fact_hash(&s, "ent:cart");
    s.graph.requirements.get_mut("req:color").unwrap().statement =
        "The background uses red.".into();
    assert_ne!(hash, v5::entity_fact_hash(&s, "ent:cart"));
}

#[test]
fn reconciling_one_stale_source_does_not_owe_other_documents() {
    let mut s = concept_store();
    let mut r = concept();
    let b = mention("b.md", "/b", "The background uses #1E40AF.");
    r.sources.push(b.clone());
    s.graph.requirements.insert("req:background".into(), r);
    for doc in ["a.md", "b.md"] {
        for sec in s.docs.get_mut(doc).unwrap().sections.values_mut() {
            sec.raw = "Removed.".into();
        }
    }
    let anchors = vec!["req:background".into()];
    let ops = vec![Op::RemoveRequirementSource {
        id: "req:background".into(),
        source: b,
        reason: "gone".into(),
    }];
    let sections = vec!["/b".into()];
    assert!(crate::goals::untouched_stale(&s, &ops, &anchors, &[("b.md", &sections)]).is_empty());
    assert_eq!(
        crate::goals::untouched_stale(&s, &ops, &anchors, &[]),
        anchors
    );
}

// Committed decisions hold this hash, so a project compiled by an older build keeps its
// reviews only while the value stays the same.
#[test]
fn the_fact_hash_of_an_entity_keeps_its_committed_value() {
    let mut s = concept_store();
    let named = |name: &str, parent: Option<&str>| Entity {
        name: name.into(),
        parent: parent.map(String::from),
        ..Default::default()
    };
    s.graph.entities = BTreeMap::from([
        ("ent:shop".into(), named("Shop", None)),
        ("ent:cart".into(), named("Cart", Some("ent:shop"))),
        ("ent:line".into(), named("Line", Some("ent:cart"))),
        ("ent:item".into(), named("Item", Some("ent:cart"))),
    ]);
    let cart = s.graph.entities.get_mut("ent:cart").unwrap();
    cart.aliases = vec!["Trolley".into(), "Basket".into()];
    cart.mentions = vec![
        mention("b.md", "/b", "A cart belongs to one shop."),
        // The source of a requirement, with another run of whitespace.
        mention(
            "a.md",
            "/a",
            "The background is\n  blue. Use #1E40AF for it.",
        ),
    ];
    let mut color = concept();
    color.entities = vec!["ent:cart".into(), "ent:cart".into(), "ent:line".into()];
    color.edges = vec![
        edge("ent:cart", "ent:line", Some("composition")),
        edge("ent:item", "ent:item", None),
    ];
    let mut paid = seeded_req("b.md", "A cart becomes an order.");
    paid.transition = Some(Transition {
        subject: "ent:cart".into(),
        from: "open".into(),
        to: "ordered".into(),
        trigger: None,
        guard: None,
    });
    let mut apart = seeded_req("b.md", "A line names an item.");
    apart.entities = vec!["ent:line".into()];
    apart.edges = vec![edge("ent:line", "ent:cart", None)];
    s.graph.requirements = BTreeMap::from([
        ("req:color".into(), color),
        ("req:paid".into(), paid),
        ("req:apart".into(), apart),
    ]);
    assert_eq!(v5::entity_fact_hash(&s, "ent:cart"), "5d9f0a173543cf0a");
}

fn edge(a: &str, b: &str, rel_type: Option<&str>) -> ReqEdge {
    ReqEdge {
        a: a.into(),
        b: b.into(),
        rel_type: rel_type.map(String::from),
        cardinality: None,
    }
}
