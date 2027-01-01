// What a goal waits for, the order batches run in, and what counts as backlog.
use super::*;

const CATALOG: &str = "g:reconcile-section:catalog.md#/catalog";
const ORDERS: &str = "g:reconcile-section:orders.md#/orders";
const HOLDS: &str = "g:reconcile-section:orders.md#/orders/holds";
const REVIEW_ORDER: &str = "g:review-entity:ent:order";
const REVIEW_PRODUCT: &str = "g:review-entity:ent:product";

fn mark(s: &mut Store, doc: &str, section: &str, generation: u64) {
    s.docs.get_mut(doc).unwrap().coverage.insert(
        section.into(),
        Coverage {
            state: "covered".into(),
            note: None,
            claimed_by: Some(format!("g{generation}")),
        },
    );
}

fn add_doc(s: &mut Store, doc: &str, text: &str) {
    s.docs.insert(
        doc.into(),
        DocRecord {
            content_hash: hash_hex(text),
            sections: crate::md::parse_sections(text),
            coverage: BTreeMap::new(),
        },
    );
}

fn edited(s: &mut Store, section: &str, generation: u64) {
    let kind = store::CHANGE_SECTION_DIRTY;
    record(
        s,
        generation,
        kind,
        section,
        "section",
        json!({"changed": 1}),
    );
}

fn touched(s: &mut Store, entity: &str, generation: u64) {
    let kind = store::CHANGE_ENTITY;
    record(s, generation, kind, entity, "fields", json!({}));
}

fn goal(kind: &str, target: &str, change: Value) -> Goal {
    Goal {
        id: goals::goal_id(kind, target),
        kind: kind.into(),
        target: target.into(),
        change,
        ..Default::default()
    }
}

// Two documents the graph read at generation 3, with a derived fact, a derived grouping,
// and a view beside the quoted ones.
fn read_store() -> Store {
    let mut s = Store::default();
    s.status.generation = 3;
    add_doc(
        &mut s,
        "catalog.md",
        "# Catalog\n\nA product has a price.\n",
    );
    add_doc(
        &mut s,
        "orders.md",
        "# Orders\n\nAn order has a total.\n\n## Holds\n\nA held order waits for review.\n",
    );
    mark(&mut s, "catalog.md", "/catalog", 3);
    mark(&mut s, "orders.md", "/orders", 3);
    mark(&mut s, "orders.md", "/orders/holds", 3);
    let source = |doc: &str, section: &str, quote: &str| SourceRef {
        doc: doc.into(),
        section: section.into(),
        quote: quote.into(),
    };
    let derived = |from: &str| {
        Some(Provenance::Derived {
            from: vec![from.into()],
            reasoning: "a fixture derivation".into(),
        })
    };
    let price = source("catalog.md", "/catalog", "A product has a price.");
    let total = source("orders.md", "/orders", "An order has a total.");
    let held = source(
        "orders.md",
        "/orders/holds",
        "A held order waits for review.",
    );
    for (id, name, mentions, provenance) in [
        ("ent:order", "Order", vec![total.clone()], None),
        ("ent:product", "Product", vec![price.clone()], None),
        ("ent:goods", "Goods", vec![], derived("ent:product")),
    ] {
        let entity = Entity {
            name: name.into(),
            mentions,
            provenance,
            ..Default::default()
        };
        s.graph.entities.insert(id.into(), entity);
    }
    for (id, statement, entity, sources, provenance) in [
        (
            "req:order-1",
            "An order has a total.",
            "ent:order",
            vec![total],
            None,
        ),
        (
            "req:order-2",
            "A held order waits for review.",
            "ent:order",
            vec![held],
            None,
        ),
        (
            "req:product-1",
            "A product has a price.",
            "ent:product",
            vec![price],
            None,
        ),
        (
            "req:goods-1",
            "Goods are priced.",
            "ent:goods",
            vec![],
            derived("req:product-1"),
        ),
    ] {
        let requirement = Requirement {
            statement: statement.into(),
            entities: vec![entity.into()],
            sources,
            provenance,
            ..Default::default()
        };
        s.graph.requirements.insert(id.into(), requirement);
    }
    s.graph.views.insert(
        "view:class/orders".into(),
        View {
            kind: "class".into(),
            title: "Orders".into(),
            members: vec!["ent:order".into()],
            ..Default::default()
        },
    );
    s
}

