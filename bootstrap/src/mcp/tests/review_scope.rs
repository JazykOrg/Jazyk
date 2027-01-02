use super::*;
use crate::model::{Coverage, DocRecord, Entity, Requirement, SourceRef};
use std::path::{Path, PathBuf};

const AB: &str = "g:rejudge-pair:req:a~req:b";
const AC: &str = "g:rejudge-pair:req:a~req:c";
const XY: &str = "g:rejudge-pair:req:x~req:y";

struct Fixture {
    root: PathBuf,
    project: crate::project::Project,
    store: Store,
    long_quote: String,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = bare_dir(tag);
        let long_quote = "Nightly settlement archive records the approval audit. "
            .repeat(20)
            .trim_end()
            .to_string();
        let prose =
            format!("# A\n\n{long_quote}\n\nreq:literal\n\nAlternate evidence for the archive.\n");
        crate::vfs::write(root.join("docs/a.md"), &prose).unwrap();
        let project = crate::document_sets::Workspace::load(&root)
            .unwrap()
            .resolve(Some("ds_main"))
            .unwrap();
        let mut store = Store::load(&project.out);
        store.status.generation = 7;
        let sections = crate::md::parse_sections(&prose);
        store.docs.insert(
            "docs/a.md".into(),
            DocRecord {
                content_hash: crate::model::hash_hex(&prose),
                coverage: sections
                    .keys()
                    .map(|section| {
                        (
                            section.clone(),
                            Coverage {
                                state: "covered".into(),
                                note: None,
                                claimed_by: None,
                            },
                        )
                    })
                    .collect(),
                sections,
            },
        );
        for (id, name) in [("ent:ledger", "Ledger"), ("ent:dispatch", "Dispatch")] {
            store.graph.entities.insert(
                id.into(),
                Entity {
                    name: name.into(),
                    ..Default::default()
                },
            );
        }
        for (id, entity, statement, quote) in [
            (
                "req:a",
                "ent:ledger",
                "Nightly settlement archive records approval audits.",
                long_quote.as_str(),
            ),
            (
                "req:b",
                "ent:ledger",
                "Nightly settlement archive requires approval audits.",
                "req:literal",
            ),
            (
                "req:c",
                "ent:ledger",
                "Approval audits inspect the nightly settlement archive.",
                "req:literal",
            ),
            (
                "req:x",
                "ent:dispatch",
                "Dispatch verifies parcel tracking labels before shipment.",
                "req:literal",
            ),
            (
                "req:y",
                "ent:dispatch",
                "Dispatch prints parcel tracking labels after shipment.",
                "req:literal",
            ),
        ] {
            store.graph.requirements.insert(
                id.into(),
                Requirement {
                    statement: statement.into(),
                    entities: vec![entity.into()],
                    sources: vec![SourceRef {
                        doc: "docs/a.md".into(),
                        section: "/a".into(),
                        quote: quote.into(),
                    }],
                    ..Default::default()
                },
            );
        }
        tie(&mut store, &["req:a", "req:b"]);
        tie(&mut store, &["req:a", "req:c"]);
        store.save_for_test();
        crate::board::tests::control_auto().save(&project.out);
        Self {
            root,
            project,
            store,
            long_quote,
        }
    }

    fn server(&self) -> McpServer {
        McpServer::new(
            self.project.clone(),
            self.project.out.clone(),
            vec!["compile".into()],
            false,
        )
    }

    fn assert_no_work(&self, server: &McpServer) {
        assert!(server.open.lock().unwrap().is_none());
        assert!(server.parked.lock().unwrap().is_empty());
        assert!(crate::control::leases(&self.project.out).is_empty());
        assert!(crate::open_work::list(&self.project.out)
            .unwrap()
            .is_empty());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.root).unwrap();
    }
}

