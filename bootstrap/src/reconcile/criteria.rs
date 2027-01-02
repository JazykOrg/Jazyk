// The criteria a command needs before its own work: the open `derive-criteria` goals of
// its entities, run through the session loop a build uses. A goal the sessions leave open
// is named with its reason, and the command goes on with the criteria that exist.
// Mirrors docs/consumers/gen.md#command and docs/compiler/goals/derive-criteria.md#readiness.
use super::build_loop::{run_loop, Loop, Work};
use super::*;
use crate::gen::GenSettings;

// What the run did, for the command's report.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CriteriaRun {
    pub sessions: u32,
    // The goals still open, with the reason.
    pub left: Vec<(String, String)>,
}

impl CriteriaRun {
    // One line per goal left open, the first few of a long list.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn lines(&self) -> Vec<String> {
        const SHOWN: usize = 5;
        let mut out: Vec<String> = self
            .left
            .iter()
            .take(SHOWN)
            .map(|(goal, why)| format!("criteria: {goal} stays open: {why}"))
            .collect();
        if self.left.len() > SHOWN {
            out.push(format!(
                "criteria: {} more goals stay open (`jazyk status` counts them)",
                self.left.len() - SHOWN
            ));
        }
        out
    }
}

// Before a generation: the entities it will generate. An entity the run skips owes no
// session.
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub(crate) async fn before_generation(
    proj: &Project,
    out: &Path,
    runner: &dyn crate::runner::SessionRunner,
    build: &crate::control::BuildGuard,
    named: &[String],
    force: bool,
    trace: &Trace,
) -> Result<CriteriaRun, String> {
    let store = Store::load(out);
    let named: BTreeSet<&str> = named.iter().map(|e| store.resolve_id(e)).collect();
    let wanted = |id: &str| named.is_empty() || named.contains(id);
    let entities: BTreeSet<String> = if force {
        let ids = store.graph.entities.keys();
        ids.filter(|id| wanted(id)).cloned().collect()
    } else {
        crate::gen::pending(&store, &GenSettings::resolve(proj))
            .iter()
            .filter_map(|p| p["entity"].as_str())
            .filter(|id| wanted(id))
            .map(String::from)
            .collect()
    };
    let work = work("generate-criteria", out, build, &entities);
    write_criteria(proj, out, runner, work, trace).await
}

// Before a binding: the entities leading the requirements it will bind.
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub(crate) async fn before_binding(
    proj: &Project,
    out: &Path,
    runner: &dyn crate::runner::SessionRunner,
    build: &crate::control::BuildGuard,
    targets: &[String],
    trace: &Trace,
) -> Result<CriteriaRun, String> {
    let store = Store::load(out);
    let targets: BTreeSet<&str> = targets.iter().map(|t| store.resolve_id(t)).collect();
    let entities: BTreeSet<String> = crate::bind::pending(&store, &GenSettings::resolve(proj))
        .iter()
        .filter(|p| {
            targets.is_empty()
                || ["requirement", "entity"]
                    .iter()
                    .any(|k| p[*k].as_str().is_some_and(|id| targets.contains(id)))
        })
        .filter_map(|p| p["entity"].as_str().map(String::from))
        .collect();
    let work = work("bind-criteria", out, build, &entities);
    write_criteria(proj, out, runner, work, trace).await
}

fn work(
    command: &str,
    out: &Path,
    build: &crate::control::BuildGuard,
    entities: &BTreeSet<String>,
) -> Work {
    let goal = |e: &String| goals::goal_id("derive-criteria", e);
    Work {
        key: continuation::key_of(command, out),
        worker: build.token().to_string(),
        only: Some(entities.iter().map(goal).collect()),
    }
}

#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
async fn write_criteria(
    proj: &Project,
    out: &Path,
    runner: &dyn crate::runner::SessionRunner,
    work: Work,
    trace: &Trace,
) -> Result<CriteriaRun, String> {
    let saved = Continuation::load(&work.key, None)?;
    if saved.as_ref().is_some_and(|s| s.result.is_some()) {
        return Ok(CriteriaRun::default());
    }
    let mut store = Store::load(out);
    let (parsed, _) = parse_all(proj);
    store.sync_docs(&parsed);
    // The command that needs the criteria is their release.
    let control = Control {
        generate: "auto".into(),
        ..Control::load(proj, out)
    };
    let left = |store: &Store, run: &SessionsRun| -> Vec<(String, String)> {
        let board = Board::derive_for_selection(store, proj, &control);
        let ids = work.only.iter().flatten().filter(|id| board.open(id));
        ids.map(|id| {
            let why = (run.parked.iter())
                .find(|p| p.goal.id == *id)
                .and_then(|p| p.reason.clone())
                .or_else(|| board.readiness.get(id)?.reason().map(String::from))
                .or_else(|| run.stopped_early.clone())
                .unwrap_or_else(|| "its session ended without finishing it".into());
            (id.clone(), why)
        })
        .collect()
    };
    let lp = Loop {
        proj,
        out,
        trace,
        control: &control,
        bounds: Bounds::default(),
        work: &work,
    };
    if saved.is_none() {
        let board = lp.derive(&store);
        if board.batches.is_empty() {
            return Ok(CriteriaRun {
                sessions: 0,
                left: left(&store, &SessionsRun::default()),
            });
        }
        let ready: usize = board.batches.iter().map(|b| b.goals.len()).sum();
        trace.line(
            "criteria",
            &format!("{ready} entities have requirements without criteria; writing them first"),
        );
    }
    let run = run_loop(&lp, runner, &mut store, None).await;
    if let Some(reason) = run.suspend_reason {
        return Err(reason);
    }
    let still = left(&store, &run);
    let report = finalize(&mut store, proj, run.parked, None, trace);
    if let Some(mut state) = Continuation::load(&work.key, None)? {
        state.result = Some(report);
        state.save(&work.key).await?;
    }
    Ok(CriteriaRun {
        sessions: run.sessions,
        left: still,
    })
}

#[cfg(test)]
mod tests;