// Mirrors docs/compiler/reconciler.md#sources-of-a-goal.
#[test]
fn a_goal_rests_on_the_sections_its_target_comes_from() {
    let s = read_store();
    // Every section is open, so what a goal waits for is everything it reads.
    let mut extraction = sources::Extraction::default();
    for section in [
        "catalog.md#/catalog",
        "orders.md#/orders",
        "orders.md#/orders/holds",
    ] {
        extraction.add(&goal("reconcile-section", section, json!({})));
    }
    let reads = |kind: &str, target: &str, change: Value| {
        extraction.holding(&s, &goal(kind, target, change))
    };
    let none = || json!({});
    assert_eq!(reads("retrace", "req:order-2", none()), [HOLDS]);
    assert_eq!(
        reads("rejudge-pair", "req:order-1~req:product-1", none()),
        [CATALOG, ORDERS]
    );
    // An entity rests on its mentions and on the requirements that name it.
    assert_eq!(reads("review-entity", "ent:order", none()), [ORDERS, HOLDS]);
    assert_eq!(reads("generate", "ent:order", none()), [ORDERS, HOLDS]);
    // A fact no document states rests on what it was derived from.
    assert_eq!(reads("retrace", "req:goods-1", none()), [CATALOG]);
    assert_eq!(reads("review-entity", "ent:goods", none()), [CATALOG]);
    assert_eq!(
        reads("retrace", "view:class/orders", none()),
        [ORDERS, HOLDS]
    );
    assert_eq!(
        reads(
            "conform-instance",
            "ent:product",
            json!({"type": "ent:order"})
        ),
        [CATALOG, ORDERS, HOLDS]
    );
    // A diagram area rests on the nodes the goal lists, a source obligation on its section.
    assert_eq!(
        reads(
            "diagram-coverage",
            "structure:ent:order",
            json!({"candidates": {"ent:product": "hash"}})
        ),
        [CATALOG]
    );
    assert_eq!(
        reads("diagram-coverage", "source:orders.md#/orders/holds", none()),
        [HOLDS]
    );
    assert!(reads("retrace", "req:gone", none()).is_empty());

    // A document whose anchors are being placed holds what rests on any of its sections.
    let mut placing = sources::Extraction::default();
    placing.add(&goal("place-anchors", "orders.md", none()));
    assert_eq!(
        placing.holding(&s, &goal("retrace", "req:order-2", none())),
        ["g:place-anchors:orders.md"]
    );
    assert!(placing
        .holding(&s, &goal("retrace", "req:product-1", none()))
        .is_empty());
}

// Mirrors docs/compiler/reconciler.md#readiness.
#[test]
fn unfinished_extraction_holds_only_the_goals_that_read_it() {
    let mut s = read_store();
    touched(&mut s, "ent:order", 4);
    touched(&mut s, "ent:product", 4);
    edited(&mut s, "orders.md#/orders/holds", 5);
    let b = derive(&s);
    assert!(b.is_ready(HOLDS), "{:?}", b.readiness[HOLDS]);
    assert!(
        b.is_ready(REVIEW_PRODUCT),
        "{:?}",
        b.readiness[REVIEW_PRODUCT]
    );
    assert_eq!(
        b.readiness[REVIEW_ORDER].reason(),
        Some("waits for g:reconcile-section:orders.md#/orders/holds, which it reads")
    );
}

