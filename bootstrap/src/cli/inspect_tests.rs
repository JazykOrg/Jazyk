use super::inspect::{
    board_from_disk, committed_status, preview_text, render_meters, render_sets_overview,
    render_status, ripple_text_for, status_report,
};
use super::*;
use crate::store::Store;

// The aggregate status reads as one line per set, never as JSON.
// Mirrors docs/frontends/cli.md#jazyk-status.
#[test]
fn status_without_a_set_is_one_line_per_set() {
    let summary = serde_json::json!({"sets": [
        {"name": "Documents", "state": "clean", "generation": 32, "verdict": {"state": "converged"},
         "counts": {"open": 0, "ready": 0, "blocked": 33, "gated": 31, "parked": 0, "failed": 0}, "warnings": []},
        {"name": "Orders", "state": "dirty", "generation": 4, "verdict": {"state": "in-progress"},
         "counts": {"open": 4, "ready": 1, "backlog": 4, "backlog_ready": 1, "parked": 1, "failed": 4},
         "warnings": ["No files match x/**"]},
        {"name": "Notes", "state": "dirty", "generation": 0, "verdict": {"state": ""},
         "counts": {"open": 12, "ready": 12, "blocked": 2, "gated": 2, "unread": 12}, "warnings": []},
        {"name": "Cloned", "state": "dirty", "generation": 0, "verdict": {"state": ""},
         "hasGraph": true, "counts": {"open": 3, "ready": 3, "backlog": 3, "backlog_ready": 3}, "warnings": []},
        {"name": "Empty", "state": "clean", "generation": 1, "verdict": {"state": "converged"},
         "counts": {}, "warnings": []}
    ]});
    assert_eq!(
        render_sets_overview(&summary),
        "Documents: clean, local generation 32, verdict converged; 31 on request (`jazyk release generate`), 2 for a person\n\
         Orders: dirty, local generation 4, verdict in-progress; 1 ready, 2 waiting, 1 parked, 4 failed\n  \
         warning: No files match x/**\n\
         Notes: not compiled (optional: `jazyk compile` starts model sessions); 12 to compile, 2 on request (`jazyk release generate`)\n\
         Cloned: holds a graph, no build here yet; 3 ready\n\
         Empty: clean, local generation 1, verdict converged\n"
    );
    assert!(render_sets_overview(&serde_json::json!({"sets": []})).contains("jazyk sets add"));
}

// A meter with nothing to count leaves its line out, and one with one of a thing says so.
// Mirrors docs/frontends/cli.md#meters.
#[test]
fn meters_are_one_line_each_and_empty_ones_are_left_out() {
    use serde_json::json;
    let full = json!({
        "extraction": {"percent": 96, "covered": 185, "total": 193},
        "links": {"current": 41, "review": 3, "broken": 1, "suggested": 0},
        "backlog": {"judgment": 11, "restructuring": 6, "optional": 5},
        "person": {"proposals": 12, "documents": 3, "questions": 2, "suggestions": 1},
        "followUps": {"error": 1, "warning": 4, "info": 9},
    });
    assert_eq!(
        render_meters(&full),
        "extraction: 96% (185 of 193 sections)\n\
         links: 41 current, 3 to review, 1 broken\n\
         backlog: 11 to judge, 6 to restructure, and 5 optional\n\
         waits on a person: 12 proposals in 3 documents, 2 questions, 1 suggestion\n\
         follow-ups: 1 error, 4 warnings, 9 info (`jazyk follow-ups --all`)\n"
    );
    let quiet = json!({
        "extraction": {"percent": 100, "covered": 1, "total": 1},
        "links": {"current": 0, "review": 0, "broken": 0, "suggested": 0},
        "backlog": {"judgment": 0, "restructuring": 0, "optional": 0},
        "person": {"proposals": 1, "documents": 0, "questions": 0, "suggestions": 0},
        "followUps": {"error": 0, "warning": 0, "info": 0},
    });
    assert_eq!(
        render_meters(&quiet),
        "extraction: 100% (1 of 1 section)\nwaits on a person: 1 proposal\n"
    );
    let backlog = |judgment: u64, restructuring: u64, optional: u64| {
        let mut meters = quiet.clone();
        meters["backlog"] = json!({"judgment": judgment, "restructuring": restructuring,
            "optional": optional});
        render_meters(&meters).lines().nth(1).unwrap().to_string()
    };
    assert_eq!(backlog(3, 0, 0), "backlog: 3 to judge");
    assert_eq!(backlog(3, 0, 4), "backlog: 3 to judge, and 4 optional");
    assert_eq!(backlog(0, 0, 4), "backlog: 4 optional");
    assert_eq!(render_meters(&serde_json::Value::Null), "");
}

