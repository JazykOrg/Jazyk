// The build loop: the build entry points, the session loop, the deterministic tail,
// and the dead-endpoint breaker.
use super::*;
use std::collections::{HashMap, HashSet};

#[cfg(not(target_arch = "wasm32"))]
mod concurrent;

// A status write the build loop makes, its refusal traced (the store already reports it
// on stderr). Returns the refusal. Mirrors docs/compiler/graph.md#concurrency.
fn write_status_traced(s: &mut Store, what: &str, trace: &Trace) -> Option<String> {
    let why = s.write_status(what).err()?;
    trace.line("build", &format!("{} not saved: {}", what, why));
    Some(why)
}

// Apply what a derivation learned to the store: records whose evidence lapsed, failed
// entries whose subject changed again, parked entries whose target is gone.
fn absorb_derivation(store: &mut Store, board: &Board) {
    store.clear_changes(&board.lapsed);
    if !board.reopened.is_empty()
        || !board.dropped_parked.is_empty()
        || !board.dropped_failed.is_empty()
    {
        let named = |ids: &[String]| ids.iter().cloned().collect::<HashSet<String>>();
        let (reopened, dropped) = (named(&board.reopened), named(&board.dropped_failed));
        let gone = |id: &String| reopened.contains(id) || dropped.contains(id);
        store.status.failed.retain(|f| !gone(&f.goal.id));
        let dropped = named(&board.dropped_parked);
        store
            .status
            .parked
            .retain(|p| !dropped.contains(&p.goal.id));
        // A refusal is reported on stderr; the next derivation lapses the same goals.
        store.write_status("absorb derivation").ok();
    }
}

fn reload(store: &mut Store, out: &Path, proj: &Project) {
    *store = Store::load(out);
    let (parsed, _) = parse_all(proj);
    store.sync_docs(&parsed);
}

#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub async fn compile(proj: &Project, llm: &Llm, out: &Path, trace: &Trace) -> BuildReport {
    compile_with(proj, llm, out, trace, Bounds::default()).await
}

// What its command allows a build. Mirrors docs/frontends/cli.md#jazyk-compile.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bounds {
    // `--sessions`: at most that many, then an honest incomplete, so a project advances one
    // batch at a time.
    pub sessions: Option<usize>,
    // `--no-backlog`: only the goals that read the documents.
    pub no_backlog: bool,
}

#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub async fn compile_with(
    proj: &Project,
    llm: &Llm,
    out: &Path,
    trace: &Trace,
    bounds: Bounds,
) -> BuildReport {
    let refused = |e: String| {
        trace.line("build", &format!("build refused: {}", e));
        BuildReport {
            verdict: "incomplete".into(),
            errors: 1,
            ..Default::default()
        }
    };
    // A store of a newer version is refused before the lease, the runner, or any file
    // write (docs/compiler/graph.md#store-version).
    if let Some(why) = crate::store::newer_store(out) {
        return refused(why);
    }
    // The control plane's build contract: one coarse lease for the run, refused while
    // an agent is mid-task, and the run itself is an approval in manual mode.
    let _build = match crate::control::begin_internal_build(proj, out, "compile") {
        Ok(g) => g,
        Err(e) => return refused(e),
    };
    // Every session runs against a runner: natively an ACP worker session against the
    // configured agent, whose process lives for the run and spawns on the first
    // session; in a browser tab the loop in this same module
    // (docs/frontends/wasm.md#sessions).
    #[cfg(not(target_arch = "wasm32"))]
    let runner: Box<dyn crate::runner::SessionRunner> = if crate::vfs::is_scoped() {
        match crate::inprocess::InProcessRunner::start(proj, llm, out) {
            Ok(r) => Box::new(r),
            Err(e) => return refused(e),
        }
    } else {
        match crate::acp::runner::AcpRunner::start(proj, llm, out) {
            Ok(r) => Box::new(r),
            Err(e) => return refused(e),
        }
    };
    #[cfg(target_arch = "wasm32")]
    let runner: Box<dyn crate::runner::SessionRunner> =
        match crate::inprocess::InProcessRunner::start(proj, llm, out) {
            Ok(r) => Box::new(r),
            Err(e) => return refused(e),
        };
    compile_under(proj, out, trace, bounds, runner.as_ref(), _build).await
}

// A build with its lease held and its runner chosen: the rest of `compile_with`, and
// what a test drives with a scripted runner (docs/compiler/sessions.md#execution).
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub(crate) async fn compile_under(
    proj: &Project,
    out: &Path,
    trace: &Trace,
    bounds: Bounds,
    runner: &dyn crate::runner::SessionRunner,
    _build: crate::control::BuildGuard,
) -> BuildReport {
    runner.set_build_token(Some(_build.token().to_owned()));
    trace.line("build", &format!("agent: {}", runner.agent_name()));
    let began = crate::verify::now_iso();

    let command_key = continuation::key(out);
    let saved = match Continuation::load(&command_key, bounds.sessions) {
        Ok(saved) => saved,
        Err(reason) => return suspended_build(reason, 0, 0, 0, 0),
    };
    if let Some(result) = saved.as_ref().and_then(|state| state.result.as_ref()) {
        return result.clone();
    }
    let resuming = saved.is_some();
    // A store of a newer version stops the build before it writes any file or runs any
    // session (docs/compiler/graph.md#store-version).
    if let Some(why) = crate::store::newer_store(out) {
        trace.line("build", &why);
        return suspended_build(why, 0, 0, 0, 0);
    }

    // Every build keeps the generated ignore file current
    // (docs/compiler/document-sets.md#persistence-and-identity).
    if let Err(e) = crate::document_sets::ensure_ignore(&proj.root) {
        trace.line("build", &format!("cannot write .jazyk/.gitignore: {}", e));
    }
    // Logs past retention go when a build starts (docs/compiler/jazyk-folder.md#logs).
    crate::logs::prune(out);
    // The merge driver `.jazyk/.gitattributes` names is registered
    // (docs/compiler/jazyk-folder.md#gitattributes).
    crate::document_sets::register_merge_driver(&proj.root);
    let mut store = Store::open_for_build(out);
    let found = store.status.generation;
    if !resuming {
        // The build's own cost entry opens empty; it clears the latest builds' entries
        // only when no other build runs on the set (docs/compiler/graph.md#storage-layout).
        let alone = !crate::control::builds(out)
            .iter()
            .any(|l| l.worker != _build.token());
        if let Err(why) = store.write_status_costs(
            "build opening",
            Some((_build.token(), &Costs::default())),
            alone,
            0,
        ) {
            trace.line("build", &format!("build opening not saved: {}", why));
        }
    }
    let (parsed, _links) = parse_all(proj);
    if !resuming {
        store.sync_docs(&parsed);
    }
    // Stamp the documents matching the project roots, so commits with no Project at
    // hand (edits, answers, MCP sessions) order documents by the same link levels.
    // Mirrors docs/compiler/graph.md#storage-layout.
    if !resuming {
        store.status.roots = store
            .docs
            .keys()
            .filter(|d| proj.is_root_file(d))
            .cloned()
            .collect();
        write_status_traced(&mut store, "build roots", trace);
        sweep(&mut store, trace);
    }
    trace.line("build", &graph_line(&store, found));
    // A typed command is an approval (docs/compiler/control-plane.md#modes-and-releases):
    // record the compile release so manual mode gates nothing this run asked for.
    crate::control::release(proj, out, Some("compile"));
    let mut control = Control::load(proj, out);
    crate::control::ask_for_sections(&mut control.released, &store);
    // The build's own progress file, beside any other build's on this set; it goes
    // when the build ends (docs/compiler/graph.md#a-builds-progress).
    let mut record = crate::control::RunRecord::start(out, _build.token(), _build.stage());
    let run = run_sessions_recorded(
        proj,
        out,
        trace,
        bounds,
        runner,
        &mut store,
        &parsed,
        &control,
        Some(&mut record),
    )
    .await;
    if let Some(reason) = run.suspend_reason {
        return suspended_build(
            reason,
            run.derived,
            run.sessions,
            run.applied,
            run.costs.tokens,
        );
    }
    let mut report = finalize(
        &mut store,
        proj,
        run.parked,
        Some((_build.token(), &run.costs)),
        trace,
    );
    // A standalone build sweeps under its own lease; a workflow sweeps once at its end.
    // A cancelled build leaves the task list as its sessions left it.
    if !crate::task_runtime::sweep_deferred() && !trace.is_cancelled() {
        report.retired_tasks = sweep_tasks(proj, &_build, trace);
    }
    report.goals = run.derived;
    report.sessions = run.sessions;
    report.applied = run.applied;
    report.stopped_early = run.stopped_early;
    report.out_of_sessions = run.out_of_sessions;
    report.feedback = crate::feedback::of_batches(out, &run.batches, &began);
    if !trace.is_cancelled() {
        let asked = asked_so_far(&control, &store, proj, out);
        report.later = left_to_the_next(&store, proj, &asked, trace);
    }
    if let Some(mut state) = match Continuation::load(&command_key, bounds.sessions) {
        Ok(state) => state,
        Err(reason) => {
            return suspended_build(
                reason,
                run.derived,
                run.sessions,
                run.applied,
                run.costs.tokens,
            )
        }
    } {
        state.result = Some(report.clone());
        if let Err(reason) = state.save(&command_key).await {
            return suspended_build(
                reason,
                run.derived,
                run.sessions,
                run.applied,
                run.costs.tokens,
            );
        }
    }
    report
}

