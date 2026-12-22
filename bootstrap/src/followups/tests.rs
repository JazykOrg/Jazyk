use super::*;

#[test]
fn severities_order_errors_first() {
    assert!(Severity::Error < Severity::Warning && Severity::Warning < Severity::Info);
    for s in Severity::ALL {
        assert_eq!(Severity::parse(s.name()), Some(s));
    }
    assert_eq!(Severity::parse("fatal"), None);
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