// A one-document project in a temp dir: the smallest board with a ready batch.
fn temp_project(name: &str) -> (Project, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("jazyk-cli-{}-{}", name, crate::sys::process_id()));
    crate::vfs::remove_dir_all(&dir).ok();
    crate::vfs::create_dir_all(dir.join("docs")).unwrap();
    crate::vfs::write(
        { let path = dir.join(".jazyk/jazyk.toml"); crate::vfs::create_dir_all(path.parent().unwrap()).unwrap(); path },
        "version = 1\n\n[[sets]]\nid = \"ds_main\"\nname = \"Main\"\ndocs = [\"docs/**/*.md\"]\nroots = []\nsource = []\n",
    )
    .unwrap();
    crate::vfs::write(dir.join("docs/a.md"), "# A\n\nThe body.\n").unwrap();
    let project = Project::load(&dir);
    let out = project.out.clone();
    crate::vfs::create_dir_all(&out).unwrap();
    crate::control::Control {
        compile: "auto".into(),
        ..Default::default()
    }
    .save(&out);
    (project, out)
}

// The previewed PROTOCOL line names the batch the board minted (b<generation>-<n>,
// numbered from 1), the same id `begin_goals` accepts: a preview formatting its
// own id sent a real session's first call into `no-ready-batch`. The batch id and
// a document path resolve to the same prompt. Mirrors docs/frontends/cli.md#jazyk-preview.
#[test]
fn preview_names_the_boards_own_batch() {
    let (proj, out) = temp_project("preview");
    let (store, control, board) = board_from_disk(&proj, &out);
    // Reading the documents writes none of them down.
    assert!(Store::load(&out).docs.is_empty());
    let batch = board.batches.first().expect("a ready batch").clone();
    assert!(
        !batch.id.ends_with("-0"),
        "batches number from 1: {}",
        batch.id
    );

    let lint = crate::project::Linting::default();
    let text = preview_text(&store, &control, &board, "", &lint).unwrap();
    let proto = text
        .lines()
        .find(|l| l.starts_with("PROTOCOL"))
        .expect("a protocol line");
    assert!(proto.contains(&batch.id), "{}", proto);
    // The batch of a build is open when its session starts.
    assert!(proto.contains("already open"), "{}", proto);
    assert!(!text.contains("begin_goals"), "{}", text);
    assert!(
        !proto.contains(&format!("b{}-0", store.status.generation)),
        "{}",
        proto
    );
    // The mode is the control plane's, never a constant.
    assert!(text.contains("auto mode"), "{}", text);

    assert_eq!(
        preview_text(&store, &control, &board, &batch.id, &lint).unwrap(),
        text
    );
    let by_doc = preview_text(&store, &control, &board, "docs/a.md", &lint).unwrap();
    assert!(by_doc.contains(&batch.id), "{}", by_doc);
    assert!(preview_text(&store, &control, &board, "b0-99", &lint).is_err());
    assert!(preview_text(&store, &control, &board, "ent:ghost", &lint).is_err());
    crate::vfs::remove_dir_all(proj.root).ok();
}

