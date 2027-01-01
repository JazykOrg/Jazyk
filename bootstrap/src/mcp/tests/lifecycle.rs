use super::*;

fn anchor_opening_fixture(
    tag: &str,
    docs: &[(&str, &str)],
) -> (std::path::PathBuf, crate::document_sets::Workspace, Store) {
    let dir = bare_dir(tag);
    let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
    let project = workspace.resolve(Some("ds_main")).unwrap();
    let mut store = Store::load(&project.out);
    store.status.generation = 7;
    for &(doc, text) in docs {
        crate::vfs::write(dir.join(doc), text).unwrap();
        let sections = crate::md::parse_sections(text);
        store.docs.insert(
            doc.into(),
            crate::model::DocRecord {
                content_hash: crate::model::hash_hex(text),
                coverage: sections
                    .keys()
                    .map(|section| {
                        (
                            section.clone(),
                            crate::model::Coverage {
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
    }
    crate::board::tests::control_auto().save(&project.out);
    (dir, workspace, store)
}

// The requirement a placement is about, with the source that moved away.
fn holds(store: &mut Store, placement: &crate::model::AnchorProposal) {
    let (doc, section) = crate::model::split_section_ref(&placement.from).unwrap();
    store.graph.requirements.insert(
        placement.anchor.clone(),
        crate::model::Requirement {
            statement: format!("{} states its sentence.", placement.anchor),
            sources: vec![crate::model::SourceRef {
                doc,
                section,
                quote: placement.quote.clone(),
            }],
            ..Default::default()
        },
    );
}

fn workspace_anchor_opening(
    workspace: &crate::document_sets::Workspace,
    goal: &str,
    packaged: bool,
) -> Value {
    let project = workspace.files_project();
    let out = project.out.clone();
    let server = McpServer::with_bridge(
        project,
        out,
        vec!["compile".into()],
        false,
        BridgeFlags {
            packaged,
            all_tools: true,
            ..Default::default()
        },
    );
    let call = |name: &str, arguments: Value| {
        let reply = server
            .handle("tools/call", &json!({"name": name, "arguments": arguments}))
            .unwrap();
        assert_ne!(reply["isError"], true, "{reply}");
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let opened = call("begin_goals", json!({"goals": [goal]}));
    call(
        "abandon_goals",
        json!({"setId":"ds_main","reason":"Test complete"}),
    );
    opened
}

#[test]
fn begin_goals_exposes_document_alignment_proposals_verbatim() {
    use crate::model::{AnchorCandidate, AnchorProposal, DocAlignment};

    let (dir, workspace, mut store) = anchor_opening_fixture(
        "opening-alignment-evidence",
        &[
            ("docs/a.md", "# A\n\nreq:literal\n"),
            ("docs/b.md", "# B\n\nOther prose.\n"),
        ],
    );
    // Both documents have pending proposals. Opening A must render its own block.
    for (doc, section, anchor, generation) in [
        ("docs/a.md", "/a", "req:a", 6),
        ("docs/b.md", "/b", "req:b", 7),
    ] {
        let placement = AnchorProposal {
            anchor: anchor.into(),
            from: format!("{doc}#{section}/old"),
            quote: "req:literal".into(),
            excerpt: "ent:literal".into(),
            candidates: vec![AnchorCandidate {
                section: format!("{doc}#{section}"),
                similarity: 0.75,
                quote_locates: false,
                nearest: Some("view:literal".into()),
                excerpt: "crit:literal".into(),
            }],
        };
        holds(&mut store, &placement);
        store.status.alignment.push(DocAlignment {
            doc: doc.into(),
            changes: Vec::new(),
            proposals: vec![placement],
        });
        crate::board::tests::record(
            &mut store,
            generation,
            crate::store::CHANGE_ALIGNMENT_PENDING,
            doc,
            "alignment",
            json!({"proposals":[anchor]}),
        );
    }
    store.save_for_test();

    let goal = "g:ds_main::place-anchors:docs/a.md";
    let opened = workspace_anchor_opening(&workspace, goal, false);
    let row = opened["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == goal)
        .unwrap();
    assert_eq!(
        row["change"],
        json!({"proposals": 1, "ops": {}, "anchors": ["req:ds_main::a"]})
    );
    let mut expected = json!(store.status.alignment[0].proposals);
    expected[0]["anchor"] = json!("req:ds_main::a");
    assert_eq!(row["alignmentProposals"], expected);
    assert!(row.get("pendingReevaluation").is_none());
    // The id says its set.
    assert!(row.get("setId").is_none() && row.get("localId").is_none());

    let packaged = workspace_anchor_opening(&workspace, goal, true);
    let ids = packaged["goals"].as_array().unwrap();
    assert!(ids.iter().all(Value::is_string));
    assert!(ids.contains(&json!(goal)));
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn begin_goals_exposes_current_original_alignment_section() {
    use crate::model::{AnchorCandidate, AnchorProposal, DocAlignment};

    const PASSAGE: &str = concat!(
        "A batch id stores its generation.\n",
        "  The index comes from the current board.\n",
        "  req:literal\n",
        "  Claiming a batch can change the available goals.\n",
        "  Closing a batch can also change them.\n",
        "  The graph generation stays the same.\n",
        "  The worker must use the current goal list.\n",
    );
    let doc = "docs/a.md";
    let current =
        format!("# A\n\nEarlier prose.\n{PASSAGE}Later prose.\n\n## Literal\n\nreq:literal");
    let (dir, workspace, mut store) = anchor_opening_fixture(
        "opening-original-alignment-section",
        &[(doc, &current), ("docs/b.md", "# B\n\nOld batch wording.")],
    );
    let cross_doc = AnchorCandidate {
        section: "docs/b.md#/b".into(),
        similarity: 1.0,
        quote_locates: true,
        nearest: None,
        excerpt: "Old batch wording.".into(),
    };
    let proposals = [
        AnchorProposal {
            anchor: "req:batch".into(),
            from: "docs/a.md#/a".into(),
            quote: "Old batch wording.".into(),
            excerpt: "Earlier batch evidence.".into(),
            candidates: vec![
                cross_doc.clone(),
                AnchorCandidate {
                    section: "docs/a.md#/a".into(),
                    similarity: 0.74,
                    quote_locates: false,
                    nearest: Some(PASSAGE.split_whitespace().collect::<Vec<_>>().join(" ")),
                    excerpt: "Earlier prose.\nA batch id stores its generation.".into(),
                },
            ],
        },
        AnchorProposal {
            anchor: "req:literal".into(),
            from: "docs/a.md#/a/literal".into(),
            quote: "req:literal".into(),
            excerpt: "req:literal".into(),
            candidates: vec![cross_doc.clone()],
        },
        AnchorProposal {
            anchor: "req:deleted".into(),
            from: "docs/a.md#/a/deleted".into(),
            quote: "Old batch wording.".into(),
            excerpt: "Old batch wording.".into(),
            candidates: vec![cross_doc],
        },
    ];
    proposals.iter().for_each(|p| holds(&mut store, p));
    store.status.alignment.push(DocAlignment {
        doc: doc.into(),
        changes: Vec::new(),
        proposals: proposals.to_vec(),
    });
    crate::board::tests::record(
        &mut store,
        7,
        crate::store::CHANGE_ALIGNMENT_PENDING,
        doc,
        "alignment",
        json!({"proposals":["req:batch", "req:literal", "req:deleted"]}),
    );
    store.save_for_test();

    let goal = "g:ds_main::place-anchors:docs/a.md";
    let opened = workspace_anchor_opening(&workspace, goal, false);
    let row = opened["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == goal)
        .unwrap();
    let mut expected = json!(proposals);
    expected[0]["anchor"] = json!("req:ds_main::batch");
    expected[0]["originalSection"] = json!({"section": "docs/a.md#/a", "excerpt": PASSAGE});
    expected[1]["anchor"] = json!("req:ds_main::literal");
    expected[1]["originalSection"] =
        json!({"section": "docs/a.md#/a/literal", "excerpt": "req:literal"});
    expected[2]["anchor"] = json!("req:ds_main::deleted");
    assert_eq!(row["alignmentProposals"], expected);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn begin_goals_exposes_pending_reevaluation_for_its_section() {
    use crate::model::{Requirement, SourceRef};

    let doc = "docs/a.md";
    let (dir, workspace, mut store) = anchor_opening_fixture(
        "opening-reevaluation-evidence",
        &[(doc, "# A\n\nreq:literal\n\n## Other\n\nreq:elsewhere\n")],
    );
    // The first same-ID source already locates after placement. The second is
    // stale by quote alone. The third owes reevaluation in another section.
    for (id, section, quote) in [
        ("req:flagged", "/a", "req:literal"),
        ("req:stale", "/a", "req:missing"),
        ("req:other", "/a/other", "req:elsewhere"),
    ] {
        store.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: format!("Statement for {id}."),
                sources: vec![SourceRef {
                    doc: doc.into(),
                    section: section.into(),
                    quote: quote.into(),
                }],
                ..Default::default()
            },
        );
    }
    assert!(store.quote_locates(doc, "/a", "req:literal"));
    assert!(!store.quote_locates(doc, "/a", "req:missing"));
    store.status.reevaluate = vec!["req:flagged".into(), "req:other".into()];
    crate::board::tests::record(
        &mut store,
        7,
        crate::store::CHANGE_SECTION_DIRTY,
        "docs/a.md#/a",
        "section",
        json!({"added":1,"addedLines":["req:literal"],"removed":1,"removedLines":["req:missing"]}),
    );
    store.save_for_test();

    let goal = "g:ds_main::reconcile-section:docs/a.md#/a";
    let opened = workspace_anchor_opening(&workspace, goal, false);
    let row = opened["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == goal)
        .unwrap();
    assert_eq!(
        row["change"]["staleAnchors"],
        json!(["req:ds_main::flagged", "req:ds_main::stale"])
    );
    assert_eq!(row["pendingReevaluation"], json!(["req:ds_main::flagged"]));
    assert_eq!(row["change"]["dirty"]["addedLines"], json!(["req:literal"]));
    assert_eq!(
        row["change"]["dirty"]["removedLines"],
        json!(["req:missing"])
    );
    assert!(row.get("alignmentProposals").is_none());
    crate::vfs::remove_dir_all(dir).unwrap();
}

// In a `manual` project nobody is woken for changed sections. The serving says that they are
// unread, opens them for whoever asks, and never calls such a graph converged, whatever
// brought the text into the store.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn unread_sections_wait_for_a_reader_and_for_no_release() {
    let (dir, project, server) = super::graph_edits::fixture("unread-sections");
    let out = project.out.clone();
    let call = |name: &str, arguments: Value| {
        let reply = server
            .handle("tools/call", &json!({"name": name, "arguments": arguments}))
            .unwrap();
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let says_unread = |board: &Value| {
        let unread = board["counts"]["unread"].as_u64().unwrap();
        let backlog = board["counts"]["backlog"].as_u64().unwrap();
        assert!(unread > 0, "{board}");
        let verdict = board["verdict"].as_str().unwrap();
        assert!(
            verdict.starts_with(&format!("incomplete: {} open", unread + backlog)),
            "{board}"
        );
        // Nothing here waits for an approval.
        let note = board["note"].as_str().unwrap_or_default();
        assert!(!note.contains("release"), "{note}");
        assert!(!note.contains("graph reflects the docs"), "{note}");
        // Listing the board settles nothing: no verdict is on record afterwards.
        assert!(Store::load(&out).status.verdict.is_empty());
    };
    says_unread(&call("goals", json!({})));
    says_unread(&call("goals", json!({"full": true})));
    // The change wakes nobody, and whoever polls hears of it.
    let poll = server.changes_reply(false, vec![]);
    assert_eq!(poll["graphStale"], true);
    let next = poll["next"].as_str().unwrap();
    assert!(next.contains("nobody asked for them"), "{next}");
    // Reads left the store as it was.
    let store = Store::load(&out);
    assert_eq!(store.status.generation, 0);
    assert!(store.docs.is_empty());

    // A conversational edit brings the text into the store and opens a judgment. The
    // sections stay unread beside it.
    super::graph_edits::cart(&server);
    assert!(!Store::load(&out).docs.is_empty());
    let board = call("goals", json!({}));
    says_unread(&board);
    assert_eq!(board["counts"]["backlog"], 1, "{board}");
    // Judging text that nobody read would be made again, so whoever names nothing reads
    // first, and whoever wants the judgment names it.
    let judged = board["moreBatches"][0]["id"].clone();
    let opened = call("begin_goals", json!({"batch": judged}));
    assert_eq!(opened["goals"][0]["kind"], "review-entity", "{opened}");
    call("abandon_goals", json!({"reason": "the user asked to read"}));
    let opened = call("begin_goals", json!({}));
    assert_eq!(opened["goals"][0]["kind"], "reconcile-section", "{opened}");
    call("abandon_goals", json!({"reason": "that was the test"}));

    // The editor asks an attached agent for exactly these sections, and the criteria are
    // not among them.
    let gated = || {
        let gen = crate::gen::GenSettings::resolve(&project);
        let control = crate::control::Control::load(&project, &out);
        crate::webapi::workers::workers_snapshot(&project, &out, &gen, &control)["gated"].clone()
    };
    assert_eq!(gated()["compile"], board["counts"]["unread"]);
    crate::control::release(&project, &out, Some("compile"));
    assert_eq!(gated()["compile"], 0);
    let poll = server.changes_reply(false, vec![]);
    let next = poll["next"].as_str().unwrap();
    assert!(!next.contains("nobody asked for them"), "{next}");
    let opened = call("begin_goals", json!({}));
    assert!(opened["error"].is_null(), "{opened}");
    call("abandon_goals", json!({"reason": "test complete"}));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// An agent that woke for a request reads what somebody asked for, and is told when that is
// done. One that reads everything goes on by itself.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn a_request_ends_with_the_text_it_asked_for() {
    for begin_next in [false, true] {
        let dir = bare_dir(&format!("request-ends-{begin_next}"));
        for name in ["a", "b", "c"] {
            let text = format!("# {name}\n\nNavigation index.\n");
            crate::vfs::write(dir.join(format!("docs/{name}.md")), text).unwrap();
        }
        let project = crate::document_sets::Workspace::load(&dir)
            .unwrap()
            .resolve(Some("ds_main"))
            .unwrap();
        let out = project.out.clone();
        crate::control::release(&project, &out, Some("compile"));
        let mut control = crate::control::Control::load(&project, &out);
        assert_eq!(control.compile, "manual");
        control.released.compile.retain(|doc, _| doc == "docs/b.md");
        control.save(&out);
        let server = McpServer::new(project.clone(), out.clone(), vec!["compile".into()], false);
        let read = |section: &str| {
            let opened = server.begin_goals(&json!({"arguments": {}}));
            assert_eq!(opened["goals"][0]["target"], section, "{opened}");
            let mut open = server.open.lock().unwrap();
            let session = &mut open.as_mut().unwrap().session;
            let mark = json!({"section": section, "state": "non-normative", "note": "Navigation."});
            session.dispatch("set_coverage", &mark).unwrap();
            drop(open);
            let goal = opened["goals"][0]["id"].clone();
            let why = "The section is a navigation index and is marked non-normative.";
            server.done_batch(&json!({"arguments": {
                "summary": "Recorded navigation coverage.",
                "beginNext": begin_next,
                "goals": [{"goal": goal, "justification": why}],
            }}))
        };
        let done = read("docs/b.md#/b");
        assert_eq!(done["committed"], true, "{done}");
        assert!(
            done["began"].is_null() && done["next"]["id"].is_null(),
            "{done}"
        );
        let next = done["next"]["note"].as_str().unwrap();
        assert!(
            next.starts_with("the text that somebody asked for is read. 2 other"),
            "{next}"
        );
        let done = read("docs/a.md#/a");
        let next = match begin_next {
            true => &done["began"],
            false => &done["next"],
        };
        assert_eq!(next["goals"][0]["target"], "docs/c.md#/c", "{done}");
        crate::vfs::remove_dir_all(dir).unwrap();
    }
}

// It has not ended while another batch here holds a part of it, and what failed is named.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn a_request_that_is_not_read_to_its_end_says_so() {
    for fails in [false, true] {
        let dir = bare_dir(&format!("request-left-{fails}"));
        for name in ["a", "b", "c"] {
            let text = format!("# {name}\n\nNavigation index.\n");
            crate::vfs::write(dir.join(format!("docs/{name}.md")), text).unwrap();
        }
        // All of them are roots, so none waits for another one.
        let config = dir.join(".jazyk/jazyk.toml");
        let text = crate::vfs::read_to_string(&config).unwrap();
        let text = text.replace("roots = []", "roots = [\"docs/*.md\"]");
        crate::vfs::write(&config, text).unwrap();
        let project = crate::document_sets::Workspace::load(&dir)
            .unwrap()
            .resolve(Some("ds_main"))
            .unwrap();
        let out = project.out.clone();
        crate::control::release(&project, &out, Some("compile"));
        let mut control = crate::control::Control::load(&project, &out);
        control.released.compile.remove("docs/a.md");
        control.save(&out);
        let server = McpServer::new(project, out, vec!["compile".into()], true);
        let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
        let begin = |section: &str| {
            let goal = format!("g:reconcile-section:{section}");
            let opened = call("begin_goals", json!({"goals": [goal]}));
            assert_eq!(opened["goals"].as_array().unwrap().len(), 1, "{opened}");
            assert_eq!(opened["goals"][0]["target"], section, "{opened}");
            opened["batch"].clone()
        };
        let read = |batch: &Value, section: &str| {
            let mark = json!({"batch": batch, "section": section, "state": "non-normative",
                "note": "Navigation."});
            call("set_coverage", mark);
            let why = "The section is a navigation index and is marked non-normative.";
            let goal = format!("g:reconcile-section:{section}");
            let done = json!({"batch": batch, "summary": "Read it.",
                "goals": [{"goal": goal, "justification": why}]});
            call("done", done)["next"]["note"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let b = begin("docs/b.md#/b");
        if fails {
            let why = json!({"batch": b, "goal": "g:reconcile-section:docs/b.md#/b",
                "reason": "The index names a page that nobody wrote."});
            call("mark_goal_failed", why);
            call("done", json!({"batch": b, "summary": "It failed."}));
        }
        let c = begin("docs/c.md#/c");
        let next = read(&c, "docs/c.md#/c");
        if fails {
            let except = "is read, except docs/b.md#/b, whose goal failed. 1 other";
            assert!(next.contains(except), "{next}");
        } else {
            let open = format!("is open in this session, in {}.", b.as_str().unwrap());
            assert!(next.contains(&open), "{next}");
            let next = read(&b, "docs/b.md#/b");
            assert!(next.contains("is read. 1 other"), "{next}");
        }
        crate::vfs::remove_dir_all(dir).unwrap();
    }
}

// A request only says who wants the work, so taking it back stops no batch that reads.
// Mirrors docs/compiler/control-plane.md#compiling-needs-no-approval.
#[test]
fn a_batch_that_reads_commits_without_a_release() {
    let dir = bare_dir("reads-without-release");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "manual".into();
    control.save(&out);
    crate::control::release(&project, &out, Some("compile"));
    let server = McpServer::new(project.clone(), out.clone(), vec!["compile".into()], false);
    let opened = server.begin_goals(&json!({"arguments": {}}));
    assert!(opened["error"].is_null(), "{opened}");
    let section = "docs/a.md#/a";
    let goal = format!("g:reconcile-section:{section}");
    {
        let mut guard = server.open.lock().unwrap();
        let batch = guard.as_mut().unwrap();
        assert_eq!(batch.goals.len(), 1);
        assert_eq!(batch.goals[0].id, goal);
        batch
            .session
            .dispatch(
                "set_coverage",
                &json!({"section":section, "state":"non-normative", "note":"Navigation."}),
            )
            .unwrap();
    }
    let generation = crate::store::read_generation(&out);
    let mut control = crate::control::Control::load(&project, &out);
    assert!(control.released.compile.remove("docs/a.md").is_some());
    control.save(&out);
    let done = server.done_batch(&json!({"arguments": {
        "summary":"Recorded navigation coverage.",
        "goals":[{"goal":goal,"justification":"The section is a navigation index and is marked non-normative."}],
    }}));
    assert_eq!(done["committed"], true, "{done}");
    assert_eq!(done["verdict"], "converged", "{done}");
    assert!(crate::store::read_generation(&out) > generation);
    assert!(server.open.lock().unwrap().is_none());
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn deferred_skills_are_only_marked_delivered_after_their_payload_is_read() {
    let dir = bare_dir("deferred-skill-delivery");
    crate::vfs::write(
        dir.join("docs/a.md"),
        format!("# A\n\n{}\n", "Navigation index. ".repeat(3000)),
    )
    .unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    let server = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    let call = |name: &str, args: Value| {
        let value = server
            .handle("tools/call", &json!({"name":name,"arguments":args}))
            .unwrap();
        assert_ne!(value["isError"], true, "{value}");
        serde_json::from_str::<Value>(value["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let opening = call("begin_goals", json!({}));
    let instructions = opening["instructions"].as_str().unwrap();
    assert!(
        instructions.contains("Skills not inlined"),
        "{instructions}"
    );
    let named = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    let goal_ids: Vec<&str> = opening["goals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|goal| goal["id"].as_str().unwrap())
        .collect();
    let named_call = |name: &str, args: Value| {
        let reply = named
            .handle("tools/call", &json!({"name": name, "arguments": args}))
            .unwrap();
        assert_ne!(reply["isError"], true, "{reply}");
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let named_opening = named_call("begin_goals", json!({"goals": goal_ids}));
    assert_eq!(named_opening["goals"], opening["goals"]);
    let named_instructions = named_opening["instructions"].as_str().unwrap();
    let automatic_pointer = instructions.lines().next().unwrap();
    assert!(automatic_pointer.contains("extraction"));
    assert_eq!(named_instructions.lines().next(), Some(automatic_pointer));
    let named_skill = named_call("load_skill", json!({"name": "extraction"}));
    named.pause_open_work();
    drop(named);

    assert!(!instructions.contains("extraction (active; delivered earlier)"));
    assert!(!server
        .delivered
        .lock()
        .unwrap()
        .skills
        .contains("extraction"));
    let read = call("load_skill", json!({"name":"extraction"}));
    assert!(read["payload"].as_str().is_some_and(|p| p.len() > 100));
    assert_eq!(named_skill["payload"], read["payload"]);
    assert!(server
        .delivered
        .lock()
        .unwrap()
        .skills
        .contains("extraction"));
    let again = call("load_skill", json!({"name":"extraction"}));
    assert!(again["payload"].is_null());
    let batch = call(
        "load_skill",
        json!({"names":["judgment", "missing-skill", "diagrams"]}),
    );
    assert!(batch["results"][0]["payload"].is_string());
    assert_eq!(batch["results"][1]["error"]["rule"], "unknown-skill");
    assert!(batch["results"][2]["payload"].is_string());
    let delivered = server.delivered.lock().unwrap().skills.clone();
    assert!(delivered.contains("judgment") && delivered.contains("diagrams"));
    assert!(!delivered.contains("missing-skill"));
    let next = call("begin_goals", json!({"goals": goal_ids}));
    assert!(next["instructions"]
        .as_str()
        .unwrap()
        .contains("extraction (active; delivered earlier)"));
    server.pause_open_work();
    drop(server);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn checkpoint_restores_staged_batch_and_its_gate_state() {
    let dir = bare_dir("checkpoint-batch");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let make = || {
        McpServer::with_bridge(
            project.clone(),
            out.clone(),
            vec!["compile".into()],
            true,
            BridgeFlags {
                ephemeral: true,
                ..Default::default()
            },
        )
    };
    let call = |server: &McpServer, name: &str, arguments: Value| {
        let result = server
            .handle("tools/call", &json!({"name":name,"arguments":arguments}))
            .unwrap();
        assert_ne!(result["isError"], true, "{result}");
        serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let original = make();
    call(&original, "begin_goals", json!({}));
    call(
        &original,
        "set_coverage",
        json!({"section":"docs/a.md#/a", "state":"non-normative", "note":"Navigation."}),
    );
    let goals = original
        .open
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .goals
        .iter()
        .map(|g| g.id.clone())
        .collect::<Vec<_>>();
    let checkpoint = original.checkpoint().unwrap();
    let generation = crate::store::read_generation(&out);
    assert!(!checkpoint["open"]["session"]["staged"]
        .as_array()
        .unwrap()
        .is_empty());
    drop(original);
    let restored = make();
    restored.restore(checkpoint.clone()).unwrap();
    assert_eq!(restored.checkpoint().unwrap(), checkpoint);
    let claims = goals.iter().map(|goal| json!({"goal":goal,"justification":"The section is a navigation index and is marked non-normative."})).collect::<Vec<_>>();
    let result = call(
        &restored,
        "done",
        json!({"summary":"Recorded the navigation coverage.","goals":claims}),
    );
    assert_eq!(result["committed"], true, "{result}");
    assert!(crate::store::read_generation(&out) > generation);
    drop(restored);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A scoped serving whose batch committed answers every later write, goal tool,
// done, and abandon with session-complete, naming the batch; an unscoped serving
// keeps the no-open-batch refusal. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
#[test]
fn a_committed_scoped_serving_says_the_session_is_complete() {
    let dir = bare_dir("session-complete");
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let flags = BridgeFlags {
        only: Some("b7-1".into()),
        ..BridgeFlags::default()
    };
    let s = McpServer::with_bridge(
        project.clone(),
        out.clone(),
        vec!["compile".to_string()],
        true,
        flags,
    );
    *s.finished.lock().unwrap() = Some("b7-1".into());
    let call = |name: &str, args: Value| {
        let r = s
            .handle("tools/call", &json!({"name": name, "arguments": args}))
            .unwrap();
        let text = r["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        (r["isError"].as_bool().unwrap_or(false), text)
    };
    for (name, args) in [
        (
            "mark_goal_done",
            json!({"goal": "g:reconcile-section:docs/a.md#/a", "justification": "Done."}),
        ),
        ("upsert_entity", json!({"name": "Order"})),
        ("done", json!({"summary": "again"})),
        ("abandon_goals", json!({})),
    ] {
        let (is_err, text) = call(name, args);
        assert!(is_err, "{}: {}", name, text);
        assert!(
            text.contains("session-complete")
                && text.contains("b7-1")
                && text.contains("end your turn"),
            "{}: {}",
            name,
            text
        );
    }
    let open = McpServer::with_bridge(
        project,
        out,
        vec!["compile".to_string()],
        true,
        BridgeFlags::default(),
    );
    *open.finished.lock().unwrap() = Some("b7-1".into());
    let r = open
        .handle(
            "tools/call",
            &json!({"name": "done", "arguments": {"summary": "x"}}),
        )
        .unwrap();
    assert!(r["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .contains("no-open-batch"));
}

// Other work can resolve what a build gave to a session. Its serving opens nothing else, so
// it says that the session is over. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
#[test]
fn a_scoped_serving_without_an_open_goal_says_the_session_is_complete() {
    let dir = bare_dir("session-resolved");
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let begin = |only: Option<&str>, args: Value| {
        let flags = BridgeFlags {
            only: only.map(String::from),
            ..BridgeFlags::default()
        };
        let modes = vec!["compile".to_string()];
        let s = McpServer::with_bridge(project.clone(), project.out.clone(), modes, true, flags);
        let call = json!({"name": "begin_goals", "arguments": args});
        let reply = s.handle("tools/call", &call).unwrap();
        reply["content"][0]["text"].as_str().unwrap().to_string()
    };
    for args in [json!({}), json!({"batch": "b7-1"})] {
        let text = begin(Some("b7-1"), args);
        assert!(text.contains("session-complete"), "{text}");
        assert!(text.contains("end your turn now"), "{text}");
    }
    let text = begin(None, json!({"batch": "b7-1"}));
    assert!(text.contains("no-ready-batch"), "{text}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The agent-run benchmark runs a derived-goal case end to end: the fixture seeds
// and derives, the session opens holding its prompt's loaded set, and finish_case
// commits the staged work before grading. A serving that committed only extraction
// and review cases scored an agent zero on three correct criteria.
// Mirrors docs/benchmark/benchmark.md#agent-run-benchmarks.
#[test]
fn benchmark_serving_commits_a_derived_goal_case() {
    let dir = bare_dir("bench-derived");
    let project = crate::project::Project::load(&dir);
    let out = project.out.clone();
    let s = McpServer::with_bridge(
        project,
        out,
        vec!["benchmark".to_string()],
        false,
        BridgeFlags::default(),
    );
    let call = |name: &str, args: Value| -> Value {
        let r = s
            .handle("tools/call", &json!({"name": name, "arguments": args}))
            .unwrap();
        let text = r["content"][0]["text"].as_str().unwrap_or_default();
        serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
    };
    let begun = call("begin_case", json!({"case": "criteria-density"}));
    assert_eq!(begun["case"]["name"], "criteria-density", "{}", begun);
    assert!(
        begun["instructions"]
            .as_str()
            .unwrap_or_default()
            .contains("derive-criteria"),
        "the prompt names the goal: {}",
        begun["instructions"]
    );
    assert!(
        begun["package"]
            .as_str()
            .unwrap_or_default()
            .contains("req:company-1"),
        "the session opens holding its prompt's loaded set: {}",
        begun["package"]
    );
    let staged = call(
        "upsert_criterion",
        json!({
            "requirement": "req:company-1",
            "kind": "positive",
            "statement": "An observer counting the company's departments finds exactly 4 departments.",
            "provenance": {"derived": {"from": ["req:company-1"], "reasoning": "covers the stated count"}},
        }),
    );
    assert!(staged["id"].is_string(), "{}", staged);
    let second = call(
        "upsert_criterion",
        json!({
            "requirement": "req:company-2",
            "kind": "boundary",
            "statement": "A claim for `500` dollars needs no approval from the head of department.",
            "provenance": {"derived": {"from": ["req:company-2"], "reasoning": "the value at the edge"}},
        }),
    );
    assert!(second["id"].is_string(), "{}", second);
    let third = call(
        "upsert_criterion",
        json!({
            "requirement": "req:company-2",
            "kind": "boundary",
            "statement": "A claim for `501` dollars needs the head of department's approval.",
            "provenance": {"derived": {"from": ["req:company-2"], "reasoning": "the value past the edge"}},
        }),
    );
    assert!(third["id"].is_string(), "{}", third);
    let marked = call(
        "mark_goal_done",
        json!({
            "goal": "g:derive-criteria:ent:company",
            "justification": "Each requirement carries the criteria its shape needs.",
            "evidence": {"requirements": [
                {"id": "req:company-1", "criteria": [staged["id"]], "verdict": "complete"},
                {"id": "req:company-2", "criteria": [second["id"], third["id"]], "verdict": "complete"},
            ]},
        }),
    );
    assert!(marked["marked"].is_string(), "{}", marked);
    let scored = call("finish_case", json!({"summary": "criteria derived"}));
    assert_eq!(scored["scored"]["score"], json!(1.0), "{}", scored);
    // One line per case, so a long list stays readable to an agent whose client
    // truncates replies (Codex's guard refused a case it could not see listed).
    let list = call("benchmark_cases", json!({}));
    let rows = list["cases"].as_array().unwrap();
    assert!(rows.iter().all(|r| r.is_string()), "{}", list);
    assert!(
        rows.iter()
            .any(|r| r == "criteria-density (review, derive-criteria): scored 1.0"),
        "{}",
        list
    );
    // Feedback answers with no graph in the serving's out directory.
    let fed = call(
        "report_feedback",
        json!({"kind": "wrong", "subject": "begin_case", "message": "a test note"}),
    );
    assert!(fed.get("error").is_none(), "{}", fed);
}

#[test]
fn goals_reports_generations_for_pending_documents_without_saving() {
    let dir = bare_dir("goals-generations");
    let doc = "docs/a.md";
    crate::vfs::write(dir.join(doc), "# A\n\nThe original body.\n").unwrap();
    let project = crate::project::Project::load(&dir);
    let out = project.out.clone();
    let (parsed, _) = crate::reconcile::parse_all(&project);
    let mut store = Store::load(&out);
    store.sync_docs_in_memory(&parsed);
    store.save_for_test();
    let committed = store.status.generation;
    assert!(committed > 0);
    let server = McpServer::new(project, out.clone(), vec!["compile".into()], false);
    let goals = |arguments: Value| {
        let reply = server
            .handle(
                "tools/call",
                &json!({"name": "goals", "arguments": arguments}),
            )
            .unwrap();
        assert_ne!(reply["isError"], true, "{reply}");
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };

    for arguments in [json!({}), json!({"full": true})] {
        let clean = goals(arguments);
        assert_eq!(clean["committedGeneration"], committed, "{clean}");
        assert_eq!(clean["previewGeneration"], committed, "{clean}");
        assert_eq!(clean["generation"], clean["previewGeneration"]);
    }

    crate::vfs::write(
        dir.join(doc),
        "# A\n\nThe original body.\n\n## Pending\n\nThe new body.\n",
    )
    .unwrap();
    let compact = goals(json!({}));
    let full = goals(json!({"full": true}));
    for reply in [&compact, &full] {
        assert_eq!(reply["committedGeneration"], committed, "{reply}");
        assert_eq!(reply["generation"], reply["previewGeneration"]);
        assert!(reply["previewGeneration"].as_u64().unwrap() > committed);
    }
    assert_eq!(compact["previewGeneration"], full["previewGeneration"]);
    assert_eq!(crate::store::read_generation(&out), committed);
    let saved = Store::load(&out);
    assert_eq!(saved.status.generation, committed);
    assert_eq!(saved.docs[doc].content_hash, store.docs[doc].content_hash);
    crate::vfs::remove_dir_all(dir).ok();
}

// The compile serving claims goal batches: begin_goals claims the next ready
// batch under a per-batch lease naming its goals, done without a mark per
// mandatory goal refuses with open-goal, and abandon_goals releases the claim.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn begin_goals_claims_the_next_batch_and_done_wants_marks() {
    let dir = std::env::temp_dir().join(format!("jazyk-mcp-goals-{}", crate::sys::process_id()));
    crate::vfs::remove_dir_all(&dir).ok();
    crate::vfs::create_dir_all(dir.join("docs")).unwrap();
    crate::vfs::write(
            { let path = dir.join(".jazyk/jazyk.toml"); crate::vfs::create_dir_all(path.parent().unwrap()).unwrap(); path },
            "version = 1\n\n[[sets]]\nid = \"ds_main\"\nname = \"Main\"\ndocs = [\"docs/**/*.md\"]\nroots = []\nsource = []\n",
        )
        .unwrap();
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nThe body.\n").unwrap();
    let project = crate::project::Project::load(&dir);
    let out = project.out.clone();
    crate::vfs::create_dir_all(&out).unwrap();
    let control = crate::control::Control {
        compile: "auto".into(),
        ..Default::default()
    };
    control.save(&out);
    let server = McpServer::new(project, out.clone(), vec!["compile".into()], false);

    let empty = server
        .handle(
            "tools/call",
            &json!({"name": "begin_goals", "arguments": {"goals": []}}),
        )
        .unwrap();
    assert_eq!(empty["isError"], true);
    let error: Value = serde_json::from_str(empty["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["error"]["rule"], "empty-goal-selection");
    assert!(server.open.lock().unwrap().is_none());

    let v = server.begin_goals(&json!({"arguments": {}}));
    assert!(v["error"].is_null(), "{}", v);
    // The batch id is b<generation>-<n>: the sync that absorbed the fresh
    // document bumped the generation before the board derived.
    let batch = v["batch"].as_str().unwrap().to_string();
    assert!(batch.starts_with('b') && batch.contains('-'), "{}", batch);
    let instructions = v["instructions"].as_str().unwrap();
    assert!(instructions.contains("## Goals"), "{}", instructions);
    assert!(
        instructions.contains(&batch),
        "the protocol line names the batch"
    );
    assert!(v["package"].as_str().unwrap().contains("## Loaded"));
    // The open batch is recorded, naming its goals, for information.
    let leases = crate::control::leases(&out);
    let lease = leases
        .iter()
        .find(|l| l.task == batch)
        .expect("an open batch entry");
    assert!(
        !lease.goals.is_empty() && lease.goals.iter().all(|g| g.starts_with("g:")),
        "{:?}",
        lease.goals
    );
    // A second begin refuses while the batch is open.
    let again = server.begin_goals(&json!({"arguments": {}}));
    assert_eq!(again["error"]["rule"], "batch-open");
    // done without a mark per mandatory goal refuses with open-goal and keeps
    // the changeset open.
    let d = server.done_batch(&json!({"arguments": {"summary": "did nothing"}}));
    assert_eq!(d["error"]["rule"], "open-goal", "{}", d);
    let a = server.abandon_goals(&json!({"arguments": {"reason": "test"}}));
    assert_eq!(a["abandoned"], json!(batch));
    assert!(crate::control::leases(&out).is_empty());
    crate::vfs::remove_dir_all(&dir).ok();
}

// A document of two sections that compile in one batch, without a release.
fn cart_project(tag: &str) -> (std::path::PathBuf, crate::project::Project, McpServer) {
    let dir = bare_dir(tag);
    let text = "# Shop\n\nA Cart holds items.\n\n## Page\n\nThe Cart shows its items.\n";
    crate::vfs::write(dir.join("docs/shop.md"), text).unwrap();
    let project = crate::project::Project::load(&dir);
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    let server = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    (dir, project, server)
}

// The writes that read both sections, as the entries of one `stage` call.
fn cart_edits() -> Value {
    let (shop, page) = ("docs/shop.md#/shop", "docs/shop.md#/shop/page");
    let (holds, shows) = ("A Cart holds items.", "The Cart shows its items.");
    let requirement = |section: &str, text: &str| {
        json!({"tool": "upsert_requirement", "arguments": {
            "statement": text, "entities": ["ent:cart"], "section": section, "quote": text}})
    };
    let covered = |section: &str| json!({"tool": "set_coverage", "arguments": {"section": section, "state": "covered"}});
    json!([
        {"tool": "upsert_entity", "arguments": {
            "name": "Cart", "mention": {"section": shop, "quote": holds}}},
        requirement(shop, holds),
        requirement(page, shows),
        covered(shop),
        covered(page)
    ])
}

fn claims(goals: &Value, justification: &str) -> Value {
    let goals = goals.as_array().unwrap().iter();
    json!(goals
        .map(|g| json!({"goal": g["id"], "justification": justification}))
        .collect::<Vec<_>>())
}

// `stage` runs the writes of a batch in one call: each entry faces its own gates, a
// refused one leaves the others staged, and the goals they open are named once. The
// receipt of the batch comes with its opening alone.
// Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn stage_runs_several_writes_and_each_stands_alone() {
    let (dir, project, server) = cart_project("stage-edits");
    let call = |arguments: Value| super::graph_edits::call(&server, "stage", arguments);
    let closed = server.stage(&json!({"edits": cart_edits()}));
    assert_eq!(closed["error"]["rule"], "no-open-batch", "{closed}");
    let opened = super::graph_edits::call(&server, "begin_goals", json!({}));
    assert!(opened["workId"].is_string(), "{opened}");
    assert_eq!(opened["goals"].as_array().unwrap().len(), 2, "{opened}");
    for empty in [json!({}), json!({"edits": []})] {
        assert_eq!(server.stage(&empty)["error"]["rule"], "bad-args");
    }

    let mut edits = cart_edits();
    edits[1]["arguments"]["quote"] = json!("A Cart loses items.");
    let edits = edits.as_array_mut().unwrap();
    edits.push(json!({"tool": "settle_pairs", "arguments": {"verdicts": []}}));
    edits.push(json!({"tool": "set_coverage"}));
    let v = call(json!({"edits": edits}));
    assert_eq!(v["accepted"], 4, "{v}");
    assert_eq!(v["results"].as_array().unwrap().len(), 4, "{v}");
    assert_eq!(v["results"][0]["id"], "ent:cart", "{v}");
    let refused: Vec<_> = v["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["edit"].as_u64().unwrap(), r["tool"].as_str().unwrap()))
        .collect();
    let expected = [
        (1, "upsert_requirement"),
        (5, "settle_pairs"),
        (6, "set_coverage"),
    ];
    assert_eq!(refused, expected, "{v}");
    assert_eq!(v["rejected"][1]["error"]["rule"], "wrong-toolset", "{v}");
    let why = v["rejected"][1]["error"]["message"].as_str().unwrap();
    assert!(why.contains("upsert_requirement"), "{why}");
    assert_eq!(v["rejected"][2]["error"]["rule"], "bad-args", "{v}");
    assert!(v.get("workId").is_none() && v.get("ownerToken").is_none());
    // Each of them says what is wrong with it, and none of them waits for another one.
    assert!(v.get("note").is_none(), "{v}");
    assert!(!v.to_string().contains("opensRepeated"), "{v}");

    // The repaired entry alone is sent again. Nothing reached the store before `done`.
    let v = call(json!({"edits": [cart_edits()[1]]}));
    assert_eq!(v["accepted"], 1, "{v}");
    assert!(v.get("rejected").is_none(), "{v}");
    assert!(Store::load(&project.out).graph.requirements.is_empty());
    let why = "Each sentence of the section is recorded.";
    let done = json!({"summary": "Read both.", "goals": claims(&opened["goals"], why)});
    let v = super::graph_edits::call(&server, "done", done);
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(Store::load(&project.out).graph.requirements.len(), 2);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// `done` takes the last writes of a batch. A refused one commits nothing, and the accepted
// ones stay staged. Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn done_takes_the_last_writes_of_a_batch() {
    let (dir, project, server) = cart_project("done-edits");
    let opened = super::graph_edits::call(&server, "begin_goals", json!({}));
    let goals = claims(
        &opened["goals"],
        "Each sentence of the section is recorded.",
    );
    let mut edits = cart_edits();
    edits[0]["arguments"]["mention"]["quote"] = json!("A Cart loses items.");
    let finish = |edits: Value| {
        let v = json!({"summary": "Read both.", "edits": edits, "goals": goals});
        let reply = server
            .handle("tools/call", &json!({"name": "done", "arguments": v}))
            .unwrap();
        let text = reply["content"][0]["text"].as_str().unwrap();
        (
            reply["isError"] == true,
            serde_json::from_str::<Value>(text).unwrap(),
        )
    };
    let (failed, v) = finish(edits);
    assert!(failed, "{v}");
    assert_eq!(v["error"]["rule"], "edits-refused", "{v}");
    // Without its entity no requirement stands either.
    let staged = &v["staged"];
    assert_eq!(staged["rejected"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(staged["waiting"], json!({"Cart": 2}), "{v}");
    assert_eq!(staged["accepted"], 2, "{v}");
    assert!(staged["note"].is_string(), "{v}");
    assert!(staged["status"].is_string(), "{v}");
    assert!(Store::load(&project.out).graph.entities.is_empty());
    // An empty list counts as absent. The two writes still wait, so nothing is committed.
    let (failed, v) = finish(json!([]));
    assert!(failed, "{v}");
    assert_eq!(v["error"]["rule"], "edits-waiting", "{v}");

    // A write that is sent again is no second one.
    let again = cart_edits().as_array().unwrap()[..3].to_vec();
    let (failed, v) = finish(json!(again));
    assert!(!failed, "{v}");
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["staged"]["accepted"], 3, "{v}");
    // The loaded set went with the batch.
    assert!(v["staged"].get("status").is_none(), "{v}");
    assert!(v["verdict"].as_str().unwrap().starts_with("converged"));
    assert_eq!(Store::load(&project.out).graph.requirements.len(), 2);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// What the page of the cart project states, as entries for a section.
fn cart_sections() -> Value {
    let (holds, shows) = ("A Cart holds items.", "The Cart shows its items.");
    let why = "Its one sentence is recorded.";
    json!([
        {
            "section": "docs/shop.md#/shop",
            "entities": [{"name": "Cart", "quote": holds, "attributes": [{"name": "items", "quote": holds}]}],
            "requirements": [{"statement": holds, "quote": holds, "entities": ["Cart"]}],
            "coverage": "covered",
            "justification": why
        },
        {
            "section": "docs/shop.md#/shop/page",
            "requirements": [{
                "statement": shows, "quote": shows, "entities": ["ent:cart"],
                "criteria": [{"statement": "A Cart with two items shows two lines.", "kind": "positive", "quote": shows}]
            }],
            "coverage": "covered",
            "justification": why
        }
    ])
}

// One entry holds what a section states: its writes face the ordinary gates, and its
// justification claims the goal. So one call reads a small batch.
// Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn an_entry_holds_what_a_section_states() {
    let (dir, project, server) = cart_project("section-entry");
    let opened = super::graph_edits::call(&server, "begin_goals", json!({}));
    let done = json!({"summary": "Read both.", "edits": cart_sections()});
    let v = super::graph_edits::call(&server, "done", done);
    assert_eq!(v["committed"], true, "{v}");
    let staged = &v["staged"];
    assert_eq!(staged["accepted"], 6, "every part counts: {v}");
    assert!(staged.get("rejected").is_none(), "{v}");
    let (shop, page) = (&staged["results"][0], &staged["results"][1]);
    assert_eq!(shop["entities"], json!(["ent:cart"]), "{v}");
    assert_eq!(shop["coverage"], "covered", "{v}");
    assert!(shop.get("criteria").is_none(), "{v}");
    assert_eq!(page["criteria"].as_array().unwrap().len(), 1, "{v}");
    let goals: Vec<_> = opened["goals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| &g["id"])
        .collect();
    assert_eq!(vec![&shop["goal"], &page["goal"]], goals, "{v}");

    let graph = Store::load(&project.out).graph;
    assert_eq!(graph.requirements.len(), 2);
    let (id, criterion) = graph.criteria.first_key_value().unwrap();
    assert_eq!(json!([id]), page["criteria"], "{v}");
    assert_eq!(json!([criterion.requirement]), page["requirements"], "{v}");
    let cart = &graph.entities["ent:cart"];
    assert_eq!(cart.mentions[0].quote, "A Cart holds items.");
    assert_eq!(cart.attributes[0].name, "items");
    assert!(v["verdict"].as_str().unwrap().starts_with("converged"));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A refused part names its place and holds back the claim of its section. It is sent again
// alone, and a refused requirement takes its criteria with it.
// Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn a_refused_part_of_a_section_is_sent_again_alone() {
    let (dir, project, server) = cart_project("section-refused");
    let stage = |edits: Value| super::graph_edits::call(&server, "stage", json!({"edits": edits}));
    // A document of the next batch.
    crate::vfs::write(dir.join("docs/terms.md"), "# Terms\n\nA Cart is one.\n").unwrap();
    super::graph_edits::call(&server, "begin_goals", json!({}));
    let mut edits = cart_sections();
    let sound = edits[1]["requirements"][0].clone();
    edits[1]["requirements"][0]["quote"] = json!("The Cart hides its items.");
    let v = stage(edits);
    assert_eq!(v["accepted"], 4, "{v}");
    let refused = v["rejected"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "the claim is not tried: {v}");
    assert_eq!(refused[0]["edit"], 1, "{v}");
    assert_eq!(refused[0]["at"], "requirements[0]", "{v}");
    assert_eq!(refused[0]["tool"], "upsert_requirement", "{v}");
    assert!(v["results"][0]["goal"].is_string(), "{v}");
    let page = &v["results"][1];
    assert_eq!(page["coverage"], "covered", "{v}");
    assert!(page.get("goal").is_none() && page.get("criteria").is_none());

    // A refused criterion goes again within its requirement, which stays as it is.
    let section = "docs/shop.md#/shop/page";
    let again = |requirement: &Value| {
        stage(
            json!([{"section": section, "requirements": [requirement], "justification": "It is recorded now."}]),
        )
    };
    let mut vague = sound.clone();
    vague["criteria"][0]["kind"] = json!("example");
    let v = again(&vague);
    assert_eq!(v["rejected"][0]["at"], "requirements[0].criteria[0]", "{v}");
    let first = v["results"][0]["requirements"].clone();
    let v = again(&sound);
    assert_eq!(v["accepted"], 2, "{v}");
    assert_eq!(v["results"][0]["requirements"], first, "{v}");
    assert!(v["results"][0]["goal"].is_string(), "{v}");
    assert!(Store::load(&project.out).graph.requirements.is_empty());

    // What an entry does not know, and a section that no goal of the batch reads.
    let v = stage(json!([
        {"section": section, "requirement": []},
        {"section": "docs/terms.md#/terms", "justification": "Nothing is there."}
    ]));
    assert_eq!((&v["accepted"], &v["results"]), (&json!(0), &json!([])));
    let why = v["rejected"][0]["error"]["message"].as_str().unwrap();
    assert!(why.contains("does not know requirement.") && why.contains("requirements, coverage"));
    assert_eq!(v["rejected"][1]["at"], "justification", "{v}");
    assert_eq!(v["rejected"][1]["error"]["rule"], "unknown-goal", "{v}");
    let v = super::graph_edits::call(&server, "done", json!({"summary": "Read both."}));
    assert_eq!(v["committed"], true, "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A claim comes after every write of its call and answers for its own section, so neither
// the order of the entries nor the mark of another section refuses it.
// Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn a_claim_rests_on_every_write_of_its_call() {
    let (dir, project, server) = cart_project("claim-order");
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let page = "docs/shop.md#/shop/page";
    let mark = json!({"tool": "set_coverage", "arguments": {"section": page, "state": "covered"}});
    let claim = json!({"section": page, "justification": "Its one sentence is recorded."});
    let shows = &cart_edits()[2];
    let shop = &cart_sections()[0];

    call("begin_goals", json!({}));
    let v = call("stage", json!({"edits": [mark, claim, shop, shows]}));
    assert!(v.get("rejected").is_none(), "{v}");
    let claimed: Vec<_> = (v["results"].as_array().unwrap().iter())
        .filter_map(|r| r["goal"].as_str())
        .collect();
    assert_eq!(claimed.len(), 2, "{v}");
    call("abandon_goals", json!({"reason": "once more, in parts"}));

    // The page is marked and nothing of it is recorded yet: its claim waits, and the
    // claim of the other section does not.
    call("begin_goals", json!({}));
    let v = call("stage", json!({"edits": [mark, shop]}));
    assert!(v.get("rejected").is_none(), "{v}");
    let v = call("stage", json!({"edits": [claim]}));
    assert_eq!(v["rejected"][0]["at"], "justification", "{v}");
    assert_eq!(v["results"], json!([]), "a lost claim did nothing: {v}");
    let v = call(
        "done",
        json!({"summary": "Read both.", "edits": [shows, claim]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(Store::load(&project.out).graph.requirements.len(), 2);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// What was refused and what is staged are both counted, so an agent sends the one again and
// not the other. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_refused_write_of_done_says_what_is_staged() {
    let (dir, _project, server) = cart_project("done-counts");
    super::graph_edits::call(&server, "begin_goals", json!({}));
    let mut edits = cart_edits();
    edits[2]["arguments"]["quote"] = json!("The Cart hides its items.");
    let done = json!({"summary": "Read both.", "edits": edits});
    let call = json!({"name": "done", "arguments": done});
    let reply = server.handle("tools/call", &call).unwrap();
    let v: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(v["error"]["rule"], "edits-refused", "{v}");
    let why = v["error"]["message"].as_str().unwrap();
    assert!(why.contains("Refused writes: 1, staged: 4."), "{why}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The claims of a refused finish are kept, so the repair alone is sent again.
// Mirrors docs/compiler/sessions.md#commit.
#[test]
fn a_refused_finish_keeps_its_claims() {
    let (dir, project, server) = cart_project("kept-claims");
    let opened = super::graph_edits::call(&server, "begin_goals", json!({}));
    let why = "Each sentence of the section is recorded.";
    let mut edits = cart_edits();
    edits[2]["arguments"]["quote"] = json!("The Cart hides its items.");
    let done = json!({"summary": "Read both.", "edits": edits,
        "goals": claims(&opened["goals"], why)});
    let v = super::follow_ups::refused(&server, "done", done);
    assert_eq!(v["error"]["rule"], "edits-refused", "{v}");
    let told = v["error"]["message"].as_str().unwrap();
    assert!(told.contains("are kept: send only what changes"), "{told}");
    let done = json!({"summary": "Read both.", "edits": [cart_edits()[2]]});
    let v = super::graph_edits::call(&server, "done", done);
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(Store::load(&project.out).graph.requirements.len(), 2);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A commit that opens many judgments counts them by kind, and the journal names them all.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_commit_counts_the_goals_it_opened_when_they_are_many() {
    let (dir, project, server) = cart_project("opened-by-kind");
    let names = ["Cart", "Order", "Invoice", "Refund", "Parcel", "Voucher"];
    let line = |name: &str| format!("The {name} carries a date.");
    let text: Vec<_> = names.iter().map(|name| line(name)).collect();
    let text = format!("# Shop\n\n{}\n", text.join(" "));
    crate::vfs::write(dir.join("docs/shop.md"), text).unwrap();
    super::graph_edits::call(&server, "begin_goals", json!({}));
    let entity = |name: &&str| json!({"name": name, "quote": line(name)});
    let requirement =
        |name: &&str| json!({"statement": line(name), "quote": line(name), "entities": [name]});
    let edits = json!([{
        "section": "docs/shop.md#/shop",
        "entities": names.iter().map(entity).collect::<Vec<_>>(),
        "requirements": names.iter().map(requirement).collect::<Vec<_>>(),
        "coverage": "covered",
        "justification": "Each sentence is a requirement."
    }]);
    let done = json!({"summary": "Read it.", "edits": edits});
    let v = super::graph_edits::call(&server, "done", done);
    let kinds = v["openedByKind"].as_object().unwrap();
    let count: u64 = kinds.values().filter_map(Value::as_u64).sum();
    assert!(v.get("opened").is_none() && count > 5, "{v}");
    let journal = crate::layout::journal_file(&project.out, v["generation"].as_u64().unwrap());
    let entry = crate::vfs::read_to_string(journal).unwrap();
    let named = entry.split("opened_goals:").nth(1).unwrap();
    assert_eq!(named.matches("goal: ").count() as u64, count, "{entry}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The reason a section states nothing is its claim and the note of its mark.
// Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn a_section_that_states_nothing_needs_one_reason() {
    let writes = |entry: Value| crate::tools::section_writes(&entry).unwrap();
    let mut entry = json!({"section": "docs/shop.md#/shop", "coverage": "non-normative", "justification": "It greets."});
    assert_eq!(writes(entry.clone())[0].arguments["note"], "It greets.");
    entry["note"] = json!("Only a greeting.");
    assert_eq!(
        writes(entry.clone())[0].arguments["note"],
        "Only a greeting."
    );
    entry["coverage"] = json!("covered");
    entry.as_object_mut().unwrap().remove("note");
    assert!(writes(entry)[0].arguments["note"].is_null());
    // A single item counts as a list of one, and a derived fact gets no section.
    let derived =
        json!({"section": "s", "requirements": {"statement": "x", "provenance": {"derived": {}}}});
    let writes = writes(derived);
    assert_eq!(writes[0].at, "requirements");
    assert!(writes[0].arguments.get("section").is_none());
}

// A compile an agent runs ends when the graph reflects the documents: the checks ran, the
// verdict is on record, and nothing of the backlog is claimed. The backlog reads as such,
// and a batch the agent opens for it goes on through it.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_compile_ends_when_the_graph_reflects_the_documents() {
    let (dir, project, server) = cart_project("compile-ends");
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let opened = call("begin_goals", json!({}));
    let read = opened["goals"].as_array().unwrap();
    assert!(read.iter().all(|g| g["mandatory"] == true), "{opened}");
    call("stage", json!({"edits": cart_edits()}));
    let why = "Each sentence of the section is recorded.";
    let v = call(
        "done",
        json!({"summary": "Read both.", "goals": claims(&opened["goals"], why), "beginNext": true}),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert!(v.get("began").is_none(), "{v}");
    let verdict = v["verdict"].as_str().unwrap();
    assert!(verdict.starts_with("converged"), "{v}");
    let next = v["next"].as_str().unwrap();
    assert!(next.contains("reflects the docs"), "{next}");
    let stored = Store::load(&project.out).status.verdict.to_string();
    assert_eq!(stored, verdict);
    assert!(crate::open_work::list(&project.out)
        .unwrap()
        .iter()
        .all(|work| work.state != "open"));

    // The board counts what is left as backlog, and a batch of it opens on request.
    let board = call("goals", json!({}));
    let backlog = board["counts"]["backlog"].as_u64().unwrap();
    assert!(backlog > 0, "{board}");
    assert_eq!(board["counts"]["open"], backlog, "{board}");
    assert!(board.get("goals").is_none(), "no list for no goal: {board}");
    let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
    let set = workspace.summary()["sets"][0].clone();
    assert_eq!(set["state"], "backlog", "{set}");
    assert_eq!(set["dirty"], true, "a compile still has work: {set}");
    assert_eq!(board["batches"], json!([]), "{board}");
    assert!(board["next"].as_str().unwrap().starts_with("begin_goals"));
    let full = call("goals", json!({"full": true}));
    let rows = full["batches"][0]["goals"].as_array().unwrap();
    for row in rows {
        assert_eq!(row["backlog"], true, "{full}");
        assert!(row.get("mandatory").is_none(), "{full}");
    }
    let more = &board["moreBatches"][0];
    assert_eq!(more["id"], full["batches"][0]["id"], "{board}");
    let counted = more["goals"].as_object().unwrap().values();
    let counted: u64 = counted.map(|n| n.as_u64().unwrap()).sum();
    assert_eq!(counted, rows.len() as u64, "{board}");
    let opened = call("begin_goals", json!({}));
    assert_eq!(opened["goals"][0]["id"], rows[0]["id"], "{opened}");
    call("abandon_goals", json!({"reason": "test complete"}));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A serving sends the contract of a goal kind once. `full: true` repeats it.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_goal_contract_is_delivered_once() {
    let (dir, _project, server) = cart_project("contract-once");
    let begin = |args: Value| {
        let v = super::graph_edits::call(&server, "begin_goals", args);
        super::graph_edits::call(&server, "abandon_goals", json!({"reason": "test"}));
        v["instructions"].as_str().unwrap().to_string()
    };
    let once = "Contract: as the reconcile-section goals of an earlier batch";
    let first = begin(json!({}));
    assert!(!first.contains(once), "{first}");
    let second = begin(json!({}));
    assert!(second.contains(once), "{second}");
    assert!(second.len() < first.len() / 2, "{second}");
    let whole = begin(json!({"full": true}));
    assert!(!whole.contains(once), "{whole}");
    assert_eq!(whole.len(), first.len());
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A quote can hold a part of a sentence. The sentence is new then, and its line names the
// fact, because the statement can miss what the rest says.
// Mirrors docs/frontends/mcp.md#a-small-batch.
#[test]
fn a_new_sentence_names_what_quotes_a_part_of_it() {
    let text = "# Shop\n\nA Cart holds items, and it expires after a day.\n\n\
        ## Page\n\nThe Cart shows its items. It shows the total, and the tax beside it.\n";
    let (dir, _, server) = served("quoted-in-part", &[("docs/shop.md", text)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call(
        "upsert_entity",
        json!({"name": "Cart", "mention":
        {"section": SHOP, "quote": "A Cart holds items"}}),
    );
    let state = |section: &str, statement: &str, quote: &str| {
        let args = json!({"statement": statement, "entities": ["ent:cart"],
            "section": section, "quote": quote});
        call("upsert_requirement", args)["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let page = "docs/shop.md#/shop/page";
    let expires = state(SHOP, "A Cart expires.", "it expires after a day.");
    let shows = state(
        page,
        "The Cart shows its items.",
        "The Cart shows its items.",
    );
    let total = state(page, "The Cart shows the total.", "It shows the total");
    let criterion = json!({"requirement": total, "statement": "A Cart of two items shows their sum.",
        "kind": "positive", "provenance": {"derived": {"from": [total], "reasoning": "A concrete case."}}});
    let criterion = call("upsert_criterion", criterion)["id"].clone();

    let v = call("begin_goals", json!({}));
    let asked = v["instructions"].as_str().unwrap();
    let part = |id: &str| format!(", quoted in part by {id}: compare each statement");
    let whole = format!("- New: the whole text{}", part(&expires));
    assert!(asked.contains(&whole), "{asked}");
    let rest = "- New: \"It shows the total, and the tax beside it.\"";
    assert!(
        asked.contains(&format!("{rest}{}", part(&total))),
        "{asked}"
    );
    assert!(!asked.contains(&part(&shows)), "{asked}");
    // Its statement can change, so what hangs on it stands below it.
    let row = format!(
        "  - {} (derived): A Cart of two items",
        criterion.as_str().unwrap()
    );
    assert!(asked.contains(&row), "{asked}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A project that compiles on its own, served to an agent in a conversation or to a worker.
pub(super) fn served(
    tag: &str,
    docs: &[(&str, &str)],
    modes: &[&str],
) -> (std::path::PathBuf, crate::project::Project, McpServer) {
    let dir = bare_dir(tag);
    for (doc, text) in docs {
        crate::vfs::write(dir.join(doc), text).unwrap();
    }
    let project = crate::project::Project::load(&dir);
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    let server = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        modes.iter().map(|mode| mode.to_string()).collect(),
        true,
        BridgeFlags {
            all_tools: true,
            ephemeral: true,
            ..Default::default()
        },
    );
    (dir, project, server)
}

pub(super) const TALK: [&str; 2] = ["chat", "compile"];

// An agent in a conversation has mostly edited a few sentences, so its batch says what it
// needs once, and nothing about conducting a session. A worker reads all of it.
// Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
#[test]
fn a_batch_in_a_conversation_opens_light() {
    let opened = |modes: &[&str], text: &str, args: Value| {
        let (dir, _, server) = served("light-opening", &[("docs/shop.md", text)], modes);
        let v = super::graph_edits::call(&server, "begin_goals", args);
        let read = super::graph_edits::call(&server, "load_skill", json!({"name": "extraction"}));
        super::graph_edits::call(&server, "abandon_goals", json!({"reason": "test"}));
        let again = super::graph_edits::call(&server, "begin_goals", json!({}));
        crate::vfs::remove_dir_all(dir).unwrap();
        (v, read, again)
    };
    let (skill, contract) = (
        "[skill: extraction (active)]",
        "Independent calls go together",
    );
    let says = |v: &Value, text: &str| v["instructions"].as_str().unwrap().contains(text);
    let fields = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let text = "# Shop\n\nA Cart holds items.\n\n## Page\n\nThe Cart shows its items.\n";

    let (light, read, again) = opened(&TALK, text, json!({}));
    let begins = light["instructions"].as_str().unwrap();
    assert!(begins.starts_with("This batch brings"), "{begins}");
    assert_eq!(begins.matches("- New: the whole text").count(), 2);
    assert_eq!(begins.matches("The Cart shows its items.").count(), 1);
    assert!(!says(&light, skill) && !says(&light, contract) && !says(&light, "## Loaded"));
    for field in [
        "package",
        "readTools",
        "goalTools",
        "writeTools",
        "finishTool",
        "next",
    ] {
        assert!(light.get(field).is_none(), "{field}");
    }
    let row = fields(&light["goals"][0]);
    assert_eq!(row, ["id", "kind", "target", "mandatory"], "{light}");
    // The method comes when somebody asks for it. Agents can share a serving, so whoever
    // opens a batch gets all it needs.
    assert!(read.to_string().len() > 10_000, "{read}");
    assert_eq!(again["instructions"], light["instructions"]);

    let (whole, ..) = opened(&TALK, text, json!({"full": true}));
    assert!(says(&whole, skill) && says(&whole, "## Loaded") && !says(&whole, contract));
    assert!(fields(&whole["goals"][0]).contains(&"change".to_string()));
    let (worker, ..) = opened(&["compile"], text, json!({}));
    assert!(says(&worker, skill) && says(&worker, contract));
    assert!(worker["package"].is_string() && worker["next"].is_string());

    // More text, or text that no count covers, needs the method.
    let page: String = (0..45)
        .map(|n| format!("Shelf {n} holds books.\n"))
        .collect();
    let drawn = "\n```plantuml\n@startuml\n[Cart] --> [Item]\n@enduml\n```\n";
    for text in [format!("{text}\n{page}"), format!("{text}{drawn}")] {
        let (v, ..) = opened(&TALK, &text, json!({}));
        assert!(says(&v, skill) && v.get("package").is_none(), "{text}");
    }
}

// The batch that `beginNext` opens goes to the agent that read the one before it, so it
// refers to the contract. Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
#[test]
fn a_conversation_reads_the_contract_once_per_opening() {
    let page = |doc: &str| {
        let parts = (1..8).map(|n| format!("## Part {n}\n\nThe Cart shows {doc} {n}.\n"));
        format!("# {doc}\n\n{}", Vec::from_iter(parts).join("\n"))
    };
    let docs = [
        ("docs/bills.md", page("bill")),
        ("docs/items.md", page("item")),
    ];
    let docs = docs.each_ref().map(|(path, text)| (*path, text.as_str()));
    let (dir, _, server) = served("contract-openings", &docs, &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let read = |opened: &Value| {
        let entries = opened["goals"].as_array().unwrap().iter().map(|goal| {
            let section = goal["target"].as_str().unwrap();
            let (doc, n) = (&section[5..9], section.rsplit('-').next().unwrap());
            let says = format!("The Cart shows {doc} {n}.");
            json!({"section": section, "coverage": "covered", "justification": "It is recorded.",
                "entities": [{"name": "Cart", "quote": says}],
                "requirements": [{"statement": says, "quote": says, "entities": ["Cart"]}]})
        });
        json!({"summary": "read them", "edits": Vec::from_iter(entries), "beginNext": true})
    };
    let earlier = crate::session::BLOCKS.get("small-contract-read");
    let first = call("begin_goals", json!({}));
    assert_eq!(first["goals"].as_array().unwrap().len(), 7, "{first}");
    assert!(!first["instructions"].as_str().unwrap().contains(earlier));
    let v = call("done", read(&first));
    let next = v["began"]["instructions"].as_str();
    let next = next.unwrap_or_else(|| panic!("no next batch: {v}"));
    assert!(next.contains(earlier), "{next}");
    // Whoever asks for the opening again has lost what came earlier too.
    let v = call("begin_goals", json!({"batch": v["began"]["batch"]}));
    let whole = v["instructions"].as_str().unwrap();
    assert!(
        !whole.contains(earlier) && whole.contains("### New sentences"),
        "{whole}"
    );
    call("abandon_goals", json!({"reason": "test"}));
    let v = call("begin_goals", json!({}));
    let again = v["instructions"].as_str().unwrap();
    assert!(
        !again.contains(earlier) && again.contains("### New sentences"),
        "{again}"
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Its writes say nothing about the loaded set and the backlog, and the verdict says what the
// blocked goals wait for. Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn the_replies_of_a_conversation_leave_the_backlog_out() {
    let text = "# Shop\n\nA Cart holds items.\n\n## Page\n\nThe Cart shows its items.\n";
    let staged = |modes: &[&str]| {
        let (dir, project, server) = served("quiet-stage", &[("docs/shop.md", text)], modes);
        let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
        let opened = call("begin_goals", json!({}));
        let staged = call("stage", json!({"edits": cart_edits()}));
        let goals = claims(&opened["goals"], "Each sentence is recorded.");
        let done = call("done", json!({"summary": "Read both.", "goals": goals}));
        assert!(Store::load(&project.out).graph.holds_facts());
        crate::vfs::remove_dir_all(dir).unwrap();
        (staged, done)
    };
    let (worker, last) = staged(&["compile"]);
    assert!(worker["status"].is_string(), "{worker}");
    let opens = worker["opens"].as_array().unwrap();
    let names = |line: &Value, kind: &str| line.as_str().unwrap().starts_with(kind);
    assert!(
        opens.iter().any(|line| names(line, "review-entity")),
        "{worker}"
    );
    let (quiet, done) = staged(&TALK);
    assert_eq!(quiet["accepted"], worker["accepted"], "{quiet}");
    assert!(
        quiet.get("status").is_none() && quiet.get("opens").is_none(),
        "{quiet}"
    );
    // The last reply of a worker counts what the project still has. An agent took such
    // counts for its own work.
    let state = last["verdict"].as_str().unwrap();
    assert!(
        state.starts_with("converged, ") && state.contains(" blocked"),
        "{last}"
    );
    let note = last["verdictNote"].as_str().unwrap();
    assert!(
        note.contains("; 3 wait for `jazyk release generate`"),
        "{note}"
    );
    assert!(!note.contains("person"), "{note}");
    assert!(last["overwrites"].is_array(), "{last}");
    assert_eq!(done["verdict"], "converged", "{done}");
    let next = done["next"].as_str().unwrap();
    assert!(
        next.contains("needs nothing more here; a search for contradictions"),
        "{next}"
    );
    for field in [
        "coveragePct",
        "verdictNote",
        "ready",
        "opened",
        "openedByKind",
        "overwrites",
        "conflictNotices",
    ] {
        assert!(done.get(field).is_none(), "{field}: {done}");
    }
}

// An agent files what it found while it holds a review, and the review commits as it was
// judged. Mirrors docs/compiler/goals/review-entity.md#gate.
#[test]
fn a_finding_filed_beside_an_open_review_asks_the_review_for_nothing() {
    let text = "# Shop\n\nA Cart holds items.\n\n## Page\n\nThe Cart shows its items.\n";
    let (dir, project, server) = served("review-beside", &[("docs/shop.md", text)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let opened = call("begin_goals", json!({}));
    let read = claims(&opened["goals"], "Each sentence is recorded.");
    let done = call(
        "done",
        json!({"summary": "Read both.", "edits": cart_edits(), "goals": read}),
    );
    assert_eq!(done["committed"], true, "{done}");
    let review = "g:review-entity:ent:cart";
    let opened = call("begin_goals", json!({"goals": [review]}));
    assert_eq!(opened["goals"][0]["id"], review, "{opened}");
    let filed = call(
        "edit_graph",
        json!({"edits": [{"tool": "report_diagnostic", "arguments": {
            "rule": "ambiguity", "severity": "info", "subjects": ["ent:cart"],
            "message": "No sentence says how many items a Cart holds."}}]}),
    );
    let finding = (Store::load(&project.out).graph.diagnostics.iter())
        .find(|(_, d)| d.rule == "ambiguity")
        .map(|(id, _)| id.clone());
    assert!(finding.is_some(), "{filed}");
    let done = call(
        "done",
        json!({"summary": "Reviewed the Cart.", "goals": [{
            "goal": review, "justification": "The definition fits both sentences.",
            "evidence": {"definition": "current"}}]}),
    );
    assert_eq!(done["committed"], true, "{done}");
    assert_eq!(done["resolved"], json!([review]), "{done}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A refused entity is one refusal. The writes that name it, by its name or its ID, wait for
// it and land with it, without being sent again.
// Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn the_writes_that_name_a_refused_entity_wait_for_it() {
    let text = "# Shop\n\nA Shopping cart holds items.\n\n## Code\n\nThe Shopping cart module holds the rules of the cart.\n";
    let (dir, project, server) = served("refused-entity", &[("docs/shop.md", text)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    let (shop, code) = ("docs/shop.md#/shop", "docs/shop.md#/shop/code");
    let (holds, rules) = (
        "A Shopping cart holds items.",
        "The Shopping cart module holds the rules of the cart.",
    );
    let batch = json!({"summary": "read both", "edits": [
        {"section": shop, "coverage": "covered", "justification": "Its sentence is recorded.",
         "entities": [{"name": "Shopping cart", "quote": holds}],
         "requirements": [{"statement": holds, "quote": holds, "entities": ["Shopping cart"]}]},
        {"section": code, "coverage": "covered", "justification": "Its sentence is recorded.",
         "entities": [{"name": "Shopping cart module", "quote": rules}],
         "requirements": [{"statement": rules,
            "quote": rules, "entities": ["shopping cart module", "ent:shopping-cart"]}]},
        {"tool": "upsert_requirement", "arguments": {
            "statement": "The rules of the cart stand in a module of their own.",
            "section": code, "quote": rules, "entities": ["ent:shopping-cart-module"]}},
        {"tool": "upsert_requirement", "arguments": {
            "statement": "The rules of the cart stand in a file.",
            "section": code, "quote": rules, "entities": ["ent:shelf"]}}
    ]});
    let v = super::follow_ups::refused(&server, "done", batch);
    let why = v["error"]["message"].as_str().unwrap();
    let counts = "Refused writes: 2, staged: 4, kept until the entity they name is there: 2.";
    assert!(why.contains(counts), "{why}");
    let rejected = v["staged"]["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 2, "{v}");
    assert_eq!(rejected[0]["error"]["rule"], "near-duplicate", "{v}");
    assert_eq!(rejected[0]["at"], "entities[0]", "{v}");
    assert_eq!(
        v["staged"]["waiting"],
        json!({"Shopping cart module": 2}),
        "{v}"
    );
    // Nobody tried to create this one.
    assert_eq!(rejected[1]["error"]["rule"], "unknown-id", "{v}");
    assert_eq!(rejected[1]["edit"], 3, "{v}");
    let note = v["staged"]["note"].as_str().unwrap();
    assert!(note.contains("They are kept"), "{note}");
    let results = v["staged"]["results"].as_array().unwrap();
    assert!(results[0]["goal"].is_string(), "{v}");
    assert!(results[1].get("goal").is_none(), "{v}");
    assert!(Store::load(&project.out).graph.entities.is_empty());

    let entity =
        json!({"name": "Shopping cart module", "note": "the code of the concept", "quote": rules});
    let again = json!({"section": code, "entities": [entity], "justification": "Its sentence is recorded."});
    let v = call("done", json!({"summary": "read both", "edits": [again]}));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["staged"]["accepted"], 3, "{v}");
    let results = v["staged"]["results"].as_array().unwrap();
    let waited: Vec<&Value> = results.iter().filter(|r| r["waited"] == true).collect();
    assert_eq!(waited.len(), 2, "{v}");
    assert_eq!(waited[0]["section"], code, "{v}");
    assert_eq!(
        waited[0]["requirements"].as_array().unwrap().len(),
        1,
        "{v}"
    );
    for field in ["waiting", "note"] {
        assert!(v["staged"].get(field).is_none(), "{v}");
    }
    assert!(v.get("leftOut").is_none(), "{v}");
    let graph = Store::load(&project.out).graph;
    assert_eq!(graph.requirements.len(), 3, "{v}");
    let module = &graph.entities["ent:shopping-cart-module"];
    assert!(module.distinct_from.contains_key("ent:shopping-cart"));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// An entity of a section's entry needs no quote: the section's sentence that names it is
// found, also in a list and in a table.
// Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn an_entity_of_an_entry_finds_its_own_quote() {
    let text = "# Shop\n\nThe shop has these parts:\n\n- a Shelf for each kind of article\n\n| part | use |\n| --- | --- |\n| Till | takes the money |\n";
    let (dir, project, server) = served("own-quote", &[("docs/shop.md", text)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    let stated = json!([
        {"statement": "The shop has a Shelf for each kind of article.",
         "quote": "a Shelf for each kind of article", "entities": ["Shelf"]},
        {"statement": "The Till takes the money.", "quote": "takes the money", "entities": ["Till"]}]);
    let entry = json!({"section": "docs/shop.md#/shop", "coverage": "covered",
        "entities": [{"name": "Shelf"}, {"name": "Till"}], "requirements": stated,
        "justification": "Both parts are recorded."});
    let v = call(
        "done",
        json!({"summary": "read the shop", "edits": [entry]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let graph = Store::load(&project.out).graph;
    let quote = |id: &str| graph.entities[id].mentions[0].quote.clone();
    assert_eq!(quote("ent:shelf"), "a Shelf for each kind of article");
    assert!(quote("ent:till").contains("Till"), "{}", quote("ent:till"));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The page of the tests about writes that wait: two entities with names a gate stops, and a
// section that only lacks them.
pub(super) const LINKS: &str = "# Links\n\nA Link opens a page. A Table lists every Link.\n\n## Sheet\n\nThe sheet shows the Link. The sheet holds a Table.\n";
const HEAD: &str = "docs/links.md#/links";
const SHEET: &str = "docs/links.md#/links/sheet";

pub(super) fn links_edits() -> Value {
    let stated = |text: &str, entities: &[&str]| json!({"statement": text, "quote": text, "entities": entities});
    json!([
        {"section": HEAD, "coverage": "covered", "justification": "Both sentences are recorded.",
         "entities": [{"name": "Link", "quote": "A Link opens a page."},
                      {"name": "Table", "quote": "A Table lists every Link."}],
         "requirements": [stated("A Link opens a page.", &["Link"])]},
        {"section": SHEET, "coverage": "covered", "justification": "Both sentences are recorded.",
         "requirements": [stated("The sheet shows the Link.", &["Link"]),
                          stated("The sheet holds a Table.", &["Table"])]}
    ])
}

pub(super) fn noted(name: &str, quote: &str) -> Value {
    json!({"section": HEAD, "entities": [
        {"name": name, "quote": quote, "note": "a thing of the product"}]})
}

// The claim of a section that lacks nothing but entities waits with its parts, and is taken
// with the last of them. Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn the_claim_of_a_section_waits_with_its_parts() {
    let (dir, project, server) = served("waiting-claim", &[("docs/links.md", LINKS)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    let v = call("stage", json!({"edits": links_edits()}));
    let rules: Vec<&Value> = v["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["error"]["rule"])
        .collect();
    assert_eq!(rules, ["junk-name", "junk-name"], "{v}");
    assert_eq!(v["waiting"], json!({"Link": 2, "Table": 1}), "{v}");

    let v = call(
        "stage",
        json!({"edits": [noted("Link", "A Link opens a page.")]}),
    );
    assert_eq!(v["waiting"], json!({"Table": 1}), "{v}");
    assert_eq!(v["accepted"], 3, "{v}");
    let sheet = |v: &Value| {
        let results = v["results"].as_array().unwrap();
        results
            .iter()
            .find(|r| r["section"] == SHEET)
            .unwrap()
            .clone()
    };
    assert!(
        sheet(&v)["waited"] == true && sheet(&v).get("goal").is_none(),
        "{v}"
    );

    let mut last = noted("Table", "A Table lists every Link.");
    last["justification"] = json!("Both sentences are recorded.");
    let v = call("stage", json!({"edits": [last]}));
    assert!(v.get("waiting").is_none(), "{v}");
    assert!(sheet(&v)["goal"].is_string(), "{v}");
    let v = call("done", json!({"summary": "read both"}));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(Store::load(&project.out).graph.requirements.len(), 3, "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The refusal of an entity asks for that entity alone, so the claim of its section has to
// outlive it. Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn a_refused_entity_takes_nothing_from_the_claim_of_its_section() {
    let (dir, project, server) = served("entity-claim", &[("docs/links.md", LINKS)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    let v = call("stage", json!({"edits": links_edits()}));
    assert_eq!(v["rejected"].as_array().unwrap().len(), 2, "{v}");
    let entities = [
        noted("Link", "A Link opens a page."),
        noted("Table", "A Table lists every Link."),
    ];
    let v = call("done", json!({"summary": "read both", "edits": entities}));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(Store::load(&project.out).graph.requirements.len(), 3, "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// An entity does not wait for its own name, so its second refusal is told like the first.
// Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn an_entity_that_is_refused_again_says_why() {
    let (dir, _, server) = served("refused-again", &[("docs/links.md", LINKS)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    call("stage", json!({"edits": links_edits()}));
    let link = json!({"tool": "upsert_entity", "arguments": {
        "name": "Link", "note": "a thing of the product",
        "provenance": {"derived": {"from": [HEAD], "reasoning": "The page is about it."}}}});
    let v = call("stage", json!({"edits": [link]}));
    let rejected = v["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 1, "{v}");
    assert_eq!(rejected[0]["error"]["rule"], "unknown-id", "{v}");
    let why = rejected[0]["error"]["message"].as_str().unwrap();
    assert!(why.contains("from names graph nodes"), "{why}");
    assert_eq!(v["waiting"], json!({"Link": 2, "Table": 1}), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// An agent that lost the reply of its batch reads it again, and goes on with that batch.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn an_open_batch_gives_its_opening_again() {
    let (dir, _, server) = served("opened-again", &[("docs/links.md", LINKS)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let first = call("begin_goals", json!({}));
    let mut edits = links_edits();
    edits[0] = noted("Link", "A Link opens a page.");
    edits.as_array_mut().unwrap().truncate(1);
    call("stage", json!({"edits": edits}));
    let again = call("begin_goals", json!({"batch": first["batch"]}));
    assert_eq!(again["instructions"], first["instructions"], "{again}");
    let note = again["note"].as_str().unwrap();
    assert!(note.contains("with 1 staged write"), "{note}");
    // The longer form names the tools and the project too.
    let long = call(
        "begin_goals",
        json!({"batch": first["batch"], "full": true}),
    );
    assert!(first.get("writeTools").is_none() && long["writeTools"].is_array());
    let text = long["instructions"].as_str().unwrap();
    assert!(
        text.contains("## Project") && text.contains(SHEET),
        "{text}"
    );
    assert_eq!(long["note"], again["note"]);
    let v = call("stage", json!({"edits": [links_edits()[1].clone()]}));
    assert_eq!(v["waiting"], Value::Null, "{v}");
    let known = v["results"][0]["requirements"].as_array().unwrap();
    assert_eq!(known.len(), 1, "the Link of the first call is there: {v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The repair of a refused part carries the claim, and waits beside the parts of the first
// call, which claimed nothing. Mirrors docs/compiler/tools.md#an-entry-for-a-section.
#[test]
fn a_section_that_waits_from_two_calls_is_claimed_once() {
    let (dir, _, server) = served("two-calls", &[("docs/links.md", LINKS)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    let mut edits = links_edits();
    let mut repair = edits[1].clone();
    edits[1]["requirements"][1]["quote"] = json!("The sheet holds no Table.");
    let v = call("stage", json!({"edits": edits}));
    assert_eq!(v["rejected"][2]["at"], "requirements[1]", "{v}");
    assert_eq!(v["waiting"], json!({"Link": 2}), "{v}");

    repair["requirements"].as_array_mut().unwrap().remove(0);
    repair["requirements"][0]["entities"] = json!(["Link"]);
    let v = call("stage", json!({"edits": [repair]}));
    assert_eq!(v["waiting"], json!({"Link": 3}), "{v}");
    let v = call(
        "stage",
        json!({"edits": [noted("Link", "A Link opens a page.")]}),
    );
    let of_sheet = |r: &&Value| r["section"] == SHEET;
    let sheets: Vec<&Value> = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(of_sheet)
        .collect();
    assert_eq!(sheets.len(), 1, "{v}");
    assert_eq!(sheets[0]["requirements"].as_array().unwrap().len(), 2);
    assert!(sheets[0]["goal"].is_string(), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// `done` commits nothing past a write that waits, unless it is told to leave it out.
// Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn a_write_that_waits_is_left_out_only_when_the_agent_says_so() {
    let (dir, project, server) = served("left-out", &[("docs/links.md", LINKS)], &TALK);
    let opened = super::graph_edits::call(&server, "begin_goals", json!({}));
    let goals = claims(&opened["goals"], "What the section states is recorded.");
    let mut edits = links_edits();
    edits
        .as_array_mut()
        .unwrap()
        .push(noted("Link", "A Link opens a page."));
    let finish = |more: Value| {
        let mut v = json!({"summary": "read both", "goals": goals});
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    // The entity came later in the same call, so only the other one is missing.
    let v = super::follow_ups::refused(&server, "done", finish(json!({"edits": edits})));
    assert_eq!(v["error"]["rule"], "edits-refused", "{v}");
    assert_eq!(v["staged"]["waiting"], json!({"Table": 1}), "{v}");
    let v = super::follow_ups::refused(&server, "done", finish(json!({})));
    assert_eq!(v["error"]["rule"], "edits-waiting", "{v}");
    let why = v["error"]["message"].as_str().unwrap();
    assert!(
        why.contains("Table (1)") && why.contains("leaveOut"),
        "{why}"
    );
    assert!(v["staged"].get("note").is_none(), "{v}");
    let v = super::graph_edits::call(&server, "done", finish(json!({"leaveOut": true})));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["leftOut"], json!({"Table": 1}), "{v}");
    assert!(v["staged"].get("waiting").is_none(), "{v}");
    let graph = Store::load(&project.out).graph;
    let mut stated: Vec<&str> = graph
        .requirements
        .values()
        .map(|r| r.statement.as_str())
        .collect();
    stated.sort();
    assert_eq!(
        stated,
        ["A Link opens a page.", "The sheet shows the Link."]
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

// An alias is a name too, and the entity can come by a call of its own. A write that then
// fails for a reason of its own is told by its statement, and waits no longer.
// Mirrors docs/compiler/tools.md#compilation-tools.
#[test]
fn a_waiting_write_goes_in_with_an_alias_or_comes_back_by_its_statement() {
    let (dir, project, server) = served("waiting-alias", &[("docs/links.md", LINKS)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let opened = call("begin_goals", json!({}));
    let mut edits = links_edits();
    edits[1]["requirements"][0]["edges"] = json!([{"a": "Link", "b": "Link"}]);
    call("stage", json!({"edits": edits}));
    call(
        "upsert_entity",
        json!({"name": "Web link", "aliases": ["Link"],
        "mention": {"section": HEAD, "quote": "A Link opens a page."}}),
    );
    let goals = claims(&opened["goals"], "What the section states is recorded.");
    let done = json!({"summary": "read both", "goals": goals});
    let v = super::follow_ups::refused(&server, "done", done.clone());
    assert_eq!(v["error"]["rule"], "edits-refused", "{v}");
    let rejected = v["staged"]["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 1, "{v}");
    assert_eq!(rejected[0]["error"]["rule"], "bad-edge", "{v}");
    assert_eq!(rejected[0]["statement"], "The sheet shows the Link.", "{v}");
    assert_eq!(
        (&rejected[0]["waited"], &rejected[0]["section"]),
        (&json!(true), &json!(SHEET))
    );
    assert!(
        rejected[0].get("edit").is_none() && rejected[0].get("at").is_none(),
        "{v}"
    );
    assert_eq!(v["staged"]["waiting"], json!({"Table": 1}), "{v}");

    let mut done = done;
    done["edits"] = json!([noted("Table", "A Table lists every Link.")]);
    let v = call("done", done);
    assert_eq!(v["committed"], true, "{v}");
    let graph = Store::load(&project.out).graph;
    assert_eq!(graph.requirements.len(), 2, "{v}");
    let opens = graph
        .requirements
        .values()
        .find(|r| r.statement == "A Link opens a page.");
    assert_eq!(opens.unwrap().entities, ["ent:web-link"]);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The document of the tests below, with one sentence or with two.
pub(super) const HOLDS: &str = "A Cart holds items.";
const EMPTIED: &str = "An abandoned Cart is emptied after a day.";
const SHOP: &str = "docs/shop.md#/shop";

fn write_shop(dir: &std::path::Path, sentences: &[&str]) {
    let text = format!("# Shop\n\n{}\n", sentences.join(" "));
    crate::vfs::write(dir.join("docs/shop.md"), text).unwrap();
}

// What a batch sends for one sentence of the section.
fn states(sentence: &str) -> Value {
    json!({"summary": "read it", "edits": [
        {"section": SHOP, "coverage": "covered", "justification": "The sentence is recorded.",
         "entities": [{"name": "Cart", "quote": HOLDS}],
         "requirements": [{"statement": sentence, "quote": sentence, "entities": ["Cart"]}]}
    ]})
}

// A sentence written while its section is open in a batch is the next change. The batch
// commits what it read, and its section opens again for the new sentence alone.
// Mirrors docs/compiler/graph.md#a-document-that-changes-while-a-batch-is-open.
#[test]
fn a_batch_commits_what_it_read() {
    let first = format!("# Shop\n\n{HOLDS}\n");
    let (dir, project, server) = served("newer-text", &[("docs/shop.md", &first)], &TALK);
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "manual".into();
    control.save(&out);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("release_work", json!({"stage": "compile"}));
    call("begin_goals", json!({}));
    write_shop(&dir, &[HOLDS, EMPTIED]);

    // The batch keeps its text, so a quote of the new sentence does not stand in it.
    let v = super::follow_ups::refused(&server, "done", states(EMPTIED));
    let why = v["staged"]["changedSince"].as_str().unwrap();
    assert!(
        why.starts_with("docs/shop.md changed after this batch opened"),
        "{why}"
    );
    let single =
        json!({"statement": EMPTIED, "section": SHOP, "quote": EMPTIED, "entities": ["Cart"]});
    let v = super::follow_ups::refused(&server, "upsert_requirement", single);
    assert_eq!(v["error"]["rule"], "quote-not-found", "{v}");
    assert_eq!(v["changedSince"], why, "{v}");

    let v = call("done", states(HOLDS));
    assert_eq!(v["committed"], true, "{v}");
    let newer = v["changedSince"].as_str().unwrap();
    assert!(newer.starts_with(SHOP), "{newer}");
    // The release covers the text it was given for, and the sentence came after it.
    let next = v["next"].as_str().unwrap();
    assert!(next.contains("1 other changed section(s)"), "{next}");
    // The mark stands for what the batch saw.
    let store = Store::load(&out);
    let read = &store.docs["docs/shop.md"];
    assert!(!read.sections["/shop"].raw.contains(EMPTIED), "{v}");
    assert_eq!(read.coverage["/shop"].state, "covered");

    let opened = call("begin_goals", json!({}));
    let asked = opened["instructions"].as_str().unwrap();
    let new = asked
        .lines()
        .find(|line| line.starts_with("- New:"))
        .unwrap();
    assert!(new.contains(EMPTIED) && !new.contains(HOLDS), "{asked}");
    let packed = "An order packs its Cart.";
    write_shop(&dir, &[HOLDS, EMPTIED, packed]);
    // Asking for the text on disk goes beside an open batch.
    let v = call("release_work", json!({"stage": "compile"}));
    assert_eq!(v["released"], "compile", "{v}");
    let v = super::follow_ups::refused(&server, "release_work", json!({"stage": "generate"}));
    let why = v["error"]["message"].as_str().unwrap();
    assert!(why.contains(opened["batch"].as_str().unwrap()), "{why}");
    let v = call("done", states(EMPTIED));
    assert!(v["changedSince"].is_string(), "{v}");
    assert_eq!(v["next"]["goals"][0]["target"], SHOP, "{v}");
    call("begin_goals", json!({}));
    let v = call("done", states(packed));
    assert!(v.get("changedSince").is_none(), "{v}");
    assert_eq!(v["verdict"], "converged", "{v}");
    assert_eq!(Store::load(&out).graph.requirements.len(), 3);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Another writer can take the newer text into the store first. The facts of the batch land,
// one whose sentence changed is stale, and the text that nobody read gets no mark.
// Mirrors docs/compiler/graph.md#a-document-that-changes-while-a-batch-is-open.
#[test]
fn a_mark_never_covers_text_that_nobody_read() {
    let first = format!("# Shop\n\n{HOLDS}\n");
    let (dir, project, server) = served("newer-store", &[("docs/shop.md", &first)], &TALK);
    let out = project.out.clone();
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    write_shop(&dir, &["A Cart holds goods.", EMPTIED]);
    Store::load(&out).sync_docs(&crate::reconcile::parse_all(&project).0);
    let v = call("done", states(HOLDS));
    assert_eq!(v["committed"], true, "{v}");
    assert!(v["changedSince"].as_str().unwrap().starts_with(SHOP));
    let store = Store::load(&out);
    assert_eq!(store.graph.requirements.len(), 1);
    let read = &store.docs["docs/shop.md"];
    assert!(read.sections["/shop"].raw.contains(EMPTIED), "{v}");
    assert!(!read.coverage.contains_key("/shop"), "{v}");
    let board = crate::board::Board::compute(&project, &out);
    let goal = board.goal(&format!("g:reconcile-section:{SHOP}")).unwrap();
    let stale = goal.change["staleAnchors"].to_string();
    let recorded = store.graph.requirements.keys().next().unwrap();
    assert!(stale.contains(recorded.as_str()), "{}", goal.change);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A fact that no document states waits for a person, and the reply of its commit says so.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_commit_says_that_its_derived_facts_wait_for_a_person() {
    let text = "# Shop\n\nA Cart holds items.\n";
    let (dir, _, server) = served("derived-wait", &[("docs/shop.md", text)], &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    call("begin_goals", json!({}));
    let holds = "A Cart holds items.";
    let derived = json!({"derived": {"from": ["ent:cart"], "reasoning": "somebody fills it"}});
    let v = call(
        "done",
        json!({"summary": "read it", "edits": [
            {"section": "docs/shop.md#/shop", "coverage": "covered", "justification": "It is recorded.",
             "entities": [{"name": "Cart", "quote": holds}],
             "requirements": [{"statement": holds, "quote": holds, "entities": ["Cart"]}]},
            {"tool": "upsert_requirement", "arguments": {
                "statement": "A person fills the Cart.", "entities": ["ent:cart"],
                "provenance": derived}}
        ]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let note = v["ratificationNote"].as_str().unwrap();
    assert!(
        note.starts_with("1 derived fact(s) of this commit"),
        "{note}"
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

// One edit in two documents opens as one batch, and one `done` commits it. A quote can come
// from both, and from no other document. Goals that the call names stay apart from the others.
// Mirrors docs/frontends/mcp.md#one-batch-for-an-edit.
#[test]
fn an_edit_of_two_documents_is_one_batch() {
    let docs = [
        ("docs/shop.md", "# Shop\n\nA Cart holds items.\n"),
        ("docs/page.md", "# Page\n\nThe Cart shows its items.\n"),
        ("docs/a.md", "# Plan\n\nThe Cart comes first.\n"),
    ];
    let (dir, project, server) = served("one-batch", &docs, &TALK);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let entry = |doc: &str, statement: &str| {
        json!({"section": doc, "coverage": "covered", "justification": "Its sentence is recorded.",
            "requirements": [{"statement": statement, "quote": statement,
                "entities": ["ent:cart"]}]})
    };
    // Somebody read the plan before, and nobody the other two.
    let (shop, page) = ("docs/shop.md#/shop", "docs/page.md#/page");
    let plan = "docs/a.md#/plan";
    call(
        "upsert_entity",
        json!({"name": "Cart",
        "mention": {"section": shop, "quote": "A Cart holds items."}}),
    );
    let goal = |section: &str| format!("g:reconcile-section:{section}");
    let v = call("begin_goals", json!({"goals": [goal(plan)]}));
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    call(
        "done",
        json!({"summary": "read the plan",
        "edits": [entry(plan, "The Cart comes first.")]}),
    );

    // A worker's list has one batch per document. Its id opens that document alone.
    let modes = vec!["compile".to_string()];
    let worker = McpServer::new(project.clone(), project.out.clone(), modes, true);
    let apart = super::graph_edits::call(&worker, "goals", json!({}));
    let apart = apart["batches"].as_array().unwrap();
    assert_eq!(apart.len(), 2, "{apart:?}");
    let v = call("begin_goals", json!({"batch": apart[1]["id"]}));
    assert_eq!(v["batch"], apart[1]["id"], "{v}");
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    call("abandon_goals", json!({"reason": "test"}));

    let board = call("goals", json!({}));
    let opened = call("begin_goals", json!({}));
    assert_eq!(board["batches"].as_array().unwrap().len(), 1, "{board}");
    assert_eq!(board["batches"][0]["id"], opened["batch"], "{board}");
    let of = |v: &Value| -> Vec<String> {
        let goals = v["goals"].as_array().unwrap().iter();
        goals
            .map(|g| g["id"].as_str().unwrap().to_string())
            .collect()
    };
    let mut both = of(&opened);
    both.sort();
    assert_eq!(both, [goal(page), goal(shop)], "{opened}");
    let foreign = json!({"edits": [{"tool": "upsert_requirement", "arguments": {
        "section": plan, "quote": "The Cart comes first.", "entities": ["ent:cart"],
        "statement": "The Cart is the first thing to build."}}]});
    let v = call("stage", foreign);
    let error = &v["rejected"][0]["error"];
    assert_eq!(error["rule"], "wrong-document", "{v}");
    let why = error["message"].as_str().unwrap();
    assert!(
        why.contains("docs/page.md") && why.contains("docs/shop.md"),
        "{why}"
    );
    let v = call(
        "done",
        json!({"summary": "read both", "edits": [
        entry(shop, "A Cart holds items."), entry(page, "The Cart shows its items.")]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["resolved"].as_array().unwrap().len(), 2, "{v}");
    let saved = Store::load(&project.out);
    assert_eq!(saved.graph.requirements.len(), 3);
    assert!(saved.docs.values().all(|doc| doc.coverage.len() == 1));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Sentences that an edit put in two places at once are placed in one batch too, whatever
// documents they came from. Mirrors docs/frontends/mcp.md#one-batch-for-an-edit.
#[test]
fn the_placements_of_an_edit_are_one_batch() {
    use crate::model::{AnchorCandidate, AnchorProposal, DocAlignment};
    let (cart, page) = ("A cart is small.", "A page is small.");
    let twice = |title: &str, text: &str| format!("# {title}\n\n{text}\n\n## More\n\n{text}\n");
    let (a, b) = (twice("A", cart), twice("B", page));
    let docs = [("docs/a.md", a.as_str()), ("docs/b.md", b.as_str())];
    let (dir, workspace, mut store) = anchor_opening_fixture("shared-placement", &docs);
    for (doc, root, anchor, quote) in [
        ("docs/a.md", "/a", "req:a", cart),
        ("docs/b.md", "/b", "req:b", page),
    ] {
        let place = |section: &str| AnchorCandidate {
            section: format!("{doc}#{root}{section}"),
            similarity: 1.0,
            quote_locates: true,
            nearest: None,
            excerpt: quote.into(),
        };
        let placement = AnchorProposal {
            anchor: anchor.into(),
            from: format!("{doc}#{root}/gone"),
            quote: quote.into(),
            excerpt: quote.into(),
            candidates: vec![place(""), place("/more")],
        };
        holds(&mut store, &placement);
        store.status.alignment.push(DocAlignment {
            doc: doc.into(),
            changes: Vec::new(),
            proposals: vec![placement],
        });
        crate::board::tests::record(
            &mut store,
            7,
            crate::store::CHANGE_ALIGNMENT_PENDING,
            doc,
            "alignment",
            json!({"proposals": 1}),
        );
    }
    store.save_for_test();
    let project = workspace.resolve(Some("ds_main")).unwrap();
    let opened = |modes: &[&str]| {
        let server = McpServer::new(
            project.clone(),
            project.out.clone(),
            modes.iter().map(|mode| mode.to_string()).collect(),
            true,
        );
        let v = super::graph_edits::call(&server, "begin_goals", json!({}));
        (v["goals"].as_array().unwrap().len(), server)
    };
    let (goals, worker) = opened(&["compile"]);
    assert_eq!(goals, 1);
    super::graph_edits::call(&worker, "abandon_goals", json!({"reason": "test"}));
    let (goals, server) = opened(&TALK);
    assert_eq!(goals, 2);
    let place = |anchor: &str, section: &str| {
        json!({"tool": "place_anchor",
        "arguments": {"anchor": anchor, "section": section, "reevaluate": false}})
    };
    let v = super::graph_edits::call(
        &server,
        "done",
        json!({"summary": "placed both",
        "edits": [place("req:a", "docs/a.md#/a/more"), place("req:b", "docs/b.md#/b")],
        "goals": [
            {"goal": "g:place-anchors:docs/a.md", "justification": "It says more there."},
            {"goal": "g:place-anchors:docs/b.md", "justification": "It stands first there."},
        ]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let saved = Store::load(&project.out);
    assert!(saved.status.alignment.is_empty());
    let at = |id: &str| saved.graph.requirements[id].sources[0].section.clone();
    assert_eq!((at("req:a"), at("req:b")), ("/a/more".into(), "/b".into()));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// report_spend is served with every toolset, the read-only graph serving included,
// and outside an open batch it is refused toward `jazyk spend`.
// Mirrors docs/compiler/tools.md#spend-tool.
#[test]
fn report_spend_is_served_everywhere_and_refused_outside_a_batch() {
    let dir = bare_dir("spend-tool");
    let project = crate::project::Project::load(&dir);
    let out = project.out.clone();
    let graph = McpServer::new(
        crate::project::Project::load(&dir),
        out.clone(),
        vec!["graph".into()],
        false,
    );
    assert!(tool_names(&graph).iter().any(|n| n == "report_spend"));
    let r = graph
        .handle(
            "tools/call",
            &json!({"name": "report_spend", "arguments": {"tokens": 500}}),
        )
        .unwrap();
    assert_eq!(r["isError"], true);
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("no-open-batch") && text.contains("jazyk spend"),
        "{}",
        text
    );
    let compile = McpServer::new(project, out, vec!["compile".into()], false);
    assert!(tool_names(&compile).iter().any(|n| n == "report_spend"));
    let r = compile
        .handle(
            "tools/call",
            &json!({"name": "report_spend", "arguments": {"tokens": 500}}),
        )
        .unwrap();
    assert_eq!(r["isError"], true);
    assert!(r["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("no-open-batch"));
    crate::vfs::remove_dir_all(&dir).ok();
}
#[test]
fn stop_fence_discards_implicit_finish_and_rejects_late_done() {
    let dir = bare_dir("stop-fence");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let fence = out.join("cancel-test");
    let server = McpServer::with_bridge(
        project,
        out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags {
            ephemeral: true,
            cancel_file: Some(fence.clone()),
            ..Default::default()
        },
    );
    let call = |name: &str, arguments: Value| {
        let v = server
            .handle("tools/call", &json!({"name":name, "arguments":arguments}))
            .unwrap();
        assert_ne!(v["isError"], true, "{v}");
        serde_json::from_str::<Value>(v["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    call("begin_goals", json!({}));
    call(
        "set_coverage",
        json!({"section":"docs/a.md#/a", "state":"non-normative", "note":"Navigation."}),
    );
    let generation = crate::store::read_generation(&out);
    assert!(!server
        .open
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .session
        .staged
        .is_empty());
    crate::vfs::write(&fence, "stopped").unwrap();
    assert!(server
        .handle("tools/call", &json!({"name":"done", "arguments":{}}))
        .is_err());
    server.finish();
    assert!(server.open.lock().unwrap().is_none());
    assert_eq!(
        crate::store::read_generation(&out),
        generation,
        "EOF committed cancelled work"
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A serving with no open batch builds a session per call, but the repeated-call
// guard and the feedback cap carry across its calls.
// Mirrors docs/compiler/sessions.md#repeated-calls and docs/compiler/tools.md#feedback-tool.
#[test]
fn per_call_sessions_keep_the_guard_and_the_feedback_cap() {
    let dir = bare_dir("call-memory");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nThe tool sorts lines.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let (parsed, _) = crate::reconcile::parse_all(&project);
    let mut store = Store::load(&project.out);
    store.sync_docs(&parsed);
    store.save_for_test();
    let serving = McpServer::new(
        project.clone(),
        project.out.clone(),
        vec!["graph".into()],
        false,
    );
    let call = |name: &str, args: Value| {
        serving
            .handle("tools/call", &json!({"name":name,"arguments":args}))
            .unwrap()
    };
    let first = call("search", json!({"query":"sorts"}));
    assert_ne!(first["isError"], true, "{first}");
    call("search", json!({"query":"sorts"}));
    let third = call("search", json!({"query":"sorts"}));
    assert_eq!(third["isError"], true, "{third}");
    assert!(
        third["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("repeated-call"),
        "{third}"
    );
    for n in 0..7 {
        call(
            "report_feedback",
            json!({"kind":"other","message":format!("note {n}")}),
        );
    }
    let log = crate::vfs::read_to_string(crate::feedback::path(&project.out)).unwrap_or_default();
    assert_eq!(log.lines().count(), crate::tools::FEEDBACK_LIMIT, "{log}");
    crate::vfs::remove_dir_all(dir).ok();
}

// Nothing claims work: two servings open the same batch, both finish, the first
// commit wins and the second gets a commit conflict with the batch still open on the
// current generation. Mirrors docs/compiler/graph.md#commit-conflicts.
#[test]
fn two_servings_overlap_warn_and_both_commit_with_recorded_overwrite() {
    let dir = bare_dir("race-same");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let make = || {
        McpServer::with_bridge(
            project.clone(),
            out.clone(),
            vec!["compile".into()],
            true,
            BridgeFlags {
                ephemeral: true,
                ..Default::default()
            },
        )
    };
    let text = |result: Value| {
        serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let call = |server: &McpServer, name: &str, arguments: Value| {
        text(
            server
                .handle("tools/call", &json!({"name":name,"arguments":arguments}))
                .unwrap(),
        )
    };
    let (one, two) = (make(), make());
    let a = call(&one, "begin_goals", json!({}));
    let b = call(&two, "begin_goals", json!({}));
    assert!(a["error"].is_null() && b["error"].is_null(), "{a} {b}");
    // The same goals under two batch ids: a batch id skips the ids already open.
    assert_eq!(a["goals"], b["goals"], "both opened the same work");
    // Both are visible as open, and neither refused the other.
    let goal = a["goals"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        crate::control::leases(&out)
            .iter()
            .filter(|l| l.goals.contains(&goal))
            .count(),
        2
    );
    let staged_one = call(
        &one,
        "set_coverage",
        json!({"section":"docs/a.md#/a","state":"non-normative","note":"First navigation review."}),
    );
    assert!(staged_one["error"].is_null(), "{staged_one}");
    let staged_two = call(
        &two,
        "set_coverage",
        json!({"section":"docs/a.md#/a","state":"non-normative","note":"Second navigation review."}),
    );
    assert_eq!(
        staged_two["warnings"].as_array().unwrap().len(),
        1,
        "{staged_two}"
    );
    assert!(staged_two["warnings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("commits first"));
    let read = call(&one, "graph_status", json!({}));
    assert_eq!(read["warnings"].as_array().unwrap().len(), 1, "{read}");
    assert!(read.get("conflictNotices").is_none(), "{read}");
    let finish = |server: &McpServer| {
        let goals = server.open.lock().unwrap().as_ref().unwrap().goals.clone();
        let claims = goals
            .iter()
            .map(|g| json!({"goal":g.id,"justification":"The section is a navigation index and is marked non-normative."}))
            .collect::<Vec<_>>();
        call(
            server,
            "done",
            json!({"summary":"Recorded coverage.","goals":claims}),
        )
    };
    let first = finish(&one);
    assert_eq!(first["committed"], true, "{first}");
    let noticed = call(&two, "graph_status", json!({}));
    let notices = noticed["conflictNotices"].as_array().unwrap();
    assert_eq!(notices.len(), 1, "{noticed}");
    assert_eq!(notices[0]["generation"], first["generation"]);
    assert_eq!(notices[0]["workId"], first["workId"]);
    assert_eq!(notices[0]["targets"], json!(["docs/a.md#/a"]));
    assert_eq!(notices[0]["overwrites"], json!([]));
    let second = finish(&two);
    assert_eq!(second["committed"], true, "{second}");
    assert!(
        !second["overwrites"].as_array().unwrap().is_empty(),
        "{second}"
    );
    assert_eq!(second["conflictNotices"], noticed["conflictNotices"]);
    let generation = second["generation"].as_u64().unwrap();
    let entry = crate::goals::read_journal_entry(
        &crate::layout::journal_file(&out, generation),
        generation,
    )
    .unwrap();
    assert!(!entry.overwrites.is_empty());
    assert!(entry
        .overwrites
        .iter()
        .any(|c| c["priorValue"] == "First navigation review."
            && c["value"] == "Second navigation review."));
    assert!(Store::load(&out)
        .graph
        .diagnostics
        .values()
        .any(|d| d.rule == "concurrent-overwrite" && d.severity == "info"));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Disjoint work rebases: a changeset staged before another commit landed commits on
// top of it, and its journal entry records `rebased_from`.
#[test]
fn a_disjoint_changeset_rebases_onto_a_later_commit() {
    let dir = bare_dir("race-disjoint");
    // Both documents are roots, so both reconcile at level 0 and their batches are
    // ready at once.
    crate::vfs::write(
        dir.join(".jazyk/jazyk.toml"),
        "version = 1\n\n[[sets]]\nid = \"ds_main\"\nname = \"Main\"\ndocs = [\"docs/**/*.md\"]\nroots = [\"docs/a.md\", \"docs/b.md\"]\nsource = []\n",
    )
    .unwrap();
    crate::vfs::write(
        dir.join("docs/a.md"),
        "# A\n\nNavigation index. See [C](c.md).\n",
    )
    .unwrap();
    crate::vfs::write(dir.join("docs/b.md"), "# B\n\nAnother index.\n").unwrap();
    crate::vfs::write(dir.join("docs/c.md"), "# C\n\nLinked details.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let make = || {
        McpServer::with_bridge(
            project.clone(),
            out.clone(),
            vec!["compile".into()],
            true,
            BridgeFlags {
                ephemeral: true,
                ..Default::default()
            },
        )
    };
    let call = |server: &McpServer, name: &str, arguments: Value| {
        let r = server
            .handle("tools/call", &json!({"name":name,"arguments":arguments}))
            .unwrap();
        serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let goals_for = |doc: &str| -> Vec<String> {
        crate::board::Board::compute(&project, &out)
            .open_goals()
            .iter()
            .filter(|g| g.target.starts_with(doc))
            .map(|g| g.id.clone())
            .collect()
    };
    let (one, two) = (make(), make());
    let a_goals = goals_for("docs/a.md");
    let b_goals = goals_for("docs/b.md");
    let c_goals = goals_for("docs/c.md");
    assert!(!c_goals.is_empty());
    // Whoever names a section waits for no level (docs/compiler/reconciler.md#link-levels).
    let board = crate::board::Board::compute(&project, &out);
    let waits = board.readiness[&c_goals[0]].reason().unwrap();
    assert!(waits.contains("level 0 documents"), "{waits}");
    let named = call(&one, "begin_goals", json!({"goals": c_goals}));
    assert_eq!(named["goals"][0]["id"], c_goals[0].as_str(), "{named}");
    let first = json!({"reason": "The others first."});
    call(&one, "abandon_goals", first.clone());
    // A serving of that goal alone opens it too, also by the name it has beside its set.
    let full_name = crate::webapi::sets::qualify(&c_goals[0], "ds_main");
    let bridge = BridgeFlags {
        ephemeral: true,
        only: Some(full_name.clone()),
        ..Default::default()
    };
    let modes = vec!["compile".into()];
    let alone = McpServer::with_bridge(project.clone(), out.clone(), modes, true, bridge);
    let named = call(&alone, "begin_goals", json!({"goals": [full_name]}));
    assert_eq!(named["goals"][0]["id"], c_goals[0].as_str(), "{named}");
    call(&alone, "abandon_goals", first);
    assert!(!a_goals.is_empty() && !b_goals.is_empty());
    let split = call(
        &one,
        "begin_goals",
        json!({"goals": [&a_goals[0], &b_goals[0]]}),
    );
    assert_eq!(split["error"]["rule"], "no-ready-batch");
    assert!(one.open.lock().unwrap().is_none());
    let a = call(&one, "begin_goals", json!({"goals": a_goals}));
    let b = call(&two, "begin_goals", json!({"goals": b_goals}));
    assert!(a["error"].is_null() && b["error"].is_null(), "{a} {b}");
    let finish = |server: &McpServer, doc: &str, section: &str| {
        call(
            server,
            "set_coverage",
            json!({"section":format!("{doc}#{section}"), "state":"non-normative", "note":"Navigation."}),
        );
        let goals = server.open.lock().unwrap().as_ref().unwrap().goals.clone();
        let claims = goals
            .iter()
            .map(|g| json!({"goal":g.id,"justification":"The section is a navigation index and is marked non-normative."}))
            .collect::<Vec<_>>();
        call(
            server,
            "done",
            json!({"summary":"Recorded coverage.","goals":claims}),
        )
    };
    let first = finish(&one, "docs/a.md", "/a");
    assert_eq!(first["committed"], true, "{first}");
    let second = finish(&two, "docs/b.md", "/b");
    assert_eq!(second["committed"], true, "{second}");
    let since = second["rebasedFrom"]
        .as_u64()
        .expect("the second commit rebased");
    let generation = second["generation"].as_u64().unwrap();
    let entry: crate::model::JournalEntry = serde_norway::from_str(
        &crate::vfs::read_to_string(crate::layout::journal_file(&out, generation)).unwrap(),
    )
    .unwrap();
    assert_eq!(entry.rebased_from, Some(since));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// One serving holds several open batches: a second begin opens another, a call that
// stages into a batch must name it once several are open, and naming it works on it.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn one_serving_holds_several_open_batches_and_calls_name_theirs() {
    let dir = bare_dir("several-open");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let server = McpServer::new(project, out.clone(), vec!["compile".into()], false);
    let call = |name: &str, arguments: Value| {
        let r = server
            .handle("tools/call", &json!({"name":name,"arguments":arguments}))
            .unwrap();
        serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let first = call("begin_goals", json!({}));
    // Nothing else is ready, so the default names the open batch and opens no copy of it.
    let again = call("begin_goals", json!({}));
    assert_eq!(again["error"]["rule"], "batch-open", "{again}");
    assert_eq!(again["error"]["open"], json!([first["batch"]]));
    assert!(call("goals", json!({}))["next"].is_null());
    let goal = first["goals"][0]["id"].clone();
    let second = call("begin_goals", json!({"goals": [goal]}));
    assert!(
        first["error"].is_null() && second["error"].is_null(),
        "{first} {second}"
    );
    let (one, two) = (first["batch"].clone(), second["batch"].clone());
    assert_ne!(one, two);
    let refused = call("abandon_goals", json!({"reason":"which one?"}));
    assert_eq!(refused["error"]["rule"], "batch-required", "{refused}");
    assert_eq!(refused["error"]["open"].as_array().unwrap().len(), 2);
    let a = call("abandon_goals", json!({"reason":"first","batch":one}));
    assert_eq!(a["abandoned"], one, "{a}");
    // With one left, calls act on it without naming it.
    let b = call("abandon_goals", json!({"reason":"second"}));
    assert_eq!(b["abandoned"], two, "{b}");
    // The tool list offers `batch` on the calls that act on a batch.
    let list = server.handle("tools/list", &json!({})).unwrap();
    let done = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "done")
        .unwrap();
    assert!(done["inputSchema"]["properties"]["batch"].is_object());
    crate::vfs::remove_dir_all(&dir).ok();
}

// A serving of the whole project, the one a coding agent gets, reaches each set's own
// serving: the batches, and what was delivered with them, are kept there.
// Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
#[test]
fn a_project_serving_holds_several_batches_and_sends_a_loaded_skill_once() {
    let dir = bare_dir("several-open-project");
    let long = "Navigation index. ".repeat(3000);
    crate::vfs::write(dir.join("docs/a.md"), format!("# A\n\n{long}\n")).unwrap();
    crate::vfs::write(dir.join("docs/b.md"), "# B\n\nNavigation index.\n").unwrap();
    // Two roots: neither waits for the other.
    let config = dir.join(".jazyk/jazyk.toml");
    let text = crate::vfs::read_to_string(&config).unwrap();
    let text = text.replace("roots = []", "roots = [\"docs/a.md\", \"docs/b.md\"]");
    crate::vfs::write(&config, text).unwrap();
    let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
    let set = workspace.resolve(Some("ds_main")).unwrap();
    let mut control = crate::control::Control::load(&set, &set.out);
    control.compile = "auto".into();
    control.save(&set.out);
    let project = workspace.files_project();
    let server = McpServer::new(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        false,
    );
    let call = |name: &str, arguments: Value| {
        let r = server
            .handle("tools/call", &json!({"name":name,"arguments":arguments}))
            .unwrap();
        serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let text = |v: &Value| v["instructions"].as_str().unwrap_or_default().to_owned();
    let batch_of = |doc: &str| {
        let board = call("goals", json!({}));
        let batches = board["batches"].as_array().unwrap();
        let batch = batches.iter().find(|b| b.to_string().contains(doc));
        batch.unwrap_or_else(|| panic!("{board}"))["id"].clone()
    };
    let first = call("begin_goals", json!({"batch": batch_of("docs/a.md")}));
    assert!(text(&first).contains("Skills not inlined"), "{first}");
    let skill = call("load_skill", json!({"name": "extraction"}));
    let payload = skill["payload"].as_str().unwrap();
    let second = call("begin_goals", json!({"batch": batch_of("docs/b.md")}));
    assert!(second["error"].is_null(), "{second}");
    assert!(text(&second).contains("extraction (active; delivered earlier)"));
    assert!(!text(&second).contains(payload.lines().last().unwrap()));
    let open = call("goals", json!({}))["openBatch"].clone();
    for batch in [&first["batch"], &second["batch"]] {
        assert!(
            open.as_str().unwrap().contains(batch.as_str().unwrap()),
            "{open}"
        );
    }

    let refused = call("done", json!({"summary": "Which one?"}));
    assert_eq!(refused["error"]["rule"], "batch-required", "{refused}");
    let open = refused["error"]["open"].as_array().unwrap();
    assert!(open.contains(&first["batch"]) && open.contains(&second["batch"]));
    let a = call(
        "abandon_goals",
        json!({"reason": "by batch", "batch": first["batch"]}),
    );
    assert_eq!(a["abandoned"], first["batch"], "{a}");
    let b = call(
        "abandon_goals",
        json!({"reason": "by work", "workId": second["workId"]}),
    );
    assert_eq!(b["abandoned"], second["batch"], "{b}");
    crate::vfs::remove_dir_all(&dir).ok();
}

// A changeset with a payload of its own, for the file layer alone.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn raw_work(
    dir: &std::path::Path,
    owner: &str,
    payload: Value,
) -> crate::open_work::Record {
    let new = crate::open_work::New {
        owner,
        identity: json!({}),
        batch: String::new(),
        generation: 0,
        payload,
    };
    crate::open_work::create(dir, new, None::<&Value>, &Default::default()).unwrap()
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_work_events_read_latest_and_recover_a_partial_tail() {
    use crate::open_work as work;
    use std::io::Write;

    let dir = bare_dir("native-work-event-tail");
    let lock = work::Lock::acquire(&dir).unwrap();
    let mut record = raw_work(&dir, "owner", json!({"body": "x".repeat(24576)}));
    let events = dir
        .join("local/open")
        .join(&record.receipt.id)
        .join("events.jsonl");
    // A full event supersedes history. The native reader only decodes that event.
    let mut complete = b"unreadable prior history\n".to_vec();
    complete.extend(std::fs::read(&events).unwrap());
    std::fs::write(&events, &complete).unwrap();
    let append = |bytes: &[u8]| {
        std::fs::OpenOptions::new()
            .append(true)
            .open(&events)
            .unwrap()
            .write_all(bytes)
            .unwrap();
    };
    append(&vec![0xff; 24577]);
    let recovered = work::read(&dir, &record.receipt.id).unwrap();
    assert_eq!(recovered.sequence, 0);
    assert_eq!(recovered.payload, record.payload);
    assert!(work::save(&dir, &mut record, Some(8)).is_err());
    assert!(std::fs::read(&events).unwrap().ends_with(&[0xff]));
    record.receipt.epoch += 1;
    work::save(&dir, &mut record, Some(0)).unwrap();
    let repaired = std::fs::read(&events).unwrap();
    assert!(repaired.starts_with(&complete));
    assert_eq!(repaired.iter().filter(|byte| **byte == b'\n').count(), 3);
    assert!(!repaired.contains(&0xff));
    let latest = work::read(&dir, &record.receipt.id).unwrap();
    assert_eq!(latest.sequence, 1);
    assert_eq!(latest.receipt.epoch, record.receipt.epoch);

    record.state = "committed".into();
    record.result = json!({"committed": true});
    record.payload = Value::Null;
    work::save(&dir, &mut record, Some(1)).unwrap();
    let closed = work::read(&dir, &record.receipt.id).unwrap();
    assert_eq!(closed.sequence, 2);
    assert_eq!(closed.result, record.result);
    assert!(closed.payload.is_null());
    assert_eq!(
        std::fs::read(&events)
            .unwrap()
            .iter()
            .filter(|byte| **byte == b'\n')
            .count(),
        1
    );

    append(b"bad record\n");
    assert!(work::read(&dir, &record.receipt.id)
        .unwrap_err()
        .starts_with("open-work-corrupt:"));
    std::fs::write(&events, b"unterminated").unwrap();
    assert!(work::read(&dir, &record.receipt.id)
        .unwrap_err()
        .contains("no complete event"));
    drop(lock);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_heartbeat_renews_only_the_lease() {
    use crate::open_work as work;

    let dir = bare_dir("native-compact-heartbeat");
    let lock = work::Lock::acquire(&dir).unwrap();
    let mutation = json!({"op": "update_entity", "id": "ent:example"});
    let mut record = raw_work(
        &dir,
        "owner",
        json!({"session": {"staged": [mutation]}, "body": "x".repeat(16384)}),
    );
    record.expires_at = crate::sys::now_unix() + crate::limits::OPEN_WORK_TTL_SECS / 2;
    work::save(&dir, &mut record, Some(0)).unwrap();
    let work_dir = dir.join("local/open").join(&record.receipt.id);
    let files = [
        work_dir.join("events.jsonl"),
        work_dir.join("manifest.yaml"),
        dir.join("local/journal/open-work.jsonl"),
    ]
    .map(|path| {
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    });

    assert!(work::renew_native_lease(&dir, &record.receipt, || true).is_err());
    let lease = work_dir.join("lease.json");
    assert!(!lease.exists());
    for _ in 0..3 {
        work::renew_native_lease(&dir, &record.receipt, || false).unwrap();
    }
    let lease_bytes = std::fs::read(&lease).unwrap();
    assert!(lease_bytes.len() < 256);
    let renewed = work::list(&dir).unwrap().pop().unwrap();
    assert!(renewed.active());
    assert!(renewed.heartbeat_at > record.heartbeat_at);
    assert!(renewed.expires_at > record.expires_at);
    let mut expected = record.clone();
    expected.heartbeat_at = renewed.heartbeat_at;
    expected.expires_at = renewed.expires_at;
    assert_eq!(json!(renewed), json!(expected));
    for (path, bytes) in files {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    // An interrupted replacement leaves the published lease readable.
    let temp = work_dir.join(format!(".lease.json.{}.tmp", crate::sys::process_id()));
    std::fs::write(&temp, b"{").unwrap();
    assert_eq!(
        work::read(&dir, &record.receipt.id).unwrap().expires_at,
        renewed.expires_at
    );
    // An unpublished lease has no effect, even if its bytes form a complete record.
    std::fs::write(temp, lease_bytes).unwrap();
    std::fs::write(lease, b"{").unwrap();
    assert_eq!(
        work::read(&dir, &record.receipt.id).unwrap().expires_at,
        record.expires_at
    );
    drop(lock);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_heartbeat_lease_is_fenced_by_full_events_and_owner_epoch() {
    use crate::open_work as work;

    let dir = bare_dir("native-compact-heartbeat-fence");
    let lock = work::Lock::acquire(&dir).unwrap();
    let mut record = raw_work(&dir, "old-owner", json!({}));
    record.expires_at = crate::sys::now_unix() + crate::limits::OPEN_WORK_TTL_SECS / 2;
    work::save(&dir, &mut record, Some(0)).unwrap();
    let old_receipt = record.receipt.clone();
    work::renew_native_lease(&dir, &old_receipt, || false).unwrap();
    let lease = dir
        .join("local/open")
        .join(&old_receipt.id)
        .join("lease.json");
    let old_lease = std::fs::read(&lease).unwrap();

    let sequence = record.sequence;
    record.expires_at = 0;
    work::save(&dir, &mut record, Some(sequence)).unwrap();
    let expired = work::read(&dir, &old_receipt.id).unwrap();
    assert_eq!(expired.expires_at, 0);
    assert!(!expired.active());
    assert!(work::renew_native_lease(&dir, &old_receipt, || false).is_err());
    assert_eq!(std::fs::read(&lease).unwrap(), old_lease);

    let sequence = record.sequence;
    record.receipt.epoch += 1;
    record.receipt.owner = "new-owner".into();
    record.expires_at = crate::sys::now_unix() + crate::limits::OPEN_WORK_TTL_SECS / 2;
    work::save(&dir, &mut record, Some(sequence)).unwrap();
    // Match the sequence and keep the old epoch to exercise the epoch fence alone.
    let mut stale: Value = serde_json::from_slice(&old_lease).unwrap();
    stale["sequence"] = json!(record.sequence);
    std::fs::write(&lease, stale.to_string()).unwrap();
    assert_eq!(
        work::read(&dir, &record.receipt.id).unwrap().expires_at,
        record.expires_at
    );
    assert!(work::renew_native_lease(&dir, &old_receipt, || false).is_err());
    let mut wrong_owner = record.receipt.clone();
    wrong_owner.owner = old_receipt.owner;
    assert!(work::renew_native_lease(&dir, &wrong_owner, || false).is_err());
    work::renew_native_lease(&dir, &record.receipt, || false).unwrap();
    let renewed = work::read(&dir, &record.receipt.id).unwrap();
    assert!(renewed.expires_at > record.expires_at);

    let sequence = record.sequence;
    record.state = "discarded".into();
    record.payload = Value::Null;
    work::save(&dir, &mut record, Some(sequence)).unwrap();
    stale["sequence"] = json!(record.sequence);
    stale["epoch"] = json!(record.receipt.epoch);
    stale["heartbeatAt"] = json!(renewed.heartbeat_at);
    stale["expiresAt"] = json!(renewed.expires_at);
    std::fs::write(&lease, stale.to_string()).unwrap();
    let closed = work::read(&dir, &record.receipt.id).unwrap();
    assert_eq!(closed.state, "discarded");
    assert_eq!(closed.expires_at, record.expires_at);
    assert!(!closed.active());
    assert!(work::renew_native_lease(&dir, &record.receipt, || false).is_err());
    drop(lock);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_heartbeat_retries_busy_lock_without_reviving_work() {
    use crate::mcp::open_work::native_heartbeat_tick;
    use crate::open_work as work;

    let dir = bare_dir("native-heartbeat-busy");
    let lock = work::Lock::acquire(&dir).unwrap();
    let mut record = raw_work(&dir, "owner", json!({}));
    record.expires_at = crate::sys::now_unix() + crate::limits::OPEN_WORK_TTL_SECS / 2;
    work::save(&dir, &mut record, Some(0)).unwrap();
    let receipt = record.receipt.clone();
    assert!(native_heartbeat_tick(&dir, &receipt, || false));
    assert_eq!(
        work::read(&dir, &receipt.id).unwrap().expires_at,
        record.expires_at
    );
    assert!(!native_heartbeat_tick(&dir, &receipt, || true));
    drop(lock);

    let checks = std::cell::Cell::new(0);
    assert!(!native_heartbeat_tick(&dir, &receipt, || {
        checks.set(checks.get() + 1);
        checks.get() == 2
    }));
    assert_eq!(checks.get(), 2);
    assert_eq!(
        work::read(&dir, &receipt.id).unwrap().expires_at,
        record.expires_at
    );
    assert!(native_heartbeat_tick(&dir, &receipt, || false));
    let renewed = work::read(&dir, &receipt.id).unwrap();
    assert_eq!(renewed.sequence, record.sequence);
    assert!(renewed.expires_at > record.expires_at);

    let lock = work::Lock::acquire(&dir).unwrap();
    let sequence = record.sequence;
    record.expires_at = 0;
    work::save(&dir, &mut record, Some(sequence)).unwrap();
    assert!(native_heartbeat_tick(&dir, &receipt, || false));
    drop(lock);
    assert!(!native_heartbeat_tick(&dir, &receipt, || false));
    let expired = work::read(&dir, &receipt.id).unwrap();
    assert_eq!(expired.sequence, record.sequence);
    assert!(!expired.active());

    std::fs::create_dir_all(dir.join("broken/local/.open.lock")).unwrap();
    assert!(!native_heartbeat_tick(
        &dir.join("broken"),
        &receipt,
        || false
    ));
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_work_replay_takes_precedence_over_the_lease() {
    use crate::open_work as work;

    let dir = bare_dir("native-heartbeat-replay");
    let lock = work::Lock::acquire(&dir).unwrap();
    let mut record = raw_work(&dir, "owner", json!({"staged": true}));
    record.expires_at = crate::sys::now_unix() + crate::limits::OPEN_WORK_TTL_SECS / 2;
    work::save(&dir, &mut record, Some(0)).unwrap();
    work::renew_native_lease(&dir, &record.receipt, || false).unwrap();
    let work_dir = dir.join("local/open").join(&record.receipt.id);
    let lease = std::fs::read(work_dir.join("lease.json")).unwrap();
    let events = std::fs::read(work_dir.join("events.jsonl")).unwrap();

    let entry = crate::model::JournalEntry {
        work_id: Some(record.receipt.id.clone()),
        build: "replay-test".into(),
        generation: 1,
        overwrites: vec![json!({"field": "title"})],
        ..Default::default()
    };
    std::fs::write(
        crate::layout::journal_file(&dir, 1),
        serde_norway::to_string(&entry).unwrap(),
    )
    .unwrap();
    std::fs::write(crate::layout::build_file(&dir), "generation: 1\n").unwrap();
    let pending = dir.join("local/pending-commit.json");
    std::fs::write(&pending, b"{}").unwrap();
    let in_flight = work::read(&dir, &record.receipt.id).unwrap();
    assert!(in_flight.active());
    assert!(in_flight.expires_at > record.expires_at);

    std::fs::remove_file(pending).unwrap();
    let replayed = work::read(&dir, &record.receipt.id).unwrap();
    assert_eq!(replayed.state, "committed");
    assert_eq!(replayed.sequence, record.sequence);
    assert_eq!(replayed.expires_at, record.expires_at);
    assert_eq!(
        replayed.result,
        json!({
            "committed": true, "generation": 1, "workId": record.receipt.id,
            "overwrites": entry.overwrites, "replayed": true,
        })
    );
    assert!(work::renew_native_lease(&dir, &record.receipt, || false).is_err());
    assert_eq!(std::fs::read(work_dir.join("lease.json")).unwrap(), lease);
    assert_eq!(
        std::fs::read(work_dir.join("events.jsonl")).unwrap(),
        events
    );
    drop(lock);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_opening_publishes_one_event_and_resumes_from_its_receipt() {
    use crate::open_work as work;

    let dir = bare_dir("native-opening-receipt");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    crate::board::tests::control_auto().save(&out);
    let make = || McpServer::new(project.clone(), out.clone(), vec!["compile".into()], true);
    let call = |server: &McpServer, name: &str, args: Value| {
        let reply = server
            .handle("tools/call", &json!({"name":name,"arguments":args}))
            .unwrap();
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let first = make();

    let audit = out.join("local/journal/open-work.jsonl");
    std::fs::create_dir_all(&audit).unwrap();
    let failed = call(&first, "begin_goals", json!({}));
    assert_eq!(failed["error"]["rule"], "open-work-persistence", "{failed}");
    assert!(first.open.lock().unwrap().is_none());
    assert!(work::list(&out).unwrap().is_empty());
    std::fs::remove_dir(&audit).unwrap();

    let peer = out.join("local/open/w-corrupt-peer");
    std::fs::create_dir_all(&peer).unwrap();
    std::fs::write(peer.join("events.jsonl"), b"invalid event\n").unwrap();
    assert!(work::list(&out).is_err());
    let opened = call(&first, "begin_goals", json!({}));
    assert!(opened["error"].is_null(), "{opened}");
    assert_eq!(opened["warnings"], json!([]));
    assert_eq!(opened["conflictNotices"], json!([]));
    let id = opened["workId"].as_str().unwrap();
    let events = out.join("local/open").join(id).join("events.jsonl");
    let opening = std::fs::read_to_string(&events).unwrap();
    assert_eq!(opening.lines().count(), 1);
    let record = work::read(&out, id).unwrap();
    assert_eq!(record.version, 1);
    assert_eq!(record.sequence, 0);
    assert_eq!(record.receipt.epoch, 1);
    assert_eq!(
        opened["ownerToken"].as_str(),
        Some(record.receipt.owner.as_str())
    );
    assert!(record.payload["work"].is_null());
    assert!(record.targets.is_empty());
    assert_eq!(std::fs::read_to_string(&audit).unwrap().lines().count(), 1);
    assert!(first
        .open
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .heartbeat
        .is_some());
    first.eof_finish();

    let second = make();
    let resumed = call(
        &second,
        "begin_goals",
        json!({"workId":id,"ownerToken":opened["ownerToken"]}),
    );
    assert_eq!(resumed["resumed"], true, "{resumed}");
    assert_eq!(resumed["epoch"], opened["epoch"]);
    assert_eq!(resumed["conflictNotices"], json!([]));
    assert_eq!(work::read(&out, id).unwrap().sequence, 1);
    std::fs::remove_dir_all(peer).unwrap();

    let staged = call(
        &second,
        "set_coverage",
        json!({"section":"docs/a.md#/a","state":"non-normative","note":"Navigation index."}),
    );
    assert!(staged["error"].is_null(), "{staged}");
    assert!(staged.get("workId").is_none(), "{staged}");
    let latest = work::read(&out, id).unwrap();
    assert_eq!(latest.sequence, 2);
    assert_eq!(latest.mutation_ids, [0]);
    assert_eq!(latest.call_groups, vec![vec![0]]);
    let history = std::fs::read_to_string(events).unwrap();
    assert!(history.starts_with(&opening));
    assert_eq!(history.lines().count(), 3);
    second.eof_finish();
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The listing names the latest work first, with a few of its goals and targets.
// Mirrors docs/compiler/tools.md#open-work-tools.
#[test]
fn the_listing_of_open_work_names_a_few_targets_of_each() {
    let text = "# Shop\n\nA Cart holds items.\n";
    let (dir, project, server) = served("work-listing", &[("docs/shop.md", text)], &["compile"]);
    let call = |name: &str, args: Value| super::graph_edits::call(&server, name, args);
    let opened = call("begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    let mut record = crate::open_work::read(&project.out, id).unwrap();
    let sequence = record.sequence;
    record.targets = (0..40).map(|n| format!("req:shop-{n:02}")).collect();
    record.identity["previousOwner"] = json!({"workerId": "earlier"});
    crate::open_work::save(&project.out, &mut record, Some(sequence)).unwrap();

    for args in [json!({}), json!({"state": "all"})] {
        let listed = call("open_work", args);
        let row = &listed["work"][0];
        assert_eq!(row["workId"], id, "{listed}");
        assert_eq!(row["targets"].as_array().unwrap().len(), 5, "{row}");
        assert_eq!(row["targetCount"], 40, "{row}");
        assert_eq!(row["goals"].as_array().unwrap().len(), 1, "{row}");
        assert!(row.get("goalCount").is_none(), "{row}");
        assert!(row["identity"]["workerId"].is_string(), "{row}");
        assert!(row["identity"].get("previousOwner").is_none(), "{row}");
    }
    // A node finds its work, also one that the entry leaves out.
    let found = call("open_work", json!({"node": "req:shop-39"}));
    assert_eq!(found["work"][0]["workId"], id, "{found}");
    call("abandon_goals", json!({"reason": "test complete"}));
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn durable_open_work_survives_disconnect_and_expired_adoption_fences_old_owner() {
    let dir = bare_dir("durable-open-adopt");
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let make = || {
        McpServer::with_bridge(
            project.clone(),
            out.clone(),
            vec!["compile".into()],
            true,
            BridgeFlags {
                ephemeral: true,
                ..Default::default()
            },
        )
    };
    let call = |server: &McpServer, name: &str, args: Value| {
        let r = server
            .handle("tools/call", &json!({"name":name,"arguments":args}))
            .unwrap();
        serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let one = make();
    one.handle(
        "initialize",
        &json!({"clientInfo":{"name":"Review worker"}}),
    )
    .unwrap();
    let worker = one.worker_id();
    let observer = make();
    let observed_goal = || {
        let board = call(&observer, "goals", json!({"full":true}));
        board["goals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|goal| goal["id"] == "g:reconcile-section:docs/a.md#/a")
            .expect("the observer sees the reconcile goal")
            .clone()
    };
    let before = observed_goal();
    assert_eq!(before["ready"], true, "{before}");
    assert!(before.get("openBy").is_none());
    assert!(before.get("openWork").is_none());

    let opened = call(&one, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    let token = opened["ownerToken"].clone();
    assert_eq!(crate::open_work::read(&out, id).unwrap().sequence, 0);
    let staged = call(
        &one,
        "set_coverage",
        json!({"section":"docs/a.md#/a","state":"non-normative","note":"Retained navigation review."}),
    );
    assert!(staged["error"].is_null(), "{staged}");
    assert_eq!(crate::open_work::read(&out, id).unwrap().sequence, 1);
    let after = observed_goal();
    assert_eq!(after["ready"], before["ready"], "{after}");
    assert_eq!(after["openBy"], json!([worker.as_str()]));
    let work = after["openWork"].as_array().unwrap();
    assert_eq!(work.len(), 1, "{after}");
    assert_eq!(work[0]["workId"], id);
    assert_eq!(work[0]["identity"]["workerId"], worker);
    assert_eq!(work[0]["identity"]["clientName"], "Review worker");
    assert!(work[0].get("ownerToken").is_none());

    let generation = crate::store::read_generation(&out);
    one.eof_finish();
    drop(one);
    assert_eq!(
        crate::store::read_generation(&out),
        generation,
        "disconnect must not commit"
    );
    let two = make();
    let resumed = call(&two, "begin_goals", json!({"workId":id,"ownerToken":token}));
    assert_eq!(resumed["resumed"], true, "{resumed}");
    assert_eq!(
        two.open
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .session
            .staged
            .len(),
        1
    );
    let mut r = crate::open_work::read(&out, id).unwrap();
    let seq = r.sequence;
    r.expires_at = 0;
    crate::open_work::save(&out, &mut r, Some(seq)).unwrap();
    let three = make();
    let adopted = call(
        &three,
        "adopt_open_work",
        json!({"id":id,"expectedEpoch":r.receipt.epoch,"reason":"Recover interrupted work."}),
    );
    assert_eq!(adopted["resumed"], true, "{adopted}");
    assert_ne!(adopted["ownerToken"], token);
    let stale = call(
        &two,
        "set_coverage",
        json!({"section":"docs/a.md#/a","state":"non-normative","note":"Late old owner."}),
    );
    assert_eq!(stale["error"]["rule"], "open-work-owner", "{stale}");
    let goals = three.open.lock().unwrap().as_ref().unwrap().goals.clone();
    let claims = goals
        .iter()
        .map(|g| json!({"goal":g.id,"justification":"Navigation index marked non-normative."}))
        .collect::<Vec<_>>();
    let done = call(
        &three,
        "done",
        json!({"summary":"Recovered navigation coverage.","goals":claims}),
    );
    assert_eq!(done["committed"], true, "{done}");
    let audit = crate::vfs::read_to_string(out.join("local/journal/open-work.jsonl")).unwrap();
    assert!(audit.contains("previousOwner"), "{audit}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn crash_mid_session_leaves_a_resumable_changeset_on_disk() {
    const CHILD: &str = "JAZYK_OPEN_WORK_CRASH_FIXTURE";
    let child = std::env::var_os(CHILD).map(std::path::PathBuf::from);
    let dir = child.clone().unwrap_or_else(|| bare_dir("crash-resume"));
    if child.is_none() {
        crate::vfs::write(dir.join("docs/a.md"), "# A\n\nNavigation index.\n").unwrap();
    }
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let out = project.out.clone();
    let mut control = crate::control::Control::load(&project, &out);
    control.compile = "auto".into();
    control.save(&out);
    let make = || {
        McpServer::with_bridge(
            project.clone(),
            out.clone(),
            vec!["compile".into()],
            true,
            BridgeFlags {
                ephemeral: true,
                ..Default::default()
            },
        )
    };
    let call = |s: &McpServer, name: &str, args: Value| {
        let r = s
            .handle("tools/call", &json!({"name":name,"arguments":args}))
            .unwrap();
        assert_ne!(r["isError"], true, "{r}");
        serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    if child.is_some() {
        let s = make();
        call(&s, "begin_goals", json!({}));
        call(
            &s,
            "set_coverage",
            json!({"section":"docs/a.md#/a","state":"non-normative","note":"Crash-safe review."}),
        );
        crate::vfs::write(dir.join("ready"), "ready").unwrap();
        loop {
            std::thread::park();
        }
    }
    let mut process = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "mcp::tests::lifecycle::crash_mid_session_leaves_a_resumable_changeset_on_disk",
        ])
        .env(CHILD, &dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while !dir.join("ready").exists() {
        if started.elapsed().as_secs() > 10 {
            process.kill().ok();
            panic!("crash fixture did not stage in time");
        }
        assert!(
            process.try_wait().unwrap().is_none(),
            "child exited before staging"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    process.kill().unwrap();
    process.wait().unwrap();
    let records = crate::open_work::list(&out).unwrap();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.mutations.len(), 1);
    let server = make();
    let resumed = call(
        &server,
        "begin_goals",
        json!({"workId":record.receipt.id,"ownerToken":record.receipt.owner}),
    );
    assert_eq!(resumed["resumed"], true);
    assert_eq!(
        server
            .open
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .session
            .staged
            .len(),
        1
    );
    let staged = call(&server, "read_open_work", json!({"id":record.receipt.id}));
    let mutation_id = staged["mutations"][0]["mutationId"].as_u64().unwrap();
    let unstaged = call(&server, "unstage", json!({"mutationIds":[mutation_id]}));
    assert_eq!(unstaged["stillStaged"], 0, "{unstaged}");
    call(
        &server,
        "set_coverage",
        json!({"section":"docs/a.md#/a","state":"non-normative","note":"Crash-safe review."}),
    );
    let restaged = call(&server, "read_open_work", json!({"id":record.receipt.id}));
    assert!(
        restaged["mutations"][0]["mutationId"].as_u64().unwrap() > mutation_id,
        "mutation IDs must not be reused"
    );
    let discarded = call(
        &server,
        "abandon_goals",
        json!({"reason":"Crash recovery verified."}),
    );
    assert!(discarded["error"].is_null());
    let closed = crate::open_work::read(&out, &record.receipt.id).unwrap();
    assert!(closed.mutations.is_empty());
    assert!(closed.payload.is_null());
    let log = crate::vfs::read_to_string(
        out.join("local/open")
            .join(&record.receipt.id)
            .join("events.jsonl"),
    )
    .unwrap();
    assert!(
        !log.contains("Crash-safe review."),
        "discard retained payload"
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The session of a build works on the goals that the build registered, whatever the number of
// its batch means on a later board, and goes on with what a checkpoint left of them. One that
// got its prompt before derives a part of the board, and does the same.
// Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
#[test]
fn a_build_session_keeps_its_batch_until_nothing_is_left() {
    a_build_session_keeps_its_batch(false);
    a_build_session_keeps_its_batch(true);
}

fn a_build_session_keeps_its_batch(packaged: bool) {
    let dir = bare_dir(&format!("scoped-checkpoint-{packaged}"));
    let text = "# Intro\n\nFirst note.\n\n## Middle\n\nSecond note.\n\n## Last\n\nThird note.\n";
    crate::vfs::write(dir.join("docs/a.md"), "# Other\n\nOther note.\n").unwrap();
    crate::vfs::write(dir.join("docs/b.md"), text).unwrap();
    let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
    let project = workspace.resolve(Some("ds_main")).unwrap();
    let out = project.out.clone();
    crate::board::tests::control_auto().save(&out);
    let goal = |section: &str| format!("g:reconcile-section:docs/{section}");
    let sections = ["b.md#/intro", "b.md#/intro/middle", "b.md#/intro/last"];
    let given = sections.map(goal);
    let other = goal("a.md#/other");
    let board = crate::board::Board::compute(&project, &out);
    let holds = |b: &&crate::board::Batch| b.goals.contains(&other);
    let number = board.batches.iter().find(holds).unwrap().id.clone();

    let serve = |token: Option<&str>| {
        let flags = BridgeFlags {
            only: Some(number.clone()),
            build_token: token.map(String::from),
            packaged,
            ..BridgeFlags::default()
        };
        let modes = vec!["compile".to_string()];
        McpServer::with_bridge(project.clone(), out.clone(), modes, true, flags)
    };
    let call = |server: &McpServer, name: &str, args: Value| -> Value {
        let params = json!({"name": name, "arguments": args});
        let reply = server.handle("tools/call", &params).unwrap();
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let goals = |reply: &Value| -> Vec<String> {
        let goals = reply["goals"].as_array().unwrap().iter();
        let id = |goal: &Value| goal["id"].as_str().or(goal.as_str()).unwrap().to_string();
        goals.map(id).collect()
    };
    let read = |server: &McpServer, section: &str, more: Value| {
        let target = format!("docs/{section}");
        let note = json!({"section": target, "state": "non-normative", "note": "A plain note."});
        call(server, "set_coverage", note);
        let why = "The section is a plain note and obliges nobody to anything.";
        let claim = json!([{"goal": goal(section), "justification": why}]);
        let mut args = json!({"summary": "read", "goals": claim});
        let more = more.as_object().unwrap().clone();
        args.as_object_mut().unwrap().extend(more);
        let done = call(server, "done", args);
        assert_eq!(done["committed"], true, "{done}");
        done
    };

    let lost = call(&serve(Some("build-1")), "begin_goals", json!({}));
    assert_eq!(lost["error"]["rule"], "session-complete", "{lost}");
    crate::control::claim_goals(&out, &number, "build-0", std::slice::from_ref(&other)).unwrap();
    crate::control::claim_goals(&out, &number, "build-1", &given).unwrap();
    let session = serve(Some("build-1"));
    let opened = call(&session, "begin_goals", json!({"goals": given}));
    assert_eq!(opened["batch"], number, "{opened}");

    let done = read(&session, sections[0], json!({"checkpoint": true}));
    assert_eq!(done["next"]["id"], number, "{done}");
    assert_eq!(goals(&done["next"]), given[1..]);
    let again = call(&session, "begin_goals", json!({}));
    assert_eq!(again["batch"], number, "{again}");
    let more = json!({"checkpoint": true, "beginNext": true});
    let done = read(&session, sections[1], more);
    assert_eq!(done["began"]["batch"], number, "{done}");
    let held = session.open.lock().unwrap().as_ref().unwrap().goals.clone();
    assert_eq!(held.iter().map(|g| &g.id).collect::<Vec<_>>(), [&given[2]]);

    // Text of another document waits, for another session.
    let done = read(&session, sections[2], json!({"beginNext": true}));
    assert!(done["began"].is_null(), "{done}");
    assert!(done["next"]["goals"].is_null(), "{done}");
    let note = done["next"]["note"].as_str().unwrap();
    assert!(note.contains("session is complete"), "{note}");
    let over = call(&session, "begin_goals", json!({}));
    assert_eq!(over["error"]["rule"], "session-complete", "{over}");
    // The build closes the entry when the session ends.
    let entries = crate::control::leases(&out);
    assert!(entries.iter().any(|l| l.worker == "build-1"));
    crate::control::release_lease(&out, &number, "build-0");
    crate::control::release_lease(&out, &number, "build-1");

    // Somebody who names a number without a build means the board they saw. The commit that
    // reads the last section says that the session is over, too.
    let board = crate::board::Board::compute(&project, &out);
    let number = board.batches.iter().find(holds).unwrap().id.clone();
    let flags = BridgeFlags {
        only: Some(number.clone()),
        ..BridgeFlags::default()
    };
    let modes = vec!["compile".to_string()];
    let by_hand = McpServer::with_bridge(project.clone(), out.clone(), modes, true, flags);
    let opened = call(&by_hand, "begin_goals", json!({}));
    assert_eq!(opened["batch"], number, "{opened}");
    let done = read(&by_hand, "a.md#/other", json!({}));
    let next = done["next"].as_str().unwrap();
    assert!(next.contains("session is complete"), "{done}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The build derives the board after a session and records what the commit opened, so the reply
// of `done` says none of it. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
#[test]
fn the_session_of_a_build_hears_of_its_commit_alone() {
    let reads = |token: Option<&str>| {
        let dir = bare_dir(&format!("commit-alone-{}", token.unwrap_or("none")));
        crate::vfs::write(
            dir.join("docs/a.md"),
            "# Desk\n\nThe Clerk files the Report.\n",
        )
        .unwrap();
        let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
        let project = workspace.resolve(Some("ds_main")).unwrap();
        let out = project.out.clone();
        crate::board::tests::control_auto().save(&out);
        let goal = "g:reconcile-section:docs/a.md#/desk".to_string();
        let worker = token.unwrap_or("build-0");
        crate::control::claim_goals(&out, "b1-1", worker, std::slice::from_ref(&goal)).unwrap();
        let flags = BridgeFlags {
            only: Some("b1-1".into()),
            build_token: token.map(String::from),
            packaged: true,
            ..BridgeFlags::default()
        };
        let modes = vec!["compile".to_string()];
        let server = McpServer::with_bridge(project.clone(), out.clone(), modes, true, flags);
        let call = |name: &str, args: Value| -> Value {
            let params = json!({"name": name, "arguments": args});
            let reply = server.handle("tools/call", &params).unwrap();
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
        };
        let opened = call("begin_goals", json!({}));
        assert_eq!(opened["batch"], "b1-1", "{opened}");
        let quote = "The Clerk files the Report.";
        let done = call(
            "done",
            json!({"summary": "read it", "edits": [{
                "section": "docs/a.md#/desk",
                "entities": [{"name": "Clerk"}, {"name": "Report"}],
                "requirements": [{"statement": quote, "quote": quote, "entities": ["Clerk", "Report"]}],
                "coverage": "covered",
                "justification": "The one sentence of the section is a requirement.",
            }]}),
        );
        assert_eq!(done["committed"], true, "{done}");
        let committed = crate::store::read_generation(&out);
        let entries = crate::goals::read_journal_range(&out, 0, committed);
        let session = entries.into_iter().find(|e| e.kind == "session").unwrap();
        assert_eq!(session.resolved_goals.len(), 1);
        crate::vfs::remove_dir_all(dir).unwrap();
        (done, session.opened_goals.len())
    };
    let tells = |done: &Value| ["opened", "openedByKind"].map(|key| !done[key].is_null());
    let (done, recorded) = reads(None);
    assert!(tells(&done).contains(&true), "{done}");
    assert!(recorded > 0);
    let (done, recorded) = reads(Some("build-1"));
    assert!(!tells(&done).contains(&true), "{done}");
    assert_eq!(recorded, 0);
    assert!(done["verdict"].is_null(), "{done}");
    let note = done["next"]["note"].as_str().unwrap();
    assert!(note.contains("session is complete"), "{note}");
    assert_eq!(done["next"].as_object().unwrap().len(), 1, "{done}");
}

#[test]
fn checkpoint_commits_completed_sections_while_other_goals_remain_open() {
    let dir = bare_dir("partial-checkpoint");
    crate::vfs::write(
        dir.join("docs/a.md"),
        "# Intro\n\nBackground material.\n\n## Later\n\nLater material.\n",
    )
    .unwrap();
    let project = crate::document_sets::Workspace::load(&dir)
        .unwrap()
        .resolve(Some("ds_main"))
        .unwrap();
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    let server = McpServer::with_bridge(
        project.clone(),
        project.out.clone(),
        vec!["compile".into()],
        true,
        BridgeFlags::default(),
    );
    let call = |name: &str, args: Value| {
        let value = server
            .handle("tools/call", &json!({"name":name,"arguments":args}))
            .unwrap();
        assert_ne!(value["isError"], true, "{value}");
        serde_json::from_str::<Value>(value["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let opening = call("begin_goals", json!({}));
    call(
        "set_coverage",
        json!({"section":"docs/a.md#/intro", "state":"non-normative", "note":"Background material."}),
    );
    call(
        "mark_goal_done",
        json!({"goal":"g:reconcile-section:docs/a.md#/intro", "justification":"The introduction is background material."}),
    );
    let done = call(
        "done",
        json!({"summary":"Save the completed introduction.", "checkpoint":true, "beginNext":true}),
    );
    assert_eq!(done["committed"], true, "{done}");
    assert_ne!(done["workId"], opening["workId"]);
    let next = crate::open_work::read(&project.out, done["workId"].as_str().unwrap()).unwrap();
    assert_eq!(next.state, "open");
    assert_eq!(next.sequence, 0);
    assert_eq!(done["began"]["batch"].as_str(), Some(next.batch.as_str()));
    assert!(next.payload["work"].is_null());
    server.eof_finish();
    let saved = crate::store::Store::load(&project.out);
    assert!(saved.status.generation > 0);
    assert!(saved.docs["docs/a.md"].coverage.contains_key("/intro"));
    assert!(!saved.docs["docs/a.md"]
        .coverage
        .contains_key("/intro/later"));
    let board = crate::board::Board::compute(&project, &project.out);
    assert!(board
        .goals
        .iter()
        .any(|g| g.target == "docs/a.md#/intro/later"));
    assert!(crate::open_work::list(&project.out)
        .unwrap()
        .iter()
        .any(|r| r.state == "committed"));
    crate::vfs::remove_dir_all(dir).unwrap();
}
