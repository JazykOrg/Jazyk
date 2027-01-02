// Requirement, criterion, and view mutations and the change records they write.
use super::*;

// Mirrors docs/compiler/model/criterion.md: a criterion keys on its requirement plus
// statement, a restatement is refused, a statement change on the requirement marks
// its derived criteria revised, and a deleted requirement takes its criteria along.
#[test]
fn criteria_key_on_their_requirement_and_follow_it() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    seed_doc(
        &mut s,
        "t.md",
        "# T\nThe sort utility outputs its lines in ascending order.\n\nGiven the lines 321, 654, 453 the utility outputs 321, 453, 654.\n",
    );
    let quoted = |st: &str| Criterion {
        requirement: "req:t-1".into(),
        statement: st.into(),
        kind: "positive".into(),
        source: Some(mention("t.md", "/t", "Given the lines 321, 654, 453")),
        ..Default::default()
    };
    let ops = vec![
        create("prov:1", "Sort"),
        Op::CreateRequirement {
            id: "req:t-1".into(),
            requirement: Requirement {
                statement: "The sort utility outputs its lines in ascending order.".into(),
                entities: vec!["prov:1".into()],
                sources: vec![mention(
                    "t.md",
                    "/t",
                    "outputs its lines in ascending order",
                )],
                ..Default::default()
            },
        },
        Op::CreateCriterion {
            id: "crit:new-1".into(),
            criterion: quoted("Given the lines 321, 654, 453, the utility outputs 321, 453, 654."),
        },
        Op::CreateCriterion {
            id: "crit:new-2".into(),
            criterion: Criterion {
                requirement: "req:t-1".into(),
                statement: "Given one line, the utility outputs that line unchanged.".into(),
                kind: "boundary".into(),
                provenance: Some(Provenance::Derived {
                    from: vec!["req:t-1".into()],
                    reasoning: "the edge of the ordering rule".into(),
                }),
                ..Default::default()
            },
        },
        Op::CreateCriterion {
            id: "crit:new-3".into(),
            criterion: quoted("The sort utility outputs its lines in ascending order"),
        },
        Op::CreateCriterion {
            id: "crit:new-4".into(),
            criterion: quoted("Given the lines 321, 654, 453, the utility outputs 321, 453, 654"),
        },
    ];
    let r = s.apply(ops, &wi().commit(3, Some(100)));
    assert!(
        r.skipped.iter().any(|x| x.contains("criterion-restates")),
        "{:?}",
        r.skipped
    );
    let ids: Vec<&String> = s.graph.criteria.keys().collect();
    assert_eq!(ids.len(), 2, "{:?}", ids);
    assert!(ids.iter().all(|id| id.starts_with("crit:t-")), "{:?}", ids);
    // The quoted criterion and the derived one, by provenance, not by mint order.
    let quoted_id = s
        .graph
        .criteria
        .iter()
        .find(|(_, c)| c.provenance.is_none())
        .map(|(id, _)| id.clone())
        .unwrap();
    let derived_id = s
        .graph
        .criteria
        .iter()
        .find(|(_, c)| c.provenance.is_some())
        .map(|(id, _)| id.clone())
        .unwrap();
    assert_eq!(s.criteria_of("req:t-1").len(), 2);
    assert!(s.status.has_change(CHANGE_CRIT_CREATED, &quoted_id));
    assert!(s.status.has_change(CHANGE_CRIT_CREATED, &derived_id));
    // The requirement's statement changes: the derived criterion is revised, the
    // quoted one keeps its own quote.
    s.apply(
        vec![Op::UpdateRequirement {
            id: "req:t-1".into(),
            statement: Some(
                "The sort utility outputs its lines in ascending order by default.".into(),
            ),
            entities: None,
            edges: None,
            transition: None,
            clear_transition: false,

            source: None,
            provenance: None,
        }],
        &wi().commit(4, Some(100)),
    );
    assert!(s.status.has_change(CHANGE_CRIT_REVISED, &derived_id));
    assert!(!s.status.has_change(CHANGE_CRIT_REVISED, &quoted_id));
    // The requirement goes: its criteria go with it.
    s.apply(
        vec![Op::DeleteRequirement {
            id: "req:t-1".into(),
            reason: "gone".into(),
        }],
        &wi().commit(5, Some(100)),
    );
    assert!(s.graph.criteria.is_empty());
    assert!(s.status.has_change(CHANGE_CRIT_DELETED, &quoted_id));
    assert!(s.status.has_change(CHANGE_CRIT_DELETED, &derived_id));
}

