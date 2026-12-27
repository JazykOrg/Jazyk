use super::*;

// Mirrors docs/compiler/goals/reconcile-section.md#created-when: a bare heading's
// dirt derives no goal, the sections with a body derive theirs.
#[test]
fn a_dirty_bare_heading_derives_no_reconcile_goal() {
    let mut s = Store::default();
    let text = "# Backend\n\n## API Endpoints\n\n## Database\n\nThe backend uses PostgreSQL.\n";
    s.docs.insert(
        "backend.md".into(),
        crate::model::DocRecord {
            content_hash: crate::model::hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: Default::default(),
        },
    );
    let mut batch = store::RecordBatch::new(1);
    for sec in ["/backend", "/backend/api-endpoints", "/backend/database"] {
        batch.push(
            0,
            store::CHANGE_SECTION_DIRTY,
            &format!("backend.md#{}", sec),
            "edit",
            json!({"added": 1}),
        );
    }
    for r in batch.records() {
        s.status.record_change(r.clone());
    }
    s.status.generation = 1;
    let goals = ReconcileSection.derive_goals(&s, &gen_settings());
    let targets: Vec<&str> = goals.iter().map(|g| g.target.as_str()).collect();
    assert_eq!(
        targets,
        vec!["backend.md#/backend/database"],
        "{:?}",
        targets
    );
}

// Mirrors docs/compiler/compilation.md#coverage: a code block follows its parent's
// coverage; a diagram owes its own.
#[test]
fn a_code_block_section_owes_no_coverage_of_its_own() {
    let text = "# Doc\n\nprose\n\n```rust\nfn main() {}\n```\n\n```plantuml\n@startuml\nA -> B\n@enduml\n```\n";
    let sections = crate::md::parse_sections(text);
    let block = sections
        .values()
        .find(|s| s.kind == "code-block")
        .expect("code-block");
    assert!(!section_has_body(block));
    let diagram = sections
        .values()
        .find(|s| s.kind == "diagram")
        .expect("diagram");
    assert!(section_has_body(diagram));
    // A preamble's whole text is its body: one line of prose before the first
    // heading owes its mark; a heading alone owes none.
    let sections = crate::md::parse_sections("The system shall respond.\n\n# Doc\n");
    assert_eq!(sections["/"].kind, "preamble");
    assert!(section_has_body(&sections["/"]));
    assert_eq!(sections["/doc"].kind, "root");
    assert!(!section_has_body(&sections["/doc"]));
}