// A finding on two statements that nobody has judged.
fn tie(store: &mut Store, subjects: &[&str]) {
    let id = format!("diag:contradiction-{}", store.graph.diagnostics.len() + 1);
    let finding = json!({"rule": "contradiction", "severity": "error", "subjects": subjects,
        "message": "They cannot both hold."});
    let finding = serde_json::from_value(finding).unwrap();
    store.graph.diagnostics.insert(id, finding);
}

fn call(server: &McpServer, name: &str, args: Value) -> Value {
    let result = server
        .handle("tools/call", &json!({"name":name,"arguments":args}))
        .unwrap();
    serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn files(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(path: &Path, state: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        if path.is_dir() {
            state.insert(path.to_path_buf(), None);
            for entry in std::fs::read_dir(path).unwrap() {
                visit(&entry.unwrap().path(), state);
            }
        } else if path.exists() {
            state.insert(path.to_path_buf(), Some(std::fs::read(path).unwrap()));
        }
    }
    let mut state = BTreeMap::new();
    visit(root, &mut state);
    state
}

#[test]
fn exact_pair_scope_survives_same_generation_repacking_and_never_expands() {
    let mut f = Fixture::new("exact-pair-repack");
    let server = f.server();
    let before = crate::board::Board::compute(&f.project, &f.project.out);
    let batch = before
        .batches
        .iter()
        .find(|batch| batch.goals.iter().any(|id| id == AB))
        .unwrap();
    assert_eq!(batch.goals, [AB, AC]);
    let preview = call(&server, "goals", json!({"reviewPairs":[AB, AC]}));
    assert!(preview["error"].is_null(), "{preview}");
    assert_eq!(preview["reviewEndpoints"].as_object().unwrap().len(), 3);
    assert_eq!(
        preview["reviewEndpoints"]["req:a"]["sources"][0]["quote"],
        f.long_quote
    );
    f.assert_no_work(&server);

    tie(&mut f.store, &["req:x", "req:y"]);
    f.store.save_for_test();
    crate::control::claim_goals(&f.project.out, &batch.id, "other", &batch.goals).unwrap();
    let repacked = crate::board::Board::compute(&f.project, &f.project.out);
    let new_batch = repacked
        .batches
        .iter()
        .find(|batch| batch.goals.iter().any(|id| id == AB))
        .unwrap();
    assert_eq!(repacked.generation, before.generation);
    assert_ne!(new_batch.id, batch.id);
    assert!(new_batch.goals.iter().any(|id| id == XY));

    let scope = &preview["reviewScope"];
    let opened = call(&server, "begin_goals", json!({"reviewScope":scope}));
    assert!(opened["error"].is_null(), "{opened}");
    assert_eq!(opened["reviewScope"], *scope);
    assert_eq!(opened["reviewEndpoints"], preview["reviewEndpoints"]);
    let work_id = opened["workId"].as_str().unwrap();
    let record = crate::open_work::read(&f.project.out, work_id).unwrap();
    assert_eq!(record.goals, [AB, AC]);
    let claimed = crate::control::leases(&f.project.out);
    let lease = claimed
        .iter()
        .find(|lease| Some(lease.task.as_str()) == opened["batch"].as_str())
        .unwrap();
    assert_eq!(lease.goals, [AB, AC]);

    let outside = call(
        &server,
        "settle_pairs",
        json!({"verdicts":[{"goal":XY,"verdict":"consistent","justification":"They can both hold."}]}),
    );
    assert_eq!(
        outside["results"][0]["error"]["rule"], "unknown-goal",
        "{outside}"
    );
    assert!(call(&server, "done", json!({"summary":"No verdicts yet."}))["error"].is_object());
    let abandoned = call(
        &server,
        "abandon_goals",
        json!({"reason":"Fixture cleanup"}),
    );
    assert_eq!(abandoned["abandoned"], opened["batch"]);
    assert_eq!(
        crate::open_work::read(&f.project.out, work_id)
            .unwrap()
            .state,
        "discarded"
    );
}

#[test]
fn a_changed_quote_refuses_the_whole_scope_until_an_explicit_subset_retry() {
    let mut f = Fixture::new("exact-pair-stale");
    let server = f.server();
    let preview = call(&server, "goals", json!({"reviewPairs":[AB, AC]}));
    let scope = &preview["reviewScope"];
    f.store.graph.requirements.get_mut("req:b").unwrap().sources[0].quote =
        "Alternate evidence for the archive.".into();
    f.store.save_for_test();
    let before = files(&f.project.out);
    let refused = call(&server, "begin_goals", json!({"reviewScope":scope}));
    assert_eq!(
        refused["error"]["rule"], "review-scope-mismatch",
        "{refused}"
    );
    assert_eq!(
        refused["mismatches"],
        json!([{"index":0,"goal":AB,"reason":"stale-evidence"}])
    );
    assert_eq!(refused["validScope"], json!([scope[1]]));
    assert!(refused.get("reviewEndpoints").is_none());
    assert_eq!(files(&f.project.out), before);
    f.assert_no_work(&server);

    let opened = call(
        &server,
        "begin_goals",
        json!({"reviewScope":refused["validScope"]}),
    );
    assert_eq!(opened["goals"].as_array().unwrap().len(), 1);
    assert_eq!(opened["goals"][0]["id"], AC);
    let record =
        crate::open_work::read(&f.project.out, opened["workId"].as_str().unwrap()).unwrap();
    assert_eq!(record.goals, [AC]);

    let refused = call(&server, "begin_goals", json!({"reviewScope":[]}));
    assert_eq!(refused["error"]["rule"], "invalid-review-scope");
    assert_eq!(
        server.open.lock().unwrap().as_ref().unwrap().id,
        opened["batch"].as_str().unwrap()
    );
    assert!(server.parked.lock().unwrap().is_empty());

    server.eof_finish();
    let resumed = f.server();
    let receipt = call(
        &resumed,
        "begin_goals",
        json!({"workId":opened["workId"],"ownerToken":opened["ownerToken"]}),
    );
    assert_eq!(receipt["resumed"], true, "{receipt}");
    let abandoned = call(
        &resumed,
        "abandon_goals",
        json!({"reason":"Fixture cleanup"}),
    );
    assert_eq!(abandoned["goals"], json!([AC]));
}

#[test]
fn exact_preview_retry_returns_only_valid_endpoints_through_workspace() {
    let mut f = Fixture::new("exact-preview-retry-workspace");
    let fanned = crate::goals::tests::fanned_store();
    f.store.graph = fanned.graph;
    // No finding ties the hub to this one.
    f.store.graph.diagnostics.remove("diag:contradiction-08");
    for requirement in f.store.graph.requirements.values_mut() {
        requirement.sources.push(SourceRef {
            doc: "docs/a.md".into(),
            section: "/a".into(),
            quote: "req:literal".into(),
        });
    }
    f.store.save_for_test();
    let server = McpServer::new(
        crate::document_sets::Workspace::load(&f.root)
            .unwrap()
            .files_project(),
        f.project.out.clone(),
        vec!["compile".into()],
        false,
    );
    let first = "g:ds_main::rejudge-pair:req:hub~req:p01";
    let untied = "g:ds_main::rejudge-pair:req:hub~req:p08";
    let last = "g:ds_main::rejudge-pair:req:hub~req:p12";
    let before = files(&f.project.out);
    let all_invalid = call(&server, "goals", json!({"reviewPairs":[untied]}));
    assert_eq!(all_invalid["validScope"], json!([]));
    assert!(all_invalid.get("eligibleScope").is_none());
    assert!(all_invalid.get("reviewEndpoints").is_none());

    let response = server
        .handle(
            "tools/call",
            &json!({
                "name":"goals", "arguments":{"reviewPairs":[first, untied, last]}
            }),
        )
        .unwrap();
    assert_eq!(response["isError"], true);
    let refused: Value =
        serde_json::from_str(response["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        refused["error"]["rule"], "review-scope-mismatch",
        "{refused}"
    );
    assert_eq!(
        refused["mismatches"],
        json!([{"index":1,"goal":untied,"reason":"not-open"}])
    );
    let scope = refused["validScope"].as_array().unwrap();
    assert!(refused.get("eligibleScope").is_none());
    assert_eq!(
        scope
            .iter()
            .map(|row| row["goal"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [first, last]
    );
    let endpoints = refused["reviewEndpoints"].as_object().unwrap();
    assert_eq!(endpoints.len(), 3);
    for id in ["req:ds_main::hub", "req:ds_main::p01", "req:ds_main::p12"] {
        assert_eq!(endpoints[id]["resolvedId"], id);
        assert_eq!(endpoints[id]["sources"][0]["quote"], "req:literal");
    }
    assert_eq!(files(&f.project.out), before);
    assert!(server.children.lock().unwrap().is_empty());
    f.assert_no_work(&server);

    let opened = call(&server, "begin_goals", json!({"reviewScope":scope}));
    assert!(opened["error"].is_null(), "{opened}");
    assert_eq!(opened["reviewScope"], refused["validScope"]);
    assert_eq!(opened["reviewEndpoints"], refused["reviewEndpoints"]);
    let record =
        crate::open_work::read(&f.project.out, opened["workId"].as_str().unwrap()).unwrap();
    assert_eq!(
        record
            .goals
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "g:rejudge-pair:req:hub~req:p01",
            "g:rejudge-pair:req:hub~req:p12"
        ])
    );
    let abandoned = call(
        &server,
        "abandon_goals",
        json!({"setId":"ds_main","reason":"Fixture cleanup"}),
    );
    assert_eq!(abandoned["abandoned"], opened["batch"]);
}

// The opening that an agent asks for again names its work as the first one did.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn an_exact_scope_gives_its_opening_again() {
    let f = Fixture::new("exact-scope-again");
    let modes = vec!["chat".into(), "compile".into()];
    let server = McpServer::new(f.project.clone(), f.project.out.clone(), modes, true);
    let preview = call(&server, "goals", json!({"reviewPairs":[AB]}));
    let scope = json!({"reviewScope":preview["reviewScope"]});
    let opened = call(&server, "begin_goals", scope);
    assert!(opened["workId"].is_string(), "{opened}");
    let mut again = call(&server, "begin_goals", json!({"batch":opened["batch"]}));
    let note = again.as_object_mut().unwrap().remove("note");
    assert!(note.is_some_and(|note| note.is_string()), "{again}");
    assert_eq!(again, opened);
}

// A verdict writes the decision of its pair and nothing else, and opens no further goal.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
#[test]
fn a_pair_checkpoint_records_its_verdict_and_opens_nothing() {
    let mut f = Fixture::new("exact-pair-checkpoint");
    let fanned = crate::goals::tests::fanned_store();
    f.store.graph = fanned.graph;
    for requirement in f.store.graph.requirements.values_mut() {
        requirement.sources.push(SourceRef {
            doc: "docs/a.md".into(),
            section: "/a".into(),
            quote: "req:literal".into(),
        });
    }
    f.store.save_for_test();
    let server = f.server();
    let settled = "g:rejudge-pair:req:hub~req:p01";
    let other = "g:rejudge-pair:req:hub~req:p08";
    let prior = crate::board::Board::compute(&f.project, &f.project.out);
    assert!(prior.is_ready(settled) && prior.is_ready(other));
    let preview = call(&server, "goals", json!({"reviewPairs":[settled]}));
    let opening = call(
        &server,
        "begin_goals",
        json!({"reviewScope":preview["reviewScope"]}),
    );
    assert_eq!(opening["goals"][0]["id"], settled, "{opening}");
    let result = call(
        &server,
        "settle_pairs",
        json!({"verdicts":[{"goal":settled,"verdict":"contradiction","justification":"The gateway cannot both reject and drop a token."}]}),
    );
    assert_eq!(result["settled"], json!([settled]), "{result}");
    let done = call(
        &server,
        "done",
        json!({"summary":"Finish the exact verdict."}),
    );
    assert_eq!(done["committed"], true, "{done}");
    assert_eq!(done["applied"], 0);
    assert_eq!(done["resolved"], json!([settled]));
    assert!(
        done["opened"].as_array().is_none_or(Vec::is_empty),
        "{done}"
    );

    let generation = done["generation"].as_u64().unwrap();
    let entry = crate::goals::read_journal_entry(
        &crate::layout::journal_file(&f.project.out, generation),
        generation,
    )
    .unwrap();
    assert_eq!(entry.work_id.as_deref(), opening["workId"].as_str());
    assert!(entry.mutations.is_empty());
    assert_eq!(entry.resolved_goals[0].goal, settled);
    assert!(entry.opened_goals.is_empty());
    let after = crate::board::Board::compute(&f.project, &f.project.out);
    assert!(after.is_ready(other));
    assert!(!after.open(settled));
    let store = Store::load(&f.project.out);
    assert_eq!(
        store.decisions.pairs["req:hub~req:p01"].verdict,
        "diagnosed"
    );
}

#[test]
fn exact_partial_preview_requires_the_full_initial_context_to_fit() {
    let f = Fixture::new("exact-preview-retry-budget");
    let mut server = f.server();
    let args = json!({"reviewPairs":[AB, XY, AC]});
    let before = files(&f.project.out);
    let preview = call(&server, "goals", args.clone());
    assert_eq!(
        preview["mismatches"],
        json!([{"index":1,"goal":XY,"reason":"not-open"}])
    );
    assert!(preview["reviewEndpoints"].is_object(), "{preview}");
    let bytes = serde_json::to_vec(&(&preview["validScope"], &preview["reviewEndpoints"]))
        .unwrap()
        .len();

    // Use the admission path to measure the boundary, including the shared stub and skills.
    let snapshot = server.review_snapshot().unwrap();
    let review = crate::mcp::review_scope::select(
        &snapshot.store,
        &snapshot.board,
        &snapshot.project,
        preview["validScope"].as_array().unwrap(),
        None,
    )
    .unwrap();
    let goals: Vec<_> = review
        .batch
        .goals
        .iter()
        .map(|id| snapshot.board.goal(id).unwrap().clone())
        .collect();
    let (loaded, skills) = review
        .initial_context(&snapshot.store, &goals, server.context_budget)
        .unwrap();
    let full_context = bytes + loaded.used() + skills.rendered_chars();
    assert!(full_context > bytes);
    server.context_budget = full_context - 1;
    for (index, pair) in [AB, AC].into_iter().enumerate() {
        let single = call(&server, "goals", json!({"reviewPairs":[pair]}));
        assert_eq!(
            single["reviewScope"],
            json!([preview["validScope"][index]]),
            "{single}"
        );
    }

    let limited = call(&server, "goals", args.clone());
    assert_eq!(limited["error"]["rule"], "review-scope-mismatch");
    assert!(limited["error"]["message"]
        .as_str()
        .unwrap()
        .contains("choose a smaller scope"));
    assert_eq!(
        limited["mismatches"],
        json!([
            {"index":0,"goal":AB,"reason":"scope-does-not-fit"},
            {"index":1,"goal":XY,"reason":"not-open"},
            {"index":2,"goal":AC,"reason":"scope-does-not-fit"}
        ])
    );
    assert_eq!(limited["validScope"], json!([]));
    assert_eq!(limited["eligibleScope"], preview["validScope"]);
    assert!(limited.get("reviewEndpoints").is_none());

    let over_capacity = call(
        &server,
        "begin_goals",
        json!({"reviewScope":limited["eligibleScope"]}),
    );
    assert_eq!(
        over_capacity["mismatches"],
        json!([
            {"goal":AB,"reason":"scope-does-not-fit"},
            {"goal":AC,"reason":"scope-does-not-fit"}
        ])
    );
    assert_eq!(over_capacity["validScope"], json!([]));
    assert!(over_capacity.get("reviewEndpoints").is_none());

    server.context_budget = bytes - 1;
    assert_eq!(call(&server, "goals", args.clone()), limited);
    server.context_budget = full_context;
    assert_eq!(call(&server, "goals", args), preview);
    assert_eq!(files(&f.project.out), before);
    f.assert_no_work(&server);

    server.context_budget = full_context - 1;
    let smaller = json!([limited["eligibleScope"][1]]);
    let opened = call(&server, "begin_goals", json!({"reviewScope":smaller}));
    assert!(opened["error"].is_null(), "{opened}");
    assert_eq!(opened["reviewScope"], smaller);
    assert_eq!(opened["goals"].as_array().unwrap().len(), 1);
    assert_eq!(opened["goals"][0]["id"], AC);
    let abandoned = call(
        &server,
        "abandon_goals",
        json!({"reason":"Fixture cleanup"}),
    );
    assert_eq!(abandoned["abandoned"], opened["batch"]);
}

#[test]
fn exact_partial_preview_reports_scheduler_fit_through_workspace() {
    let mut f = Fixture::new("exact-preview-retry-packing");
    for (id, pad) in [("req:b", "x"), ("req:c", "y")] {
        let statement = &mut f.store.graph.requirements.get_mut(id).unwrap().statement;
        statement.push(' ');
        statement.push_str(&pad.repeat(crate::limits::CONTEXT_BUDGET / 2));
    }
    f.store.save_for_test();
    let control = crate::board::tests::control_auto();
    let board = crate::board::Board::derive_for_selection(&f.store, &f.project, &control);
    let ready = [AB, AC]
        .into_iter()
        .map(|id| board.goal(id).unwrap())
        .collect();
    assert_eq!(board.pack_ready(&f.store, &f.project, ready).len(), 2);

    let server = McpServer::new(
        crate::document_sets::Workspace::load(&f.root)
            .unwrap()
            .files_project(),
        f.project.out.clone(),
        vec!["compile".into()],
        false,
    );
    let first = "g:ds_main::rejudge-pair:req:a~req:c";
    let missing = "g:ds_main::rejudge-pair:req:x~req:y";
    let last = "g:ds_main::rejudge-pair:req:a~req:b";
    let before = files(&f.project.out);
    let eligible: Vec<_> = [first, last]
        .into_iter()
        .map(|pair| {
            let single = call(&server, "goals", json!({"reviewPairs":[pair]}));
            assert_eq!(single["reviewScope"][0]["goal"], pair, "{single}");
            single["reviewScope"][0].clone()
        })
        .collect();
    let refused = call(
        &server,
        "goals",
        json!({"reviewPairs":[first, missing, last]}),
    );
    assert_eq!(
        refused["error"]["rule"], "review-scope-mismatch",
        "{refused}"
    );
    assert_eq!(
        refused["mismatches"],
        json!([
            {"index":0,"goal":first,"reason":"scope-does-not-fit"},
            {"index":1,"goal":missing,"reason":"not-open"},
            {"index":2,"goal":last,"reason":"scope-does-not-fit"}
        ])
    );
    assert_eq!(refused["eligibleScope"], json!(eligible));
    assert_eq!(refused["validScope"], json!([]));
    assert!(refused.get("reviewEndpoints").is_none());
    assert_eq!(files(&f.project.out), before);
    assert!(server.children.lock().unwrap().is_empty());
    f.assert_no_work(&server);

    let smaller = json!([refused["eligibleScope"][0]]);
    let opened = call(&server, "begin_goals", json!({"reviewScope":smaller}));
    assert!(opened["error"].is_null(), "{opened}");
    assert_eq!(opened["reviewScope"], smaller);
    assert_eq!(opened["goals"].as_array().unwrap().len(), 1);
    assert_eq!(opened["goals"][0]["id"], first);
    let abandoned = call(
        &server,
        "abandon_goals",
        json!({"setId":"ds_main","reason":"Fixture cleanup"}),
    );
    assert_eq!(abandoned["abandoned"], opened["batch"]);
}

#[test]
fn exact_review_preview_uses_pending_docs_without_writing_or_registering() {
    let f = Fixture::new("exact-pair-read-only");
    let server = McpServer::new(
        crate::document_sets::Workspace::load(&f.root)
            .unwrap()
            .files_project(),
        f.project.out.clone(),
        vec!["compile".into()],
        false,
    );
    let mut control = crate::control::Control::load(&f.project, &f.project.out);
    control.compile = "manual".into();
    control.save(&f.project.out);
    crate::vfs::write(
        f.root.join("docs/unreleased.md"),
        "# New\n\nPending compilation.\n",
    )
    .unwrap();
    let before = files(&f.project.out);
    let preview = call(&server, "goals", json!({"reviewPairs":[AB]}));
    assert!(preview["error"].is_null(), "{preview}");
    assert_eq!(
        preview["reviewEndpoints"]["req:ds_main::b"]["sources"][0]["quote"],
        "req:literal"
    );
    assert_eq!(files(&f.project.out), before);
    let empty = call(&server, "begin_goals", json!({"reviewScope":[]}));
    assert_eq!(empty["error"]["rule"], "invalid-review-scope");
    let mixed = call(
        &server,
        "begin_goals",
        json!({"reviewScope":preview["reviewScope"],"workId":"w-foreign"}),
    );
    assert_eq!(mixed["error"]["rule"], "invalid-review-scope");
    let mut stale = preview["reviewScope"].clone();
    stale[0]["fingerprint"] = json!("0".repeat(64));
    let refused = call(&server, "begin_goals", json!({"reviewScope":stale}));
    assert_eq!(
        refused["mismatches"][0]["reason"], "stale-evidence",
        "{refused}"
    );
    assert_eq!(files(&f.project.out), before);
    assert!(server.children.lock().unwrap().is_empty());
    f.assert_no_work(&server);

    let opened = call(
        &server,
        "begin_goals",
        json!({"reviewScope":preview["reviewScope"]}),
    );
    assert!(opened["error"].is_null(), "{opened}");
    let current = Store::load(&f.project.out);
    assert!(current.status.generation > f.store.status.generation);
    assert!(current.docs.contains_key("docs/unreleased.md"));
}

#[test]
fn exact_review_respects_readiness_context_and_failed_persistence_leaks_no_work() {
    let f = Fixture::new("exact-pair-guards");
    let mut server = f.server();
    let preview = call(&server, "goals", json!({"reviewPairs":[AB]}));
    let scope = &preview["reviewScope"];
    // The section both statements are quoted from gained a sentence nobody read yet.
    let source = f.root.join("docs/a.md");
    let prose = crate::vfs::read_to_string(&source).unwrap();
    crate::vfs::write(&source, format!("{prose}\nNeeds reconciliation first.\n")).unwrap();
    let before = files(&f.project.out);
    let refused = call(&server, "begin_goals", json!({"reviewScope":scope}));
    assert_eq!(refused["mismatches"][0]["reason"], "not-ready", "{refused}");
    assert_eq!(files(&f.project.out), before);
    crate::vfs::write(&source, prose).unwrap();

    server.context_budget = 1_000;
    let refused = call(&server, "begin_goals", json!({"reviewScope":scope}));
    assert_eq!(
        refused["mismatches"][0]["reason"], "scope-does-not-fit",
        "{refused}"
    );
    assert_eq!(files(&f.project.out), before);
    server.context_budget = crate::limits::CONTEXT_BUDGET;

    crate::vfs::create_dir_all(f.project.out.join("local/journal/open-work.jsonl")).unwrap();
    let refused = call(&server, "begin_goals", json!({"reviewScope":scope}));
    assert_eq!(
        refused["error"]["rule"], "open-work-persistence",
        "{refused}"
    );
    f.assert_no_work(&server);
}