// A commit writes the change records its mutations caused, each with its cause;
// resolving the goals clears them by id. Mirrors docs/compiler/graph.md#change-records.
#[test]
fn commit_writes_change_records_and_clear_changes_removes_them() {
    let mut s = Store {
        out: own_dir("records"),
        ..Default::default()
    };
    seed_doc(&mut s, "t.md", "# T\nThe Cart holds items.\n");
    let ops = vec![
        create("ent:cart", "Cart"),
        Op::CreateRequirement {
            id: "req:t-1".into(),
            requirement: Requirement {
                statement: "The Cart holds items.".into(),
                entities: vec!["ent:cart".into()],
                sources: vec![mention("t.md", "/t", "The Cart holds items.")],
                ..Default::default()
            },
        },
    ];
    let report = s.apply(ops, &session());
    assert_eq!(report.generation, 1);
    assert_eq!(report.changes.len(), 2, "{:?}", report.changes);
    let entity = report
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_ENTITY)
        .unwrap();
    assert_eq!(
        (
            entity.subject.as_str(),
            entity.mutation,
            entity.via.as_str()
        ),
        ("ent:cart", 1, "fields")
    );
    let created = report
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_REQ_CREATED)
        .unwrap();
    assert_eq!(
        (
            created.subject.as_str(),
            created.mutation,
            created.via.as_str()
        ),
        ("req:t-1", 2, "section")
    );
    assert!(report.changes.iter().all(|c| c.id.starts_with("c1-")));
    assert_ne!(report.changes[0].id, report.changes[1].id);
    // The journal entry names the session's goal and the store version is stamped.
    let entry: JournalEntry = yaml_to(&crate::layout::journal_dir(&s.out).join("g1.yaml")).unwrap();
    assert_eq!(entry.kind, "session");
    assert_eq!(entry.batch, vec!["g:reconcile-section:t.md".to_string()]);
    assert!(entry.opened_goals.is_empty());
    assert_eq!(Store::load(&s.out).status.version, STORE_VERSION);
    // Resolved goals ride on the entry; opened goals land after the board re-derives.
    let mut commit = wi().commit(2, Some(10));
    commit.resolved.push(Resolved {
        goal: "g:reconcile-section:t.md".into(),
        justification: "covered".into(),
        evidence: serde_json::Value::Null,
    });
    let report = s.apply(vec![], &commit);
    s.record_opened_goals(
        report.generation,
        vec![OpenedGoal {
            goal: "g:review-entity:ent:cart".into(),
            cause: Cause {
                generation: 1,
                mutation: 1,
                via: "fields".into(),
            },
        }],
    );
    let entry: JournalEntry = yaml_to(&crate::layout::journal_dir(&s.out).join("g2.yaml")).unwrap();
    assert_eq!(entry.resolved_goals.len(), 1);
    assert_eq!(entry.opened_goals[0].goal, "g:review-entity:ent:cart");
    assert_eq!(entry.rounds, 2);
    // Nobody reviewed the cart yet, so the created record stands. The entity record goes
    // by its id, persisted. Mirrors docs/compiler/graph.md#change-records.
    assert!(s.status.has_change(CHANGE_REQ_CREATED, "req:t-1"));
    let ids = s.status.change_ids(&[CHANGE_ENTITY], "ent:cart");
    assert_eq!(ids.len(), 1);
    s.clear_changes(&ids);
    assert!(!s.status.has_change(CHANGE_ENTITY, "ent:cart"));
    // The section was never covered, so a load finds it dirty again; the cleared
    // record stays cleared.
    let back = Store::load(&s.out);
    assert!(back.status.has_change(CHANGE_SECTION_DIRTY, "t.md#/t"));
    assert!(!back.status.has_change(CHANGE_ENTITY, "ent:cart"));
    assert!(back.unread_statements("ent:cart").is_empty());
}

#[test]
fn same_sentence_subsumed_statement_refreshes_in_place() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    seed_doc(
        &mut s,
        "t.md",
        "# T\n- `createUser` - creates a new user account\n",
    );
    let base = Requirement {
        statement: "The user management system creates a new user account.".into(),
        entities: vec!["ent:um".into()],
        sources: vec![mention(
            "t.md",
            "/t",
            "- `createUser` - creates a new user account",
        )],
        ..Default::default()
    };
    s.apply(
        vec![
            create("ent:um", "User Management"),
            Op::CreateRequirement {
                id: "req:t-1".into(),
                requirement: base.clone(),
            },
        ],
        &session(),
    );
    // A resumed build rewords the same sentence's statement; one fact, one node.
    let reworded = Requirement {
        statement: "The user management system creates a new user account using createUser.".into(),
        ..base
    };
    let r = s.apply(
        vec![Op::CreateRequirement {
            id: "req:t-2".into(),
            requirement: reworded,
        }],
        &session(),
    );
    assert_eq!(s.graph.requirements.len(), 1);
    assert!(s.graph.requirements["req:t-1"]
        .statement
        .contains("using createUser"));
    assert!(r.changed_requirements.contains("req:t-1"));
    assert!(s.status.has_change(CHANGE_REQ_REVISED, "req:t-1"));
    // Distinct atomic facts from one sentence stay separate.
    assert!(!statement_subsumes(
        "The gateway is a REST service.",
        "The gateway is built with Go."
    ));
    // A second fact that repeats the first's words and adds a clause is not a
    // rewording: the deadline and the cancellation it triggers are two statements.
    assert!(!statement_rewords(
        "An Order is paid within 21 days of placement.",
        "When an Order is not paid within 21 days of placement, Orderly cancels it."
    ));
    assert!(!statement_rewords(
        "The Shop sends a confirmation email.",
        "The Shop does not send a confirmation email."
    ));
    assert!(statement_rewords(
        "The Admin CLI creates a user.",
        "The Admin CLI creates a user using createUser."
    ));
    // An obligation modal and a verb ending restate the same fact; a local model
    // minted "the system empties the Cart" beside "shall empty" off one quote.
    assert!(statement_rewords(
        "When the customer checks out, the system shall empty the Cart.",
        "When the customer checks out, the system empties the Cart."
    ));
    // A permission is not the obligation.
    assert!(!statement_rewords(
        "The Customer must cancel the Order.",
        "The Customer can cancel the Order."
    ));
}

