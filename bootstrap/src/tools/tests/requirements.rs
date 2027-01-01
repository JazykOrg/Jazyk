use super::*;

// A heading quoted as body text is refused with the reason, not the generic
// absence line (docs/compiler/graph.md#validation-gates).
#[test]
fn heading_quoted_as_body_is_named() {
    let mut t = session();
    let err = t
        .dispatch(
            "upsert_requirement",
            &json!({

                "statement": "The Cart exists.",
                "entities": ["ent:customer"],
                "section": "/shop/cart",
                "quote": "## Cart",
            }),
        )
        .unwrap_err();
    assert_eq!(err.rule, "quote-not-found");
    assert!(err.message.contains("heading"), "{}", err.message);
}

#[test]
fn quote_must_locate() {
    let mut t = session();
    let err = t
        .dispatch("upsert_entity", &json!({"name": "Shopping Cart", "mention": {"section": "/shop/cart", "quote": "this text is not there"}}))
        .unwrap_err();
    assert_eq!(err.rule, "quote-not-found");
}

// Most criteria show the requirement at work, so nobody has to say so. A later call that
// leaves the kind out does not change it. Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn a_criterion_is_positive_unless_a_call_says_otherwise() {
    let mut t = session();
    let holds = "The Shopping Cart holds items a Customer intends to buy.";
    let requirement = json!({"statement": holds, "entities": ["ent:customer"],
        "section": "/shop/cart", "quote": holds});
    let requirement = t.dispatch("upsert_requirement", &requirement).unwrap()["id"].clone();
    let mut criterion = |statement: &str, kind: Value| {
        let mut args = json!({"requirement": requirement, "statement": statement,
            "section": "/shop/cart", "quote": holds, "kind": kind});
        if args["kind"].is_null() {
            args.as_object_mut().unwrap().remove("kind");
        }
        t.dispatch("upsert_criterion", &args).unwrap();
        let staged = t.staged.iter().rev().find_map(|op| match op {
            Op::CreateCriterion { criterion, .. } if criterion.statement == statement => {
                Some(criterion.kind.clone())
            }
            _ => None,
        });
        staged.unwrap()
    };
    let two = "A Customer who adds two items sees both.";
    assert_eq!(criterion(two, Value::Null), "positive");
    let none = "A new Cart shows no item.";
    assert_eq!(criterion(none, json!("boundary")), "boundary");
    assert_eq!(criterion(none, Value::Null), "boundary");
}

// A sentence copied right and placed wrong: the refusal names its section, and the mention
// of an entity goes there without a second call.
// Mirrors docs/compiler/graph.md#validation-gates.
#[test]
fn a_quote_from_another_section_hears_where_it_stands() {
    let holds = "The Shopping Cart holds items a Customer intends to buy.";
    let mut t = session();
    let requirement = json!({"statement": holds, "entities": ["ent:customer"],
        "section": "/shop", "quote": holds});
    let err = t.dispatch("upsert_requirement", &requirement).unwrap_err();
    assert_eq!(err.rule, "quote-not-found");
    let place = "the sentence stands in shop.md#/shop/cart, not in shop.md#/shop;";
    assert!(err.message.starts_with(place), "{}", err.message);

    let entity = |name: &str, quote: &str| json!({"name": name, "mention": {"section": "/shop", "quote": quote}});
    let v = t.dispatch("upsert_entity", &entity("Shopping Cart", holds));
    let v = v.unwrap_or_else(|e| panic!("{}: {}", e.rule, e.message));
    assert_eq!(v["advice"][0]["rule"], "mention-placed", "{v}");
    let mention = &t.staged_entities["ent:shopping-cart"].mentions[0];
    assert_eq!(
        (mention.section.as_str(), &*mention.quote),
        ("/shop/cart", holds)
    );

    // A single word is no sentence, and a heading is no text.
    let err = t
        .dispatch("upsert_entity", &entity("Sprocket", "Sprocket"))
        .unwrap_err();
    assert!(
        err.message.contains("stands in shop.md#/shop/cart"),
        "{}",
        err.message
    );
    let err = t
        .dispatch("upsert_entity", &entity("Cart", "## Cart"))
        .unwrap_err();
    assert!(!err.message.contains("stands in"), "{}", err.message);
}