// A changed section is unread, whether somebody asked for it or not, so it is open work.
// Gated ledger work only waits beside the verdict.
// Mirrors docs/compiler/compilation.md#convergence.
#[test]
fn an_unread_section_holds_the_verdict_and_gated_ledger_work_does_not() {
    let mut s = read_store();
    let text = "# Refunds\n\nA refund returns the paid amount.\n";
    add_doc(&mut s, "refunds.md", text);
    let refunds = "g:reconcile-section:refunds.md#/refunds";
    let mut control = Control {
        compile: "manual".into(),
        ..control_auto()
    };
    let project = project_for(&s);
    let b = Board::derive(&s, &project, &control);
    assert!(b.unasked.contains(refunds) && b.is_ready(refunds));
    assert!(b.due_goals().is_empty(), "it wakes nobody");
    let c = b.counts();
    assert_eq!((c.open, c.unread, c.ready), (1, 1, 1), "{c:?}");
    assert!(c.gated > 0 && c.gated <= c.blocked, "{c:?}");
    let v = b.verdict();
    assert_eq!((v.state.as_str(), v.open), ("incomplete", 1), "{v}");
    assert_eq!(v.blocked as usize, c.blocked);

    // Asked for, the section wakes whoever is attached. Read, it holds nothing.
    control
        .released
        .compile
        .insert("refunds.md".into(), hash_hex(text));
    let b = Board::derive(&s, &project, &control);
    assert!(b.unasked.is_empty());
    let due: Vec<&str> = b.due_goals().iter().map(|g| g.id.as_str()).collect();
    assert_eq!(due, [refunds]);
    assert_eq!((b.unread(), b.verdict().open), (1, 1), "{}", b.verdict());
    mark(&mut s, "refunds.md", "/refunds", 4);
    let b = Board::derive(&s, &project, &control);
    assert!(b.verdict().converged(), "{}", b.verdict());
    assert!(b.verdict().blocked > 0, "{}", b.verdict());
}

// Text can wait for a compile for months, so what the graph holds does not wait with it.
// Mirrors docs/compiler/reconciler.md#readiness.
#[test]
fn text_nobody_asked_for_holds_no_later_goal() {
    let mut s = read_store();
    touched(&mut s, "ent:order", 4);
    edited(&mut s, "orders.md#/orders/holds", 5);
    let mut control = Control {
        compile: "manual".into(),
        ..control_auto()
    };
    let project = project_for(&s);
    let b = Board::derive(&s, &project, &control);
    assert!(b.unasked.contains(HOLDS) && b.is_ready(HOLDS));
    assert!(b.is_ready(REVIEW_ORDER), "{:?}", b.readiness[REVIEW_ORDER]);
    // Whoever names nothing reads first.
    assert!(b.due_goals().is_empty());

    let text = &s.docs["orders.md"].content_hash;
    let asked = ("orders.md".to_string(), text.clone());
    control.released.compile.extend([asked]);
    let b = Board::derive(&s, &project, &control);
    assert!(!b.is_ready(REVIEW_ORDER));
}

