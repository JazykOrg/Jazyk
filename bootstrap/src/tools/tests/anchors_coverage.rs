use super::*;

// A section that yielded a statement cannot also state none of them.
#[test]
fn non_normative_contradicts_an_extracted_statement() {
    let mut t = session();
    t.dispatch(
        "upsert_requirement",
        &json!({

            "statement": "The Shopping Cart shall hold items a Customer intends to buy.",
            "entities": ["ent:customer"],
            "section": "/shop/cart",
            "quote": "The Shopping Cart holds items a Customer intends to buy."
        }),
    )
    .unwrap();
    let err = t
        .dispatch(
            "set_coverage",
            &json!({"section": "/shop/cart", "state": "non-normative", "note": "just facts"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "contradicts-extraction");
    assert!(err.message.contains("covered"), "{}", err.message);
    // The honest mark still goes through.
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    // A section that yielded nothing is still free to be non-normative.
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop", "state": "non-normative", "note": "navigation only"}),
    )
    .unwrap();
}

// A statement that the same batch deletes or moves away is no evidence against the mark.
// Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn a_statement_the_batch_deletes_leaves_its_section_free() {
    let quote = "The Shopping Cart holds items a Customer intends to buy.";
    let mut t = session();
    let stated = quoted_req(quote, &["ent:customer"], quote);
    let snapshot = std::sync::Arc::make_mut(&mut t.snapshot);
    let requirements = &mut snapshot.graph.requirements;
    requirements.insert("req:cart-1".into(), stated);
    let mark = json!({"section": "/shop/cart", "state": "non-normative", "note": "It leads on."});
    let refused = t.dispatch("set_coverage", &mark).unwrap_err();
    assert_eq!(refused.rule, "contradicts-extraction");
    let delete = json!({"id": "req:cart-1", "reason": "The section states nothing."});
    t.dispatch("delete_requirement", &delete).unwrap();
    t.dispatch("set_coverage", &mark).unwrap();
}

// A reply says what changed in the loaded set since the last one, and how much stands.
// Mirrors docs/compiler/context.md#rendering.
#[test]
fn a_reply_lists_only_the_lines_of_the_loaded_set_that_changed() {
    let mut t = session();
    let graph = &mut t.snapshot_mut().graph;
    for name in ["Shelf", "Till", "Door"] {
        let id = format!("ent:{}", name.to_lowercase());
        graph.entities.insert(id, plain(name));
    }
    t.dispatch("load", &json!({"target": "ent:shelf"})).unwrap();
    let mut load = |id: &str| {
        let v = t.dispatch("load", &json!({"target": id})).unwrap();
        v["status"].as_str().unwrap().to_string()
    };
    let status = load("ent:till");
    assert!(status.starts_with("## Loaded ("), "{status}");
    assert!(
        status.contains("- ent:till ") && !status.contains("- ent:shelf "),
        "{status}"
    );
    assert!(
        status.contains("1 more as before; graph_status renders them"),
        "{status}"
    );
    // The opening of a batch is a rendering too.
    t.loaded_shown();
    let note = json!({"id": "ent:door", "definition": "A Door opens."});
    let v = t.dispatch("update_entity", &note).unwrap();
    let status = v["status"].as_str().unwrap();
    assert!(!status.contains("ent:till"), "{status}");
}

// The listing renders the committed snapshot; a line a staged mutation touches
// says so (docs/compiler/context.md#the-loaded-set).
#[test]
fn staged_statement_is_noted_on_the_listing() {
    let mut t = session();
    t.dispatch("load", &json!({"target": "ent:customer"}))
        .unwrap();
    t.dispatch(
        "update_entity",
        &json!({"id": "ent:customer", "definition": "A Customer is a person who buys."}),
    )
    .unwrap();
    let status = t.dispatch("graph_status", &json!({})).unwrap()["status"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(status.contains("(staged: revised)"), "{}", status);
}

// Passing the statement statement as the quote is the common miscall; the rejection has to
// point at the existing anchor, not just repeat that the quote is absent.
#[test]
fn reanchor_rejection_names_the_existing_anchor() {
    let mut t = session();
    let id = t
        .dispatch(
            "upsert_requirement",
            &json!({

                "statement": "The Shopping Cart shall hold items a Customer intends to buy.",
                "entities": ["ent:customer"],
                "section": "/shop/cart",
                "quote": "The Shopping Cart holds items a Customer intends to buy."
            }),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let err = t
        .dispatch(
            "update_requirement",
            &json!({"id": id, "entities": ["ent:customer"], "section": "shop.md#/shop/cart",
                    "quote": "The Shopping Cart shall hold items a Customer intends to buy."}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "quote-not-found");
    assert!(
        err.message.contains("omit `section` and `quote`"),
        "{}",
        err.message
    );
    // Only-entities is the call that was meant, and it is accepted.
    t.dispatch(
        "update_requirement",
        &json!({"id": id, "entities": ["ent:customer"]}),
    )
    .unwrap();
}

#[test]
fn coverage_restage_replaces_earlier_mark() {
    let mut t = session();
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "non-normative", "note": "just prose"}),
    )
    .unwrap();
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    let marks: Vec<&Op> = t
        .staged
        .iter()
        .filter(|o| matches!(o, Op::SetCoverage { .. }))
        .collect();
    assert_eq!(marks.len(), 1);
    match marks[0] {
        Op::SetCoverage { state, .. } => assert_eq!(state, "covered"),
        _ => unreachable!(),
    }
}