fn suspended_build(
    reason: String,
    goals: usize,
    sessions: u32,
    applied: usize,
    tokens: u64,
) -> BuildReport {
    BuildReport {
        verdict: "suspended".into(),
        goals,
        sessions,
        applied,
        tokens,
        suspend_reason: Some(reason),
        ..Default::default()
    }
}

// The releases a running build works under: its own, the generate release as its commits carried
// it, and what a widened selection asked for. A document that got anchors to place since the
// build started is the next one's as a whole.
// Mirrors docs/compiler/compilation.md#a-build.
fn asked_so_far(control: &Control, store: &Store, proj: &Project, out: &Path) -> Control {
    let mut control = control.clone();
    let now = Control::load(proj, out).released;
    let released = &mut control.released;
    released.generate = released.generate.max(now.generate);
    if crate::selection::current().is_some() {
        released.compile = now.compile;
        released.sections.extend(now.sections);
    }
    let placing = (store.status.changes.iter())
        .filter(|c| c.kind == crate::store::CHANGE_ALIGNMENT_PENDING)
        .map(|c| c.subject.as_str());
    let later: BTreeSet<&str> = placing
        .filter(|doc| !crate::control::covers(released, store, doc, doc))
        .collect();
    released.sections.retain(|at, _| {
        let doc = at.split_once('#').map_or(at.as_str(), |(doc, _)| doc);
        !later.contains(doc)
    });
    control
}

// Say what a build left to the next one, because it was saved while the build ran. Answers with
// the goals that read it. Mirrors docs/compiler/compilation.md#a-build.
fn left_to_the_next(store: &Store, proj: &Project, asked: &Control, trace: &Trace) -> Vec<String> {
    const NAMED: usize = 3;
    let goals = Board::left_to_ask_for(store, proj, asked);
    let docs = goals
        .iter()
        .filter_map(|g| crate::board::target_doc(&g.target));
    let docs: Vec<String> = docs.collect::<BTreeSet<_>>().into_iter().collect();
    if !docs.is_empty() {
        let more = match docs.len().saturating_sub(NAMED) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let named = docs[..docs.len().min(NAMED)].join(", ");
        let why = format!("changed while this build ran, so the next one reads it: {named}{more}");
        trace.line("build", &why);
    }
    goals.into_iter().map(|g| g.id).collect()
}

// What the session loop leaves for the tail: the goals the board derived when the
// build opened, the sessions run, the mutations applied, the spend, the goals parked
// along the way, and why it stopped before the open goals ran out.
#[derive(Default)]
pub(crate) struct SessionsRun {
    pub derived: usize,
    pub sessions: u32,
    pub applied: usize,
    pub costs: Costs,
    pub parked: Vec<ParkedGoal>,
    pub stopped_early: Option<String>,
    // The `--sessions` count is why, and no failing endpoint.
    pub out_of_sessions: bool,
    // The ids of the batches it opened.
    pub batches: BTreeSet<String>,
    pub suspend_reason: Option<String>,
}

use crate::control::InFlightBatch;
use crate::runner::SessionReport;

// The tallies of one build's session loop. A resumable build keeps them in its command
// continuation between sessions, so a resumed build counts on where it stopped.
#[derive(Default)]
pub(super) struct Tally {
    pub derived_ids: BTreeSet<String>,
    pub sessions: u32,
    pub applied: usize,
    pub costs: Costs,
    pub attempts: BTreeMap<String, u32>,
    pub parked: Vec<ParkedGoal>,
    pub parked_ids: BTreeSet<String>,
    pub known: BTreeSet<String>,
    pub resolved_changes: BTreeMap<String, serde_json::Value>,
    pub cycles: BTreeMap<String, (serde_json::Value, u32)>,
    pub dead_endpoint: usize,
    pub endpoint_error: String,
    // Why no further session opens, once a budget is spent.
    pub stopped_early: Option<String>,
    // The goals of each batch the build opened, by batch id.
    pub opened: BTreeMap<String, Vec<String>>,
}

impl Tally {
    fn take(saved: &mut Continuation) -> Tally {
        Tally {
            derived_ids: std::mem::take(&mut saved.derived_ids),
            sessions: saved.sessions,
            applied: saved.applied,
            costs: std::mem::take(&mut saved.costs),
            attempts: std::mem::take(&mut saved.attempts),
            parked: std::mem::take(&mut saved.parked),
            parked_ids: std::mem::take(&mut saved.parked_ids),
            known: std::mem::take(&mut saved.known),
            resolved_changes: std::mem::take(&mut saved.resolved_changes),
            cycles: std::mem::take(&mut saved.cycles),
            dead_endpoint: saved.dead_endpoint,
            endpoint_error: std::mem::take(&mut saved.endpoint_error),
            stopped_early: saved.stopped_early.take(),
            opened: std::mem::take(&mut saved.opened),
        }
    }