#[test]
fn requirement_remaps_provisional_ids_and_derives_edges() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    seed_doc(
        &mut s,
        "t.md",
        "# T\nWhen checkout completes, the system empties the Cart of Products.\n",
    );
    let ops = vec![
        create("prov:1", "Cart"),
        create("prov:2", "Product"),
        Op::CreateRequirement {
            id: "req:t-1".into(),
            requirement: Requirement {
                statement: "When checkout completes, the system empties the Cart.".into(),
                entities: vec!["prov:1".into(), "prov:2".into()],
                edges: vec![ReqEdge {
                    a: "prov:1".into(),
                    b: "prov:2".into(),
                    rel_type: Some("composition".into()),
                    cardinality: Some("1..*".into()),
                }],
                sources: vec![mention("t.md", "/t", "the system empties the Cart")],
                ..Default::default()
            },
        },
    ];
    let r = s.apply(ops, &wi().commit(3, Some(100)));
    assert_eq!(r.applied, 3);
    let req = &s.graph.requirements["req:t-1"];
    assert_eq!(
        req.entities,
        vec!["ent:cart".to_string(), "ent:product".to_string()]
    );
    assert_eq!(s.graph.relationships.len(), 1);
    let rel = s.graph.relationships.values().next().unwrap();
    assert_eq!(rel.strongest(), "composition");
    assert_eq!(rel.contributions[0].cardinality.as_deref(), Some("1..*"));
    // A two-entity requirement with edges owes no declare-edges; one without does.
    assert!(!s.status.has_change(CHANGE_EDGES_MISSING, "req:t-1"));
    s.apply(
        vec![Op::UpdateRequirement {
            id: "req:t-1".into(),
            statement: None,
            entities: None,
            edges: Some(vec![]),
            transition: None,
            clear_transition: false,

            source: None,
            provenance: None,
        }],
        &session(),
    );
    assert!(s.status.has_change(CHANGE_EDGES_MISSING, "req:t-1"));
    assert!(s.graph.relationships.is_empty());
}

// A transition that comes off is a change of the fact, and the journal says so. An entry
// that says nothing about it reads as before.
// Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn a_transition_comes_off_and_the_journal_says_so() {
    let mut s = Store {
        out: own_dir("transition-off"),
        ..Default::default()
    };
    seed_doc(&mut s, "t.md", "# T\nThe order ships.\n");
    s.apply(
        vec![
            create("ent:order", "Order"),
            Op::CreateRequirement {
                id: "req:t-1".into(),
                requirement: Requirement {
                    entities: vec!["ent:order".into()],
                    transition: Some(Transition {
                        subject: "ent:order".into(),
                        from: "packed".into(),
                        to: "shipped".into(),
                        trigger: None,
                        guard: None,
                    }),
                    ..seeded_req("t.md", "The order ships.")
                },
            },
        ],
        &session(),
    );
    assert_eq!(s.graph.state_machines.len(), 1);
    let off = |clear_transition| Op::UpdateRequirement {
        id: "req:t-1".into(),
        statement: None,
        entities: None,
        edges: None,
        transition: None,
        clear_transition,
        source: None,
        provenance: None,
    };
    let r = s.apply(vec![off(true)], &session());
    assert_eq!(r.applied, 1, "{:?}", r.skipped);
    assert!(s.graph.requirements["req:t-1"].transition.is_none());
    assert!(s.graph.state_machines.is_empty());
    let entry = journal_entry(&s, r.generation);
    assert_eq!(entry.mutations[0]["clear_transition"], true);
    let kept = serde_json::to_value(off(false)).unwrap();
    assert!(kept["clear_transition"].is_null(), "{kept}");
    let read: Op = serde_json::from_value(kept).unwrap();
    assert!(matches!(
        read,
        Op::UpdateRequirement {
            clear_transition: false,
            ..
        }
    ));
}