// The one-pass linked subjects list what the per-document scan lists, for every
// document, in its order: one entry per entity through its first linking mention,
// the requirement quotes after, twelve at most.
#[test]
fn linked_subjects_match_the_per_document_scan() {
    let mut s = Store::default();
    let ent = |name: &str, mentions: &[(&str, &str)]| Entity {
        name: name.into(),
        mentions: mentions
            .iter()
            .map(|(d, q)| SourceRef {
                doc: d.to_string(),
                section: "/x".into(),
                quote: q.to_string(),
            })
            .collect(),
        ..Default::default()
    };
    // Order links to orders.md twice (the first mention counts), Cart links to
    // both, Stock names nothing it links, Ledger is linked only through a quote.
    s.graph.entities.insert(
        "ent:order".into(),
        ent(
            "Order",
            &[
                ("a.md", "An [Order](orders.md) is placed."),
                ("b.md", "The [Order](orders.md) again."),
            ],
        ),
    );
    s.graph.entities.insert(
        "ent:cart".into(),
        ent(
            "Cart",
            &[(
                "a.md",
                "The [Cart](cart.md) feeds the [order flow](orders.md).",
            )],
        ),
    );
    s.graph.entities.insert(
        "ent:stock".into(),
        ent("Stock", &[("a.md", "See [inventory](stock.md).")]),
    );
    s.graph.entities.insert(
        "ent:ledger".into(),
        ent("Ledger", &[("orders.md", "Ledger")]),
    );
    s.graph.requirements.insert(
        "req:a-1".into(),
        Requirement {
            statement: "The ledger records every order.".into(),
            entities: vec!["ent:ledger".into(), "ent:order".into()],
            sources: vec![SourceRef {
                doc: "a.md".into(),
                section: "/a".into(),
                quote: "The Ledger records every [Order](orders.md).".into(),
            }],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:o-1".into(),
        Requirement {
            statement: "Stock is reserved.".into(),
            entities: vec!["ent:stock".into()],
            sources: vec![SourceRef {
                doc: "orders.md".into(),
                section: "/o".into(),
                quote: "[Stock](stock.md) is reserved.".into(),
            }],
            ..Default::default()
        },
    );
    for st in [
        s,
        crate::board::tests::settled_store(),
        crate::derive::tests::synthetic_store(120, 300),
    ] {
        let all = linked_subjects_all(&st);
        let mut docs: BTreeSet<String> = st.docs.keys().cloned().collect();
        docs.extend(all.keys().cloned());
        docs.extend([
            "orders.md".to_string(),
            "cart.md".to_string(),
            "stock.md".to_string(),
            "nope.md".to_string(),
        ]);
        for d in docs {
            assert_eq!(
                linked_subjects(&st, &d),
                linked_subjects_scan(&st, &d),
                "{}",
                d
            );
        }
    }
    let st = Store::default();
    assert!(linked_subjects_all(&st).is_empty());
}

// A criterion with a sentence of its own is a stale anchor of its section when the sentence
// goes. One on its requirement's sentence is named beside it, and owes a decision only when
// the requirement says something else now.
// Mirrors docs/compiler/goals/reconcile-section.md#created-when and #gate.
#[test]
fn a_criterion_whose_sentence_is_gone_opens_its_section() {
    let text = "# Bell\n\n## Ring\n\nThe bell rings twice at noon.\nE.g.: at 12:00 two strokes are heard in the yard.\n";
    let mut s = Store::default();
    let covered = crate::model::Coverage {
        state: "covered".into(),
        note: None,
        claimed_by: None,
    };
    s.docs.insert(
        "bell.md".into(),
        crate::model::DocRecord {
            content_hash: crate::model::hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: [("/bell/ring".to_string(), covered)].into(),
        },
    );
    let quote = |quote: &str| SourceRef {
        doc: "bell.md".into(),
        section: "/bell/ring".into(),
        quote: quote.into(),
    };
    let criterion = |requirement: &str, source: SourceRef| crate::model::Criterion {
        requirement: requirement.into(),
        statement: "At noon the yard hears the bell.".into(),
        source: Some(source),
        ..Default::default()
    };
    let requirement = |source: SourceRef| Requirement {
        statement: "The bell rings at noon.".into(),
        sources: vec![source],
        ..Default::default()
    };
    let ring = requirement(quote("The bell rings twice at noon."));
    s.graph.requirements.insert("req:ring".into(), ring);
    let own = quote("E.g.: at 12:00 two strokes are heard outside.");
    let case = criterion("req:ring", own.clone());
    s.graph.criteria.insert("crit:case".into(), case);
    let derived = |s: &Store| ReconcileSection.derive_goals(s, &gen_settings());
    let goals = derived(&s);
    assert_eq!(goals.len(), 1, "{goals:?}");
    assert_eq!(goals[0].change["staleAnchors"], json!(["crit:case"]));
    let hint = "stale crit:case \"At noon the yard hears the bell.\" was quoted \"E.g.: at 12:00 two strokes are heard outside.\", nearest now \"E.g.: at 12:00 two strokes are heard in the yard.\" (evidence for req:ring)";
    assert!(
        goals[0].hints.iter().any(|h| h == hint),
        "{:?}",
        goals[0].hints
    );

    let sections = ["/bell/ring".to_string()];
    let gate = |s: &Store, staged: &[Op], anchors: &[&str]| {
        let anchors: Vec<String> = anchors.iter().map(|a| a.to_string()).collect();
        untouched_stale(s, staged, &anchors, &[("bell.md", &sections)])
    };
    let reword = |id: &str| {
        let statement = "The yard hears two strokes at noon.";
        op(json!({"op": "update_criterion", "id": id, "statement": statement}))
    };
    let stands = quote("E.g.: at 12:00 two strokes are heard in the yard.");
    let anew = op(
        json!({"op": "place_anchor", "id": "crit:case", "from": own, "to": stands,
        "reevaluate": false}),
    );
    assert_eq!(gate(&s, &[], &["crit:case"]), vec!["crit:case"]);
    let worded = gate(&s, &[reword("crit:case")], &["crit:case"]);
    assert_eq!(worded, vec!["crit:case"], "its quote is still dead");
    assert!(gate(&s, &[anew], &["crit:case"]).is_empty());

    // Both on one sentence, which now names another number.
    let old = quote("The bell rings once at noon.");
    s.graph.criteria.remove("crit:case");
    s.graph.requirements.get_mut("req:ring").unwrap().sources = vec![old.clone()];
    let same = criterion("req:ring", old);
    s.graph.criteria.insert("crit:same".into(), same);
    let goals = derived(&s);
    assert_eq!(goals[0].change["staleAnchors"], json!(["req:ring"]));
    let named = |h: &String| h.ends_with("; the same sentence: crit:same");
    assert!(goals[0].hints.iter().any(named), "{:?}", goals[0].hints);
    let requote = |statement: Option<&str>| {
        let source = quote("The bell rings twice at noon.");
        op(
            json!({"op": "update_requirement", "id": "req:ring", "statement": statement,
            "source": source}),
        )
    };
    assert!(gate(&s, &[requote(None)], &["req:ring"]).is_empty());
    let twice = Some("The bell rings twice at noon.");
    assert_eq!(
        gate(&s, &[requote(twice)], &["req:ring"]),
        vec!["crit:same"]
    );
    let both = [requote(twice), reword("crit:same")];
    assert!(gate(&s, &both, &["req:ring"]).is_empty());
}

// A quoted attribute is no contract: a goal that stands names it, and none opens for it.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn an_attribute_whose_quote_is_gone_is_only_a_hint() {
    let text = "# Bell\n\n## Ring\n\nThe bell weighs ninety kilograms.\n";
    let mut s = Store::default();
    s.docs.insert(
        "bell.md".into(),
        crate::model::DocRecord {
            content_hash: crate::model::hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: Default::default(),
        },
    );
    let weight = crate::model::Attribute {
        name: "weight".into(),
        r#type: None,
        value: Some("80 kg".into()),
        provenance: Provenance::Quote(SourceRef {
            doc: "bell.md".into(),
            section: "/bell/ring".into(),
            quote: "The bell weighs eighty kilograms.".into(),
        }),
    };
    let bell = Entity {
        name: "Bell".into(),
        attributes: vec![weight],
        ..Default::default()
    };
    s.graph.entities.insert("ent:bell".into(), bell);
    let goals = ReconcileSection.derive_goals(&s, &gen_settings());
    let hint = "attribute weight of ent:bell was quoted \"The bell weighs eighty kilograms.\", nearest now \"The bell weighs ninety kilograms.\"";
    assert!(
        goals[0].hints.iter().any(|h| h == hint),
        "{:?}",
        goals[0].hints
    );
    let covered = crate::model::Coverage {
        state: "covered".into(),
        note: None,
        claimed_by: None,
    };
    let doc = s.docs.get_mut("bell.md").unwrap();
    doc.coverage.insert("/bell/ring".into(), covered);
    assert!(ReconcileSection
        .derive_goals(&s, &gen_settings())
        .is_empty());
}