    fn put(&self, saved: &mut Continuation) {
        saved.derived_ids = self.derived_ids.clone();
        saved.sessions = self.sessions;
        saved.applied = self.applied;
        saved.costs = self.costs.clone();
        saved.attempts = self.attempts.clone();
        saved.parked = self.parked.clone();
        saved.parked_ids = self.parked_ids.clone();
        saved.known = self.known.clone();
        saved.resolved_changes = self.resolved_changes.clone();
        saved.cycles = self.cycles.clone();
        saved.dead_endpoint = self.dead_endpoint;
        saved.endpoint_error = self.endpoint_error.clone();
        saved.stopped_early = self.stopped_early.clone();
        saved.opened = self.opened.clone();
    }

    // An id names one batch of a build. A board derived again at the same generation counts
    // from one, so a retry gets its id back here, and another batch gets a free one.
    // Mirrors docs/compiler/reconciler.md#batching.
    fn name(&self, board: &Board, batches: &mut [crate::board::Batch]) {
        let goals = |ids: &[String]| ids.iter().cloned().collect::<BTreeSet<_>>();
        let now = format!("b{}-", board.generation);
        let earlier = self.opened.iter().filter(|(id, _)| id.starts_with(&now));
        let earlier: Vec<_> = earlier.map(|(id, ids)| (id, goals(ids))).collect();
        let mut taken = board.held_batches.clone();
        taken.extend(earlier.iter().map(|(id, _)| (*id).clone()));
        for batch in batches {
            let mine = goals(&batch.goals);
            if let Some((id, _)) = earlier.iter().find(|(_, theirs)| *theirs == mine) {
                batch.id = (*id).clone();
                continue;
            }
            let mut n = 0;
            while !taken.insert(batch.id.clone()) {
                n += 1;
                batch.id = format!("{now}{n}");
            }
        }
    }

    // The run file's view of the build: its sessions, spend, and parks.
    fn record(
        &self,
        record: &mut Option<&mut crate::control::RunRecord>,
        in_flight: Vec<InFlightBatch>,
    ) {
        if let Some(r) = record.as_mut() {
            r.update(self.sessions, self.costs.tokens, in_flight, &self.parked);
        }
    }
}

// The run file's line for one batch in flight.
fn in_flight_line(active: &ActiveBatch) -> InFlightBatch {
    InFlightBatch::new(
        &active.run.id,
        active.run.goal_ids(),
        active.run.executor.clone(),
        &active.class,
        active.tier,
    )
}

// The part of the board a session loop works: the whole board for a build, the named
// goals for a command that needs them first.
pub(super) struct Work {
    // The name a resumable run saves its progress under.
    pub key: String,
    // The worker id its sessions' servings use too: the running command's token.
    pub worker: String,
    pub only: Option<BTreeSet<String>>,
}

// What every step of the session loop reads: the project, the set, the trace, the
// control plane, what its command allows, and the part of the board it works.
pub(super) struct Loop<'a> {
    pub proj: &'a Project,
    pub out: &'a Path,
    pub trace: &'a Trace,
    pub control: &'a Control,
    pub bounds: Bounds,
    pub work: &'a Work,
}

