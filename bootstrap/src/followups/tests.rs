use super::*;

#[test]
fn severities_order_errors_first() {
    assert!(Severity::Error < Severity::Warning && Severity::Warning < Severity::Info);
    for s in Severity::ALL {
        assert_eq!(Severity::parse(s.name()), Some(s));
    }
    assert_eq!(Severity::parse("fatal"), None);
}

// What to do about a finding is to ask, when a person has to choose. Why somebody filed it is
// no action. Mirrors docs/compiler/follow-ups.md#findings-and-goals.
#[test]
fn a_finding_says_what_to_do_only_when_somebody_can_choose() {
    let mut store = Store::default();
    let mut file = |id: &str, rule: &str, question: Option<&str>| {
        let prompt = question.map(|question| serde_json::json!({ "question": question }));
        let filed = serde_json::json!({
            "rule": rule,
            "severity": "warning",
            "subjects": [],
            "message": "Two sections give two numbers.",
            "reasoning": "Both speak of the same limit.",
            "prompt": prompt,
        });
        let filed = serde_json::from_value(filed).unwrap();
        store.graph.diagnostics.insert(id.into(), filed);
    };
    file("diag:a", "contradiction", Some("Which number holds?"));
    file("diag:b", "contradiction", None);
    file("diag:c", "ambiguity", None);
    let found = findings(&store, &[]);
    let actions: Vec<&str> = found.iter().map(|f| f.action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "ask the user: Which number holds?",
            "ask the user which of them holds, then correct the other",
            ""
        ]
    );
    assert!(found[2].brief().get("do").is_none());
}

// A requirement whose entities all live and whose edge names one that does not is
// repaired through its edges. Mirrors docs/compiler/follow-ups.md#graph-integrity.
#[test]
fn a_dangling_edge_asks_for_the_edges_that_remain() {
    let mut store = Store::default();
    let customer = crate::model::Entity {
        name: "Customer".into(),
        ..Default::default()
    };
    store.graph.entities.insert("ent:customer".into(), customer);
    let edge = crate::model::ReqEdge {
        a: "ent:customer".into(),
        b: "ent:hours".into(),
        rel_type: None,
        cardinality: None,
    };
    let mut held = crate::model::Requirement {
        statement: "The Customer waits.".into(),
        entities: vec!["ent:customer".into()],
        edges: vec![edge],
        ..Default::default()
    };
    let asked = |store: &mut Store, held: &crate::model::Requirement| {
        store
            .graph
            .requirements
            .insert("req:a".into(), held.clone());
        let open = dangling(store);
        assert_eq!(open.len(), 1);
        open[0].action.clone()
    };
    assert!(asked(&mut store, &held).contains("`edges` that remain"));
    held.entities.push("ent:hours".into());
    assert!(asked(&mut store, &held).contains("name another entity"));
}