// What somebody asked for starts, whatever text nobody asked for: an earlier level, an open
// placement, or a document that refers to an input.
// Mirrors docs/compiler/reconciler.md#tiers.
#[test]
fn text_somebody_asked_for_waits_for_no_other_text() {
    let board = |s: &Store, asked: &[&str]| {
        let mut control = Control {
            compile: "manual".into(),
            ..control_auto()
        };
        for doc in asked {
            let text = s.docs[*doc].content_hash.clone();
            control.released.compile.insert(doc.to_string(), text);
        }
        Board::derive(s, &project_for(s), &control)
    };
    let mut s = Store::default();
    s.status.generation = 1;
    add_doc(&mut s, "a.md", "# A\n\nAlpha holds Beta.\n");
    add_doc(&mut s, "b.md", "# B\n\nBeta moves.\n");
    let (a, b) = ("g:reconcile-section:a.md#/a", "g:reconcile-section:b.md#/b");
    assert!(!board(&s, &[]).is_ready(b) && !board(&s, &["a.md", "b.md"]).is_ready(b));
    let now = board(&s, &["b.md"]);
    let due: Vec<&str> = now.due_goals().iter().map(|g| g.id.as_str()).collect();
    assert_eq!(due, [b]);
    // The rest of the text is there for whoever reads everything, after it.
    let batches: Vec<&Vec<String>> = now.batches.iter().map(|b| &b.goals).collect();
    assert_eq!(batches, [&vec![b.to_string()], &vec![a.into()]]);

    let mut s = read_store();
    edited(&mut s, "orders.md#/orders/holds", 5);
    let quote = "A product has a price.";
    s.status.alignment.push(crate::model::DocAlignment {
        doc: "catalog.md".into(),
        changes: vec![],
        proposals: vec![crate::model::AnchorProposal {
            anchor: "ent:product".into(),
            from: "catalog.md#/catalog".into(),
            quote: quote.into(),
            excerpt: quote.into(),
            candidates: vec![crate::model::AnchorCandidate {
                section: "catalog.md#/catalog".into(),
                similarity: 0.8,
                quote_locates: false,
                nearest: None,
                excerpt: "Every product has one price.".into(),
            }],
        }],
    });
    let pending = store::CHANGE_ALIGNMENT_PENDING;
    record(&mut s, 5, pending, "catalog.md", "alignment", json!({}));
    let placing = "g:place-anchors:catalog.md";
    assert!(!board(&s, &[]).is_ready(HOLDS));
    assert!(!board(&s, &["catalog.md", "orders.md"]).is_ready(HOLDS));
    let now = board(&s, &["orders.md"]);
    assert!(now.is_ready(HOLDS) && now.is_ready(placing));
    let first: Vec<&String> = now.batches.iter().filter_map(|b| b.goals.first()).collect();
    assert_eq!(first[..2], [HOLDS, placing], "a placement comes after it");

    let mut s = read_store();
    edited(&mut s, "orders.md#/orders/holds", 5);
    add_doc(&mut s, "map.png", "bytes");
    let input = s.docs.get_mut("map.png").unwrap().sections.get_mut("/");
    let input = input.expect("the text before the first heading");
    input.kind = "blob".into();
    input.raw = json!({"references": [{"doc": "orders.md"}]}).to_string();
    let map = "g:reconcile-section:map.png#/";
    assert!(!board(&s, &[]).is_ready(map) && !board(&s, &["orders.md"]).is_ready(map));
    let now = board(&s, &["map.png"]);
    assert!(now.is_ready(map), "{:?}", now.readiness[map]);
    // A selection reads the input alone as well.
    let only = crate::selection::Item::whole("map.png");
    let _selected = crate::selection::enter(crate::selection::Handle::new(Some(vec![only])));
    let now = derive(&s);
    assert!(now.is_ready(map), "{:?}", now.readiness[map]);
}

// Whoever asks for a section asks for what it waits for, also when the anchors of its document
// lost their place after the request. Mirrors
// docs/compiler/control-plane.md#compiling-needs-no-approval.
#[test]
fn a_request_for_a_section_takes_the_placement_along() {
    let mut s = read_store();
    edited(&mut s, "catalog.md#/catalog", 5);
    let quote = "A product has a price.";
    s.status.alignment.push(crate::model::DocAlignment {
        doc: "catalog.md".into(),
        changes: vec![],
        proposals: vec![crate::model::AnchorProposal {
            anchor: "ent:product".into(),
            from: "catalog.md#/catalog".into(),
            quote: quote.into(),
            excerpt: quote.into(),
            candidates: vec![],
        }],
    });
    let pending = store::CHANGE_ALIGNMENT_PENDING;
    record(&mut s, 5, pending, "catalog.md", "alignment", json!({}));
    let placing = "g:place-anchors:catalog.md";
    let mut control = Control {
        compile: "manual".into(),
        ..control_auto()
    };
    let now = Board::derive(&s, &project_for(&s), &control);
    assert!(now.unasked.contains(CATALOG) && now.unasked.contains(placing));
    let asked = &mut control.released;
    crate::control::ask_for_sections(asked, &s);
    asked.sections.retain(|at, _| at == "catalog.md#/catalog");
    let now = Board::derive(&s, &project_for(&s), &control);
    assert!(now.unasked.is_empty(), "{:?}", now.unasked);
    assert!(now.is_ready(placing) && !now.is_ready(CATALOG));
}