impl Loop<'_> {
    // The board the loop takes batches from, limited to the goals the loop works.
    pub(super) fn derive(&self, store: &Store) -> Board {
        let control = asked_so_far(self.control, store, self.proj, self.out);
        let mut board = Board::derive(store, self.proj, &control);
        // Text saved since the start is the next build's.
        // Mirrors docs/compiler/compilation.md#a-build.
        if self.is_partial() || !board.unasked.is_empty() {
            let only = self.work.only.as_ref();
            let works = |g: &&Goal| {
                !board.unasked.contains(&g.id)
                    && only.is_none_or(|only| only.contains(&g.id))
                    && (!self.bounds.no_backlog || goals::is_extraction(&g.kind))
            };
            let works = board.goals.iter().filter(works);
            let works: BTreeSet<String> = works.map(|g| g.id.clone()).collect();
            board.focus(&works, store, self.proj);
        }
        board
    }

    // Whether its command or its caller leaves goals of the board aside.
    fn is_partial(&self) -> bool {
        self.work.only.is_some() || self.bounds.no_backlog
    }

    // The session cap: the `--sessions` count, or the build cap over the goals derived
    // so far. Mirrors docs/compiler/sessions.md#budgets.
    fn cap(&self, t: &Tally) -> usize {
        self.bounds.sessions.unwrap_or(
            crate::limits::BUILD_SESSION_FACTOR * t.derived_ids.len()
                + crate::limits::BUILD_SESSION_FLOOR,
        )
    }

    // A selection widened since the last derivation applies from here on.
    fn widen(&self, store: &Store, board: &mut Board) {
        if let Some(handle) = crate::selection::handle() {
            let widened = handle.take_widened();
            if !widened.is_empty() {
                for added in &widened {
                    self.trace.event(TraceEvent::Selection {
                        label: "build".into(),
                        added: if added.is_empty() {
                            serde_json::Value::Null
                        } else {
                            json!(added)
                        },
                        selection: json!(handle.items()),
                    });
                }
                crate::control::release(self.proj, self.out, Some("compile"));
                *board = self.derive(store);
            }
        }
    }

    // The batches the loop may open next, in the order it prefers them: a GC burst
    // first, unless the cap is tight, when compile outranks GC and GC waits. A graph-only
    // build leaves the work a generation asks for: the criteria and the ledger.
    // Mirrors docs/compiler/reconciler.md#scheduling.
    fn candidates(&self, board: &Board, t: &Tally) -> Vec<crate::board::Batch> {
        let runnable = |b: &crate::board::Batch| {
            !crate::workflow::graph_only()
                || b.goals.iter().all(|id| {
                    board
                        .goal(id)
                        .is_some_and(|g| !crate::board::on_request(&g.kind))
                })
        };
        let compile: Vec<crate::board::Batch> = board
            .batches
            .iter()
            .filter(|b| b.class == goals::Class::Compile && runnable(b))
            .cloned()
            .collect();
        let gc = board
            .batches
            .iter()
            .filter(|b| b.class == goals::Class::Gc && runnable(b))
            .cloned();
        let remaining = self.cap(t).saturating_sub(t.sessions as usize);
        let mut next = if remaining <= compile.len() {
            compile
        } else {
            gc.chain(compile).collect()
        };
        t.name(board, &mut next);
        next
    }

    // The batch to open, with the small ones after it when its agent takes them. What a
    // session left open comes back in the batches the board forms, so a batch that was too
    // much for one session is smaller the next time.
    // Mirrors docs/compiler/reconciler.md#small-batches.
    fn join(
        &self,
        t: &Tally,
        runner: &dyn crate::runner::SessionRunner,
        store: &Store,
        board: &Board,
        batches: &[crate::board::Batch],
        apart: &dyn Fn(&crate::board::Batch) -> bool,
    ) -> Option<crate::board::Batch> {
        let (first, others) = batches.split_first()?;
        if !runner.joins_small(&batch_run(board, first)) {
            return Some(first.clone());
        }
        let tried = |b: &crate::board::Batch| b.goals.iter().any(|g| t.attempts.contains_key(g));
        let apart = |b: &crate::board::Batch| tried(b) || apart(b);
        Some(board.joined(store, first, others.to_vec(), true, &apart).0)
    }

    fn exhausted(&self, t: &Tally) -> bool {
        t.sessions as usize >= self.cap(t) || t.dead_endpoint >= crate::limits::ENDPOINT_BREAKER
    }

    // A spent budget ends the loop. The goals it did not reach stay open, and the reason is
    // said once. Mirrors docs/compiler/reconciler.md#a-build-that-stops-early.
    fn exhaust(&self, t: &mut Tally, board: &Board) {
        let cap = self.cap(t);
        let reason = if t.dead_endpoint >= crate::limits::ENDPOINT_BREAKER {
            format!("the endpoint answers only errors ({})", t.endpoint_error)
        } else if self.bounds.sessions.is_some() {
            format!("the session limit of {} (--sessions) ran out", cap)
        } else {
            format!("the build cap of {} sessions ran out", cap)
        };
        let mut left = board.selected_open_goals();
        left.retain(|g| !t.parked_ids.contains(&g.id));
        let backlog = match left.iter().any(|g| goals::is_extraction(&g.kind)) {
            true => "",
            false => ", all of them backlog",
        };
        let left = left.len();
        self.trace.line(
            "build",
            &format!("stopped early: {reason}; {left} goals stay open{backlog}"),
        );
        t.stopped_early = Some(reason);
    }

    // Open one batch: the graph as it sees it, its trace events, and the run its
    // session gets, at the generation it starts from.
    fn open(
        &self,
        t: &mut Tally,
        runner: &dyn crate::runner::SessionRunner,
        store: &Store,
        board: &Board,
        batch: &crate::board::Batch,
    ) -> ActiveBatch {
        t.sessions += 1;
        t.opened.insert(batch.id.clone(), batch.goals.clone());
        // The graph as this batch sees it, for replays (docs/compiler/sessions.md#snapshots).
        crate::store::snapshot_graph(self.out, &batch.id);
        self.trace.event(TraceEvent::BatchStart {
            label: batch.id.clone(),
            class: batch.class.name().into(),
            tier: batch.tier,
            goals: batch
                .goals
                .iter()
                .filter_map(|id| board.goal(id))
                .map(|g| json!({"id": g.id, "kind": g.kind, "target": g.target}))
                .collect(),
            executor: batch.executor.clone(),
        });
        if batch.class == goals::Class::Gc {
            for g in batch.goals.iter().filter_map(|id| board.goal(id)) {
                let (count, limit, what) = burst_measure(g);
                self.trace.event(TraceEvent::GcBurst {
                    label: batch.id.clone(),
                    goal_kind: g.kind.clone(),
                    target: g.target.clone(),
                    count,
                    limit,
                    detail: what,
                });
            }
        }
        let generation = crate::store::read_generation(self.out);
        let mut run = batch_run(board, batch);
        if runner.reads_prompt() {
            // The batch was cut from this board over this graph, so nobody derives them again.
            let (goals, mode) = (&board.goals, &self.control.compile);
            let block = crate::session::ProjectBlock::from_goals(store, goals, &run.goals, mode);
            let prompt = crate::runner::render_prompt(self.proj, store, &run, block);
            run.prompt = Some(prompt);
        }
        // One session per batch: the runner resolves the executor, ships the
        // assembled prompt, and the serving commits under its own gates.
        ActiveBatch {
            records: batch
                .goals
                .iter()
                .map(|id| (id.clone(), board.records_of(id)))
                .collect(),
            run,
            class: batch.class.name().into(),
            tier: batch.tier,
            generation,
            report: None,
        }
    }

    // Fold one finished session into the build: its spend, the breaker, the store
    // catching up with its commits, and each of its goals resolved, failed, retried,
    // or parked; then the reopen cycles and the goals its commits opened. With
    // `own_entries`, other sessions of this build committed beside it, so only the
    // journal entries of this batch take its spend and its opened goals go to the
    // entry that caused them. Mirrors docs/compiler/reconciler.md#scheduling.
    fn settle(
        &self,
        t: &mut Tally,
        store: &mut Store,
        board: &mut Board,
        active: &ActiveBatch,
        report: &SessionReport,
        own_entries: bool,
    ) -> u64 {
        let (proj, out, trace) = (self.proj, self.out, self.trace);
        let batch_id = active.run.id.clone();
        let batch_goals = active.run.goal_ids();
        let gen_before = active.generation;
        t.applied += report.applied;
        t.costs
            .charge(&active.run.kind(), &active.run.class(), report.tokens);
        t.costs.unmeasured += u64::from(report.unmeasured());
        if let Some(model) = &report.model {
            t.costs.charge_model(model, report.tokens);
        }
        // Count consecutive failures that spent nothing: an endpoint answering
        // only errors, not sessions worth retrying. Any success or any spend
        // resets the streak. Mirrors docs/compiler/reconciler.md#escalation.
        let endpoint_down;
        (t.dead_endpoint, endpoint_down) =
            breaker_step(t.dead_endpoint, report.tokens, report.failed.as_deref());
        if endpoint_down {
            if let Some(e) = report.failed.as_ref() {
                t.endpoint_error = e.clone();
            }
        }
        if let Some(e) = report.failed.clone().filter(|_| !trace.is_cancelled()) {
            trace.event(TraceEvent::SessionFailed {
                label: batch_id.clone(),
                goals: batch_goals.clone(),
                attempt: t.attempts.get(&batch_goals[0]).copied().unwrap_or(0) + 1,
                error: e,
            });
        } else if report.applied == 0 {
            trace.line(&batch_id, "no mutations staged");
        }
        // The session's commits live on disk; the store catches up, the sweep runs, the
        // board re-derives, and the goals the commit opened are recorded on its entry.
        // The turn's measured spend lands on the entries it wrote: the commit itself
        // happened inside the serving, before the cost was known
        // (docs/compiler/graph.md#journal).
        crate::store::Store::stamp_tokens_of(
            out,
            gen_before,
            crate::store::read_generation(out),
            report.tokens,
            report.cached,
            report.model.as_deref(),
            own_entries.then_some(batch_goals.as_slice()),
        );
        reload(store, out, proj);
        sweep(store, trace);
        crate::derive::record_ledger_stale(store, &crate::gen::GenSettings::resolve(proj));
        *board = self.derive(store);
        absorb_derivation(store, board);
        // Whether a record went that a goal of this board still stands on. No goal stands on
        // a lapsed one.
        let mut moved = false;
        let gen_after = crate::store::read_generation(out);
        // Only the entries this session wrote (docs/compiler/graph.md#journal).
        let written = goals::read_journal_range(out, gen_before, gen_after);
        let resolved_in_journal: BTreeMap<String, String> = written
            .iter()
            .flat_map(|e| {
                e.resolved_goals
                    .iter()
                    .map(|r| (r.goal.clone(), r.justification.clone()))
            })
            .collect();
        for id in &batch_goals {
            let still_open = board.open(id);
            let resolved = resolved_in_journal.contains_key(id);
            // A pair the commit sent back to waiting under the cap is unresolved,
            // not gone: its records stand and it opens again when a slot frees.
            // Mirrors docs/compiler/reconciler.md#pairs.
            if !still_open && !resolved && board.waiting.contains_key(id) {
                trace.event(TraceEvent::Goal {
                    label: batch_id.clone(),
                    goal: id.clone(),
                    event: "waiting".into(),
                    cause: None,
                    justification: None,
                    reason: Some("sent back to waiting under the pair degree cap".into()),
                });
                *t.attempts.entry(id.clone()).or_insert(0) += 1;
                continue;
            }
            if !still_open || resolved {
                let justification = resolved_in_journal
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| "the goal no longer derives".into());
                trace.event(TraceEvent::Goal {
                    label: batch_id.clone(),
                    goal: id.clone(),
                    event: "resolved".into(),
                    cause: None,
                    justification: Some(justification),
                    reason: None,
                });
                // The commit cleared them already, as a rule.
                let ids = active.records.get(id).cloned().unwrap_or_default();
                moved |= store.clear_resolved(&ids);
                if let Some(g) = active.run.goals.iter().find(|goal| goal.id == *id) {
                    t.resolved_changes.insert(id.clone(), g.change.clone());
                }
                // Resolving a parked goal clears its entry with its record; the
                // tail only adds and replaces. Mirrors docs/compiler/reconciler.md#parked-and-failed.
                store.status.parked.retain(|p| p.goal.id != *id);
                t.attempts.remove(id);
                continue;
            }
            if let Some(GoalState::Failed { reason }) = board.goal(id).map(|g| g.state.clone()) {
                trace.event(TraceEvent::Goal {
                    label: batch_id.clone(),
                    goal: id.clone(),
                    event: "failed".into(),
                    cause: None,
                    justification: None,
                    reason: Some(reason),
                });
                continue;
            }
            // A session that spent nothing never saw its goals: their retry stays
            // theirs (docs/compiler/reconciler.md#escalation).
            if endpoint_down {
                continue;
            }
            if trace.is_cancelled() {
                continue;
            }
            let n = t.attempts.entry(id.clone()).or_insert(0);
            *n += 1;
            if *n >= crate::limits::GOAL_ATTEMPTS {
                if let Some(g) = board.goal(id) {
                    let reason = format!("left open after {} attempts in session {}", n, batch_id);
                    t.parked_ids.insert(id.clone());
                    t.parked.push(ParkedGoal::new(g.clone(), reason.clone()));
                    trace.event(TraceEvent::Goal {
                        label: batch_id.clone(),
                        goal: id.clone(),
                        event: "parked".into(),
                        cause: None,
                        justification: None,
                        reason: Some(reason),
                    });
                }
            }
        }
        if moved {
            reload(store, out, proj);
            *board = self.derive(store);
        }
        // A resolved goal back on the board with the change it was resolved under is a
        // cycle: the commit recomputed the record behind it and a session would mark
        // the same work done again. The second cycle parks it without spending the
        // remaining unfinished-goal attempts. A different change is new work under an old id
        // and starts the count over. Mirrors docs/compiler/reconciler.md#parked-and-failed.
        for g in board.open_goals() {
            let Some(change) = t.resolved_changes.remove(&g.id) else {
                continue;
            };
            if change != g.change {
                t.cycles.remove(&g.id);
                continue;
            }
            let n = match t.cycles.get(&g.id) {
                Some((c, n)) if *c == g.change => n + 1,
                _ => 1,
            };
            t.cycles.insert(g.id.clone(), (g.change.clone(), n));
            trace.event(TraceEvent::Goal {
                label: batch_id.clone(),
                goal: g.id.clone(),
                event: "reopened".into(),
                cause: None,
                justification: None,
                reason: Some(format!(
                    "re-derived with the same change after its resolution ({} of {})",
                    n,
                    crate::limits::REOPEN_CYCLES
                )),
            });
            if n >= crate::limits::REOPEN_CYCLES && !t.parked_ids.contains(&g.id) {
                let reason = format!(
                    "reopened-after-resolve: resolved and re-derived with the same change {} times in this build",
                    n
                );
                t.parked_ids.insert(g.id.clone());
                t.parked.push(ParkedGoal::new(g.clone(), reason.clone()));
                trace.event(TraceEvent::Goal {
                    label: batch_id.clone(),
                    goal: g.id.clone(),
                    event: "parked".into(),
                    cause: None,
                    justification: None,
                    reason: Some(reason),
                });
            }
        }
        let opened: Vec<OpenedGoal> = board
            .open_goals()
            .iter()
            .filter(|g| !t.known.contains(&g.id))
            .map(|g| OpenedGoal {
                goal: g.id.clone(),
                cause: g.cause.clone().unwrap_or_default(),
            })
            .collect();
        if !opened.is_empty() {
            let sessions_written = written.iter().filter(|e| e.kind == "session");
            let last_session = if own_entries {
                sessions_written
                    .clone()
                    .filter(|e| e.batch.iter().any(|g| batch_goals.contains(g)))
                    .map(|e| e.generation)
                    .max()
            } else {
                sessions_written.clone().map(|e| e.generation).max()
            }
            .unwrap_or(gen_after);
            for o in &opened {
                trace.event(TraceEvent::Goal {
                    label: batch_id.clone(),
                    goal: o.goal.clone(),
                    event: "opened".into(),
                    cause: Some(o.cause.clone()),
                    justification: None,
                    reason: None,
                });
            }
            if own_entries {
                // Another session's commit in the range opened its own goals: each
                // goal lands on the entry its cause names.
                let mut by_entry: BTreeMap<u64, Vec<OpenedGoal>> = BTreeMap::new();
                for o in opened {
                    let entry = if sessions_written
                        .clone()
                        .any(|e| e.generation == o.cause.generation)
                    {
                        o.cause.generation
                    } else {
                        last_session
                    };
                    by_entry.entry(entry).or_default().push(o);
                }
                for (generation, opened) in by_entry {
                    store.record_opened_goals(generation, opened);
                }
            } else {
                store.record_opened_goals(last_session, opened);
            }
        }
        t.known = board.open_goals().iter().map(|g| g.id.clone()).collect();
        // The session already printed its own done line; this is the board after the
        // commit and the re-derivation, one note per batch.
        trace.event(TraceEvent::Note {
            label: batch_id.clone(),
            text: format!(
                "board: {} open, {} blocked",
                board.counts().open,
                board.counts().blocked
            ),
            verbose: false,
        });
        gen_after
    }
}

