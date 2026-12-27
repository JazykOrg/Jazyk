// The board and causality values: the goal board as the reconciler derives it, the
// next session's prompt, the explanation of a goal or target, and the ripple DAG.
// Target-neutral (docs/frontends/wasm.md#one-api-two-transports).
use crate::project::Project;
use serde_json::{json, Value};
use std::path::Path;
// The board reply: every goal (with its readiness tier), the batches the scheduler
// would form, the counts, the verdict, and the CLI's summary line.
pub fn board_value(proj: &Project, out: &Path) -> Value {
    let board = crate::board::Board::compute(proj, out);
    let mut v = board.answer();
    if let Some(goals) = v["goals"].as_array_mut() {
        for g in goals {
            let tier = g["kind"].as_str().and_then(crate::goals::tier);
            g["tier"] = json!(tier);
        }
    }
    v["verdict"] = json!(board.verdict().to_string());
    v["summary"] = json!(board.summary_line());
    v
}

// The board of a selected build: only the goals in the selection, with readiness and
// batches computed over them alone. Mirrors docs/frontends/gui.md#selected-builds.
pub fn selected_board_value(proj: &Project, out: &Path, body: &Value) -> Result<Value, String> {
    let Some(items) = crate::selection::parse(&body["selection"])? else {
        return Err("send a selection".into());
    };
    crate::selection::validate(proj, &items)?;
    crate::selection::with(items.clone(), || {
        let mut store = crate::store::Store::load(out);
        let (parsed, _) = crate::reconcile::parse_all(proj);
        store.sync_docs_in_memory(&parsed);
        let control = crate::control::Control::load(proj, out);
        let board = crate::board::Board::derive(&store, proj, &control);
        let mut v = board.answer();
        if let Some(goals) = v["goals"].as_array_mut() {
            goals.retain(|g| {
                g["id"]
                    .as_str()
                    .is_some_and(|id| !board.outside.contains(id))
            });
            for g in goals {
                let tier = g["kind"].as_str().and_then(crate::goals::tier);
                g["tier"] = json!(tier);
            }
        }
        v["outside"] = json!(board.outside.len());
        v["selection"] = crate::selection::describe(&store, &items);
        v["verdict"] = json!(board.verdict().to_string());
        v["summary"] = json!(board.summary_line());
        Ok(v)
    })
}

// The next session's prompt exactly as the model receives it, plus the batch's
// toolset and the executor it resolves to. With ?goal=, the batch that goal would
// join. Mirrors docs/frontends/gui.md#api (`GET /api/preview`) and docs/compiler/sessions.md#preview.
pub fn preview_value(proj: &Project, out: &Path, target: &str) -> Value {
    let mut store = crate::store::Store::load(out);
    let (parsed, _) = crate::reconcile::parse_all(proj);
    store.sync_docs_in_memory(&parsed);
    let control = crate::control::Control::load(proj, out);
    let board = crate::board::Board::derive(&store, proj, &control);
    let target = target.trim();
    // ratify and answer goals have no session; preview prints what the human owes.
    if let Some(g) = board.goal(target) {
        if crate::goals::blocked_on_human(&g.kind) {
            let text = board
                .explain(&store, target)
                .unwrap_or_else(|| format!("{} is blocked on the human", target));
            return json!({
                "batch": Value::Null,
                "prompt": text,
                "humanBlocked": true,
                "note": "this goal has no session; a human resolves it",
            });
        }
    }
    // The pane opens before a generate release: a gated goal forms no batch yet, so the
    // batch the release would form is derived as if released and marked `gated`
    // (docs/frontends/gui.md#api, `GET /api/preview`).
    let mut gated = false;
    let released_board;
    let (board, batch) = match find_batch(&board, target) {
        Some(b) => (&board, Some(b)),
        None if !board.gated.is_empty() => {
            let mut released = control.clone();
            released.generate = "auto".into();
            released_board = crate::board::Board::derive(&store, proj, &released);
            let b = find_batch(&released_board, target);
            gated = b.is_some();
            (&released_board, b)
        }
        None => (&board, None),
    };
    let Some(batch) = batch else {
        let note = if target.is_empty() {
            "no ready batch; the board says why".to_string()
        } else {
            format!("no ready batch holds `{}`; the board says why", target)
        };
        return json!({ "batch": Value::Null, "prompt": Value::Null, "note": note });
    };
    let goals: Vec<crate::model::Goal> = batch
        .goals
        .iter()
        .filter_map(|id| board.goal(id))
        .cloned()
        .collect();
    let (loaded, skills) = crate::session::initial_loaded(&store, &goals);
    let mut pb = crate::session::ProjectBlock::compute(&store, &goals, &control.compile)
        .with_lint(&proj.linting);
    pb.batch = batch.id.clone();
    let prompt = crate::session::session_prompt(&store, &goals, &loaded, &skills, &pb);
    let mut kinds: Vec<&str> = Vec::new();
    for g in &goals {
        if !kinds.contains(&g.kind.as_str()) {
            kinds.push(&g.kind);
        }
    }
    let toolset = crate::tools::toolset_for_kinds(&kinds);
    let executor = resolve_executor_name(proj, &goals);
    let mut v = json!({
        "batch": board.batch_json(batch),
        "prompt": prompt,
        "toolset": toolset,
        "gated": gated,
    });
    if gated {
        v["note"] = json!("awaiting release: this is the batch the release forms");
    }
    match executor {
        Ok(name) => v["executor"] = json!(name),
        Err(e) => v["executorError"] = json!(e),
    }
    v
}

