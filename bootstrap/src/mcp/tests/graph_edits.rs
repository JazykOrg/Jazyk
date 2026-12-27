use super::*;

pub(super) fn fixture(tag: &str) -> (std::path::PathBuf, crate::project::Project, McpServer) {
    let dir = bare_dir(tag);
    crate::vfs::write(
        dir.join("docs/domain.md"),
        "# Domain\n\nA Cart holds items.\n",
    )
    .unwrap();
    crate::vfs::write(
        dir.join("docs/reader.md"),
        "# Reader\n\nThe Cart shows its items.\n",
    )
    .unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let server = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["chat".into()],
        false,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    (dir, project, server)
}

pub(super) fn call(server: &McpServer, name: &str, arguments: Value) -> Value {
    let reply = server
        .handle("tools/call", &json!({"name":name,"arguments":arguments}))
        .unwrap();
    let value: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_ne!(reply["isError"], true, "{name}: {value}");
    value
}

pub(super) fn cart(server: &McpServer) {
    call(
        server,
        "upsert_entity",
        json!({"name":"Cart","mention":{"section":"docs/domain.md#/domain","quote":"A Cart holds items."}}),
    );
}

pub(super) fn requirement(server: &McpServer) -> String {
    call(server, "upsert_requirement", json!({"statement":"The Cart shows its items.","entities":["ent:cart"],"section":"docs/reader.md#/reader","quote":"The Cart shows its items."}))["id"].as_str().unwrap().to_string()
}