// Mirrors docs/compiler/reconciler.md#link-levels.
#[test]
fn link_levels_order_a_first_extraction_only() {
    let fresh = || {
        let mut s = Store::default();
        s.status.generation = 1;
        add_doc(&mut s, "a.md", "# A\n\nAlpha holds Beta.\n");
        add_doc(&mut s, "b.md", "# B\n\nBeta moves.\n");
        s
    };
    let (a, b) = ("g:reconcile-section:a.md#/a", "g:reconcile-section:b.md#/b");
    let board = derive(&fresh());
    assert!(board.is_ready(a), "{:?}", board.readiness[a]);
    assert_eq!(
        board.readiness[b].reason(),
        Some("a first extraction: level 0 documents reconcile first")
    );
    // Nor does a goal that somebody names.
    let mut control = control_auto();
    control.named.insert(b.to_string());
    let board = Board::derive(&fresh(), &project_for(&fresh()), &control);
    assert!(board.is_ready(b), "{:?}", board.readiness[b]);
    assert!(board.batches.iter().any(|batch| batch.goals == [b]));
    // An edit to a document the graph knows waits for no level.
    let mut s = fresh();
    mark(&mut s, "b.md", "/b", 1);
    edited(&mut s, "b.md#/b", 2);
    let board = derive(&s);
    assert!(
        board.is_ready(a) && board.is_ready(b),
        "{:?}",
        board.readiness
    );
    // And it holds none: the later document is read beside it.
    let mut s = fresh();
    mark(&mut s, "a.md", "/a", 1);
    edited(&mut s, "a.md#/a", 2);
    let board = derive(&s);
    assert!(
        board.is_ready(a) && board.is_ready(b),
        "{:?}",
        board.readiness
    );
}

// Mirrors docs/compiler/reconciler.md#batch-order.
#[test]
fn the_newest_evidence_runs_first() {
    // Between documents the newest edit leads. Inside one, sections keep document order.
    let mut s = read_store();
    edited(&mut s, "catalog.md#/catalog", 4);
    edited(&mut s, "orders.md#/orders", 5);
    edited(&mut s, "orders.md#/orders/holds", 9);
    let b = derive(&s);
    let batches: Vec<&Vec<String>> = b.batches.iter().map(|x| &x.goals).collect();
    assert_eq!(
        batches[..2],
        [
            &vec![ORDERS.to_string(), HOLDS.into()],
            &vec![CATALOG.into()]
        ]
    );

    // Judgment on the newer change leads, even when an earlier build parked the older.
    let order_of = |s: &Store| -> Vec<String> {
        let b = derive(s);
        let ids = b.batches.iter().flat_map(|x| &x.goals);
        ids.filter(|id| id.starts_with("g:review-entity:"))
            .cloned()
            .collect()
    };
    let mut s = read_store();
    touched(&mut s, "ent:order", 4);
    touched(&mut s, "ent:product", 9);
    let parked = ParkedGoal {
        goal: derive(&s).goal(REVIEW_ORDER).unwrap().clone(),
        reason: None,
    };
    assert_eq!(order_of(&s), [REVIEW_PRODUCT, REVIEW_ORDER]);
    s.status.parked = vec![parked];
    assert_eq!(order_of(&s), [REVIEW_PRODUCT, REVIEW_ORDER]);

    // Among goals of one age the parked one leads.
    let mut s = read_store();
    touched(&mut s, "ent:order", 9);
    touched(&mut s, "ent:product", 9);
    assert_eq!(order_of(&s), [REVIEW_ORDER, REVIEW_PRODUCT]);
    let parked = ParkedGoal {
        goal: derive(&s).goal(REVIEW_PRODUCT).unwrap().clone(),
        reason: None,
    };
    s.status.parked = vec![parked];
    assert_eq!(order_of(&s), [REVIEW_PRODUCT, REVIEW_ORDER]);
}