// `jazyk status` closes with what to do next: on a fresh project the first build,
// and the ready count with the command that runs it; the JSON carries the same
// lines. Mirrors docs/frontends/cli.md#jazyk-status.
#[test]
fn status_says_what_to_do_next() {
    let (proj, out) = temp_project("status");
    let report = status_report(&proj, &out);
    let next: Vec<&str> = report["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        next.iter()
            .any(|n| n.contains("`jazyk compile` runs the first build")),
        "{:?}",
        next
    );
    assert!(
        next.iter()
            .any(|n| n.contains("ready: `jazyk compile` runs them")),
        "{:?}",
        next
    );
    let text = render_status(&report);
    assert!(text.starts_with("store: version"), "{}", text);
    assert!(text.contains("\nnext: "), "{}", text);
    assert!(text.contains("shape: "), "{}", text);
    crate::vfs::remove_dir_all(proj.root).ok();
}

// A session whose agent reports no tokens is counted apart and never priced at nothing.
// Mirrors docs/frontends/cli.md#jazyk-status.
#[test]
fn the_cost_line_counts_unmeasured_sessions_apart() {
    use serde_json::json;
    let (proj, out) = temp_project("cost-line");
    let mut report = status_report(&proj, &out);
    let mut line = |cost: serde_json::Value| {
        report["cost"] = cost;
        let text = render_status(&report);
        let mut lines = text.lines();
        let line = lines.find(|line| line.starts_with("cost: "));
        line.unwrap().to_string()
    };
    let top = json!({"kind": "reconcile-section", "share": 78});
    assert_eq!(
        line(
            json!({"sessions": 41, "unmeasured": 2, "tokens": 310_000, "top": top,
            "model": "claude-opus-5-5"})
        ),
        "cost: 41 sessions (2 unmeasured), 310k tokens (78% reconcile-section), claude-opus-5-5"
    );
    assert_eq!(
        line(json!({"sessions": 3, "unmeasured": 3, "tokens": 0})),
        "cost: 3 sessions (3 unmeasured), tokens unknown"
    );
    assert_eq!(
        line(json!({"sessions": 1, "tokens": 900})),
        "cost: 1 session, 900 tokens"
    );
    crate::vfs::remove_dir_all(proj.root).ok();
}

#[test]
fn scoped_status_previews_pending_docs_with_committed_coverage() {
    use crate::model::{Coverage, DocRecord};
    use serde_json::json;

    let (proj, out) = temp_project("status-pending");
    let prose = "# A\n\nThe body.\n";
    let (parsed, _) = crate::reconcile::parse_all(&proj);
    let (hash, sections) = &parsed["docs/a.md"];
    let mut committed = Store::load(&out);
    committed.status.generation = 7;
    committed.docs.insert(
        "docs/a.md".into(),
        DocRecord {
            content_hash: hash.clone(),
            coverage: sections
                .keys()
                .map(|key| {
                    (
                        key.clone(),
                        Coverage {
                            state: "covered".into(),
                            note: None,
                            claimed_by: None,
                        },
                    )
                })
                .collect(),
            sections: sections.clone(),
        },
    );
    committed.save_for_test();
    let clean = status_report(&proj, &out);
    assert_eq!(clean["generation"], 7, "{clean}");
    assert_eq!(
        clean["coverage"],
        json!({"percent":100,"covered":1,"total":1})
    );

    crate::vfs::write(
        proj.root.join("docs/a.md"),
        format!("{prose}\n## Pending\n\nThe new body.\n"),
    )
    .unwrap();
    let pending = status_report(&proj, &out);
    assert_eq!(pending["generation"], clean["generation"]);
    assert_eq!(pending["coverage"], clean["coverage"]);
    assert!(pending["board"]["open"].as_u64().unwrap() > clean["board"]["open"].as_u64().unwrap());
    let after = Store::load(&out);
    assert_eq!(after.status.generation, committed.status.generation);
    assert_eq!(after.docs["docs/a.md"].content_hash, *hash);
    crate::vfs::remove_dir_all(proj.root).ok();
}