#[test]
fn done_rejects_untouched_stale_anchor() {
    let mut t = session_with_stale_anchor();
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    let goal = "g:reconcile-section:shop.md#/shop/cart";
    let err = t
        .dispatch(
            "mark_goal_done",
            &json!({"goal": goal, "justification": "Covered."}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "stale-anchor");
    assert!(
        err.message.contains("req:shop-1"),
        "names the anchor: {}",
        err.message
    );
    // Failing the goal does not let the batch commit around the anchor.
    t.dispatch(
        "mark_goal_failed",
        &json!({"goal": goal, "reason": "cannot decide the anchor"}),
    )
    .unwrap();
    let err = t
        .dispatch("done", &json!({"summary": "covered around the anchor"}))
        .unwrap_err();
    assert_eq!(err.rule, "stale-anchor");
}

#[test]
fn stale_anchor_satisfied_by_delete() {
    let mut t = session_with_stale_anchor();
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    t.dispatch(
        "delete_requirement",
        &json!({"id": "req:shop-1", "reason": "the document dropped the statement"}),
    )
    .unwrap();
    t.dispatch(
        "mark_goal_done",
        &json!({"goal": "g:reconcile-section:shop.md#/shop/cart", "justification": "The fact is gone; deleted the anchor."}),
    )
    .unwrap();
    t.dispatch("done", &json!({"summary": "anchor deleted"}))
        .unwrap();
    assert!(t.done.is_some());
}

#[test]
fn stale_anchor_satisfied_by_same_statement_reupsert() {
    let mut t = session_with_stale_anchor();
    // Same statement, fresh verbatim quote: the natural key resolves at stage time
    // and the model sees the anchor's id, not a misleading fresh one.
    let v = t
        .dispatch(
            "upsert_requirement",
            &json!({ "statement": "The Shopping Cart shall hold items a Customer intends to buy.", "entities": ["ent:shopping-cart"], "section": "/shop/cart", "quote": "The Shopping Cart keeps items a Customer intends to buy."}),
        )
        .unwrap();
    assert_eq!(v["id"], "req:shop-1");
    assert_eq!(v["updated"], true);
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    t.dispatch(
        "mark_goal_done",
        &json!({"goal": "g:reconcile-section:shop.md#/shop/cart", "justification": "Re-recorded on the anchor."}),
    )
    .unwrap();
    t.dispatch("done", &json!({"summary": "re-anchored"}))
        .unwrap();
    assert!(t.done.is_some());
}

#[test]
fn stale_anchor_reworded_statement_resolves_to_the_anchor() {
    let mut t = session_with_stale_anchor();
    // The statement was reworded (it subsumes the anchor's) and the old quote no
    // longer locates: the upsert lands on the anchor's id, updating in place.
    let v = t
        .dispatch(
            "upsert_requirement",
            &json!({ "statement": "The Shopping Cart shall hold items.", "entities": ["ent:shopping-cart"], "section": "/shop/cart", "quote": "The Shopping Cart keeps items a Customer intends to buy."}),
        )
        .unwrap();
    assert_eq!(v["id"], "req:shop-1");
    assert_eq!(v["updated"], true);
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    t.dispatch(
        "mark_goal_done",
        &json!({"goal": "g:reconcile-section:shop.md#/shop/cart", "justification": "Reworded onto the anchor."}),
    )
    .unwrap();
    t.dispatch("done", &json!({"summary": "re-anchored reworded"}))
        .unwrap();
    assert!(t.done.is_some());
}

fn align_session() -> ToolSession {
    let mut s = Store::default();
    let text = "# Shop\nintro\n\n## Basket\nThe Basket keeps items a Customer intends to buy.\nItems stay until checkout.\n";
    s.docs.insert(
        "shop.md".into(),
        DocRecord {
            content_hash: hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: BTreeMap::new(),
        },
    );
    s.graph.entities.insert(
        "ent:basket".into(),
        Entity {
            name: "Basket".into(),
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:shop-1".into(),
        Requirement {
            statement: "The Basket shall keep items until checkout.".into(),
            entities: vec!["ent:basket".into()],
            edges: Vec::new(),
            sources: vec![SourceRef {
                doc: "shop.md".into(),
                section: "/shop/cart".into(),
                quote: "Items stay until checkout.".into(),
            }],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:shop-2".into(),
        Requirement {
            statement: "The Basket shall hold items a Customer intends to buy.".into(),
            entities: vec!["ent:basket".into()],
            edges: Vec::new(),
            sources: vec![SourceRef {
                doc: "shop.md".into(),
                section: "/shop/cart".into(),
                quote: "The Cart holds items a Customer intends to buy.".into(),
            }],
            ..Default::default()
        },
    );
    let candidate = |locates: bool| crate::model::AnchorCandidate {
        section: "shop.md#/shop/basket".into(),
        similarity: if locates { 1.0 } else { 0.8 },
        quote_locates: locates,
        nearest: (!locates)
            .then(|| "The Basket keeps items a Customer intends to buy.".to_string()),
        excerpt: String::new(),
    };
    s.status.alignment.push(crate::model::DocAlignment {
        doc: "shop.md".into(),
        changes: vec![],
        proposals: vec![
            crate::model::AnchorProposal {
                anchor: "req:shop-1".into(),
                from: "shop.md#/shop/cart".into(),
                quote: "Items stay until checkout.".into(),
                excerpt: String::new(),
                candidates: vec![candidate(true)],
            },
            crate::model::AnchorProposal {
                anchor: "req:shop-2".into(),
                from: "shop.md#/shop/cart".into(),
                quote: "The Cart holds items a Customer intends to buy.".into(),
                excerpt: String::new(),
                candidates: vec![candidate(false)],
            },
        ],
    });
    let goal = Goal {
        id: "g:place-anchors:shop.md".into(),
        kind: "place-anchors".into(),
        mandatory: true,
        target: "shop.md".into(),
        change: json!({"anchors": ["req:shop-1", "req:shop-2"]}),
        ..Default::default()
    };
    ToolSession::new(
        s,
        WorkScope::for_batch("b0-1", std::slice::from_ref(&goal)),
        64,
        24_000,
    )
}

// The reply and the entry an agent copies from name these fields otherwise.
// Mirrors docs/compiler/tools.md#validation-and-errors.
#[test]
fn a_field_goes_by_the_name_an_agent_copies_too() {
    let mut s = align_session();
    let placed = json!({"anchor": "req:shop-1", "section": "/shop/basket", "reevaluate": false});
    s.dispatch("place_anchor", &placed).unwrap();
    s.dispatch("orphan_anchor", &json!({"anchor": "req:shop-2"}))
        .unwrap();
    assert_eq!(s.staged.len(), 2);

    let mut t = session();
    let mark = json!({"section": "/shop", "coverage": "non-normative", "note": "navigation only"});
    t.dispatch("set_coverage", &mark).unwrap();
    // The field's own name wins, and another tool knows no such name.
    let both = json!({"section": "/shop", "coverage": "covered", "state": "non-normative", "note": "navigation only"});
    t.dispatch("set_coverage", &both).unwrap();
    let states = t.staged.iter().filter_map(|op| match op {
        Op::SetCoverage { state, .. } => Some(state.as_str()),
        _ => None,
    });
    assert_eq!(states.collect::<Vec<_>>(), ["non-normative"]);
    assert!(t
        .dispatch("load", &json!({"anchor": "ent:customer"}))
        .is_err());
}

#[test]
fn align_done_rejects_an_undecided_proposal() {
    let mut s = align_session();
    s.dispatch(
        "place_anchor",
        &json!({"id": "req:shop-1", "section": "/shop/basket", "reevaluate": false}),
    )
    .unwrap();
    let err = s
        .dispatch(
            "mark_goal_done",
            &json!({"goal": "g:place-anchors:shop.md", "justification": "Both proposals decided."}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "undecided-proposal");
    assert!(err.message.contains("req:shop-2"));
    let err = s.dispatch("done", &json!({"summary": "x"})).unwrap_err();
    assert_eq!(err.rule, "open-goal");
    s.dispatch("orphan_anchor", &json!({"id": "req:shop-2"}))
        .unwrap();
    s.dispatch(
        "mark_goal_done",
        &json!({"goal": "g:place-anchors:shop.md", "justification": "Both proposals decided."}),
    )
    .unwrap();
    assert!(s.dispatch("done", &json!({"summary": "x"})).is_ok());
    assert_eq!(s.staged.len(), 2);
}

// The last decision about an anchor counts. Two of them in one changeset once made `done`
// refuse the whole batch. Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn a_placement_can_be_decided_again() {
    let mut s = align_session();
    let place =
        |again: bool| json!({"id": "req:shop-1", "section": "/shop/basket", "reevaluate": again});
    let other = json!({"id": "req:shop-2"});
    s.dispatch("orphan_anchor", &other).unwrap();
    s.dispatch("place_anchor", &place(true)).unwrap();
    s.dispatch("place_anchor", &place(false)).unwrap();
    assert_eq!(s.staged.len(), 2);
    assert!(
        matches!(&s.staged[1], Op::PlaceAnchor { id, reevaluate: false, .. } if id == "req:shop-1")
    );
    s.dispatch("orphan_anchor", &json!({"id": "req:shop-1"}))
        .unwrap();
    assert!(matches!(
        &s.staged[..],
        [Op::OrphanAnchor { .. }, Op::OrphanAnchor { .. }]
    ));
}

// A proposal shows its place as one reference, and a caller copies that.
// Mirrors docs/compiler/goals/place-anchors.md#source-identity.
#[test]
fn the_source_of_a_placement_goes_by_either_reference() {
    for section in ["/shop/cart", "shop.md#/shop/cart"] {
        let mut s = align_session();
        let from =
            json!({"doc": "shop.md", "section": section, "quote": "Items stay until checkout."});
        let placed = json!({"id": "req:shop-1", "from": from, "section": "/shop/basket", "reevaluate": false});
        s.dispatch("place_anchor", &placed).unwrap();
        assert!(
            matches!(&s.staged[..], [Op::PlaceAnchor { from, .. }] if from.section == "/shop/cart"),
            "{section}"
        );
    }
}

// The placement it could decide lands, and the other one waits with the failed goal.
#[test]
fn a_failed_placement_goal_does_not_hold_up_its_batch() {
    let mut s = align_session();
    s.dispatch(
        "place_anchor",
        &json!({"id": "req:shop-1", "section": "/shop/basket", "reevaluate": false}),
    )
    .unwrap();
    s.dispatch(
        "mark_goal_failed",
        &json!({"goal": "g:place-anchors:shop.md",
                "reason": "Two sections could state the second one."}),
    )
    .unwrap();
    s.dispatch("done", &json!({"summary": "x"})).unwrap();
    assert_eq!(s.staged.len(), 1);
}

// Another edit can take the requirement of a proposal away while a batch lists it.
// Mirrors docs/compiler/goals/place-anchors.md#gate.
#[test]
fn a_proposal_that_is_not_pending_any_more_needs_no_decision() {
    let mut s = align_session();
    s.snapshot_mut().graph.requirements.remove("req:shop-2");
    for block in &mut s.snapshot_mut().status.alignment {
        block.proposals.retain(|p| p.anchor != "req:shop-2");
    }
    let err = s
        .dispatch("orphan_anchor", &json!({"id": "req:shop-2"}))
        .unwrap_err();
    assert_eq!(err.rule, "unknown-anchor");
    assert!(
        err.message.contains("nothing is left to decide"),
        "{}",
        err.message
    );
    let claim =
        json!({"goal": "g:place-anchors:shop.md", "justification": "Both proposals decided."});
    let err = s.dispatch("mark_goal_done", &claim).unwrap_err();
    assert!(
        err.message.contains("req:shop-1") && !err.message.contains("req:shop-2"),
        "{}",
        err.message
    );
    s.dispatch("orphan_anchor", &json!({"id": "req:shop-1"}))
        .unwrap();
    s.dispatch("mark_goal_done", &claim).unwrap();
    assert!(s.dispatch("done", &json!({"summary": "x"})).is_ok());
}

#[test]
fn place_anchor_gates_quote_and_section_and_rejects_strangers() {
    let mut s = align_session();
    let err = s
        .dispatch(
            "place_anchor",
            &json!({"id": "ent:basket", "section": "/shop/basket", "reevaluate": false}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "unknown-anchor");
    let err = s
        .dispatch(
            "place_anchor",
            &json!({"id": "req:shop-2", "section": "/shop/nowhere", "reevaluate": false}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "unknown-section");
    let err = s
        .dispatch("place_anchor", &json!({"id": "req:shop-2", "section": "/shop/basket", "quote": "not in the text", "reevaluate": false}))
        .unwrap_err();
    assert_eq!(err.rule, "quote-not-found");
    // Without a quote the old one rides along; the reply says it will not locate.
    let v = s
        .dispatch(
            "place_anchor",
            &json!({"id": "req:shop-2", "section": "/shop/basket", "reevaluate": false}),
        )
        .unwrap();
    assert_eq!(v["reevaluate"], true);
    // With the new sentence verbatim it is a clean relocation.
    let v = s
        .dispatch("place_anchor", &json!({"id": "req:shop-1", "section": "shop.md#/shop/basket", "quote": "Items stay until checkout.", "reevaluate": false}))
        .unwrap();
    assert_eq!(v["reevaluate"], false);
    assert!(matches!(&s.staged[1], Op::PlaceAnchor { to, .. } if to.section == "/shop/basket"));
}

// A relocated anchor flagged for re-evaluation owes the reconcile turn a decision
// even though its quote locates.
#[test]
fn reconcile_done_holds_a_flagged_anchor_whose_quote_locates() {
    let mut s = session();
    s.snapshot_mut().graph.requirements.insert(
        "req:shop-9".into(),
        Requirement {
            statement: "The Shopping Cart shall hold items a Customer intends to buy.".into(),
            entities: vec!["ent:shopping-cart".into()],
            edges: Vec::new(),
            sources: vec![SourceRef {
                doc: "shop.md".into(),
                section: "/shop/cart".into(),
                quote: "The Shopping Cart holds items a Customer intends to buy.".into(),
            }],
            ..Default::default()
        },
    );
    s.snapshot_mut().status.reevaluate.push("req:shop-9".into());
    s.scope
        .goals
        .retain(|g| g.sections == vec!["/shop/cart".to_string()]);
    s.scope.goals[0].stale_anchors.push("req:shop-9".into());
    s.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    let goal = "g:reconcile-section:shop.md#/shop/cart";
    let err = s
        .dispatch(
            "mark_goal_done",
            &json!({"goal": goal, "justification": "Covered."}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "stale-anchor");
    s.dispatch(
        "delete_requirement",
        &json!({"id": "req:shop-9", "reason": "meaning changed"}),
    )
    .unwrap();
    s.dispatch(
        "mark_goal_done",
        &json!({"goal": goal, "justification": "Re-judged and removed."}),
    )
    .unwrap();
    assert!(s.dispatch("done", &json!({"summary": "x"})).is_ok());
}

// `section` and `quote` replace the quote a criterion has, the one an earlier call of the
// same batch gave it too. Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn update_criterion_replaces_the_quote_of_a_quoted_criterion() {
    let mut t = session();
    let quote = |quote: &str| SourceRef {
        doc: "shop.md".into(),
        section: "/shop/cart".into(),
        quote: quote.into(),
    };
    let gone = quote("The cart keeps two items.");
    let items = "The Shopping Cart holds items a Customer intends to buy.";
    t.snapshot_mut().graph.requirements.insert(
        "req:shop-1".into(),
        Requirement {
            statement: "The cart holds items.".into(),
            sources: vec![quote(items)],
            ..Default::default()
        },
    );
    t.snapshot_mut().graph.criteria.insert(
        "crit:shop-1".into(),
        Criterion {
            requirement: "req:shop-1".into(),
            statement: "Two items added stay in the cart.".into(),
            kind: "positive".into(),
            source: Some(gone.clone()),
            ..Default::default()
        },
    );
    let gadget = "A Gadget and a Line sit beside a Sprocket";
    let mut call = |text: &str| {
        let args = json!({"id": "crit:shop-1", "section": "/shop/cart", "quote": text});
        t.dispatch("update_criterion", &args)
    };
    assert_eq!(
        call("The cart is red.").unwrap_err().rule,
        "quote-not-found"
    );
    call(items).unwrap();
    call(gadget).unwrap();
    let placed: Vec<(&SourceRef, &SourceRef)> = (t.staged.iter())
        .filter_map(|op| match op {
            Op::PlaceAnchor { from, to, .. } => Some((from, to)),
            _ => None,
        })
        .collect();
    let (items, gadget) = (quote(items), quote(gadget));
    assert_eq!(placed, vec![(&gone, &items), (&items, &gadget)]);
    let mut store = Store::clone(&t.snapshot);
    store.out =
        std::env::temp_dir().join(format!("jazyk-tool-requote-{}", crate::sys::process_id()));
    let report = store.apply(t.staged.clone(), &crate::store::Commit::store("test"));
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(store.graph.criteria["crit:shop-1"].source, Some(gadget));
    crate::vfs::remove_dir_all(&store.out).ok();
}