// The quote of an attribute is renewed with its sentence, so only a hint shows that the
// attribute goes by a word the documents gave up.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn a_name_the_documents_gave_up_is_a_hint() {
    let attribute = |name: &str| crate::model::Attribute {
        name: name.into(),
        r#type: None,
        value: None,
        provenance: Provenance::Derived {
            from: vec!["req:x".into()],
            reasoning: "seen in a statement".into(),
        },
    };
    let named = |name: &str, alias: &str, attributes: Vec<crate::model::Attribute>| Entity {
        name: name.into(),
        aliases: vec![alias.into()],
        attributes,
        ..Default::default()
    };
    let hints = |more: &str| {
        let text = format!(
            "# Event\n\n## Notice\n\nThe notice is ten minutes.\n\n## List\n\nIt shows the notice.\n{more}"
        );
        let mut s = Store::default();
        s.docs.insert(
            "event.md".into(),
            crate::model::DocRecord {
                content_hash: crate::model::hash_hex(&text),
                sections: crate::md::parse_sections(&text),
                coverage: Default::default(),
            },
        );
        let event = named("Event", "Lead time event", vec![attribute("lead time")]);
        s.graph.entities.insert("ent:event".into(), event);
        let lead = named("Lead Times", "Head start", Vec::new());
        s.graph.entities.insert("ent:lead".into(), lead);
        let other = named("Snooze", "Later", vec![attribute("length")]);
        s.graph.entities.insert("ent:snooze".into(), other);
        let mut batch = store::RecordBatch::new(1);
        for (section, line) in [
            ("list", "It shows the lead time."),
            ("notice", "The lead time is ten minutes."),
        ] {
            batch.push(
                0,
                store::CHANGE_SECTION_DIRTY,
                &format!("event.md#/event/{section}"),
                "edit",
                json!({"added": 1, "removed": 1, "removedLines": [line]}),
            );
        }
        for r in batch.records() {
            s.status.record_change(r.clone());
        }
        s.status.generation = 1;
        let goals = ReconcileSection.derive_goals(&s, &gen_settings());
        let lines = goals.iter().flat_map(|g| {
            let hints = g.hints.iter().filter(|h| h.starts_with("no document says"));
            hints.map(|h| (g.target.clone(), h.clone()))
        });
        lines.collect::<Vec<_>>()
    };
    let lines = hints("");
    assert_eq!(lines.len(), 2, "{lines:?}");
    for ((target, hint), goes_by) in lines.iter().zip([
        "\"Lead Times\" any more, and ent:lead still goes by it",
        "\"lead time\" any more, and an attribute of ent:event still goes by it",
    ]) {
        assert_eq!(target, "event.md#/event/list");
        assert!(hint.contains(goes_by), "{hint}");
    }
    // Any other section that says it keeps the name alive, also in the plural.
    assert_eq!(hints("\n## Past\n\nLead times were longer once.\n"), []);
}