#[test]
fn unprocessed_section_counts_toward_coverage_without_a_warning() {
    let (project, out) = temp_project("status-unprocessed");
    let (parsed, _) = crate::reconcile::parse_all(&project);
    let mut store = Store::load(&out);
    store.sync_docs(&parsed);

    let (committed, _, board) = board_from_disk(&project, &out);
    let section = "docs/a.md#/a";
    let goal = board
        .goal(&format!("g:reconcile-section:{section}"))
        .expect("the unprocessed section owes reconciliation");
    assert_eq!(goal.change["unprocessed"], true);
    assert!(!committed.docs["docs/a.md"].coverage.contains_key("/a"));
    let status = status_report(&project, &out);
    assert_eq!(
        status["coverage"],
        serde_json::json!({"percent":0,"covered":0,"total":1})
    );
    assert!(crate::reconcile::checks(&committed, &project).iter().all(
        |(_, subjects, severity, _, _)| {
            severity != "warning" || !subjects.iter().any(|subject| subject == section)
        }
    ));
    crate::vfs::remove_dir_all(project.root).unwrap();
}

// A three-generation journal (an edit, a session resolving its goal and opening
// another, a session resolving that one) renders as one indented cascade, and a
// bare `jazyk ripple` roots at the same place: the last build.
// Mirrors docs/frontends/cli.md#jazyk-ripple.
#[test]
fn ripple_renders_a_three_generation_cascade() {
    use crate::model::{
        Cause, Entity, JournalEntry, OpenedGoal, ReqEdge, Requirement, Resolved, Transition,
    };
    let dir = std::env::temp_dir().join(format!("jazyk-ripple-test-{}", crate::sys::process_id()));
    crate::vfs::remove_dir_all(&dir).ok();
    crate::vfs::create_dir_all(crate::layout::journal_dir(&dir)).unwrap();
    let sec = "g:reconcile-section:docs/orders.md#/orders/holds";
    let pair = "g:rejudge-pair:req:orders-6~req:payment-9";
    let g1 = JournalEntry {
        build: "g1".into(),
        generation: 1,
        kind: "edit".into(),
        dirtied: vec!["docs/orders.md#/orders/holds".into()],
        opened_goals: vec![OpenedGoal {
            goal: sec.into(),
            cause: Cause {
                generation: 1,
                mutation: 0,
                via: "section-dirty".into(),
            },
        }],
        ..Default::default()
    };
    let g2 = JournalEntry {
        build: "g2".into(),
        generation: 2,
        kind: "session".into(),
        batch: vec![sec.into()],
        resolved_goals: vec![Resolved {
            goal: sec.into(),
            justification: "req:orders-6 revised (quote, statement)".into(),
            evidence: serde_json::Value::Null,
        }],
        opened_goals: vec![OpenedGoal {
            goal: pair.into(),
            cause: Cause {
                generation: 2,
                mutation: 1,
                via: "entities".into(),
            },
        }],
        tokens: Some(21_000),
        ..Default::default()
    };
    let g3 = JournalEntry {
        build: "g3".into(),
        generation: 3,
        kind: "session".into(),
        batch: vec![pair.into()],
        resolved_goals: vec![Resolved {
            goal: pair.into(),
            justification: "consistent".into(),
            evidence: serde_json::Value::Null,
        }],
        tokens: Some(8_000),
        ..Default::default()
    };
    for (n, e) in [(1, &g1), (2, &g2), (3, &g3)] {
        crate::vfs::write(
            crate::layout::journal_dir(&dir).join(format!("g{}.yaml", n)),
            serde_norway::to_string(e).unwrap(),
        )
        .unwrap();
    }
    let mut store = Store {
        out: dir.clone(),
        ..Default::default()
    };
    for name in [
        "folder",
        "document",
        "editor",
        "workspace",
        "draft",
        "unused",
    ] {
        store.graph.entities.insert(
            format!("ent:{name}"),
            Entity {
                name: name.into(),
                ..Default::default()
            },
        );
    }
    store.graph.requirements.insert(
        "req:structure".into(),
        Requirement {
            statement: "The folder has a name.".into(),
            entities: vec!["ent:folder".into()],
            ..Default::default()
        },
    );
    store.graph.requirements.insert(
        "req:editing".into(),
        Requirement {
            statement: "The editor opens the document in the workspace.".into(),
            entities: vec![
                "ent:editor".into(),
                "ent:document".into(),
                "ent:workspace".into(),
            ],
            edges: vec![ReqEdge {
                a: "ent:editor".into(),
                b: "ent:document".into(),
                rel_type: None,
                cardinality: None,
            }],
            ..Default::default()
        },
    );
    store.graph.requirements.insert(
        "req:approval".into(),
        Requirement {
            statement: "A submitted draft becomes approved.".into(),
            entities: vec!["ent:draft".into()],
            transition: Some(Transition {
                subject: "ent:draft".into(),
                from: "submitted".into(),
                to: "approved".into(),
                trigger: None,
                guard: None,
            }),
            ..Default::default()
        },
    );

    let text = ripple_text_for(&store, Some("g1"), false).unwrap();
    assert!(
        text.starts_with("edit docs/orders.md#/orders/holds (human) g1"),
        "{}",
        text
    );
    assert!(
        text.contains("└─ reconcile-section docs/orders.md#/orders/holds g2: req:orders-6 revised"),
        "{}",
        text
    );
    assert!(
        text.contains("└─ rejudge-pair req:orders-6~req:payment-9 g3: consistent"),
        "{}",
        text
    );
    assert!(text.contains("2 sessions"), "{}", text);
    assert!(text.contains("29k tokens"), "{}", text);
    assert!(text.contains("nothing parked or failed"), "{}", text);

    let coverage = "entities with no interaction evidence: 2\n";
    assert!(!text.contains(coverage));
    assert_eq!(
        ripple_text_for(&store, None, false).unwrap(),
        format!("{text}{coverage}")
    );
    let report = committed_status(&Project::default(), &store);
    assert_eq!(report["entitiesWithoutInteractionEvidence"], 2);
    assert!(render_status(&report).contains(coverage));
    // An unknown root is an error, not an empty tree.
    assert!(ripple_text_for(&store, Some("ent:ghost"), false).is_err());
    crate::vfs::remove_dir_all(&dir).ok();
}