#[test]
fn requirement_needs_a_statement_and_known_entities() {
    let mut t = session();
    let err = t
        .dispatch("upsert_requirement", &json!({ "statement": "   ", "entities": ["ent:customer"], "section": "/shop/cart", "quote": "holds items"}))
        .unwrap_err();
    assert_eq!(err.rule, "bad-args");
    let err2 = t
        .dispatch("upsert_requirement", &json!({ "statement": "The Cart holds items.", "entities": ["ent:cart"], "section": "/shop/cart", "quote": "holds items"}))
        .unwrap_err();
    assert_eq!(err2.rule, "unknown-id");
    assert!(
        err2.message.contains("upsert_entity"),
        "repair hint: {}",
        err2.message
    );
    // Free-form statements land: no shape gate stands between prose and the graph.
    let ok = t
        .dispatch("upsert_requirement", &json!({ "statement": "The cart is nice.", "entities": ["ent:customer"], "section": "/shop/cart", "quote": "holds items"}))
        .unwrap();
    assert_eq!(ok["created"], true);
}

// Mirrors docs/compiler/model/criterion.md and tools.md#write-tools: a criterion
// enters on its requirement, folds on the same statement, refuses a restatement,
// and covers the section its quote sits in.
#[test]
fn criteria_enter_through_upsert_criterion_and_cover_their_section() {
    let mut t = session();
    let rid = t
        .dispatch(
            "upsert_requirement",
            &json!({
"statement": "The Shopping Cart holds the items a Customer intends to buy.",
                    "entities": ["ent:customer"], "section": "/shop/cart",
                    "quote": "The Shopping Cart holds items a Customer intends to buy."}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = t
        .dispatch(
            "upsert_criterion",
            &json!({"requirement": rid, "statement": "A Customer who adds two items sees a Cart holding two items.",
                    "kind": "positive", "section": "/shop", "quote": "intro text"}),
        )
        .unwrap();
    let c1 = v["id"].as_str().unwrap().to_string();
    assert!(c1.starts_with("crit:shop-"), "{}", v);
    assert_eq!(v["created"], true);
    let again = t
        .dispatch(
            "upsert_criterion",
            &json!({"requirement": rid, "statement": "A Customer who adds two items sees a Cart holding two items",
                    "kind": "positive", "section": "/shop", "quote": "intro text"}),
        )
        .unwrap();
    assert_eq!(again["id"], c1.as_str(), "{}", again);
    assert_eq!(again["updated"], true);
    let err = t
        .dispatch(
            "upsert_criterion",
            &json!({"requirement": rid, "statement": "The Shopping Cart holds the items a Customer intends to buy",
                    "kind": "positive", "section": "/shop", "quote": "intro text"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "criterion-restates", "{}", err.message);
    let err = t
        .dispatch(
            "upsert_criterion",
            &json!({"requirement": rid, "statement": "An empty Cart shows no items.", "kind": "boundary",
                    "provenance": {"derived": {"from": [rid]}}}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-provenance", "{}", err.message);
    let derived = t
        .dispatch(
            "upsert_criterion",
            &json!({"requirement": rid, "statement": "An empty Cart shows no items.", "kind": "boundary",
                    "provenance": {"derived": {"from": [rid], "reasoning": "the lower edge of holding items"}}}),
        )
        .unwrap();
    let c2 = derived["id"].as_str().unwrap();
    assert!(c2.starts_with("crit:shop-") && c2 != c1, "{}", derived);
    assert!(t
        .dispatch("upsert_criterion", &json!({"requirement": "req:nope-1", "statement": "x y z", "kind": "positive", "section": "/shop", "quote": "intro text"}))
        .is_err());
    // The intro section holds only the criterion's quote: covered by it.
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop", "state": "covered", "note": "crit:shop-1 carries the example."}),
    )
    .unwrap();
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered", "note": "the cart rule."}),
    )
    .unwrap();
    let v = t
        .dispatch(
            "mark_goal_done",
            &json!({"goal": "g:reconcile-section:shop.md#/shop", "justification": "The example is the criterion."}),
        )
        .unwrap();
    assert_eq!(v["marked"], "g:reconcile-section:shop.md#/shop", "{}", v);
}

// Mirrors docs/compiler/goals/declare-edges.md#gate: an edge staged without a type
// and then staged again with one is judged as the changeset leaves it, so the
// repaired call clears the refusal (a local model once spent a whole session on a
// superseded op it could not unstage).
#[test]
fn a_repaired_edge_clears_the_untyped_refusal() {
    let mut s = Store::default();
    s.graph
        .entities
        .insert("ent:operator".into(), plain("Operator"));
    s.graph
        .entities
        .insert("ent:admin-cli".into(), plain("Admin CLI"));
    s.graph.requirements.insert(
        "req:admin-3".into(),
        Requirement {
            statement: "The Admin CLI lets an Operator run Orderly.".into(),
            entities: vec!["ent:operator".into(), "ent:admin-cli".into()],
            ..Default::default()
        },
    );
    let goals = one_goal("declare-edges", "req:admin-3", Value::Null);
    let mut t = ToolSession::new(s, WorkScope::for_batch("b0-1", &goals), 64, 24_000);
    let mark = |t: &mut ToolSession| {
        t.dispatch(
            "mark_goal_done",
            &json!({"goal": "g:declare-edges:req:admin-3", "justification": "The Operator uses the Admin CLI.", "evidence": "declared"}),
        )
    };
    t.dispatch(
        "update_requirement",
        &json!({"id": "req:admin-3", "edges": [{"a": "ent:operator", "b": "ent:admin-cli", "cardinality": "1"}]}),
    )
    .unwrap();
    assert_eq!(mark(&mut t).unwrap_err().rule, "untyped-edge");
    t.dispatch(
        "update_requirement",
        &json!({"id": "req:admin-3", "edges": [{"a": "ent:operator", "b": "ent:admin-cli", "cardinality": "1", "type": "dependency"}]}),
    )
    .unwrap();
    assert!(mark(&mut t).is_ok(), "the repaired edge stands");
    assert!(t
        .dispatch("done", &json!({"summary": "Declared the edge."}))
        .is_ok());
}

#[test]
fn update_requirement_takes_an_empty_statement_as_unchanged_and_rejects_a_bad_cardinality() {
    let mut t = session();
    t.dispatch(
        "upsert_entity",
        &json!({"name": "Shopping Cart", "mention": {"section": "/shop/cart", "quote": "The Shopping Cart holds items"}}),
    )
    .unwrap();
    let r = t
        .dispatch(
            "upsert_requirement",
            &json!({ "statement": "The Shopping Cart holds items.", "entities": ["ent:shopping-cart"], "section": "/shop/cart", "quote": "holds items a Customer intends to buy"}),
        )
        .unwrap();
    let rid = r["id"].as_str().unwrap().to_string();
    // An empty statement counts as absent: the call lands, statement unchanged.
    let v = t
        .dispatch(
            "update_requirement",
            &json!({"id": rid, "statement": "", "entities": ["ent:shopping-cart"]}),
        )
        .unwrap();
    assert_eq!(v["id"], rid);
    let err = t
        .dispatch(
            "update_requirement",
            &json!({"id": rid, "entities": ["ent:shopping-cart", "ent:customer"], "edges": [{"a": "ent:shopping-cart", "b": "ent:customer", "type": "composition", "cardinality": "many"}]}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-cardinality");
    assert!(err.message.contains("1..*"), "{}", err.message);
}

// A requirement with an edge, in a session that revises it.
fn session_with_an_edge() -> ToolSession {
    let mut t = session();
    let g = &mut t.snapshot_mut().graph;
    g.entities.insert("ent:cart".into(), plain("Cart"));
    let edge = ReqEdge {
        a: "ent:cart".into(),
        b: "ent:customer".into(),
        rel_type: Some("association".into()),
        cardinality: None,
    };
    g.requirements.insert(
        "req:shop-1".into(),
        Requirement {
            edges: vec![edge],
            ..quoted_req(
                "A Customer fills the Cart.",
                &["ent:cart", "ent:customer"],
                "a Customer intends",
            )
        },
    );
    t
}

// An empty edge list takes the edges off. A call that leaves other fields empty too was
// filled in by a model, so there the edges stay and the reply says so.
// Mirrors docs/compiler/tools.md#validation-and-errors.
#[test]
fn an_empty_edge_list_takes_the_edges_off_unless_the_call_is_filled_in() {
    let revised = |args: Value| {
        let mut t = session_with_an_edge();
        let v = t.dispatch("update_requirement", &args).unwrap();
        (v, t.requirement_after("req:shop-1").unwrap())
    };
    for args in [
        json!({"id": "req:shop-1", "edges": []}),
        json!({"id": "req:shop-1", "edges": [], "statement": "The Cart waits for a Customer."}),
    ] {
        let (v, r) = revised(args);
        assert!(r.edges.is_empty(), "{:?}", r.edges);
        assert!(v["note"].is_null(), "{v}");
    }
    let statement = "The Cart waits for a Customer.";
    for args in [
        json!({"id": "req:shop-1", "statement": statement, "entities": [], "edges": [],
               "transition": {"subject": "", "from": "", "to": ""}, "section": "", "quote": ""}),
        json!({"id": "req:shop-1", "statement": statement, "edges": [], "transition": null}),
    ] {
        let (v, r) = revised(args);
        assert_eq!(r.edges.len(), 1);
        let note = v["note"].as_str().unwrap_or_default();
        assert!(note.contains("the recorded edges stay"), "{v}");
    }
    // The note is about edges the requirement has.
    let (v, _) =
        revised(json!({"id": "req:shop-1", "entities": ["ent:cart"], "edges": [], "quote": ""}));
    assert!(v["note"].is_null(), "{v}");
    // Nothing is left to change.
    for args in [
        json!({"id": "req:shop-1"}),
        json!({"id": "req:shop-1", "statement": "", "entities": [], "edges": []}),
    ] {
        let mut t = session_with_an_edge();
        let err = t.dispatch("update_requirement", &args).unwrap_err();
        assert_eq!(err.rule, "bad-args");
        assert!(
            err.message.contains("`edges` list takes"),
            "{}",
            err.message
        );
        assert!(t.staged.is_empty());
    }
}

// Two revisions of one requirement in a batch build on each other, and so does one of a
// requirement the batch recorded. Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn a_second_revision_sees_the_first() {
    let mut t = session_with_an_edge();
    t.snapshot_mut()
        .graph
        .entities
        .insert("ent:line".into(), plain("Line"));
    let tie = |b: &str| json!({"a": "ent:cart", "b": b, "type": "association"});
    for args in [
        json!({"id": "req:shop-1", "entities": ["ent:cart", "ent:customer", "ent:line"]}),
        json!({"id": "req:shop-1", "edges": [tie("ent:customer"), tie("ent:line")]}),
        json!({"id": "req:shop-1", "entities": ["ent:cart", "ent:line"]}),
    ] {
        t.dispatch("update_requirement", &args).unwrap();
    }
    let r = t.requirement_after("req:shop-1").unwrap();
    let ends: Vec<&str> = r.edges.iter().map(|e| e.b.as_str()).collect();
    assert_eq!(ends, ["ent:line"]);
    let v = t
        .dispatch(
            "upsert_requirement",
            &json!({"statement": "The Cart holds each Line.", "entities": ["ent:cart", "ent:line"],
                    "section": "/shop/cart", "quote": "A Gadget and a Line sit beside"}),
        )
        .unwrap();
    t.dispatch(
        "update_requirement",
        &json!({"id": v["id"], "edges": [tie("ent:line")]}),
    )
    .unwrap();
}

#[test]
fn edges_must_be_subset_of_entities() {
    let mut t = session();
    t.dispatch("upsert_entity", &json!({"name": "Shopping Cart", "mention": {"section": "/shop/cart", "quote": "The Shopping Cart holds items"}})).unwrap();
    let err = t
        .dispatch(
            "upsert_requirement",
            &json!({ "statement": "The Shopping Cart shall exist.", "entities": ["ent:shopping-cart"], "section": "/shop/cart", "quote": "holds items", "edges": [{"a": "ent:shopping-cart", "b": "ent:customer"}]}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-edge");
}

#[test]
fn escaped_quote_locates_and_stores_source_form() {
    let mut t = session();
    let v = t
        .dispatch(
            "upsert_requirement",
            &json!({ "statement": "The Customer shall intend to buy.", "entities": ["ent:customer"], "section": "/shop/cart", "quote": "a Customer intends to buy\\."}),
        )
        .unwrap();
    assert_eq!(v["created"], true);
    match t
        .staged
        .iter()
        .find(|o| matches!(o, Op::CreateRequirement { .. }))
        .unwrap()
    {
        Op::CreateRequirement { requirement, .. } => {
            assert_eq!(
                requirement.sources.first().unwrap().quote,
                "a Customer intends to buy."
            )
        }
        _ => unreachable!(),
    }
}

#[test]
fn repeated_upsert_resolves_to_one_staged_statement() {
    let mut t = session();
    t.dispatch(
        "upsert_entity",
        &json!({"name": "Shopping Cart", "mention": {"section": "/shop/cart", "quote": "The Shopping Cart holds items"}}),
    )
    .unwrap();
    let args = json!({ "statement": "The Shopping Cart shall hold items.", "entities": ["ent:shopping-cart"], "section": "/shop/cart", "quote": "holds items a Customer intends to buy"});
    let v1 = t.dispatch("upsert_requirement", &args).unwrap();
    assert_eq!(v1["created"], true);
    // The identical call again is idempotent within the turn: same id, one staged op.
    let v2 = t.dispatch("upsert_requirement", &args).unwrap();
    assert_eq!(v2["updated"], true);
    assert_eq!(v1["id"], v2["id"]);
    assert_eq!(
        t.staged
            .iter()
            .filter(|o| matches!(o, Op::CreateRequirement { .. }))
            .count(),
        1
    );
}

#[test]
fn update_requirement_reanchors_with_section_and_quote() {
    let mut t = session_with_stale_anchor();
    // Re-anchoring needs the pair together, and the quote must locate.
    let err = t
        .dispatch(
            "update_requirement",
            &json!({"id": "req:shop-1", "section": "/shop/cart"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-argument");
    let err2 = t
        .dispatch(
            "update_requirement",
            &json!({"id": "req:shop-1", "section": "/shop/cart", "quote": "not in the document"}),
        )
        .unwrap_err();
    assert_eq!(err2.rule, "quote-not-found");
    t.dispatch(
        "update_requirement",
        &json!({"id": "req:shop-1", "statement": "The Shopping Cart shall keep items a Customer intends to buy.", "section": "/shop/cart", "quote": "The Shopping Cart keeps items a Customer intends to buy."}),
    )
    .unwrap();
    t.dispatch(
        "set_coverage",
        &json!({"section": "/shop/cart", "state": "covered"}),
    )
    .unwrap();
    t.dispatch(
        "mark_goal_done",
        &json!({"goal": "g:reconcile-section:shop.md#/shop/cart", "justification": "Revised and re-anchored."}),
    )
    .unwrap();
    t.dispatch("done", &json!({"summary": "revised and re-anchored"}))
        .unwrap();
    assert!(t.done.is_some());
}

// A WorkItem built from a GC goal carries the kind's name as its task; the
// toolset is the kind's slice, never the read-only fallback (the snippet and
// the MCP case path build their tool list from it).
// The justification counter: document names, ids, and abbreviations running
// into lowercase never end a sentence; an opener after the period does.
#[test]
fn sentence_count_ignores_dots_in_names_and_abbreviations() {
    let n = |text: &str| crate::md::split_sentences(text).len();
    assert_eq!(n("The definition fits customer.md verbatim."), 1);
    assert_eq!(
        n("Order is a separate concept (the area vs. its member), so it stands."),
        1
    );
    assert_eq!(n("It matches, e.g. the cart line. Nothing changed."), 2);
    assert_eq!(n("One. Two. Three."), 3);
    assert_eq!(n("Is it done? Yes! Done"), 3);
    assert_eq!(n("Ends with an id like ent:order. (Then a bracket.)"), 2);
    assert_eq!(n(""), 0);
}

// A requirement quotes one sentence; a fact line of short fragments and a numbered
// item stand. Mirrors docs/compiler/graph.md#validation-gates.
#[test]
fn a_requirement_quote_spanning_two_sentences_locates() {
    let mut s = Store::default();
    let text = "# Warehouse\n\n## Frontend\n\nThe frontend is a web application built using React. It communicates with the\nbackend over a REST API.\n\n## People\n\nDot Feeney. Age 58. Occupation: ferry office manager.\n\n1. The employee submits the claim to their manager.\n";
    s.docs.insert(
        "w.md".into(),
        DocRecord {
            content_hash: hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: BTreeMap::new(),
        },
    );
    s.graph
        .entities
        .insert("ent:frontend".into(), plain("Frontend"));
    let mut t = ToolSession::new(
        s,
        reconcile_scope("w.md", &["/warehouse/frontend", "/warehouse/people"], &[]),
        64,
        24_000,
    );
    let req = |q: &str, sec: &str| {
        json!({"statement": "The Frontend is a React web application.", "entities": ["ent:frontend"],
        "section": format!("w.md#{}", sec), "quote": q})
    };
    let result = t
        .dispatch("upsert_requirement", &req("The frontend is a web application built using React. It communicates with the backend over a REST API.", "/warehouse/frontend"))
        .unwrap();
    assert!(result["id"].is_string());
    assert!(t
        .dispatch(
            "upsert_requirement",
            &req(
                "The frontend is a web application built using React.",
                "/warehouse/frontend"
            )
        )
        .is_ok());
    assert!(t
        .dispatch(
            "upsert_requirement",
            &req(
                "Dot Feeney. Age 58. Occupation: ferry office manager.",
                "/warehouse/people"
            )
        )
        .is_ok());
    assert!(t
        .dispatch(
            "upsert_requirement",
            &req(
                "1. The employee submits the claim to their manager.",
                "/warehouse/people"
            )
        )
        .is_ok());
}

#[test]
fn displayed_page_copy_uses_one_source_sentence_per_requirement() {
    let mut s = Store::default();
    let first = "A compiler that turns documentation → requirements → acceptance criteria → architecture → design → source code → tests.";
    let second = "Every requirement has a test.";
    let text = format!("# Landing Page\n\n## Hero\n\n> {first} {second}\n");
    s.docs.insert(
        "landing.md".into(),
        DocRecord {
            content_hash: hash_hex(&text),
            sections: crate::md::parse_sections(&text),
            coverage: BTreeMap::new(),
        },
    );
    s.graph
        .entities
        .insert("ent:landing".into(), plain("Landing Page"));
    let mut t = ToolSession::new(
        s,
        reconcile_scope("landing.md", &["/landing-page/hero"], &[]),
        64,
        24_000,
    );
    let req = |quote: &str| {
        json!({
            "statement": format!("The Landing Page hero displays '{quote}'"),
            "entities": ["ent:landing"], "section": "landing.md#/landing-page/hero", "quote": quote,

        })
    };
    assert!(t
        .dispatch("upsert_requirement", &req(&format!("{first} {second}")))
        .is_ok());
    assert!(t.dispatch("upsert_requirement", &req(first)).is_ok());
    assert!(t.dispatch("upsert_requirement", &req(second)).is_ok());
}

#[test]
fn matching_obligation_attaches_another_location_instead_of_minting() {
    let mut t = session();
    let args = json!({"statement":"The Customer keeps items.", "entities":["ent:customer"], "section":"/shop/cart", "quote":"holds items"});
    let first = t.dispatch("upsert_requirement", &args).unwrap();
    let mut second = args;
    second["section"] = json!("/shop");
    second["quote"] = json!("intro text");
    let next = t.dispatch("upsert_requirement", &second).unwrap();
    assert_eq!(first["id"], next["id"]);
    let creates: Vec<_> = t
        .staged
        .iter()
        .filter_map(|op| match op {
            Op::CreateRequirement { requirement, .. } => Some(requirement),
            _ => None,
        })
        .collect();
    assert_eq!(creates.len(), 1);
    assert_eq!(creates[0].sources.len(), 2);
}
