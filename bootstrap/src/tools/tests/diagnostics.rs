use super::*;

// The severity gate is the model's own list: `none` (a considered judgment
// recorded but not surfaced) passes, an invented level is refused naming the
// list. Mirrors docs/compiler/model/diagnostic.md#fields.
#[test]
fn severity_gate_is_the_diagnostic_models_list() {
    let mut t = session();
    let v = t
        .dispatch(
            "report_diagnostic",
            &json!({"rule": "ambiguity", "severity": "none",
                    "subjects": ["ent:customer"], "message": "Considered, not surfaced."}),
        )
        .unwrap();
    assert_eq!(v["created"], true);
    let err = t
        .dispatch(
            "report_diagnostic",
            &json!({"rule": "ambiguity", "severity": "critical",
                    "subjects": ["ent:customer"], "message": "Nope."}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-severity");
    for s in SEVERITIES {
        assert!(err.message.contains(s), "{}", err.message);
    }
    let err = t
        .dispatch(
            "set_coverage",
            &json!({"section": "/shop/cart", "state": "unprocessed"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-state");
}

#[test]
fn report_diagnostic_answers_with_the_id_and_reads_see_it() {
    // The model's own feedback: a bare {"reported": true} left a just-filed
    // finding unaddressable. The reply carries the id, a re-report answers
    // with the id it updates, and the session's reads see staged findings.
    let mut t = session();
    let v = t
        .dispatch(
            "report_diagnostic",
            &json!({"rule": "ambiguity", "severity": "warning",
                    "subjects": ["ent:customer"], "message": "Which customer?"}),
        )
        .unwrap();
    let id = v["id"].as_str().expect("an id").to_string();
    assert!(id.starts_with("diag:ambiguity-"), "{}", id);
    assert_eq!(v["created"], true);
    let again = t
        .dispatch(
            "report_diagnostic",
            &json!({"rule": "ambiguity", "severity": "info",
                    "subjects": ["ent:customer"], "message": "Which customer, really?"}),
        )
        .unwrap();
    assert_eq!(again["id"], id.as_str());
    assert_eq!(again["created"], false);
    let list = t.dispatch("diagnostics", &json!({})).unwrap();
    assert!(
        list["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == id.as_str()),
        "{}",
        list
    );
    // The build's own bookkeeping reads as harness-owned and never resolves
    // through a session. Mirrors docs/compiler/model/diagnostic.md#lifecycle-and-triage.
    let mut parked = t.staged_diags.values().next().unwrap().clone();
    parked.rule = "incomplete-build".into();
    parked.message = "goal parked".into();
    t.snapshot_mut()
        .graph
        .diagnostics
        .insert("diag:incomplete-build-1".into(), parked);
    let list = t
        .dispatch("diagnostics", &json!({"rule": "incomplete-build"}))
        .unwrap();
    let owned = &list["diagnostics"].as_array().unwrap()[0];
    assert_eq!(owned["owner"], "harness", "{}", list);
    let err = t
        .dispatch(
            "resolve_diagnostic",
            &json!({"id": "diag:incomplete-build-1", "reason": "resumed"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "not-resolvable");
    assert!(
        err.message.contains("owned by the harness"),
        "{}",
        err.message
    );
    let r = t
        .dispatch(
            "resolve_diagnostic",
            &json!({"id": id, "reason": "resolved in review"}),
        )
        .unwrap();
    assert_eq!(r["resolved"], true);
}

// edit_fact stages a dual write when the fact is quoted and a sentence rewrite was
// accepted, and a decree with its ratification proposal otherwise.
// Mirrors docs/compiler/tools.md#chat-tools.
#[test]
fn edit_fact_dual_writes_a_quoted_fact_and_decrees_otherwise() {
    let mut t = session();
    let old = "The Shopping Cart holds items a Customer intends to buy.";
    t.snapshot_mut()
        .graph
        .requirements
        .insert("req:shop-1".into(), quoted_req(old, &["ent:customer"], old));
    let new = "The Shopping Cart holds items a Customer selected.";
    let v = t
        .dispatch(
            "edit_fact",
            &json!({"id": "req:shop-1", "field": "statement", "value": new, "note": new}),
        )
        .unwrap();
    assert_eq!(v["path"], "dual-write");
    assert_eq!(v["prose"]["old_text"], old);
    assert_eq!(v["prose"]["new_text"], new);
    assert!(t.staged.iter().any(|op| matches!(op,
        Op::UpdateRequirement {statement:Some(s),source:None,provenance:None,..} if s == new)));
    assert!(
        matches!(t.staged.last(), Some(Op::PlaceAnchor {from,to,..}) if from.quote == old && to.quote == new)
    );
    let v = t
        .dispatch("edit_fact", &json!({"id": "req:shop-1", "field": "transition", "value": {"subject":"ent:customer","from":"ready","to":"done","trigger":"purchase"}, "decision": "Treat this as a behavior."}))
        .unwrap();
    assert_eq!(v["path"], "decree");
    let n = t.staged.len();
    assert!(matches!(
        &t.staged[n - 2],
        Op::UpdateRequirement { transition: Some(t), source: None, provenance: Some(Provenance::Decree { .. }), .. }
            if t.to == "done"
    ));
    match &t.staged[n - 1] {
        Op::ReportDiagnostic { diagnostic, .. } => {
            assert_eq!(diagnostic.rule, "ratification-pending");
            assert_eq!(diagnostic.subjects, vec!["req:shop-1".to_string()]);
            let p = diagnostic.prompt.as_ref().unwrap();
            let e = p.options[0].edit.as_ref().unwrap();
            assert_eq!(
                (e.doc.as_str(), e.section.as_str()),
                ("shop.md", "/shop/cart")
            );
            assert_eq!(e.old_text, old);
            assert_eq!(e.new_text, old, "the statement is the proposal");
            assert_eq!(p.options[1].answer.as_deref(), Some("retract"));
            assert!(p.freeform);
        }
        other => panic!("unexpected {:?}", other),
    }
    let err = t
        .dispatch(
            "edit_fact",
            &json!({"id": "req:shop-1", "field": "created", "value": "g9"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "bad-field");
    let err = t
        .dispatch(
            "edit_fact",
            &json!({"id": "req:nope", "field": "statement", "value": "x"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "unknown-id");
    // An entity's parent by decree, and a view's members.
    t.snapshot_mut()
        .graph
        .entities
        .insert("ent:cart".into(), plain("Cart"));
    let v = t
        .dispatch(
            "edit_fact",
            &json!({"id": "ent:customer", "field": "parent", "value": "ent:cart", "decision": "Put Customer under Cart."}),
        )
        .unwrap();
    assert_eq!(v["path"], "decree");
    let n = t.staged.len();
    assert!(matches!(
        &t.staged[n - 2],
        Op::UpdateEntity { parent: Some(p), provenance: Some(Provenance::Decree { .. }), .. } if p == "ent:cart"
    ));
    t.snapshot_mut().graph.views.insert(
        "view:class/public".into(),
        View {
            kind: "class".into(),
            title: "Public".into(),
            members: vec!["ent:customer".into()],
            default: true,
            ..Default::default()
        },
    );
    let v = t
        .dispatch("edit_fact", &json!({"id": "view:class/public", "field": "members", "value": ["ent:customer", "ent:cart"]}))
        .unwrap();
    assert_eq!(v["path"], "curated");
    assert!(matches!(
        t.staged.last(),
        Some(Op::UpdateView { members: Some(m), .. }) if m.len() == 2
    ));
    // A ratification proposal never closes through resolve_diagnostic.
    t.snapshot_mut().graph.diagnostics.insert(
        "diag:ratification-pending-1".into(),
        Diagnostic {
            goal: None,
            rule: "ratification-pending".into(),
            severity: "warning".into(),
            subjects: vec!["req:shop-1".into()],
            message: "x".into(),
            reasoning: None,
            lifecycle: "open".into(),
            triage: None,
            prompt: None,
            answer: None,
            created: None,
            updated: None,
        },
    );
    let err = t
        .dispatch(
            "resolve_diagnostic",
            &json!({"id": "diag:ratification-pending-1", "reason": "done"}),
        )
        .unwrap_err();
    assert_eq!(err.rule, "not-resolvable");
}

// An option can propose to take text out: its new text is empty and its old one is not.
// Mirrors docs/compiler/model/diagnostic.md#prompts.
#[test]
fn a_prompt_can_propose_to_take_text_out() {
    let mut t = session();
    let mut report = |old: &str, new: Value| {
        t.dispatch(
            "report_diagnostic",
            &json!({"rule": "ambiguity", "severity": "warning",
                "subjects": ["shop.md#/shop/cart"], "message": "Nobody says what it holds.",
                "prompt": {"question": "Does the cart hold items?", "options": [
                    {"label": "No", "edit": {"doc": "shop.md", "section": "/shop/cart",
                        "old_text": old, "new_text": new}},
                    {"label": "Yes", "answer": "it does"}]}}),
        )
    };
    // What nobody wrote is still missing.
    for (old, new) in [("", json!("")), ("holds items", Value::Null)] {
        let refused = report(old, new).unwrap_err();
        assert!(
            refused.message.contains("edit.new_text"),
            "{}",
            refused.message
        );
    }
    report("holds items", json!("")).unwrap();
    let Some(Op::ReportDiagnostic { diagnostic, .. }) = t.staged.last() else {
        panic!("{:?}", t.staged);
    };
    let options = &diagnostic.prompt.as_ref().unwrap().options;
    let edit = options[0].edit.as_ref().unwrap();
    assert_eq!(
        (edit.old_text.as_str(), edit.new_text.as_str()),
        ("holds items", "")
    );
}

// A session whose graph quotes two documents that disagree.
fn claims_and_refunds() -> ToolSession {
    let mut t = session();
    let quoted = |doc: &str, text: &str, quote: &str| Requirement {
        sources: vec![SourceRef {
            doc: doc.into(),
            section: "/terms".into(),
            quote: quote.into(),
        }],
        ..quoted_req(text, &["ent:customer"], quote)
    };
    let claim = "A claim is answered within 30 days.";
    let refund = "Claims get an answer after a week.";
    let store = t.snapshot_mut();
    for (doc, text) in [
        (
            "claims.md",
            format!("# Terms\nA refund is paid within 30 days. {claim}\n\n    limit: 30 days\n"),
        ),
        ("refunds.md", format!("# Terms\n{refund}\n")),
    ] {
        let record = DocRecord {
            content_hash: hash_hex(&text),
            sections: crate::md::parse_sections(&text),
            coverage: BTreeMap::new(),
        };
        store.docs.insert(doc.into(), record);
    }
    let requirements = &mut store.graph.requirements;
    requirements.insert(
        "req:claims-1".into(),
        quoted(
            "claims.md",
            "A claim gets its answer in thirty days.",
            claim,
        ),
    );
    requirements.insert(
        "req:refunds-1".into(),
        quoted("refunds.md", "A claim gets its answer in a week.", refund),
    );
    t
}

fn options(edits: &[Value]) -> Value {
    let options: Vec<Value> = edits
        .iter()
        .map(|edit| json!({"label": "This one", "edit": edit}))
        .collect();
    json!({"question": "How long does an answer take?", "options": options})
}

// An option names the statement it corrects, and the engine finds the text.
// Mirrors docs/compiler/model/diagnostic.md#prompts.
#[test]
fn an_option_names_the_statement_it_corrects() {
    let t = claims_and_refunds();
    let edit = |edit: Value| {
        let prompt = t.parse_prompt(&options(&[edit])).unwrap().unwrap();
        let edit = prompt.options[0].edit.clone().unwrap();
        (edit.doc, edit.old_text, edit.new_text)
    };
    let stored = |doc: &str, old: &str, new: &str| (doc.to_string(), old.into(), new.into());
    assert_eq!(
        edit(
            json!({"subject": "req:refunds-1", "old_text": "after a week", "new_text": "within 30 days"})
        ),
        stored("refunds.md", "after a week", "within 30 days")
    );
    // Without words the whole quote changes.
    assert_eq!(
        edit(json!({"subject": "refunds-1", "new_text": "Claims get an answer in 30 days."})),
        stored(
            "refunds.md",
            "Claims get an answer after a week.",
            "Claims get an answer in 30 days."
        )
    );
    // Another sentence of the section holds the same words, so the quote says which one.
    assert_eq!(
        edit(
            json!({"subject": "req:claims-1", "old_text": "within 30 days", "new_text": "within a week"})
        ),
        stored(
            "claims.md",
            "A claim is answered within 30 days.",
            "A claim is answered within a week."
        )
    );
    // The value of an example stands beside the quote.
    assert_eq!(
        edit(json!({"subject": "req:claims-1", "old_text": "limit: 30", "new_text": "limit: 7"})),
        stored("claims.md", "limit: 30", "limit: 7")
    );
}

// A reader of the statements does not know how the documents word them. One error shows
// the quotes of every option that missed, so one more call is enough.
// Mirrors docs/compiler/model/diagnostic.md#prompts.
#[test]
fn one_error_shows_the_quotes_of_every_option_that_missed() {
    let mut t = claims_and_refunds();
    let missed = options(&[
        json!({"subject": "req:claims-1", "old_text": "in thirty days", "new_text": "in a week"}),
        json!({"subject": "req:refunds-1", "old_text": "in a week", "new_text": "in thirty days"}),
    ]);
    let refused = t.parse_prompt(&missed).unwrap_err();
    assert_eq!(refused.rule, "bad-prompt");
    for shown in [
        "option 0",
        "claims.md#/terms: \"A claim is answered within 30 days.\"",
        "option 1",
        "refunds.md#/terms: \"Claims get an answer after a week.\"",
    ] {
        assert!(refused.message.contains(shown), "{}", refused.message);
    }
    // A derived statement has no text to change.
    let derived = Requirement {
        sources: Vec::new(),
        ..quoted_req("An answer takes a while.", &["ent:customer"], "")
    };
    t.snapshot_mut()
        .graph
        .requirements
        .insert("req:claims-2".into(), derived);
    let refused = t
        .parse_prompt(&options(&[
            json!({"subject": "req:claims-2", "new_text": "It takes a week."}),
        ]))
        .unwrap_err();
    assert!(
        refused.message.contains("quotes no document"),
        "{}",
        refused.message
    );
}

// An edit option's facts are gated at report time: a requirement quoted from the
// edit's section, an editable field, a value the update_requirement gates accept.
// Mirrors docs/compiler/model/diagnostic.md#prompts.
#[test]
fn a_prompt_edits_facts_pass_the_requirement_gates() {
    let mut t = session();
    let old = "The Shopping Cart holds items a Customer intends to buy.";
    t.snapshot_mut()
        .graph
        .requirements
        .insert("req:shop-1".into(), quoted_req(old, &["ent:customer"], old));
    let prompt = |section: &str, facts: Value| {
        let old_text = if section == "/shop" {
            "intro text"
        } else {
            "holds items"
        };
        normalize_args(&json!({"prompt": {"question": "Which?", "options": [
            {"label": "A", "edit": {"doc": "shop.md", "section": section,
             "old_text": old_text, "new_text": "keeps items", "facts": facts}}]}}))
    };
    let ok = prompt(
        "/shop/cart",
        json!([{"id": "shop-1", "field": "transition",
        "value": {"subject": "ent:customer", "from": "browsing", "to": "buying"}}]),
    );
    let p = t.parse_prompt(&ok["prompt"]).unwrap().unwrap();
    let facts = &p.options[0].edit.as_ref().unwrap().facts;
    assert_eq!(facts.len(), 1);
    let ops = t.fact_ops("shop.md", "/shop/cart", facts).unwrap();
    assert!(
        matches!(&ops[0], Op::UpdateRequirement { id, transition: Some(tr), .. }
        if id == "req:shop-1" && tr.to == "buying")
    );
    // An entity list first: the transition after it is judged against the new list.
    t.snapshot_mut()
        .graph
        .entities
        .insert("ent:cart".into(), plain("Cart"));
    let reordered = prompt(
        "/shop/cart",
        json!([
        {"id": "req:shop-1", "field": "entities", "value": ["ent:cart"]},
        {"id": "req:shop-1", "field": "transition", "value": {"subject": "ent:customer", "from": "a", "to": "b"}}]),
    );
    let err = t.parse_prompt(&reordered["prompt"]).unwrap_err();
    assert!(
        err.message.contains("fact 1") && err.message.contains("not among"),
        "{}",
        err.message
    );
    // An entity a fact takes off takes its edge along, and an empty list takes them all.
    let edge = |b: &str| ReqEdge {
        a: "ent:customer".into(),
        b: b.into(),
        rel_type: None,
        cardinality: None,
    };
    let r = t
        .snapshot_mut()
        .graph
        .requirements
        .get_mut("req:shop-1")
        .unwrap();
    r.entities = ["ent:customer", "ent:cart", "ent:line"]
        .map(String::from)
        .into();
    r.edges = vec![edge("ent:cart"), edge("ent:line")];
    let mut edges_of = |facts: Value| {
        let entity = plain("Line");
        t.snapshot_mut()
            .graph
            .entities
            .insert("ent:line".into(), entity);
        let p = prompt("/shop/cart", facts);
        let p = t.parse_prompt(&p["prompt"]).unwrap().unwrap();
        let facts = &p.options[0].edit.as_ref().unwrap().facts;
        let ops = t.fact_ops("shop.md", "/shop/cart", facts).unwrap();
        match ops.into_iter().next() {
            Some(Op::UpdateRequirement { edges, .. }) => edges,
            other => panic!("{other:?}"),
        }
    };
    let fewer = json!({"id": "req:shop-1", "field": "entities",
                       "value": ["ent:customer", "ent:line"]});
    let given = json!({"id": "req:shop-1", "field": "edges", "value": [{"a": "ent:customer", "b": "ent:line"}]});
    assert_eq!(edges_of(json!([fewer])), Some(vec![edge("ent:line")]));
    assert_eq!(edges_of(json!([fewer, given])), None);
    let none = json!({"id": "req:shop-1", "field": "edges", "value": []});
    assert_eq!(edges_of(json!([none])), Some(vec![]));
    let wrong_field = prompt(
        "/shop/cart",
        json!([{"id": "req:shop-1", "field": "definition", "value": "x"}]),
    );
    let err = t.parse_prompt(&wrong_field["prompt"]).unwrap_err();
    assert_eq!(err.rule, "bad-fact");
    let elsewhere = prompt(
        "/shop",
        json!([{"id": "req:shop-1", "field": "unknown-field",
        "value": "ignored", "decision": "Treat this as a behavior."}]),
    );
    let err = t.parse_prompt(&elsewhere["prompt"]);
    let err = match err {
        Err(e) => e,
        Ok(_) => panic!("a requirement quoted elsewhere is refused"),
    };
    assert!(err.message.contains("not quoted from"), "{}", err.message);
}