// The shape line: nodes per depth, then the fan-out histogram in the bands the
// registry values set. Mirrors docs/frontends/cli.md#jazyk-status.
#[test]
fn the_shape_line_renders_depths_and_the_fan_out_histogram() {
    use crate::limits::{CHILDREN_PER_ENTITY_HARD, CHILDREN_PER_ENTITY_SOFT};
    use crate::model::Entity;
    let (soft, hard) = (
        CHILDREN_PER_ENTITY_SOFT as usize,
        CHILDREN_PER_ENTITY_HARD as usize,
    );
    let empty = Store::default();
    assert_eq!(
        shape_line(&empty),
        format!(
            "shape: 0 nodes per depth; fan-out 2-{}: 0, {}-{}: 0, over {}: 0",
            soft,
            soft + 1,
            hard,
            hard
        )
    );

    // Three roots: one holds two children, one soft plus one, one hard plus one.
    let mut s = Store::default();
    let mut add = |id: &str, parent: Option<&str>| {
        s.graph.entities.insert(
            id.to_string(),
            Entity {
                name: id.to_string(),
                parent: parent.map(String::from),
                ..Default::default()
            },
        );
    };
    for root in ["ent:a", "ent:b", "ent:c"] {
        add(root, None);
    }
    for (root, n) in [("ent:a", 2), ("ent:b", soft + 1), ("ent:c", hard + 1)] {
        for i in 0..n {
            add(&format!("{}-{}", root, i), Some(root));
        }
    }
    assert_eq!(
        shape_line(&s),
        format!(
            "shape: 3 / {} nodes per depth; fan-out 2-{}: 2, {}-{}: 1, over {}: 1",
            2 + soft + 1 + hard + 1,
            soft,
            soft + 1,
            hard,
            hard
        )
    );
    if (soft, hard) == (9, 15) {
        assert_eq!(
            shape_line(&s),
            "shape: 3 / 28 nodes per depth; fan-out 2-9: 2, 10-15: 1, over 15: 1"
        );
    }
}