// A quote given again with other line breaks is the quote the requirement has: its spelling
// stays, no entity is reviewed for it, and its mentions stay derived.
// Mirrors docs/compiler/model.md#provenance.
#[test]
fn a_quote_given_again_with_other_line_breaks_changes_nothing() {
    let mut s = Store {
        out: own_dir("quote-again"),
        ..Default::default()
    };
    seed_doc(&mut s, "t.md", "# T\nThe order ships\non Monday.\n");
    let ships = "The order ships\non Monday.";
    let requirement = Requirement {
        entities: vec!["ent:order".into()],
        sources: vec![mention("t.md", "/t", ships)],
        ..seeded_req("t.md", "The order ships on Monday.")
    };
    s.apply(
        vec![
            create("ent:order", "Order"),
            Op::CreateRequirement {
                id: "req:t-1".into(),
                requirement,
            },
        ],
        &session(),
    );
    let own = s.graph.requirements["req:t-1"].sources[0].clone();
    let at = |quote: &str| SourceRef {
        quote: quote.into(),
        ..own.clone()
    };
    let (again, other) = (at("The order ships on Monday."), at("The order ships"));
    let file = s.out.join("graph/entities/ent~order.yaml");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("Monday"));
    let requote = |source: &SourceRef| Op::UpdateRequirement {
        id: "req:t-1".into(),
        statement: None,
        entities: None,
        edges: None,
        transition: None,
        clear_transition: false,
        source: Some(source.clone()),
        provenance: None,
    };
    let unchanged = |s: &Store| {
        let entry = journal_entry(s, s.status.generation);
        entry.mutations[0]["unchanged"].clone()
    };
    s.status.changes.clear();
    let r = s.apply(vec![requote(&again)], &session());
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(unchanged(&s), true);
    assert_eq!(s.graph.requirements["req:t-1"].sources[0].quote, ships);
    assert!(!s.status.has_change(CHANGE_ENTITY, "ent:order"));
    assert_eq!(s.graph.entities["ent:order"].mentions.len(), 1);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("Monday"));
    // Another quote is a change. It leaves the statement as the reviews know it.
    s.take_as_reviewed();
    s.apply(vec![requote(&other)], &session());
    assert!(unchanged(&s).is_null());
    assert_eq!(s.graph.requirements["req:t-1"].sources, [other]);
    assert!(!s.status.has_change(CHANGE_ENTITY, "ent:order"));
}

// A deleted requirement's records name its own journal mutation; each cascaded
// criterion delete names its own. Mirrors docs/compiler/graph.md#change-records.
#[test]
fn a_requirement_delete_names_its_own_mutation() {
    let mut s = Store {
        out: own_dir("delete-cascade"),
        ..Default::default()
    };
    seed_doc(
        &mut s,
        "t.md",
        "# T\nThe sort utility outputs its lines in ascending order.\n",
    );
    s.apply(
        vec![
            create("ent:sort", "Sort"),
            Op::CreateRequirement {
                id: "req:t-1".into(),
                requirement: Requirement {
                    statement: "The sort utility outputs its lines in ascending order.".into(),
                    entities: vec!["ent:sort".into()],
                    sources: vec![mention(
                        "t.md",
                        "/t",
                        "outputs its lines in ascending order",
                    )],
                    ..Default::default()
                },
            },
            Op::CreateCriterion {
                id: "crit:new-1".into(),
                criterion: Criterion {
                    requirement: "req:t-1".into(),
                    statement: "Given one line, the utility outputs that line unchanged.".into(),
                    kind: "boundary".into(),
                    provenance: Some(derived(&["req:t-1"])),
                    ..Default::default()
                },
            },
        ],
        &session(),
    );
    let r = s.apply(
        vec![Op::DeleteRequirement {
            id: "req:t-1".into(),
            reason: "gone".into(),
        }],
        &session(),
    );
    let entry = journal_entry(&s, r.generation);
    let op_at = |m: usize| {
        entry.mutations[m - 1]["op"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    let req = r
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_REQ_DELETED && c.subject == "req:t-1")
        .expect("a requirement-deleted record");
    assert_eq!(
        op_at(req.mutation),
        "delete_requirement",
        "{:?}",
        entry.mutations
    );
    let crit = r
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_CRIT_DELETED)
        .expect("a criterion-deleted record");
    assert_eq!(
        op_at(crit.mutation),
        "delete_criterion",
        "{:?}",
        entry.mutations
    );
}

// Views: upsert by kind and title, curation clears default, deletes of a member
// are allowed and noted, a default view refuses deletion, a bump raises the limit.
// `via` on a view-member-gone record names the list the dead node sat in, and a
// change on a type reaches its instances as `attributes`.
// Mirrors docs/compiler/reconciler.md#change-records.
#[test]
fn via_names_the_view_list_and_a_types_change_reaches_instances_as_attributes() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    seed_doc(&mut s, "t.md", "# T\nAna is a customer. The extra thing.\n");
    let stated = |name: &str, quote: &str| Entity {
        name: name.into(),
        mentions: vec![mention("t.md", "/t", quote)],
        ..Default::default()
    };
    let r = s.apply(
        vec![
            Op::CreateEntity {
                id: "ent:customer".into(),
                entity: stated("Customer", "customer"),
            },
            Op::CreateEntity {
                id: "ent:ana".into(),
                entity: stated("Ana", "Ana"),
            },
            Op::CreateEntity {
                id: "ent:extra".into(),
                entity: stated("Extra", "extra"),
            },
            Op::CreateRequirement {
                id: "req:t-1".into(),
                requirement: Requirement {
                    statement: "Ana is a Customer.".into(),
                    entities: vec!["ent:ana".into(), "ent:customer".into()],
                    edges: vec![ReqEdge {
                        a: "ent:ana".into(),
                        b: "ent:customer".into(),
                        rel_type: Some("instantiation".into()),
                        cardinality: None,
                    }],
                    sources: vec![mention("t.md", "/t", "Ana is a customer")],
                    ..Default::default()
                },
            },
            Op::CreateView {
                id: "view:class/zoo".into(),
                view: View {
                    kind: "class".into(),
                    title: "Zoo".into(),
                    members: vec!["ent:customer".into()],
                    collapse: vec!["ent:extra".into()],
                    provenance: Some(derived(&["ent:customer"])),
                    ..Default::default()
                },
            },
        ],
        &session(),
    );
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let r = s.apply(
        vec![Op::DeleteEntity {
            id: "ent:extra".into(),
            reason: "noise".into(),
        }],
        &session(),
    );
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let gone = r
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_VIEW_MEMBER_GONE && c.subject == "view:class/zoo")
        .expect("view-member-gone");
    assert_eq!(gone.via, "collapse");
    assert_eq!(gone.detail["gone"], serde_json::json!(["ent:extra"]));
    let r = s.apply(
        vec![Op::UpdateEntity {
            id: "ent:customer".into(),
            name: None,
            definition: Some("a person who buys".into()),
            add_aliases: Vec::new(),
            remove_aliases: Vec::new(),
            clear_parent: false,
            not_about_add: Vec::new(),
            add_mention: None,
            stereotype: None,
            parent: None,
            set_attributes: None,
            add_attributes: Vec::new(),
            remove_attributes: Vec::new(),
            provenance: None,
        }],
        &session(),
    );
    let inst = r
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_INSTANCE && c.subject == "ent:ana")
        .expect("instance-changed on the instance");
    assert_eq!(inst.via, "attributes");
    assert_eq!(inst.detail["type"], "ent:customer");
}