// The run one batch's session gets: its goals as the board holds them and the
// scheduler's executor hint.
fn batch_run(board: &Board, batch: &crate::board::Batch) -> crate::runner::BatchRun {
    crate::runner::BatchRun {
        id: batch.id.clone(),
        goals: batch
            .goals
            .iter()
            .filter_map(|id| board.goal(id))
            .cloned()
            .collect(),
        executor: batch.executor.clone(),
        prompt: None,
    }
}

// The interruption a session's report names, when the session stopped for the
// process rather than for its goals.
fn interruption(report: &SessionReport) -> Option<String> {
    report
        .stopped
        .iter()
        .chain(report.failed.iter())
        .find(|reason| crate::session_recovery::is_interruption(reason))
        .cloned()
}

// The session loop of a build: derive the board, run sessions on its batches, highest
// ready tier first, until no batch is runnable or a budget is spent. The store is
// synced and swept; the runner is whatever runs a batch (an ACP worker, the
// in-process loop, a test's stub). A runner that runs sessions concurrently gets up to
// its executors' `max_sessions` at once; any other runs one at a time.
// Mirrors docs/compiler/compilation.md#a-build and docs/compiler/reconciler.md#scheduling.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub(crate) async fn run_sessions(
    proj: &Project,
    out: &Path,
    trace: &Trace,
    max_sessions: Option<usize>,
    runner: &dyn crate::runner::SessionRunner,
    store: &mut Store,
    parsed: &ParsedDocs,
    control: &Control,
) -> SessionsRun {
    run_sessions_recorded(
        proj,
        out,
        trace,
        Bounds {
            sessions: max_sessions,
            ..Default::default()
        },
        runner,
        store,
        parsed,
        control,
        None,
    )
    .await
}