// The batch a preview target names: the first ready one for an empty target,
// else the batch whose id, goal id, or goal target matches.
fn find_batch<'a>(board: &'a crate::board::Board, target: &str) -> Option<&'a crate::board::Batch> {
    if target.is_empty() {
        return board.batches.first();
    }
    board.batches.iter().find(|b| {
        b.id == target
            || b.goals
                .iter()
                .any(|id| id == target || board.goal(id).is_some_and(|g| g.target == target))
    })
}

// The agent profile the batch's first goal resolves to, by the executor ladder.
// The browser backend has exactly one executor, itself.
#[cfg(not(target_arch = "wasm32"))]
fn resolve_executor_name(proj: &Project, goals: &[crate::model::Goal]) -> Result<String, String> {
    if crate::vfs::is_scoped() {
        return Ok("host-injected".into());
    }
    let Some(g) = goals.first() else {
        return Err("empty batch".into());
    };
    let global_acp = crate::project::load_global_acp();
    let global_execs = crate::project::load_global_executors();
    crate::acp::config::resolve_executor(
        None,
        &g.kind,
        &g.class,
        &proj.acp,
        &proj.executors,
        &global_acp,
        &global_execs,
        |n| crate::sys::env_var(n).ok(),
    )
    .map(|a| a.name)
}

// A goal: its change, cause, readiness, blockers. A node or section: the cone of
// goals a change to it would open. The same rendering as `jazyk explain`.
pub fn explain_value(proj: &Project, out: &Path, target: &str) -> Option<Value> {
    let mut store = crate::store::Store::load(out);
    let (parsed, _) = crate::reconcile::parse_all(proj);
    store.sync_docs_in_memory(&parsed);
    let control = crate::control::Control::load(proj, out);
    let board = crate::board::Board::derive(&store, proj, &control);
    let goal = board.goal(target).map(|g| {
        let mut v = board.goal_json(g);
        v["tier"] = json!(crate::goals::tier(&g.kind));
        v
    });
    board
        .explain(&store, target)
        .map(|text| json!({ "target": target, "text": text, "goal": goal }))
}

// The causality DAG over the journal, forward from a generation or the last cascade
// that touched a target; `back` walks causes instead. A generation's DAG doubles as
// the whole-build report.
pub fn ripple_value(out: &Path, root: &str, back: bool) -> Option<Value> {
    let store = crate::store::Store::load(out);
    crate::reconcile::ripple(&store, root, back).map(|tree| {
        let text = crate::reconcile::render_ripple(&tree);
        json!({ "root": root, "back": back, "tree": tree, "text": text })
    })
}