#[test]
fn commits_refresh_derived_graph_and_rendered_views() {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    let order = "ent:order";
    let payment = "ent:payment";
    let charge = "ent:charge";
    let first = "req:authorize";
    let second = "req:capture";
    let authored_view = "view:class/payments";
    let query_view = "view:class/services";
    let late_query_view = "view:class/current-services";
    let authorize = "Order authorizes Payment.";
    let capture = "Payment confirms Order.";
    seed_doc(
        &mut store,
        "t.md",
        &format!("# T\n\n{authorize} {capture}\n"),
    );

    let edge = |a: &str, b: &str, kind: &str| ReqEdge {
        a: a.into(),
        b: b.into(),
        rel_type: Some(kind.into()),
        cardinality: None,
    };
    let requirement =
        |id: &str, quote: &str, edges: Vec<ReqEdge>, from: &str, to: &str| Op::CreateRequirement {
            id: id.into(),
            requirement: Requirement {
                statement: quote.into(),
                entities: vec![order.into(), payment.into()],
                edges,
                transition: Some(Transition {
                    subject: order.into(),
                    from: from.into(),
                    to: to.into(),
                    trigger: None,
                    guard: None,
                }),
                sources: vec![mention("t.md", "/t", quote)],
                ..Default::default()
            },
        };
    let members = vec![order.to_string(), payment.to_string()];
    let mut payment_entity = entity("Payment");
    payment_entity.stereotype = Some("service".into());
    let service_view = |id: &str, title: &str| Op::CreateView {
        id: id.into(),
        view: View {
            kind: "class".into(),
            title: title.into(),
            query: Some(crate::model::ViewQuery {
                stereotype: Some("service".into()),
                ..Default::default()
            }),
            provenance: Some(derived(&[order])),
            ..Default::default()
        },
    };
    let applied = store.apply(
        vec![
            create(order, "Order"),
            Op::CreateEntity {
                id: payment.into(),
                entity: payment_entity,
            },
            Op::CreateView {
                id: authored_view.into(),
                view: View {
                    kind: "class".into(),
                    title: "Payments".into(),
                    members: members.clone(),
                    provenance: Some(derived(&[order])),
                    ..Default::default()
                },
            },
            service_view(query_view, "Services"),
        ],
        &session(),
    );
    assert!(applied.skipped.is_empty(), "{:?}", applied.skipped);
    let diagram = crate::layout::diagrams_dir(&store.out).join("class/payments.puml");
    let before = std::fs::read_to_string(&diagram).unwrap();
    assert!(store.graph.relationships.is_empty());
    assert!(store.graph.state_machines.is_empty());
    assert_eq!(store.graph.views[query_view].members, [payment]);

    let mut service = entity("Charge");
    service.stereotype = Some("service".into());
    let applied = store.apply(
        vec![
            Op::CreateEntity {
                id: charge.into(),
                entity: service,
            },
            requirement(
                first,
                authorize,
                vec![edge(order, payment, "dependency")],
                "open",
                "authorized",
            ),
            requirement(
                second,
                capture,
                vec![edge(payment, order, "association")],
                "authorized",
                "paid",
            ),
        ],
        &session(),
    );
    assert!(applied.skipped.is_empty(), "{:?}", applied.skipped);
    assert_eq!(applied.applied, 3);
    assert!(store.graph.requirements.contains_key(first));
    let contributions = &store.graph.relationships["rel:order~payment"].contributions;
    assert_eq!(contributions.len(), 2);
    assert!(contributions
        .iter()
        .any(|c| c.a == order && c.b == payment && c.r#type == "dependency"));
    assert!(contributions
        .iter()
        .any(|c| c.a == payment && c.b == order && c.r#type == "association"));
    assert_eq!(store.graph.state_machines.len(), 1);
    let machine = &store.graph.state_machines["sm:order"];
    assert_eq!(machine.subject, order);
    assert_eq!(machine.transitions.len(), 2);
    assert!(machine
        .transitions
        .iter()
        .any(|t| t.from == "open" && t.to == "authorized"));
    assert!(machine
        .transitions
        .iter()
        .any(|t| t.from == "authorized" && t.to == "paid"));
    assert_eq!(store.graph.views[query_view].members, [payment, charge]);
    let rendered = std::fs::read_to_string(&diagram).unwrap();
    assert_ne!(rendered, before);
    assert_eq!(store.graph.views[authored_view].members, members);

    let applied = store.apply(
        vec![
            Op::UpdateRequirement {
                id: second.into(),
                statement: None,
                entities: None,
                edges: Some(vec![edge(payment, order, "instantiation")]),
                transition: None,
                clear_transition: false,
                source: None,
                provenance: None,
            },
            service_view(late_query_view, "Current services"),
        ],
        &session(),
    );
    assert!(applied.skipped.is_empty(), "{:?}", applied.skipped);
    let contributions = &store.graph.relationships["rel:order~payment"].contributions;
    assert!(contributions.iter().any(|c| c.r#type == "instantiation"));
    assert_eq!(store.graph.views[late_query_view].members, [charge]);
    let revised = std::fs::read_to_string(&diagram).unwrap();
    assert_ne!(revised, rendered);
    assert_eq!(
        Store::load(&store.out).graph.views[authored_view].members,
        members
    );

    let applied = store.apply(
        vec![Op::DeleteRequirement {
            id: second.into(),
            reason: "Capture requirement withdrawn".into(),
        }],
        &session(),
    );
    assert!(applied.skipped.is_empty(), "{:?}", applied.skipped);
    let contributions = &store.graph.relationships["rel:order~payment"].contributions;
    assert_eq!(contributions.len(), 1);
    assert_eq!(contributions[0].requirements, [first]);
    let transitions = &store.graph.state_machines["sm:order"].transitions;
    assert_eq!(transitions.len(), 1);
    assert_eq!(transitions[0].requirements, [first]);
    assert_eq!(
        store.graph.views[late_query_view].members,
        [charge, payment]
    );
    assert_eq!(
        Store::load(&store.out).graph.views[authored_view].members,
        members
    );
    crate::vfs::remove_dir_all(&store.out).unwrap();
}

#[test]
fn views_curate_delete_and_bump() {
    let mut s = Store {
        out: own_dir("views"),
        ..Default::default()
    };
    seed_doc(&mut s, "t.md", "# T\ncart and order\n");
    let req = |id: &str, statement: &str| Op::CreateRequirement {
        id: id.into(),
        requirement: Requirement {
            statement: statement.into(),
            entities: vec!["ent:cart".into()],

            sources: vec![mention("t.md", "/t", "cart and order")],
            ..Default::default()
        },
    };
    s.apply(
        vec![
            create("ent:cart", "Cart"),
            create("ent:order", "Order"),
            req("req:t-1", "The cart opens."),
            req("req:t-2", "The cart closes."),
        ],
        &session(),
    );
    assert!(s.graph.views.is_empty());
    s.apply(
        vec![
            Op::CreateView {
                id: "view:class/public".into(),
                view: View {
                    kind: "class".into(),
                    title: "Public".into(),
                    members: vec!["ent:cart".into(), "ent:order".into()],
                    provenance: Some(derived(&["ent:cart"])),
                    ..Default::default()
                },
            },
            Op::CreateView {
                id: "view:usecase/t".into(),
                view: View {
                    kind: "use-case".into(),
                    title: "T".into(),
                    members: vec!["req:t-1".into(), "req:t-2".into()],
                    provenance: Some(derived(&["req:t-1"])),
                    ..Default::default()
                },
            },
        ],
        &session(),
    );
    assert_eq!(s.graph.views.len(), 2);
    // An upsert on the default's kind and title lands on it and curates it.
    let r = s.apply(
        vec![Op::CreateView {
            id: "view:class/whatever".into(),
            view: View {
                kind: "class".into(),
                title: "public".into(),
                members: vec!["ent:cart".into()],
                query: Some(ViewQuery {
                    scope: Some("public".into()),
                    ..Default::default()
                }),
                provenance: Some(derived(&["ent:cart"])),
                ..Default::default()
            },
        }],
        &session(),
    );
    assert_eq!(r.applied, 1, "{:?}", r.skipped);
    let v = &s.graph.views["view:class/public"];
    assert!(!v.default);
    // The query the session gave the curated view keeps recomputing membership:
    // the match the session left out joins as a query-match change.
    assert_eq!(v.members, vec!["ent:cart", "ent:order"]);
    assert!(s.status.has_change(CHANGE_QUERY_MATCH, "view:class/public"));
    assert!(!s.graph.views.contains_key("view:class/whatever"));
    // A curated view is never removed by the recompute, and its members survive.
    s.apply(
        vec![Op::UpdateView {
            clear_query: false,
            clear_excluded: false,
            authored: BTreeMap::new(),
            id: "view:usecase/t".into(),
            title: Some("Cart flow".into()),
            members: None,
            add_members: Vec::new(),
            remove_members: Vec::new(),
            query: None,
            collapse: None,
            exclude: vec![Exclusion {
                id: "req:t-2".into(),
                note: "example, not flow".into(),
            }],
            reasoning: Some("trimmed".into()),
        }],
        &session(),
    );
    let v = &s.graph.views["view:usecase/t"];
    assert!(!v.default);
    assert_eq!(v.title, "Cart flow");
    assert_eq!(v.members, vec!["req:t-1"]);
    assert_eq!(v.excluded.len(), 1);
    // Deleting a member of a curated view is allowed; the view owes a retrace.
    let r = s.apply(
        vec![Op::DeleteRequirement {
            id: "req:t-1".into(),
            reason: "gone".into(),
        }],
        &session(),
    );
    assert_eq!(r.applied, 1);
    assert_eq!(s.graph.views["view:usecase/t"].members, vec!["req:t-1"]);
    let gone = s
        .status
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_VIEW_MEMBER_GONE)
        .expect("view-member-gone");
    assert_eq!(gone.subject, "view:usecase/t");
    assert_eq!(gone.via, "members");
    assert_eq!(gone.detail["gone"], serde_json::json!(["req:t-1"]));
    // A bump on a view records the limit and curates it; a limit of the wrong kind
    // is refused.
    let r = s.apply(
        vec![
            Op::BumpLimit {
                id: "view:class/public".into(),
                limit: "members-per-structural-view".into(),
                value: 25,
                provenance: Provenance::Decree {
                    author: "owner".into(),
                    at: "now".into(),
                    note: None,
                },
            },
            Op::BumpLimit {
                id: "ent:cart".into(),
                limit: "edges-per-view".into(),
                value: 25,
                provenance: Provenance::Decree {
                    author: "owner".into(),
                    at: "now".into(),
                    note: None,
                },
            },
        ],
        &Commit::store("decree"),
    );
    assert_eq!(r.applied, 1, "{:?}", r.skipped);
    assert_eq!(
        s.graph.views["view:class/public"].limits["members-per-structural-view"].value,
        25
    );
    assert!(r.skipped[0].contains("does not apply to an entity"));
    let entry: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", r.generation)))
            .unwrap();
    assert_eq!(entry.kind, "decree");
    assert_eq!(entry.mutations[0]["op"], "bump_limit");
    // Now deletable.
    let r = s.apply(
        vec![Op::DeleteView {
            id: "view:class/public".into(),
            reason: "noise".into(),
        }],
        &session(),
    );
    assert_eq!(r.applied, 1, "{:?}", r.skipped);
    // Recompute cannot recreate a deleted authored definition.
    s.apply(vec![], &session());
    assert!(!s.graph.views.contains_key("view:class/public"));
}

// The 51st requirement crosses requirements-per-entity; a bump on the entity
// raises the threshold and the record clears. Mirrors docs/compiler/graph.md#limits.
#[test]
fn threshold_crossed_on_the_fifty_first_requirement_and_cleared_by_a_bump() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    seed_doc(&mut s, "t.md", "# T\nthe order\n");
    let mut ops = vec![create("ent:order", "Order")];
    for i in 0..50 {
        ops.push(Op::CreateRequirement {
            id: format!("req:t-{}", i + 1),
            requirement: Requirement {
                statement: format!("The order does thing number {}.", i),
                entities: vec!["ent:order".into()],
                sources: vec![mention("t.md", "/t", "the order")],
                ..Default::default()
            },
        });
    }
    s.apply(ops, &session());
    assert!(!s.status.has_change(CHANGE_THRESHOLD_CROSSED, "ent:order"));
    let r = s.apply(
        vec![Op::CreateRequirement {
            id: "req:t-51".into(),
            requirement: Requirement {
                statement: "The order does one thing more.".into(),
                entities: vec!["ent:order".into()],
                sources: vec![mention("t.md", "/t", "the order")],
                ..Default::default()
            },
        }],
        &session(),
    );
    let crossed = r
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_THRESHOLD_CROSSED)
        .expect("threshold-crossed");
    assert_eq!(crossed.subject, "ent:order");
    assert_eq!(crossed.via, "limits");
    assert_eq!(crossed.detail["limit"], "requirements-per-entity");
    assert_eq!(crossed.detail["count"], 51);
    assert_eq!(crossed.detail["level"], "soft");
    assert_eq!(crossed.detail["goal"], "abstract-entity");
    let id = crossed.id.clone();
    // Another commit keeps the record (no duplicate, same id), refreshing the count.
    let r = s.apply(
        vec![Op::CreateRequirement {
            id: "req:t-52".into(),
            requirement: Requirement {
                statement: "The order ships by courier.".into(),
                entities: vec!["ent:order".into()],
                sources: vec![mention("t.md", "/t", "the order")],
                ..Default::default()
            },
        }],
        &session(),
    );
    assert!(r.changes.iter().all(|c| c.kind != CHANGE_THRESHOLD_CROSSED));
    let standing: Vec<&ChangeRecord> = s
        .status
        .changes
        .iter()
        .filter(|c| c.kind == CHANGE_THRESHOLD_CROSSED)
        .collect();
    assert_eq!(standing.len(), 1);
    assert_eq!(standing[0].id, id);
    assert_eq!(standing[0].detail["count"], 52);
    // The bump raises the threshold: the crossing lapses.
    s.apply(
        vec![Op::BumpLimit {
            id: "ent:order".into(),
            limit: "requirements-per-entity".into(),
            value: 70,
            provenance: Provenance::Decree {
                author: "owner".into(),
                at: "now".into(),
                note: Some("the order is the hub".into()),
            },
        }],
        &Commit::store("decree"),
    );
    assert!(!s.status.has_change(CHANGE_THRESHOLD_CROSSED, "ent:order"));
    assert_eq!(
        s.graph.entities["ent:order"].limits["requirements-per-entity"].value,
        70
    );
}

#[test]
fn simultaneous_hard_thresholds_survive_reload_as_one_abstraction_goal() {
    const ORDER: &str = "ent:order";
    const CHILDREN: &str = crate::limits::CHILDREN_PER_ENTITY;
    const REQUIREMENTS: &str = "requirements-per-entity";
    let (child_soft, child_hard) = crate::limits::threshold(CHILDREN, None).unwrap();
    let (req_soft, req_hard) = crate::limits::threshold(REQUIREMENTS, None).unwrap();
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let mut text = String::from("# T\nThe order owns its parts.\n");
    let mut ops = vec![Op::CreateEntity {
        id: ORDER.into(),
        entity: stated("Order", "The order owns its parts.", None),
    }];
    for i in 0..=child_hard {
        let name = format!("Part {i}");
        let quote = format!("The order contains {name}.");
        text.push_str(&quote);
        text.push('\n');
        ops.push(Op::CreateEntity {
            id: format!("ent:part-{i}"),
            entity: stated(&name, &quote, Some(ORDER)),
        });
    }
    for i in 0..=req_hard {
        let statement = format!("The order validates field {i}.");
        text.push_str(&statement);
        text.push('\n');
        ops.push(Op::CreateRequirement {
            id: format!("req:field-{i}"),
            requirement: Requirement {
                sources: vec![mention("t.md", "/t", &statement)],
                statement,
                entities: vec![ORDER.into()],
                ..Default::default()
            },
        });
    }
    seed_doc(&mut s, "t.md", &text);

    let crossings = |records: &[ChangeRecord]| {
        let mut records: Vec<_> = records
            .iter()
            .filter(|c| c.kind == CHANGE_THRESHOLD_CROSSED && c.subject == ORDER)
            .cloned()
            .collect();
        records.sort_by(|a, b| a.detail["limit"].as_str().cmp(&b.detail["limit"].as_str()));
        records
    };
    let abstraction = |s: &Store| {
        let goals = crate::goals::kind("abstract-entity")
            .unwrap()
            .derive_goals(s, &crate::gen::GenSettings::from_out(&s.out));
        assert_eq!(goals.len(), 1, "{goals:?}");
        let goal = &goals[0];
        assert_eq!(goal.id, "g:abstract-entity:ent:order");
        assert!(goal.mandatory);
        goal.change.clone()
    };

    let report = s.apply(ops, &session());
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let emitted = crossings(&report.changes);
    assert_eq!(emitted.len(), 2, "the commit emitted both crossings");

    let mut s = Store::load(&s.out);
    let persisted = crossings(&s.status.changes);
    assert_eq!(persisted, emitted, "both emitted crossings survive reload");
    let children = &persisted[0];
    let requirements = &persisted[1];
    assert_eq!(children.detail["limit"], CHILDREN);
    assert_eq!(requirements.detail["limit"], REQUIREMENTS);
    assert_ne!(children.id, requirements.id);
    let combined = abstraction(&s);
    assert_eq!(combined["fan_out"], child_hard + 1);
    assert_eq!(
        combined["limit"],
        serde_json::json!({"soft": child_soft, "hard": child_hard})
    );
    assert_eq!(
        combined["limits"],
        serde_json::json!([{
            "limit": REQUIREMENTS, "count": req_hard + 1,
            "soft": req_soft, "hard": req_hard, "level": "hard"
        }])
    );

    // Recreate the one-record state through the store API, keeping the graph intact.
    s.clear_changes(std::slice::from_ref(&requirements.id));
    let mut s = Store::load(&s.out);
    assert_eq!(crossings(&s.status.changes), vec![children.clone()]);
    let report = s.apply(vec![], &session());
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let regenerated = crossings(&report.changes);
    assert_eq!(regenerated.len(), 1);
    assert_eq!(regenerated[0].detail, requirements.detail);
    assert_eq!(regenerated[0].generation, report.generation);
    assert_ne!(regenerated[0].id, requirements.id);
    let mut s = Store::load(&s.out);
    assert_eq!(
        crossings(&s.status.changes),
        vec![children.clone(), regenerated[0].clone()]
    );

    let report = s.apply(
        vec![Op::BumpLimit {
            id: ORDER.into(),
            limit: REQUIREMENTS.into(),
            value: req_hard + 1,
            provenance: Provenance::Decree {
                author: "owner".into(),
                at: "now".into(),
                note: Some("The order owns these validations.".into()),
            },
        }],
        &Commit::store("decree"),
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    let s = Store::load(&s.out);
    assert_eq!(crossings(&s.status.changes), vec![children.clone()]);
    let fan_out = abstraction(&s);
    assert_eq!(fan_out["fan_out"], child_hard + 1);
    assert!(fan_out.get("limits").is_none());
}