// The session loop of a whole build, with its run file kept current when it has one
// (docs/compiler/graph.md#a-builds-progress).
#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub(crate) async fn run_sessions_recorded(
    proj: &Project,
    out: &Path,
    trace: &Trace,
    bounds: Bounds,
    runner: &dyn crate::runner::SessionRunner,
    store: &mut Store,
    _parsed: &ParsedDocs,
    control: &Control,
    record: Option<&mut crate::control::RunRecord>,
) -> SessionsRun {
    let work = Work {
        key: continuation::key(out),
        worker: record.as_ref().map_or_else(
            || format!("internal-{}-loop", crate::sys::process_id()),
            |r| r.run().to_string(),
        ),
        only: None,
    };
    let lp = Loop {
        proj,
        out,
        trace,
        control,
        bounds,
        work: &work,
    };
    run_loop(&lp, runner, store, record).await
}

// One session with its batch registered: the session's serving opens exactly that batch under
// its id, however its own board numbers it (docs/frontends/mcp.md#mcp-into-acp-sessions).
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
async fn run_registered(
    lp: &Loop<'_>,
    runner: &dyn crate::runner::SessionRunner,
    run: &crate::runner::BatchRun,
) -> SessionReport {
    let goals = run.goal_ids();
    let _beat = crate::control::Heartbeat::claiming(lp.out, &run.id, &lp.work.worker, &goals);
    runner.run_item(run, lp.trace).await
}