#[cfg(target_arch = "wasm32")]
fn resolve_executor_name(_proj: &Project, _goals: &[crate::model::Goal]) -> Result<String, String> {
    Ok("in-page".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_project(name: &str) -> (Project, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "jazyk-gui-board-{}-{}",
            name,
            crate::sys::process_id()
        ));
        crate::vfs::remove_dir_all(&root).ok();
        crate::vfs::create_dir_all(root.join("docs")).unwrap();
        crate::vfs::write(
            root.join("docs/a.md"),
            "# Shop\n\nThe shop stores orders. An order holds items.\n",
        )
        .unwrap();
        let out = root.join(".jazyk");
        let proj = Project {
            root: root.clone(),
            docs_glob: vec!["docs/**/*.md".into()],
            out: out.clone(),
            ..Default::default()
        };
        (proj, out)
    }

    // The board endpoint's shape: goals with readiness and tier, batches, counts,
    // verdict, and the summary line, derived from disk with no LLM call.
    #[test]
    fn board_value_shapes_goals_counts_and_verdict() {
        let (proj, out) = temp_project("shape");
        let v = board_value(&proj, &out);
        let goals = v["goals"].as_array().expect("goals array");
        assert!(!goals.is_empty(), "an unprocessed section derives a goal");
        let g = goals
            .iter()
            .find(|g| g["kind"] == "reconcile-section")
            .expect("a reconcile-section goal");
        for key in [
            "id", "kind", "target", "class", "state", "ready", "gated", "tier",
        ] {
            assert!(!g[key].is_null() || key == "tier", "goal carries {}", key);
        }
        assert_eq!(g["tier"], json!(1));
        assert!(v["counts"]["by_kind"].is_object());
        assert!(v["verdict"].is_string());
        assert!(v["summary"].as_str().unwrap().starts_with("compile:"));
        assert!(v["batches"].is_array());
        crate::vfs::remove_dir_all(&proj.root).ok();
    }

    // Reading waits for no release, so its batch has a preview at once. A goal of the
    // generate stage forms no batch before its release; the preview still shows the batch
    // the release would form, marked gated, so the click has a prompt to show
    // (docs/frontends/gui.md#api, `GET /api/preview`).
    #[test]
    fn preview_value_shows_the_gated_batch_before_a_release() {
        use crate::model::{Coverage, Entity, Requirement, SourceRef};
        use crate::store::Store;
        let (mut proj, out) = temp_project("gated");
        // Only a project with a deliverable has a generate stage.
        proj.gen_deliverable = Some("src".into());
        assert_eq!(crate::control::Control::load(&proj, &out).compile, "manual");
        let v = preview_value(&proj, &out, "");
        assert_eq!(v["gated"], json!(false), "{v}");
        assert!(v["prompt"].as_str().expect("a prompt").contains("## Goals"));

        let mut store = Store::load(&out);
        store.sync_docs(&crate::reconcile::parse_all(&proj).0);
        let source = |quote: &str| SourceRef {
            doc: "docs/a.md".into(),
            section: "/shop".into(),
            quote: quote.into(),
        };
        let order = Entity {
            name: "Order".into(),
            mentions: vec![source("An order holds items.")],
            ..Default::default()
        };
        store.graph.entities.insert("ent:order".into(), order);
        let holds = Requirement {
            statement: "An Order holds items.".into(),
            entities: vec!["ent:order".into()],
            sources: vec![source("An order holds items.")],
            ..Default::default()
        };
        store.graph.requirements.insert("req:order-1".into(), holds);
        let read = Coverage {
            state: "covered".into(),
            note: None,
            claimed_by: None,
        };
        let doc = store.docs.get_mut("docs/a.md").unwrap();
        doc.coverage.insert("/shop".into(), read);
        store.save_for_test();
        let v = preview_value(&proj, &out, "g:derive-criteria:ent:order");
        assert_eq!(v["gated"], json!(true), "{v}");
        assert!(v["batch"]["id"]
            .as_str()
            .unwrap_or_default()
            .starts_with('b'));
        assert!(v["prompt"].as_str().expect("a prompt").contains("## Goals"));
        assert!(v["note"].as_str().unwrap().contains("awaiting release"));
        crate::vfs::remove_dir_all(&proj.root).ok();
    }

    // A preview names the batch, assembles the prompt, and lists the toolset,
    // without spending anything.
    #[test]
    fn preview_value_assembles_a_prompt_for_the_first_batch() {
        let (proj, out) = temp_project("preview");
        // Auto mode so nothing is gated behind a release.
        let mut control = crate::control::Control::load(&proj, &out);
        control.compile = "auto".into();
        control.save(&out);
        let v = preview_value(&proj, &out, "");
        assert!(v["batch"]["id"]
            .as_str()
            .unwrap_or_default()
            .starts_with('b'));
        let prompt = v["prompt"].as_str().expect("a prompt");
        assert!(prompt.contains("## Goals"), "the goals block is present");
        assert!(prompt.contains("## Loaded"), "the loaded block is present");
        let toolset: Vec<&str> = v["toolset"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t.as_str())
            .collect();
        assert!(toolset.contains(&"done"));
        assert!(toolset.contains(&"load"));
        crate::vfs::remove_dir_all(&proj.root).ok();
    }
}