// Mirrors docs/compiler/compilation.md#convergence.
#[test]
fn unread_text_holds_the_verdict_and_open_judgment_is_backlog() {
    let mut s = read_store();
    touched(&mut s, "ent:order", 4);
    edited(&mut s, "catalog.md#/catalog", 5);
    let v = derive(&s).verdict();
    assert!(!v.converged(), "{v}");
    assert_eq!(v.open, v.backlog + 1, "{v}");
    mark(&mut s, "catalog.md", "/catalog", 6);
    let after = derive(&s).verdict();
    assert!(after.converged(), "{after}");
    assert_eq!((after.open, after.backlog), (v.backlog, v.backlog));
    assert!(after.backlog > 0, "{after}");
    // A reader of the board learns that the rest can wait.
    let reply = derive(&s).answer_compact();
    assert_eq!(reply["verdict"], after.to_string(), "{reply}");
    let note = reply["note"].as_str().unwrap();
    assert!(note.starts_with("the graph reflects the docs"), "{note}");
    assert!(reply["next"].is_string(), "{reply}");
}

// The compact board names what the verdict waits for, and counts everything else by kind.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn the_compact_board_names_only_what_the_verdict_waits_for() {
    let mut s = read_store();
    for n in 10..30 {
        let (doc, section) = (format!("part-{n}.md"), format!("/part-{n}"));
        let text = format!("# Part {n}\n\nA part has a number.\n");
        add_doc(&mut s, &doc, &text);
        mark(&mut s, &doc, &section, 3);
        edited(&mut s, &format!("{doc}#{section}"), 5);
    }
    // The review of the order waits for the section that states it.
    edited(&mut s, "orders.md#/orders", 5);
    touched(&mut s, "ent:order", 4);
    touched(&mut s, "ent:product", 4);
    let b = derive(&s);
    let reply = b.answer_compact();
    let awaited = |id: &str| id.starts_with("g:reconcile-section:");
    let batches = reply["batches"].as_array().unwrap();
    assert_eq!(batches.len(), 6, "{reply}");
    for batch in batches {
        let goals = batch["goals"].as_array().unwrap();
        assert!(goals.iter().any(|g| awaited(g["id"].as_str().unwrap())));
    }
    let more = reply["moreBatches"].as_array().unwrap();
    assert_eq!(more.len(), 12, "{reply}");
    let left = b.batches.len() - batches.len() - more.len();
    let note = reply["batchesNote"].as_str().unwrap();
    assert!(left > 0 && note.ends_with(&format!("left out: {left}")));
    for batch in more {
        assert!(batch["goals"]
            .as_object()
            .unwrap()
            .values()
            .all(Value::is_u64));
    }
    assert!(reply.get("goals").is_none(), "{reply}");
    let waiting = reply["notReady"]["byReason"].as_object().unwrap().values();
    let first = &reply["notReady"]["byReason"]["other goals come first"];
    assert_eq!(first, &json!(["1 review-entity"]), "{reply}");
    for named in waiting.flat_map(|goals| goals.as_array().unwrap()) {
        let named = named.as_str().unwrap();
        assert!(awaited(named) || !named.starts_with("g:"), "{reply}");
    }
    let shown = reply.to_string();
    assert!(!shown.contains("g:review-entity:"), "{reply}");
    assert!(shown.len() < b.answer().to_string().len(), "{reply}");
}

// Mirrors docs/consumers/gen.md#command.
#[test]
fn a_focused_board_batches_only_the_goals_it_names() {
    let mut s = read_store();
    touched(&mut s, "ent:order", 4);
    touched(&mut s, "ent:product", 9);
    let mut b = derive(&s);
    let open = b.counts().open;
    b.focus(
        &BTreeSet::from([REVIEW_ORDER.to_string()]),
        &s,
        &project_for(&s),
    );
    let batches: Vec<&Vec<String>> = b.batches.iter().map(|x| &x.goals).collect();
    assert_eq!(batches, [&vec![REVIEW_ORDER.to_string()]]);
    assert!(b.open(REVIEW_PRODUCT) && !b.is_ready(REVIEW_PRODUCT));
    assert_eq!(b.counts().open, open);
}