// The session loop over the part of the board it is given.
#[cfg_attr(not(target_arch = "wasm32"), maybe_async::must_be_sync)]
pub(super) async fn run_loop(
    lp: &Loop<'_>,
    runner: &dyn crate::runner::SessionRunner,
    store: &mut Store,
    mut record: Option<&mut crate::control::RunRecord>,
) -> SessionsRun {
    let (proj, out, trace, max_sessions) = (lp.proj, lp.out, lp.trace, lp.bounds.sessions);
    let command_key = lp.work.key.clone();
    let mut saved = match Continuation::load(&command_key, max_sessions) {
        Ok(saved) => saved.unwrap_or_else(|| Continuation::fresh(max_sessions)),
        Err(reason) => {
            return SessionsRun {
                suspend_reason: Some(reason),
                ..Default::default()
            }
        }
    };
    // Resume the exact saved batch before deriving any new work. Its committed
    // journal is authoritative when the worker's report did not reach the parent.
    if let Some(active) = saved.active.as_mut() {
        if active.report.is_none() {
            let report = match active.committed_report(out) {
                Some(report) => report,
                None => run_registered(lp, runner, &active.run).await,
            };
            if let Some(reason) = interruption(&report) {
                return SessionsRun {
                    derived: saved.derived_ids.len(),
                    sessions: saved.sessions,
                    applied: saved.applied,
                    costs: saved.costs,
                    parked: saved.parked,
                    suspend_reason: Some(reason),
                    ..Default::default()
                };
            }
            active.report = Some(report);
            if let Err(reason) = saved.save(&command_key).await {
                return SessionsRun {
                    derived: saved.derived_ids.len(),
                    sessions: saved.sessions,
                    applied: saved.applied,
                    costs: saved.costs,
                    parked: saved.parked,
                    suspend_reason: Some(reason),
                    ..Default::default()
                };
            }
        }
    }
    crate::derive::record_ledger_stale(store, &crate::gen::GenSettings::resolve(proj));
    let mut board = lp.derive(store);
    absorb_derivation(store, &board);
    let selection = crate::selection::current();
    trace.event(TraceEvent::Board {
        label: "build".into(),
        goals: board.selected_open_goals().len(),
        kinds: if selection.is_some() || lp.is_partial() {
            selected_kinds_line(&board)
        } else {
            kinds_line(&board)
        },
        blocked: board.counts().blocked,
        selection: selection.as_ref().map(|items| json!(items)),
        no_backlog: lp.bounds.no_backlog,
    });
    let mut t = Tally::take(&mut saved);
    t.derived_ids.extend(
        board
            .selected_open_goals()
            .iter()
            .map(|goal| goal.id.clone()),
    );
    if t.known.is_empty() {
        t.known = board
            .open_goals()
            .iter()
            .map(|goal| goal.id.clone())
            .collect();
    }
    let mut active = saved.active.take();
    let mut suspend_reason = None;
    macro_rules! persist {
        () => {{
            t.put(&mut saved);
            saved.active = active.clone();
            #[cfg(not(target_arch = "wasm32"))]
            {
                saved.save(&command_key)
            }
            #[cfg(target_arch = "wasm32")]
            {
                saved.save(&command_key).await
            }
        }};
    }
    // A resumable build, or a runner that serves one session at a time, runs the
    // sequential loop below. Mirrors docs/compiler/reconciler.md#scheduling.
    #[cfg(not(target_arch = "wasm32"))]
    let concurrent =
        if active.is_none() && !continuation::enabled() && runner.max_sessions_any() > 1 {
            runner.concurrent()
        } else {
            None
        };
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(runner) = concurrent {
        suspend_reason = concurrent::run(lp, runner, store, &mut board, &mut t, &mut record);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let sequential = concurrent.is_none();
    #[cfg(target_arch = "wasm32")]
    let sequential = true;
    if sequential {
        loop {
            if active.is_none() {
                if crate::session_recovery::suspension_requested() {
                    suspend_reason = Some(match persist!() {
                        Ok(()) => "suspended".into(),
                        Err(reason) => reason,
                    });
                    break;
                }
                lp.widen(store, &mut board);
                t.derived_ids
                    .extend(board.selected_open_goals().iter().map(|g| g.id.clone()));
                // Goals parked this build take no batch; their neighbors still run.
                board.withhold(&t.parked_ids, store, proj);
                let candidates = lp.candidates(&board, &t);
                let next = lp.join(&t, runner, store, &board, &candidates, &|_| false);
                let Some(batch) = next else {
                    // A selection widened during the last batch runs before the build
                    // ends; otherwise the selection closes and later requests queue.
                    match crate::selection::handle() {
                        Some(h) if !h.seal_unless_widened() => continue,
                        _ => break,
                    }
                };
                if trace.is_cancelled() {
                    break;
                }
                if lp.exhausted(&t) {
                    lp.exhaust(&mut t, &board);
                    break;
                }
                active = Some(lp.open(&mut t, runner, store, &board, &batch));
                if let Err(reason) = persist!() {
                    suspend_reason = Some(reason);
                    break;
                }
            }
            let current = active.as_ref().expect("selected batch");
            t.record(&mut record, vec![in_flight_line(current)]);
            let report = match current.report.clone() {
                Some(report) => report,
                None => run_registered(lp, runner, &current.run).await,
            };
            if let Some(reason) = interruption(&report) {
                suspend_reason = Some(reason);
                break;
            }
            crate::control::release_lease(out, &current.run.id, &lp.work.worker);
            active.as_mut().unwrap().report = Some(report.clone());
            if let Err(reason) = persist!() {
                suspend_reason = Some(reason);
                break;
            }
            let current = active.take().expect("selected batch");
            let generation = lp.settle(&mut t, store, &mut board, &current, &report, false);
            saved.completed.push(Receipt {
                session: t.sessions,
                batch: current.run.id.clone(),
                generation,
                report,
            });
            crate::session_recovery::remove_frame(&crate::session_recovery::batch_key(
                out,
                &current.run.id,
            ));
            t.record(&mut record, Vec::new());
            if let Err(reason) = persist!() {
                suspend_reason = Some(reason);
                break;
            }
        }
    }
    if suspend_reason.is_none() {
        if let Err(reason) = persist!() {
            suspend_reason = Some(reason);
        }
    }
    // The sessions are over: a later selection needs its own build.
    if let Some(h) = crate::selection::handle() {
        h.seal();
    }

    SessionsRun {
        derived: t.derived_ids.len(),
        sessions: t.sessions,
        applied: t.applied,
        costs: t.costs,
        parked: t.parked,
        out_of_sessions: t.stopped_early.is_some()
            && max_sessions.is_some()
            && t.dead_endpoint < crate::limits::ENDPOINT_BREAKER,
        stopped_early: t.stopped_early,
        batches: t.opened.into_keys().collect(),
        suspend_reason,
    }
}

// The deterministic sweep (garbage collection and both settles), traced. Every
// commit already runs it behind its own entry (Store::apply); the build runs it here
// after alignment, which commits no changeset, and after each session so the trace
// says what a session's commit swept. Mirrors docs/compiler/graph.md#the-sweep.
fn sweep(store: &mut Store, trace: &Trace) {
    let actions = store.sweep();
    if actions.is_empty() {
        return;
    }
    let (named, others) = actions.split_at(actions.len().min(crate::followups::SWEPT_LINES));
    let more = match others.len() {
        0 => String::new(),
        n => format!("; and {n} more"),
    };
    trace.line("build", &format!("sweep: {}{more}", named.join("; ")));
}

// The deterministic tail of a build: the checks, flip detection, the verdict with its
// counts, costs, rendering, docsgen, status. No model anywhere, so whichever consumer
// empties the board runs it, the internal loop and the MCP serving alike.
// Mirrors docs/compiler/compilation.md#a-build.
// Session-owned tasks no ledger uses leave the task list when a build closes.
// Mirrors docs/consumers/gen.md#session-tasks-are-swept-when-unused.
pub fn sweep_tasks(
    proj: &Project,
    closing: &crate::control::BuildGuard,
    trace: &Trace,
) -> Vec<String> {
    let removed =
        crate::task_runtime::sweep_unused(&proj.root, Some(closing)).unwrap_or_else(|e| {
            trace.line("build", &format!("task sweep skipped: {}", e));
            Vec::new()
        });
    if !removed.is_empty() {
        trace.line("build", &format!("tasks retired: {}", removed.join(", ")));
    }
    removed
}

// The checks of a commit that took in a part: what they find about the nodes and sections it
// wrote, and the documents it finished. Answers with the open findings about them, by rule.
// Mirrors docs/compiler/compilation.md#checks.
pub(crate) fn check_written(
    s: &mut Store,
    proj: &Project,
    wrote: &BTreeSet<String>,
) -> BTreeMap<String, u64> {
    let mine = |subjects: &[String]| subjects.iter().any(|id| wrote.contains(id));
    s.reconcile_findings(checks(s, proj), &mine);
    s.open_rules(|d| mine(&d.subjects))
}

pub fn finalize(
    s: &mut Store,
    proj: &Project,
    parked: Vec<ParkedGoal>,
    costs: Option<(&str, &Costs)>,
    trace: &Trace,
) -> BuildReport {
    finalize_with_board(s, proj, parked, costs, trace).0
}

// The same tail, with the board of the store as it leaves it. None when the checks wrote
// findings: a load reads more out of these than the store in memory holds.
pub(crate) fn finalize_with_board(
    s: &mut Store,
    proj: &Project,
    parked: Vec<ParkedGoal>,
    costs: Option<(&str, &Costs)>,
    trace: &Trace,
) -> (BuildReport, Option<Board>) {
    // The tail lands the build's own spend beside the verdict; a tail with no build
    // (an MCP consumer's) lands only the token delta.
    // Mirrors docs/compiler/graph.md#storage-layout.
    let own_tokens = costs.map(|(_, c)| c.tokens);
    let write_tail = |s: &mut Store, what: &str| -> Option<String> {
        let tokens = crate::llm::take_tokens_delta();
        let why = s.write_status_costs(what, costs, false, tokens).err()?;
        trace.line("build", &format!("{} not saved: {}", what, why));
        Some(why)
    };
    // Parked goals persist whole, deduplicated by id; a cancelled build keeps the
    // ones it parked before the stop. Mirrors docs/compiler/reconciler.md#parked-and-failed.
    let keep_parked = |s: &mut Store, parked: Vec<ParkedGoal>| {
        let kept = s.status.parked.iter().enumerate();
        let mut at: HashMap<String, usize> = kept.map(|(i, p)| (p.goal.id.clone(), i)).collect();
        for g in parked {
            match at.get(&g.goal.id) {
                Some(&i) => s.status.parked[i] = g,
                None => {
                    at.insert(g.goal.id.clone(), s.status.parked.len());
                    s.status.parked.push(g);
                }
            }
        }
    };
    if trace.is_cancelled() {
        keep_parked(s, parked);
        s.status
            .parked
            .retain(|p| !s.status.failed.iter().any(|f| f.goal.id == p.goal.id));
        let control = Control::load(proj, &s.out);
        let board = Board::derive(s, proj, &control);
        s.status.verdict = board.verdict();
        s.status.verdict.state = "incomplete".into();
        let unsaved = write_tail(s, "stopped build");
        trace.line("build", "stopped; completed commits retained");
        let report = BuildReport {
            unsaved,
            verdict: s.status.verdict.to_string(),
            tokens: own_tokens.unwrap_or(s.status.costs.tokens),
            failed: s.status.verdict.failed as usize,
            blocked: s.status.verdict.blocked as usize,
            optional: s.status.verdict.optional as usize,
            ..Default::default()
        };
        return (report, None);
    }
    let opening = s.status.generation;
    let settled = s.settle_dangling_diags();
    if !settled.is_empty() {
        trace.line("build", &format!("settle: {}", settled.join("; ")));
    }
    // Flip detection adds its pairs to the build's parks.
    let (flips, flipped) = flip_detection(s);
    keep_parked(s, parked.into_iter().chain(flipped).collect());
    s.status
        .parked
        .retain(|p| !s.status.failed.iter().any(|f| f.goal.id == p.goal.id));
    let mut findings = checks(s, proj);
    findings.extend(flips);
    s.reconcile_check_diags(findings);

    // The verdict: the board after the checks, blocked and optional riding as counts.
    crate::derive::record_ledger_stale(s, &crate::gen::GenSettings::resolve(proj));
    let control = Control::load(proj, &proj.out);
    let board = Board::derive(s, proj, &control);
    absorb_derivation(s, &board);
    // A pending flip ruling holds its pair `blocked` on a human, so it rides in the
    // blocked count and never keeps the build from converging.
    // Mirrors docs/compiler/compilation.md#convergence.
    s.status.verdict = board.verdict();

    let n = crate::docsgen::write_all(s, &crate::gen::GenSettings::resolve(proj));
    if n > 0 {
        trace.line("build", &format!("docsgen: {} page(s)", n));
    }
    let rendered = crate::render::render_all(s, &s.out);
    if !rendered.rendered.is_empty() || !rendered.failed.is_empty() {
        trace.line(
            "build",
            &format!(
                "render: {} view(s) drawn, {} unchanged, {} failed",
                rendered.rendered.len(),
                rendered.skipped.len(),
                rendered.failed.len()
            ),
        );
        for (id, e) in &rendered.failed {
            trace.line("build", &format!("render failed: {}: {}", id, e));
        }
    }
    // The tail adds this build's process delta: spent.tokens is cumulative across
    // builds and processes, and llm::tokens_spent() is a process-lifetime counter, so
    // an assignment would clobber the spend of builds this process did not run.
    s.status.diagnostics = s.open_diag_counts();
    let unsaved = write_tail(s, "verdict");
    trace.line("build", &s.status.verdict.to_string());

    let (mut errors, mut warnings) = (0usize, 0usize);
    for d in s.graph.diagnostics.values() {
        if d.lifecycle == "open" && d.triage.as_deref() != Some("suppressed") {
            match d.severity.as_str() {
                "error" => errors += 1,
                "warning" => warnings += 1,
                _ => {}
            }
        }
    }
    let (covered_secs, total_secs) = goals::extracted(s);
    let v = &s.status.verdict;
    let report = BuildReport {
        verdict: v.to_string(),
        parked: s.status.parked.len(),
        failed: v.failed as usize,
        blocked: v.blocked as usize,
        optional: v.optional as usize,
        errors,
        warnings,
        coverage_pct: (covered_secs * 100)
            .checked_div(total_secs)
            .map(|pct| pct as u32)
            .unwrap_or(100),
        tokens: own_tokens.unwrap_or(s.status.costs.tokens),
        unsaved,
        ..Default::default()
    };
    let same = s.status.generation == opening && settled.is_empty();
    (report, same.then(|| board.absorbed(s)))
}

// One session's step of the dead-endpoint breaker: a failure that spent nothing is the
// endpoint's, not the goals', and advances the streak (a rate limit to the breaker at
// once, since a quota does not reset between sessions); anything else resets it.
// Returns the new streak and whether the endpoint was down.
// Mirrors docs/compiler/reconciler.md#escalation.
pub(crate) fn breaker_step(streak: usize, tokens: u64, failed: Option<&str>) -> (usize, bool) {
    match failed {
        Some(e) if tokens == 0 => {
            if rate_limited(e) || context_overflow(e) {
                (crate::limits::ENDPOINT_BREAKER, true)
            } else {
                (streak + 1, true)
            }
        }
        _ => (0, false),
    }
}

// An error saying the prompt does not fit the model's context: the fixed part of a
// session's prompt is the same for every batch, so a retry cannot help and the build
// stops at the first one (a browser's built-in model failed every batch of a sync
// with "The input is too large."). Mirrors docs/compiler/reconciler.md#escalation.
pub(crate) fn context_overflow(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("too large")
        || e.contains("too long")
        || e.contains("context length")
        || e.contains("maximum context")
        || e.contains("exceeds the context")
        || e.contains("context window")
}

// An error naming a rate or quota limit: HTTP 429, "rate limit", "usage limit", "quota".
// Mirrors docs/compiler/reconciler.md#escalation.
pub(crate) fn rate_limited(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("http 429")
        || e.contains(" 429 ")
        || e.contains("rate limit")
        || e.contains("rate_limit")
        || e.contains("usage limit")
        || e.contains("hit your limit")
        || e.contains("quota")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod input_reload_tests {
    use super::*;

    #[test]
    fn reload_keeps_current_classification_and_coverage() {
        let files = std::collections::BTreeMap::from([
            (
                ".jazyk/jazyk.toml".to_string(),
                b"version=1\n[[sets]]\nid='ds_main'\nname='Main'\ndocs=['**']\n".to_vec(),
            ),
            (
                "article.md".to_string(),
                b"# Article\n\nSupplied content.\n".to_vec(),
            ),
        ]);
        let _fs = crate::vfs::Scope::enter(&files);
        let project = crate::document_sets::Workspace::load(Path::new("/project"))
            .unwrap()
            .resolve(Some("ds_main"))
            .unwrap();
        let out = project.out.clone();
        let mut store = Store::load(&out);
        store.sync_docs(&parse_all(&project).0);
        assert!(store.docs["article.md"].sections.contains_key("/article"));
        store.decisions.inputs.insert(
            "article.md".into(),
            crate::model::InputDecision {
                mode: "asset".into(),
                sha256: crate::task_runtime::digest(&files["article.md"]),
                reason: "Supplied article.".into(),
            },
        );
        store.save_for_test();
        store.sync_docs(&parse_all(&project).0);
        store.docs.get_mut("article.md").unwrap().coverage.insert(
            "/".into(),
            crate::model::Coverage {
                state: "non-normative".into(),
                note: Some("Reference material.".into()),
                claimed_by: None,
            },
        );
        store.save_for_test();
        reload(&mut store, &out, &project);
        assert_eq!(store.docs["article.md"].sections["/"].kind, "blob");
        assert_eq!(
            store.docs["article.md"].coverage["/"].state,
            "non-normative"
        );
        assert!(!store.docs["article.md"].sections.contains_key("/article"));
    }
}