#[test]
fn chat_authored_graph_families_work_without_build_goals_or_release() {
    let (dir, project, server) = fixture("chat-graph-families");
    let before = crate::control::Control::load(&project, &project.out);
    cart(&server);
    let rid = requirement(&server);
    let criterion = call(
        &server,
        "upsert_criterion",
        json!({"requirement":rid,"statement":"A Cart containing two items shows both items.","kind":"positive","provenance":{"derived":{"from":[rid],"reasoning":"A concrete case of displaying the cart's contents."}}}),
    );
    assert!(Store::load(&project.out)
        .graph
        .criteria
        .contains_key(criterion["id"].as_str().unwrap()));
    let view = call(
        &server,
        "upsert_view",
        json!({"kind":"class","title":"Cart details","members":["ent:cart"],"reasoning":"Inspect the Cart independently of a build."}),
    );
    call(
        &server,
        "update_view",
        json!({ "reasoning": "Fixture diagram authoring","id":view["id"],"title":"Cart overview"}),
    );
    call(
        &server,
        "set_coverage",
        json!({"section":"docs/reader.md#/reader","state":"covered"}),
    );
    let diagnostic = call(
        &server,
        "report_diagnostic",
        json!({"rule":"ambiguity","severity":"info","subjects":["ent:cart"],"message":"The item ordering is unspecified."}),
    );
    call(
        &server,
        "resolve_diagnostic",
        json!({"id":diagnostic["id"],"reason":"No ordering obligation is stated."}),
    );
    let store = Store::load(&project.out);
    assert_eq!(
        store.graph.views[view["id"].as_str().unwrap()].title,
        "Cart overview"
    );
    assert!(server.open.lock().unwrap().is_none());
    let after = crate::control::Control::load(&project, &project.out);
    assert_eq!(before.compile, after.compile);
    assert_eq!(before.generate, after.generate);
    assert!(!crate::board::Board::compute(&project, &project.out)
        .goals
        .is_empty());
    assert_eq!(store.status.spent.sessions, 0);
    for g in 1..=store.status.generation {
        assert!(
            crate::layout::journal_file(&project.out, g).exists(),
            "missing journal g{g}"
        );
    }
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn graph_transaction_rolls_back_validation_commit_and_document_sync_failures() {
    let (dir, project, server) = fixture("chat-graph-rollback");
    cart(&server);
    let rid = requirement(&server);
    let before = Store::load(&project.out);
    crate::vfs::write(dir.join("docs/new.md"), "# New\n\nAnother input.\n").unwrap();
    let edit = json!({"tool":"update_entity","arguments":{"id":"ent:cart","definition":"A changed definition."}});
    let quote = json!({"tool":"upsert_entity","arguments":{"name":"Input","mention":{"section":"docs/new.md#/new","quote":"Another input."}}});
    for last in [
        json!({"tool":"update_entity","arguments":{"id":"ent:missing","definition":"Must fail."}}),
        json!({"tool":"classify_input","arguments":{"path":"docs/reader.md","mode":"asset","sha256":crate::task_runtime::digest(b"# Reader\n\nThe Cart shows its items.\n"),"reason":"Reader-facing asset."}}),
        json!({"tool":"run_task","arguments":{}}),
        json!({"tool":"edit_graph","arguments":{"edits":[]}}),
        json!({"tool":"update_entity","arguments":{"setId":"foreign","id":"ent:cart"}}),
    ] {
        refusal(server.handle(
            "tools/call",
            &json!({"name":"edit_graph","arguments":{"edits":[quote,edit,last]}}),
        ));
        let after = Store::load(&project.out);
        assert_eq!(after.status.generation, before.status.generation);
        assert_eq!(
            after.graph.entities["ent:cart"].definition,
            before.graph.entities["ent:cart"].definition
        );
        assert!(after.graph.requirements.contains_key(&rid));
        assert!(!after.docs.contains_key("docs/new.md"));
        assert!(!after.decisions.inputs.contains_key("docs/reader.md"));
        assert!(!crate::layout::journal_file(&project.out, before.status.generation + 1).exists());
    }
    let result = call(
        &server,
        "edit_graph",
        json!({"edits":[
            quote,
            {"tool":"delete_requirement","arguments":{"id":rid,"reason":"This reader-facing content is an asset."}},
            {"tool":"classify_input","arguments":{"path":"docs/reader.md","mode":"asset","sha256":crate::task_runtime::digest(b"# Reader\n\nThe Cart shows its items.\n"),"reason":"Reader-facing asset."}}
        ]}),
    );
    assert_eq!(result["committed"], true);
    assert_eq!(result["results"].as_array().unwrap().len(), 3);
    let after = Store::load(&project.out);
    assert!(!after.graph.requirements.contains_key(&rid));
    assert_eq!(after.decisions.inputs["docs/reader.md"].mode, "asset");
    assert!(after.docs.contains_key("docs/new.md"));
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn graph_edits_record_model_judgment_and_explicit_human_decisions_separately() {
    let (dir, project, server) = fixture("chat-graph-provenance");
    cart(&server);
    let rid = requirement(&server);
    let base = json!({"id":rid,"field":"transition","value":{"subject":"ent:cart","from":"empty","to":"shown","trigger":"items selected"}});
    let generation = crate::store::read_generation(&project.out);
    refusal(server.handle("tools/call", &json!({"name":"edit_fact","arguments":base})));
    assert_eq!(crate::store::read_generation(&project.out), generation);
    let mut derived = base.clone();
    derived["provenance"] = json!({"derived":{"from":["ent:cart"],"reasoning":"The Cart changes state when its items are selected."}});
    let reply = call(&server, "edit_fact", derived.clone());
    assert_eq!(reply["path"], "derived");
    let store = Store::load(&project.out);
    assert!(matches!(
        store.graph.requirements[&rid].provenance,
        Some(crate::model::Provenance::Derived { .. })
    ));
    assert!(store.pending_proposals() > 0);
    derived["decision"] = json!("Use this state transition.");
    refusal(server.handle(
        "tools/call",
        &json!({"name":"edit_fact","arguments":derived}),
    ));
    let mut human = base;
    human["decision"] = json!("Use this state transition.");
    let reply = call(&server, "edit_fact", human);
    assert_eq!(reply["path"], "decree");
    assert!(
        matches!(&Store::load(&project.out).graph.requirements[&rid].provenance, Some(crate::model::Provenance::Decree {note: Some(note), ..}) if note == "Use this state transition.")
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A person's decision that no document states is a new fact in one call, alone or in a
// transaction, and what says it already keeps its ID.
// Mirrors docs/compiler/tools.md#a-decision-no-document-states.
#[test]
fn a_decision_becomes_a_new_fact_in_one_call() {
    use crate::model::Provenance;
    let (dir, project, server) = fixture("chat-graph-decided");
    let graph = || Store::load(&project.out).graph;
    let id = |reply: &Value| reply["id"].as_str().unwrap().to_string();
    let decided = |provenance: &Option<Provenance>| match provenance {
        Some(Provenance::Decree { note, .. }) => note.clone().unwrap_or_default(),
        other => panic!("no decision: {other:?}"),
    };
    let cart = json!({"name": "Cart", "definition": "What a customer fills.",
        "attributes": [{"name": "lifetime", "value": "30 days"}],
        "decision": "The cart lives for 30 days."});
    call(&server, "upsert_entity", cart);
    let entity = graph().entities["ent:cart"].clone();
    assert_eq!(decided(&entity.provenance), "The cart lives for 30 days.");
    assert_eq!(entity.attributes[0].provenance, entity.provenance.unwrap());

    let kept = json!({"statement": "A Cart stays on record forever.",
        "entities": ["ent:cart"], "decision": "Keep every cart."});
    let reply = call(&server, "upsert_requirement", kept.clone());
    assert_eq!(reply["created"], true, "{reply}");
    assert!(
        reply["note"].as_str().unwrap().contains("user's decision"),
        "{reply}"
    );
    let rid = id(&reply);
    assert_eq!(
        decided(&graph().requirements[&rid].provenance),
        "Keep every cart."
    );
    assert!(Store::load(&project.out).pending_proposals() > 0);
    let twice = json!({"edits": [{"tool": "upsert_requirement", "arguments": kept}]});
    call(&server, "edit_graph", twice);
    assert_eq!(graph().requirements.len(), 1);

    let case = json!({"requirement": rid, "statement": "A Cart from ten years ago can be read.",
        "decision": "Ten years is a good example."});
    let case = id(&call(&server, "upsert_criterion", case));
    assert_eq!(
        decided(&graph().criteria[&case].provenance),
        "Ten years is a good example."
    );

    // A derivation gives way to the person. The sentence of a document does not.
    let guess = json!({"statement": "A Cart belongs to one customer.", "entities": ["ent:cart"]});
    let mut derived = guess.clone();
    derived["provenance"] = json!({"derived": {"from": ["ent:cart"], "reasoning": "A guess."}});
    let guessed = id(&call(&server, "upsert_requirement", derived));
    let mut confirmed = guess;
    confirmed["decision"] = json!("One cart, one customer.");
    let reply = call(&server, "upsert_requirement", confirmed);
    assert_eq!(id(&reply), guessed);
    assert_eq!(
        decided(&graph().requirements[&guessed].provenance),
        "One cart, one customer."
    );
    let stated = requirement(&server);
    let same = json!({"statement": "The Cart shows its items.", "entities": ["ent:cart"],
        "decision": "It shows them."});
    let reply = call(&server, "upsert_requirement", same);
    assert_eq!(id(&reply), stated);
    let advice = reply["advice"].to_string();
    assert!(advice.contains("docs/reader.md#/reader"), "{reply}");
    assert!(graph().requirements[&stated].provenance.is_none());
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The argument is there where a person can speak, and a refusal says where it goes.
// Mirrors docs/compiler/tools.md#a-decision-no-document-states.
#[test]
fn only_a_conversation_takes_a_decision() {
    let (dir, project, server) = fixture("chat-graph-decided-where");
    let refused = |name: &str, args: Value| {
        refusal(server.handle("tools/call", &json!({"name": name, "arguments": args})))
    };
    let takes = |server: &McpServer| -> Vec<bool> {
        let listed = server.handle("tools/list", &json!({})).unwrap();
        let listed = listed["tools"].as_array().unwrap().clone();
        let tools = ["upsert_entity", "upsert_requirement", "upsert_criterion"];
        let schema = |name: &str| listed.iter().find(|tool| tool["name"] == name).unwrap();
        let decision =
            |name: &str| !schema(name)["inputSchema"]["properties"]["decision"].is_null();
        tools.map(decision).to_vec()
    };
    call(
        &server,
        "read_jazyk_skill",
        json!({"name": "edit-documentation"}),
    );
    assert_eq!(takes(&server), [true; 3]);
    let worker = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags::default(),
    );
    assert_eq!(takes(&worker), [false; 3]);

    let said = json!({"statement": "A Cart is kept.", "entities": []});
    let none = refused("upsert_requirement", said.clone());
    assert!(
        none.contains("`decision` in the user's own words"),
        "{none}"
    );
    let mut misplaced = said.clone();
    misplaced["provenance"] = json!({"decision": {"by": "the owner", "text": "Keep it."}});
    let misplaced = refused("upsert_requirement", misplaced);
    assert!(misplaced.contains("goes into `decision`"), "{misplaced}");

    call(&server, "begin_goals", json!({}));
    let mut decided = said;
    decided["decision"] = json!("Keep it.");
    let batch = refused("upsert_requirement", decided.clone());
    assert!(
        batch.contains("human-only") && batch.contains("edit_graph"),
        "{batch}"
    );
    let beside = json!({"edits": [{"tool": "upsert_requirement", "arguments": decided}]});
    let reply = call(&server, "edit_graph", beside);
    assert_eq!(reply["committed"], true, "{reply}");
    assert!(server.open.lock().unwrap().is_some());
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn independent_transaction_leaves_the_batch_open_to_rebase() {
    let (dir, project, server) = fixture("chat-graph-independent");
    cart(&server);
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    call(&server, "begin_goals", json!({}));
    // Even an unrelated compiler goal does not hide the independent edit surface.
    let mut open = server.open.lock().unwrap();
    for goal in &mut open.as_mut().unwrap().session.scope.goals {
        goal.kind = "declare-edges".into();
    }
    drop(open);
    assert!(tool_names(&server).contains(&"edit_graph".into()));
    assert!(tool_names(&server).contains(&"update_entity".into()));
    refusal(server.handle("tools/call", &json!({"name":"update_entity","arguments":{"id":"ent:cart","definition":"Cannot borrow compiler scope."}})));
    let result = call(
        &server,
        "edit_graph",
        json!({"edits":[{"tool":"update_entity","arguments":{"id":"ent:cart","definition":"An independently edited cart."}}]}),
    );
    // The open batch is not invalidated: its commit rebases onto the edit
    // (docs/compiler/graph.md#commit-conflicts).
    assert_eq!(result["batchRebases"], true);
    assert!(server.open.lock().unwrap().is_some());
    call(
        &server,
        "abandon_goals",
        json!({"reason":"Reload the independent edit."}),
    );
    assert_eq!(
        Store::load(&project.out).graph.entities["ent:cart"]
            .definition
            .as_deref(),
        Some("An independently edited cart.")
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn transaction_cannot_escape_read_only_or_scoped_workers_and_shares_mutation_budget() {
    let (dir, project, mut server) = fixture("chat-graph-boundaries");
    cart(&server);
    let edit = json!({"tool":"edit_fact","arguments":{"id":"ent:cart","field":"definition","value":"A revised cart.","decision":"Use this definition."}});
    let transaction = json!({"edits":[edit]});
    for flags in [
        BridgeFlags {
            reader: true,
            ..Default::default()
        },
        BridgeFlags {
            only: Some("b1-1".into()),
            ..Default::default()
        },
    ] {
        let restricted = McpServer::with_bridge(
            project.clone(),
            project.out.clone(),
            vec!["chat".into()],
            false,
            flags,
        );
        assert!(!tool_names(&restricted).contains(&"edit_graph".into()));
        refusal(restricted.handle(
            "tools/call",
            &json!({"name":"edit_graph","arguments":transaction}),
        ));
    }
    let generation = crate::store::read_generation(&project.out);
    server.mutation_limit = 1;
    let error = refusal(server.handle(
        "tools/call",
        &json!({"name":"edit_graph","arguments":transaction}),
    ));
    assert!(error.contains("mutation-budget"), "{error}");
    assert_eq!(crate::store::read_generation(&project.out), generation);
    assert!(
        Store::load(&project.out).graph.entities["ent:cart"]
            .definition
            .as_deref()
            != Some("A revised cart.")
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_separate_chat_edit_survives_a_compiler_worker_that_finishes_without_work() {
    let (dir, project, chat) = fixture("chat-graph-external");
    cart(&chat);
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    let worker = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    call(&worker, "begin_goals", json!({}));
    call(
        &chat,
        "update_entity",
        json!({"id":"ent:cart","definition":"Edited in another conversation."}),
    );
    let generation = crate::store::read_generation(&project.out);
    // The other conversation's commit does not invalidate the batch: its own gates
    // still answer done, and a commit would rebase or conflict.
    let error = refusal(worker.handle("tools/call", &json!({"name":"done","arguments":{}})));
    assert!(!error.contains("batch-stale"), "{error}");
    worker.eof_finish();
    assert_eq!(crate::store::read_generation(&project.out), generation);
    assert_eq!(
        Store::load(&project.out).graph.entities["ent:cart"]
            .definition
            .as_deref(),
        Some("Edited in another conversation.")
    );
    assert!(crate::control::leases(&project.out).is_empty());
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn independent_mentions_retract_atomically_without_editing_prose_or_live_requirements() {
    let (dir, project, server) = fixture("chat-independent-mention");
    cart(&server);
    let rid = requirement(&server);
    let source = json!({"doc":"docs/domain.md","section":"/domain","quote":"A Cart holds items."});
    let bytes = crate::vfs::read(dir.join("docs/domain.md")).unwrap();
    let classify = json!({"tool":"classify_input","arguments":{"path":"docs/domain.md","mode":"asset","sha256":crate::task_runtime::digest(&bytes),"reason":"Supplied content rather than product requirements."}});
    let generation = crate::store::read_generation(&project.out);
    let invalid = json!({"tool":"retract_entity_mention","arguments":{"id":"ent:cart","source":{"doc":"docs/domain.md","section":"/domain","quote":"Wrong quote."},"reason":"Incorrect extraction."}});
    refusal(server.handle(
        "tools/call",
        &json!({"name":"edit_graph","arguments":{"edits":[invalid,classify.clone()]}}),
    ));
    assert_eq!(crate::store::read_generation(&project.out), generation);
    assert!(Store::load(&project.out).decisions.inputs.is_empty());
    refusal(server.handle("tools/call", &json!({"name":"retract_entity_mention","arguments":{"id":"ent:cart","source":{"doc":"docs/reader.md","section":"/reader","quote":"The Cart shows its items."},"reason":"Must not remove a live requirement's derived mention."}})));
    assert_eq!(crate::store::read_generation(&project.out), generation);
    let result = call(
        &server,
        "edit_graph",
        json!({"edits":[
            {"tool":"retract_entity_mention","arguments":{"id":"ent:cart","source":source,"reason":"Remove the incorrect extraction while preserving the supplied content."}},classify
        ]}),
    );
    assert_eq!(result["committed"], true);
    let store = Store::load(&project.out);
    assert!(store.graph.requirements.contains_key(&rid));
    assert!(store.graph.entities.contains_key("ent:cart"));
    assert!(store.graph.entities["ent:cart"]
        .mentions
        .iter()
        .all(|m| m.doc != "docs/domain.md"));
    assert!(store.graph.entities["ent:cart"]
        .mentions
        .iter()
        .any(|m| m.doc == "docs/reader.md"));
    assert_eq!(store.decisions.inputs["docs/domain.md"].mode, "asset");
    assert_eq!(crate::vfs::read(dir.join("docs/domain.md")).unwrap(), bytes);
    assert_eq!(store.status.spent.sessions, 0);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A mention is named the way every other tool names a sentence. A call that names none, or
// several, hears which ones there are.
// Mirrors docs/compiler/tools.md#write-tools.
#[test]
fn a_mention_is_retracted_by_its_section_and_quote() {
    let (dir, project, server) = fixture("chat-mention-by-quote");
    let text = "# Domain\n\nA Cart holds items.\nThe Cart is\nemptied at night.\n";
    crate::vfs::write(dir.join("docs/domain.md"), text).unwrap();
    cart(&server);
    let at = "docs/domain.md#/domain";
    let night = "The Cart is\nemptied at night.";
    call(
        &server,
        "upsert_entity",
        json!({"name": "Cart", "mention": {"section": at, "quote": night}}),
    );
    let rid = requirement(&server);
    let retract = |more: Value| {
        let mut arguments = json!({"id": "ent:cart", "reason": "It is about the night shift."});
        for (key, value) in more.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        json!({"name": "retract_entity_mention", "arguments": arguments})
    };
    for named in [
        json!({}),
        json!({"section": at}),
        json!({"section": at, "quote": "The Cart is full."}),
    ] {
        let error = refusal(server.handle("tools/call", &retract(named)));
        for held in ["A Cart holds items.", "emptied at night."] {
            assert!(error.contains(at) && error.contains(held), "{error}");
        }
    }
    let shown = json!({"section": "docs/reader.md#/reader", "quote": "The Cart shows its items."});
    let error = refusal(server.handle("tools/call", &retract(shown)));
    assert!(
        error.contains(&rid) && error.contains("entities"),
        "{error}"
    );
    let wrapped = json!({"section": at, "quote": "The Cart is emptied at night."});
    let done = retract(wrapped)["arguments"].clone();
    call(&server, "retract_entity_mention", done);
    let held = Store::load(&project.out).graph.entities["ent:cart"].clone();
    let quotes: Vec<&str> = held.mentions.iter().map(|m| m.quote.as_str()).collect();
    assert_eq!(quotes, ["A Cart holds items.", "The Cart shows its items."]);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn entity_scoped_tasks_exclude_unrelated_work_and_report_prerequisites_honestly() {
    let (dir, _project, _original_server) = fixture("chat-scoped-tasks");
    let config = crate::vfs::read_to_string(dir.join(".jazyk/jazyk.toml")).unwrap();
    crate::vfs::write(
        dir.join(".jazyk/jazyk.toml"),
        config.replace("source = []", "source = [\"src/**\"]"),
    )
    .unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let server = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["chat".into()],
        false,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    crate::vfs::write(
        dir.join("docs/domain.md"),
        "# Domain\n\nA Cart holds items.\n\nA Basket holds items.\n",
    )
    .unwrap();
    cart(&server);
    requirement(&server);
    call(
        &server,
        "upsert_entity",
        json!({"name":"Basket","mention":{"section":"docs/domain.md#/domain","quote":"A Basket holds items."}}),
    );
    call(
        &server,
        "upsert_requirement",
        json!({"statement":"The Basket holds items.","entities":["ent:basket"],"section":"docs/domain.md#/domain","quote":"A Basket holds items."}),
    );
    call(&server, "release_work", json!({"stage":"generate"}));
    let all = call(&server, "generation_tasks", json!({}));
    assert_eq!(all["count"], 2);
    let scoped = call(&server, "generation_tasks", json!({"entity":"ent:cart"}));
    assert_eq!(scoped["count"], 1);
    assert_eq!(scoped["tasks"][0]["entity"], "ent:cart");
    assert_eq!(scoped["readyCount"], 0);
    assert!(scoped["next"]
        .as_str()
        .unwrap()
        .contains("No matching row is ready"));
    // The fixture leaves the entity's judgment and criteria open; generation waits for
    // the criteria alone.
    let blocked = scoped["tasks"][0]["blockedBy"].as_str().unwrap();
    assert!(blocked.contains("derive-criteria on ent:cart"), "{scoped}");
    assert!(!blocked.contains("judgment"), "{scoped}");
    let mut store = Store::load(&project.out);
    store
        .graph
        .redirects
        .insert("ent:old-cart".into(), "ent:cart".into());
    store.save_for_test();
    assert_eq!(
        call(
            &server,
            "generation_tasks",
            json!({"entity":"ent:old-cart"})
        )["count"],
        1
    );
    refusal(server.handle(
        "tools/call",
        &json!({"name":"generation_tasks","arguments":{"entity":false}}),
    ));
    let bindings = call(&server, "binding_tasks", json!({"entity":"ent:cart"}));
    assert!(bindings["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["entity"] == "ent:cart"));
    for name in ["generation_tasks", "binding_tasks", "verification_tasks"] {
        refusal(server.handle(
            "tools/call",
            &json!({"name":name,"arguments":{"entity":"ent:missing"}}),
        ));
    }
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_reads_keep_context_and_skills_across_calls_and_checkpoint_recovery() {
    let (dir, project, server) = fixture("chat-context-memory");
    cart(&server);
    let first = call(&server, "load", json!({"target":"docs/domain.md#/domain"}));
    assert!(first["skill"].as_str().unwrap().contains("extraction"));
    let second = call(&server, "load", json!({"target":"docs/reader.md#/reader"}));
    assert!(second.get("skill").is_none());
    let checkpoint = server.checkpoint().unwrap();
    drop(server);
    let restored = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["chat".into()],
        false,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    restored.restore(checkpoint.clone()).unwrap();
    let status = call(&restored, "graph_status", json!({})).to_string();
    assert!(status.contains("docs/domain.md#/domain"));
    assert!(status.contains("docs/reader.md#/reader"));
    call(
        &restored,
        "unload",
        json!({"target":"docs/domain.md#/domain"}),
    );
    let again = call(
        &restored,
        "load",
        json!({"target":"docs/domain.md#/domain"}),
    );
    assert!(again.get("skill").is_none());
    call(&restored, "expand", json!({"handle":"h:ent:cart"}));
    requirement(&restored);
    let changed = call(&restored, "graph_status", json!({})).to_string();
    assert!(!changed.contains("docs/reader.md#/reader"));
    let fresh = call(
        &restored,
        "load",
        json!({"target":"docs/reader.md#/reader"}),
    );
    assert!(fresh.get("skill").is_none());
    drop(restored);
    let mut scope = crate::tools::WorkScope::serving("mcp-read");
    scope.target = "ent:cart".into();
    let mut targeted = crate::tools::ToolSession::new(Store::load(&project.out), scope, 64, 24_000);
    let reference = targeted
        .dispatch("load", &json!({"target":"docs/domain.md#/domain"}))
        .unwrap();
    assert!(reference.get("skill").is_none());
    let mut legacy = checkpoint;
    legacy.as_object_mut().unwrap().remove("callMemory");
    let old = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["chat".into()],
        false,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    old.restore(legacy).unwrap();
    drop(old);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn filtered_verification_lists_status_rows_without_an_open_verify_goal() {
    let (dir, project, server) = fixture("verification-status-filter");
    cart(&server);
    let rid = requirement(&server);
    let mut ledger = crate::gen::Ledger::default();
    ledger.requirements.insert(rid.clone(), serde_json::from_value(json!({
        "entity":"ent:cart", "files":[],
        "test":{"kind":"programmatic","label":"acceptance","artifact":"missing.rs","name":"cart_case","run":"true","cwd":"."},
        "hashes":{"requirement":"old","test":"old","files":"old"}
    })).unwrap());
    ledger.save(&project.out).unwrap();
    let board = call(&server, "verification_tasks", json!({}));
    assert_eq!(board["count"], 0);
    let status = call(
        &server,
        "verification_tasks",
        json!({"filter":"all","entity":"ent:cart"}),
    );
    assert_eq!(status["count"], 1);
    assert_eq!(status["tasks"][0]["requirement"], rid);
    assert_eq!(status["tasks"][0]["status"], "missing");
    assert!(status.get("readyCount").is_none());
    assert_eq!(
        call(&server, "verification_tasks", json!({"filter":"failing"}))["count"],
        0
    );
    for filter in [json!(false), json!("typo")] {
        refusal(server.handle(
            "tools/call",
            &json!({"name":"verification_tasks","arguments":{"filter":filter}}),
        ));
    }
    crate::vfs::remove_dir_all(dir).unwrap();
}
