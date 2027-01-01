// Deriving the board: target existence, link levels, the parked and failed entries,
// leases, and Board::derive and Board::compute.
// Mirrors docs/compiler/reconciler.md#goal-derivation.
use super::*;

pub(super) fn target_exists(store: &Store, target: &str) -> bool {
    if let Some((a, b)) = goals::pair_members(target) {
        return target_exists(store, a) && target_exists(store, b);
    }
    // A scope root exists while the scope holds a parentless entity.
    if let Some(scope) = scope_target(target) {
        return !scope_root(store, scope).is_empty();
    }
    if let Some((doc, sec)) = split_section_ref(target) {
        return store
            .docs
            .get(&doc)
            .is_some_and(|r| r.sections.contains_key(&sec));
    }
    if target.contains(':') {
        return store.graph.entities.contains_key(target)
            || store.graph.requirements.contains_key(target)
            || store.graph.views.contains_key(target)
            || store.graph.diagnostics.contains_key(target);
    }
    store.docs.contains_key(target)
}

pub(super) fn is_open(g: &Goal) -> bool {
    matches!(g.state, GoalState::Open | GoalState::Parked)
}

// These goals depend on the current proposals or ledger comparison, even if
// the target still exists. Mirrors docs/compiler/reconciler.md#parked-and-failed.
fn needs_current_finding(kind: &str) -> bool {
    kind == "place-anchors" || LEDGER_KINDS.contains(&kind)
}

// The document a goal's target lives in, when it has one.
pub fn target_doc(target: &str) -> Option<String> {
    if let Some((doc, _)) = split_section_ref(target) {
        return Some(doc);
    }
    if crate::md::is_document_target(target) {
        return Some(target.to_string());
    }
    None
}

// Breadth-first document levels from the roots over the link graph in the stored
// sections (derive::doc_levels_from does the walk). With no roots, every document is
// its own level in path order. Mirrors docs/compiler/reconciler.md#link-levels.
pub fn doc_levels(store: &Store, proj: &Project) -> BTreeMap<String, usize> {
    let roots: Vec<String> = store
        .docs
        .keys()
        .filter(|d| proj.is_root_file(d))
        .cloned()
        .collect();
    let mut levels = crate::derive::doc_levels_from(store, &roots);
    let last = levels.values().copied().max().unwrap_or(0) + 1;
    for (doc, rec) in &store.docs {
        if rec.sections.values().any(|s| s.kind == "blob") {
            levels.insert(doc.clone(), last);
        }
    }
    levels
}

// Whether a failed goal's entry still covers the goal as re-derived: the same change,
// or no newer cause; for an abstract-entity goal over a limit, a count that has not
// grown by a fifth since the failure (growth alone is not a new subject).
// Mirrors docs/compiler/reconciler.md#parked-and-failed.
pub(crate) fn failure_stands(failed: &Goal, derived: &Goal) -> bool {
    if derived.change == failed.change {
        return true;
    }
    if derived.kind == "diagram-coverage" {
        if failed.change["boundary"] != derived.change["boundary"] {
            return false;
        }
        let Some(base) = failed.change["candidates"].as_object() else {
            return false;
        };
        let Some(now) = derived.change["candidates"].as_object() else {
            return false;
        };
        let delta = base.len().div_ceil(5).max(1);
        let removed = base
            .iter()
            .filter(|(id, h)| now.get(*id) != Some(*h))
            .count();
        let added = now.keys().filter(|id| !base.contains_key(*id)).count();
        return removed + added < delta && now.len() < base.len() + delta;
    }
    if derived.kind == "abstract-entity" {
        let within = |then: Option<u64>, now: Option<u64>| match (then, now) {
            (Some(then), Some(now)) => Some(now * 5 < then * 6),
            (None, None) => None,
            _ => Some(false),
        };
        let bound = |g: &Goal| {
            (
                g.change["limits"][0]["soft"].clone(),
                g.change["limits"][0]["hard"].clone(),
            )
        };
        let caps = within(
            failed.change["limits"][0]["count"].as_u64(),
            derived.change["limits"][0]["count"].as_u64(),
        )
        .map(|w| w && bound(failed) == bound(derived));
        // The fan-out variant: the coupling candidates move with every requirement
        // on the level, so only the child count and the limits in force (a bump)
        // reopen it. A level declared flat stays failed until it changes.
        let fan_out = within(
            failed.change["fan_out"].as_u64(),
            derived.change["fan_out"].as_u64(),
        )
        .map(|w| w && failed.change["limit"] == derived.change["limit"]);
        match (caps, fan_out) {
            (Some(true), None | Some(true)) | (None, Some(true)) => return true,
            _ => {}
        }
    }
    derived.cause.as_ref().map(|c| c.generation) <= failed.cause.as_ref().map(|c| c.generation)
}

// The state a stored parked entry resumes in. A goal parked by flip detection waits
// on the ruling and is never batched, whatever state the entry was written with: a
// parked goal resumes first, and a session cannot resolve one whose cause is the
// ruling owed (docs/compiler/reconciler.md#flip-detection).
fn parked_state(p: &Goal) -> GoalState {
    let Some(subject) = flip_subject(p) else {
        return GoalState::Parked;
    };
    GoalState::Blocked {
        on: format!("human: unstable-derivation ruling on {}", subject),
    }
}

// The node a flip-parked entry waits on a ruling for; None for any other park.
pub(crate) fn flip_subject(p: &Goal) -> Option<String> {
    if !p.cause.as_ref().is_some_and(|c| c.via == "flip-detection") {
        return None;
    }
    Some(
        p.change["reparent"]
            .as_str()
            .or_else(|| p.change["subject"].as_str())
            .unwrap_or(&p.target)
            .to_string(),
    )
}

// Whether the unstable-derivation ruling on a subject is still owed: an open
// diagnostic naming it carries no answer yet.
fn ruling_owed(store: &Store, subject: &str) -> bool {
    store.graph.diagnostics.values().any(|d| {
        d.lifecycle == "open"
            && d.rule == "unstable-derivation"
            && d.answer.is_none()
            && d.subjects.iter().any(|s| s == subject)
    })
}

// `b<generation>-<n>`, the id a batch lease is filed under.
pub(crate) fn is_batch_id(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('b') else {
        return false;
    };
    let Some((g, n)) = rest.split_once('-') else {
        return false;
    };
    !g.is_empty()
        && !n.is_empty()
        && g.bytes().all(|c| c.is_ascii_digit())
        && n.bytes().all(|c| c.is_ascii_digit())
}

// What a board depends on besides the files: the project's resolved settings.
#[cfg(target_arch = "wasm32")]
fn memo_key(proj: &Project, out: &Path) -> String {
    format!(
        "{:?}|{:?}|{:?}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{:?}|{:?}",
        proj.root,
        out,
        proj.set_id,
        proj.config_hash,
        proj.config_error,
        proj.docs_glob,
        proj.roots,
        proj.gen_deliverable,
        proj.gen_code,
        proj.workflow.compile,
        proj.workflow.generate,
        proj.workflow.worker,
        proj.explicit_files,
        proj.set_docs,
    )
}

// Every goal a store shows with the state it carries, before anything asks which of them
// can start.
struct GoalList {
    goals: Vec<Goal>,
    waiting: BTreeMap<String, goals::WaitingPair>,
    closeness: BTreeMap<String, usize>,
    dropped_parked: Vec<String>,
    parked_reasons: BTreeMap<String, String>,
    reopened: Vec<String>,
    dropped_failed: Vec<String>,
}

impl GoalList {
    // The goals of the kinds somebody asks for.
    fn derive(store: &Store, gen: &GenSettings, wanted: impl Fn(&str) -> bool) -> GoalList {
        // The pair plan is computed once: its open goals stand in for the kind's
        // derivation, its waiting pairs ride on the board.
        let pairs = match wanted("rejudge-pair") {
            true => goals::pair_plan(store),
            false => goals::PairPlan::default(),
        };
        let mut goals: Vec<Goal> = REGISTRY
            .iter()
            .filter(|k| k.kind() != "rejudge-pair" && wanted(k.kind()))
            .flat_map(|k| k.derive_goals(store, gen))
            .chain(pairs.open)
            .collect();
        goals.sort_by(|a, b| a.id.cmp(&b.id));
        goals.dedup_by(|a, b| a.id == b.id);

        // Parked and failed goals keep their identity (the change) and their state.
        let mut dropped_parked = Vec::new();
        let mut parked_reasons = BTreeMap::new();
        let mut reopened = Vec::new();
        let mut dropped_failed = Vec::new();
        // Goal id to its position, kept as parked and failed goals join the list.
        let mut at: std::collections::HashMap<String, usize> = goals
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id.clone(), i))
            .collect();
        let parked = store.status.parked.iter();
        for entry in parked.filter(|entry| wanted(&entry.goal.kind)) {
            let p = &entry.goal;
            let mut kept = true;
            // A pair parked by flip detection stays parked while its ruling is owed,
            // whatever change the goal derives with now (the parked change names the
            // flip, never the goal's own records); answering the ruling clears it.
            // Mirrors docs/compiler/reconciler.md#flip-detection.
            if let Some(subject) = flip_subject(p) {
                if !ruling_owed(store, &subject) {
                    dropped_parked.push(p.id.clone());
                    continue;
                }
                match at.get(&p.id).map(|&i| &mut goals[i]) {
                    Some(g) => g.state = parked_state(p),
                    None if target_exists(store, &p.target) => {
                        let mut g = p.clone();
                        g.state = parked_state(p);
                        at.insert(g.id.clone(), goals.len());
                        goals.push(g);
                    }
                    None => {
                        dropped_parked.push(p.id.clone());
                        continue;
                    }
                }
                if let Some(r) = &entry.reason {
                    parked_reasons.insert(p.id.clone(), r.clone());
                }
                continue;
            }
            match at.get(&p.id).map(|&i| &mut goals[i]) {
                Some(g) => {
                    if g.change == p.change || p.change.is_null() {
                        if matches!(g.state, GoalState::Open) {
                            g.state = parked_state(p);
                        }
                    } else {
                        kept = false;
                    }
                }
                None => {
                    if target_exists(store, &p.target)
                        && !goals::blocked_on_human(&p.kind)
                        && !needs_current_finding(&p.kind)
                        && p.kind != "rejudge-pair"
                    {
                        let mut g = p.clone();
                        g.state = parked_state(p);
                        at.insert(g.id.clone(), goals.len());
                        goals.push(g);
                    } else {
                        kept = false;
                    }
                }
            }
            if !kept {
                dropped_parked.push(p.id.clone());
            } else if let Some(r) = &entry.reason {
                parked_reasons.insert(p.id.clone(), r.clone());
            }
        }
        let failed = store.status.failed.iter();
        for f in failed.filter(|f| wanted(&f.goal.kind)) {
            match at.get(&f.goal.id).map(|&i| &mut goals[i]) {
                Some(g) => {
                    if failure_stands(&f.goal, g) {
                        g.state = GoalState::Failed {
                            reason: f.reason.clone(),
                        };
                    } else {
                        reopened.push(f.goal.id.clone());
                    }
                }
                None => {
                    let needs_finding = needs_current_finding(&f.goal.kind);
                    if target_exists(store, &f.goal.target) && !needs_finding {
                        let mut g = f.goal.clone();
                        g.state = GoalState::Failed {
                            reason: f.reason.clone(),
                        };
                        at.insert(g.id.clone(), goals.len());
                        goals.push(g);
                    } else if needs_finding {
                        dropped_failed.push(f.goal.id.clone());
                    }
                }
            }
        }
        goals.sort_by(|a, b| a.id.cmp(&b.id));
        GoalList {
            goals,
            waiting: pairs.waiting,
            closeness: pairs.scores,
            dropped_parked,
            parked_reasons,
            reopened,
            dropped_failed,
        }
    }
}

impl Board {
    // The kinds of the generate stage, whose goals wait for a release in manual mode.
    // Mirrors docs/compiler/control-plane.md#the-generate-release.
    pub(crate) fn needs_release(kind: &str) -> bool {
        matches!(kind, "derive-criteria" | "bind" | "generate")
    }

    // Whether the goal waits for a release that covers the graph as this store holds it.
    pub(crate) fn awaits_release(store: &Store, control: &Control, goal: &Goal) -> bool {
        Self::needs_release(&goal.kind) && !control.allows_generation(store.status.generation)
    }

    // Whether the goal reads changed text that somebody asked to have compiled.
    // Mirrors docs/compiler/control-plane.md#compiling-needs-no-approval.
    pub(crate) fn is_asked(store: &Store, control: &Control, goal: &Goal) -> bool {
        let covered =
            |doc: String| crate::control::covers(&control.released, store, &doc, &goal.target);
        goals::is_extraction(&goal.kind) && target_doc(&goal.target).is_some_and(covered)
    }

    // Whether it reads text that waits for somebody to ask, in manual mode. Anybody can take
    // it, and it wakes nobody.
    fn nobody_asked(store: &Store, control: &Control, goal: &Goal) -> bool {
        control.compile == "manual"
            && goals::is_extraction(&goal.kind)
            && target_doc(&goal.target).is_some()
            && !Self::is_asked(store, control, goal)
    }

    // The open goals of some that read text nobody asked for. A section waits for the anchors of
    // its document, so whoever asked for it asked to have them placed.
    // Mirrors docs/compiler/control-plane.md#compiling-needs-no-approval.
    fn unasked_of(store: &Store, control: &Control, goals: &[Goal]) -> BTreeSet<String> {
        if control.compile != "manual" {
            return BTreeSet::new();
        }
        let open = || goals.iter().filter(|g| is_open(g));
        let asked = open().filter(|g| Self::is_asked(store, control, g));
        let read: BTreeSet<String> = asked.filter_map(|g| target_doc(&g.target)).collect();
        let placed = |g: &Goal| g.kind == "place-anchors" && read.contains(&g.target);
        let unasked = open().filter(|g| Self::nobody_asked(store, control, g) && !placed(g));
        unasked.map(|g| g.id.clone()).collect()
    }

    // The goals of the current selection that read text nobody asked for: under the releases of
    // a build that ends, what was saved after it started.
    // Mirrors docs/compiler/compilation.md#a-build.
    pub(crate) fn left_to_ask_for(store: &Store, proj: &Project, control: &Control) -> Vec<Goal> {
        let mut goals = Self::unread_goals(store, proj);
        let unasked = Self::unasked_of(store, control, &goals);
        let items = crate::selection::current();
        let part = items.map(|items| crate::selection::Resolved::new(store, &items));
        let selected = |g: &Goal| part.as_ref().is_none_or(|part| part.holds(g));
        goals.retain(|g| unasked.contains(&g.id) && selected(g));
        goals
    }

    // The documents with changed text that nobody asked to have compiled, as they are on
    // disk. Mirrors docs/frontends/gui.md#api (`GET /api/inbox`).
    pub(crate) fn unasked_documents(
        proj: &Project,
        store: &Store,
        control: &Control,
    ) -> Vec<String> {
        let hashes = crate::control::current_doc_hashes(proj);
        if control.compile != "manual" || hashes == control.released.compile {
            return Vec::new();
        }
        let mut store = store.clone();
        store.sync_docs_in_memory(&crate::reconcile::parse_all(proj).0);
        let mut goals = Self::unread_goals(&store, proj);
        goals.retain(|g| Self::nobody_asked(&store, control, g));
        let documents = goals.iter().filter_map(|g| target_doc(&g.target));
        documents.collect::<BTreeSet<_>>().into_iter().collect()
    }

    // The goals that still have to read text, without the rest of the board.
    pub(crate) fn unread_goals(store: &Store, proj: &Project) -> Vec<Goal> {
        let _scope = crate::store::ReadScope::enter(store);
        let list = GoalList::derive(store, &GenSettings::resolve(proj), goals::is_extraction);
        list.goals.into_iter().filter(is_open).collect()
    }

    // Derive the board from a store synced against the documents. Every process
    // computes the same board from the same disk state.
    pub fn derive(store: &Store, proj: &Project, control: &Control) -> Board {
        Self::derive_inner(store, proj, control, |_| true, true)
    }

    // The goals of some kinds with the state they have on the whole board. What each of them
    // waits for, and the batches, are not on it.
    // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
    pub(crate) fn derive_kinds(
        store: &Store,
        proj: &Project,
        control: &Control,
        kinds: &BTreeSet<&str>,
    ) -> Board {
        Self::derive_inner(store, proj, control, |kind| kinds.contains(kind), false)
    }

    // Exact selection uses readiness and packs only its own pairs. Lease and open
    // work discovery serve display and batch numbering, and can sweep stale leases.
    pub(crate) fn derive_for_selection(store: &Store, proj: &Project, control: &Control) -> Board {
        Self::derive_inner(store, proj, control, |_| true, false)
    }

    // The goals that read the graph alone, for counting the compiler's work. Neither the
    // ledger's goals, which hash every deliverable, nor what each goal waits for counts.
    pub(crate) fn graph_goals(store: &Store, proj: &Project) -> Vec<Goal> {
        let _scope = crate::store::ReadScope::enter(store);
        let graph = |kind: &str| !LEDGER_KINDS.contains(&kind);
        GoalList::derive(store, &GenSettings::resolve(proj), graph).goals
    }

    fn derive_inner(
        store: &Store,
        proj: &Project,
        control: &Control,
        wanted: impl Fn(&str) -> bool,
        discover_open: bool,
    ) -> Board {
        // The per-goal scans answer from indices built once for this derivation.
        // Mirrors docs/compiler/graph.md#derived-data.
        let _scope = crate::store::ReadScope::enter(store);
        let gen = GenSettings::resolve(proj);
        let GoalList {
            mut goals,
            waiting,
            closeness,
            dropped_parked,
            parked_reasons,
            reopened,
            dropped_failed,
        } = GoalList::derive(store, &gen, wanted);

        // Manual-mode gating first: a gated goal is blocked on a release, not open,
        // so it neither schedules nor holds a cone.
        let gated: BTreeSet<String> = (goals.iter())
            .filter(|g| is_open(g) && Self::awaits_release(store, control, g))
            .map(|g| g.id.clone())
            .collect();
        for g in goals.iter_mut().filter(|g| gated.contains(&g.id)) {
            g.state = GoalState::Blocked {
                on: "release: generate".into(),
            };
        }
        let unasked = Self::unasked_of(store, control, &goals);
        let failed = goals
            .iter()
            .filter(|g| matches!(g.state, GoalState::Failed { .. }));
        let requests_failed: Vec<String> = failed
            .filter(|g| control.compile == "manual" && Self::is_asked(store, control, g))
            .map(|g| g.target.clone())
            .collect();

        // Records the goals stand on, and the ones whose evidence lapsed. The records
        // are indexed by goal target; a goal's list keeps the records' own order.
        let mut by_target: BTreeMap<std::borrow::Cow<'_, str>, Vec<(usize, &ChangeRecord)>> =
            BTreeMap::new();
        for (i, c) in store.status.changes.iter().enumerate() {
            let target = if c.kind == crate::store::CHANGE_SECTION_DIRTY {
                let Some((doc, owner, _)) = goals::dirty_record_owner(store, c) else {
                    continue;
                };
                std::borrow::Cow::Owned(format!("{doc}#{owner}"))
            } else {
                std::borrow::Cow::Borrowed(c.subject.as_str())
            };
            by_target.entry(target).or_default().push((i, c));
        }
        let mut records: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut ages: BTreeMap<String, u64> = BTreeMap::new();
        for g in &goals {
            let kinds = goals::record_kinds(&g.kind);
            let subjects: Vec<&str> = match goals::pair_members(&g.target) {
                Some((a, b)) => vec![a, b],
                None => vec![g.target.as_str()],
            };
            let mut hits: Vec<(usize, &ChangeRecord)> = subjects
                .iter()
                .flat_map(|&s| by_target.get(s).into_iter().flatten())
                .filter(|(_, c)| kinds.contains(&c.kind.as_str()))
                .copied()
                .collect();
            hits.sort_unstable_by_key(|(i, _)| *i);
            hits.dedup_by_key(|(i, _)| *i);
            let newest = hits.iter().map(|(_, c)| c.generation).max().unwrap_or(0);
            let cause = g.cause.as_ref().map_or(0, |c| c.generation);
            ages.insert(g.id.clone(), newest.max(cause));
            records.insert(
                g.id.clone(),
                hits.into_iter().map(|(_, c)| c.id.clone()).collect(),
            );
        }
        let standing: BTreeSet<&String> = records.values().flatten().collect();
        let lapsed: Vec<String> = store
            .status
            .changes
            .iter()
            .filter(|c| {
                matches!(
                    c.kind.as_str(),
                    crate::store::CHANGE_SECTION_DIRTY | crate::store::CHANGE_ANCHOR_STALE
                ) && !standing.contains(&c.id)
            })
            .map(|c| c.id.clone())
            .collect();

        // A selected build counts only its own goals toward readiness.
        let outside: BTreeSet<String> = match crate::selection::current() {
            Some(items) => {
                let sel = crate::selection::Resolved::new(store, &items);
                goals.iter_mut().for_each(|goal| sel.narrow(goal));
                goals
                    .iter()
                    .filter(|g| !sel.holds(g))
                    .map(|g| g.id.clone())
                    .collect()
            }
            None => BTreeSet::new(),
        };

        // Readiness inputs.
        let mut extraction = sources::Extraction::default();
        let mut bind_open_by_entity: BTreeMap<String, usize> = BTreeMap::new();
        // A document whose place-anchors goal failed stays undecided: its sections
        // wait behind the failure, and an undecided document blocks its own sections
        // and nothing else, so they hold no other goal or link level.
        // Mirrors docs/compiler/goals/place-anchors.md#readiness.
        let undecided_docs: BTreeSet<&str> = goals
            .iter()
            .filter(|g| g.kind == "place-anchors" && matches!(g.state, GoalState::Failed { .. }))
            .map(|g| g.target.as_str())
            .collect();
        for g in goals
            .iter()
            .filter(|g| is_open(g) && !outside.contains(&g.id))
        {
            if g.kind == "reconcile-section"
                && target_doc(&g.target).is_some_and(|d| undecided_docs.contains(d.as_str()))
            {
                continue;
            }
            extraction.add(g);
            if g.kind == "bind" {
                if let Some(e) = g.change["entity"].as_str() {
                    *bind_open_by_entity.entry(e.to_string()).or_insert(0) += 1;
                }
            }
        }
        // What each later goal still waits to read: never text nobody asked for. Nothing to
        // look up once extraction is finished.
        // Mirrors docs/compiler/reconciler.md#sources-of-a-goal.
        let mut held_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if !extraction.is_empty() {
            for g in goals
                .iter()
                .filter(|g| is_open(g) && !outside.contains(&g.id))
                .filter(|g| goals::tier(&g.kind).is_some_and(|t| t > 1))
            {
                let mut holding = extraction.holding(store, g);
                holding.retain(|id| !unasked.contains(id));
                if !holding.is_empty() {
                    held_by.insert(g.id.clone(), holding);
                }
            }
        }
        let alignment_pending: BTreeSet<String> = store
            .status
            .changes
            .iter()
            .filter(|c| c.kind == crate::store::CHANGE_ALIGNMENT_PENDING)
            .map(|c| c.subject.clone())
            .collect();
        // The indices of this derivation: the referrer index every cone reads and the
        // level of every view. Mirrors docs/compiler/graph.md#derived-data.
        let refs = Refs::build(store);
        // The open compile goals by what a cone would hold them through: a node,
        // section, or document target directly, a pair target through either member.
        // Each cone then looks its blockers up instead of testing every goal, and
        // the list keeps the goals' order. Diagram reviews and ledger work read the
        // structure and hold no cone. Mirrors docs/compiler/reconciler.md#gc-gating.
        let mut compile_by_key: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, o) in goals.iter().enumerate() {
            if o.class != "compile" || !is_open(o) || outside.contains(&o.id) {
                continue;
            }
            if unasked.contains(&o.id) {
                continue;
            }
            if !o.mandatory || goals::tier(&o.kind).is_none_or(|t| t > 2) {
                continue;
            }
            match goals::pair_members(&o.target) {
                Some((a, b)) => {
                    compile_by_key.entry(a).or_default().push(i);
                    compile_by_key.entry(b).or_default().push(i);
                }
                None => compile_by_key.entry(o.target.as_str()).or_default().push(i),
            }
        }
        let mut reach = Reach::new(store, &refs);
        let blocking: BTreeMap<u32, Vec<usize>> = compile_by_key
            .into_iter()
            .map(|(key, goals)| (reach.number(key), goals))
            .collect();
        let mut cone_blockers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for g in goals.iter().filter(|g| g.class == "gc") {
            let mut targets = vec![g.target.clone()];
            if g.kind == "consolidate-requirements" {
                let members = g.change["requirements"].as_array().into_iter().flatten();
                targets.extend(members.filter_map(|id| id.as_str().map(String::from)));
            }
            let mut hits: Vec<usize> = Vec::new();
            // Nothing to walk for while no compile goal is open.
            for target in targets.iter().filter(|_| !blocking.is_empty()) {
                let held = reach.held(target);
                let waits = held.iter().filter_map(|number| blocking.get(number));
                hits.extend(waits.flatten());
            }
            hits.sort_unstable();
            hits.dedup();
            let blockers: Vec<String> = hits.into_iter().map(|i| goals[i].id.clone()).collect();
            cone_blockers.insert(g.id.clone(), blockers);
        }
        let mut view_levels: BTreeMap<String, String> = BTreeMap::new();
        if goals.iter().any(|g| g.kind == "split-view") {
            let ix = crate::derive::Indices::of(store);
            let levels = crate::derive::view_levels(store, &ix);
            for g in goals.iter().filter(|g| g.kind == "split-view") {
                if let Some(l) = levels.get(&g.target) {
                    view_levels.insert(g.target.clone(), l.clone());
                }
            }
        }

        let by_id: BTreeMap<String, usize> = goals
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id.clone(), i))
            .collect();
        let open_kinds: BTreeSet<(String, String)> = goals
            .iter()
            .filter(|g| is_open(g))
            .map(|g| (g.kind.clone(), g.target.clone()))
            .collect();
        let mut board = Board {
            generation: store.status.generation,
            committed_generation: store.status.generation,
            goals,
            readiness: BTreeMap::new(),
            gated: BTreeSet::new(),
            placing: extraction.placing(&unasked),
            reading: extraction.reading(&unasked),
            never_read: extraction.never_read(store, &unasked),
            unasked,
            requests_failed,
            open_by: BTreeMap::new(),
            open_work: BTreeMap::new(),
            held_batches: BTreeSet::new(),
            own: BTreeSet::new(),
            batches: Vec::new(),
            lapsed,
            reopened,
            dropped_parked,
            dropped_failed,
            parked_reasons,
            verdict: store.status.verdict.clone(),
            open_diags: store.open_diag_counts(),
            dangling_diags: store.has_dangling_diags(),
            alignment_pending,
            held_by,
            ages,
            doc_levels: doc_levels(store, proj),
            blob_inputs: store
                .docs
                .iter()
                .filter_map(|(doc, rec)| {
                    rec.sections
                        .values()
                        .find(|s| s.kind == "blob")
                        .map(|s| (doc.clone(), crate::input::referring_documents(s)))
                })
                .collect(),
            known_docs: sources::known_docs(store),
            named: control.named.clone(),
            bind_open_by_entity,
            cone_blockers,
            view_levels,
            records,
            by_id,
            open_kinds,
            waiting,
            closeness,
            outside,
            read_elsewhere: (0, 0),
            selected: crate::selection::current().is_some(),
        };

        // Readiness per kind, then the control plane: a release gate and a lease both
        // render as blocked with the reason.
        let mut readiness: BTreeMap<String, Ready> = BTreeMap::new();
        for g in &board.goals {
            let r = match g.state {
                GoalState::Failed { ref reason } => Ready::Blocked(format!("failed: {}", reason)),
                GoalState::Blocked { ref on } => Ready::Blocked(format!("blocked on {}", on)),
                _ => goals::kind(&g.kind)
                    .map(|k| k.ready(g, &board))
                    .unwrap_or(Ready::Blocked("unknown kind".into())),
            };
            readiness.insert(g.id.clone(), r);
        }
        board.readiness = readiness;
        for id in &gated {
            let waits = "awaiting release: `jazyk release generate` (or the GUI) approves it";
            board
                .readiness
                .insert(id.clone(), Ready::Blocked(waits.into()));
        }
        board.gated = gated;
        for id in &board.outside {
            board
                .readiness
                .insert(id.clone(), Ready::Blocked("outside the selection".into()));
        }
        if !discover_open {
            return board;
        }
        board.find_open(&store.out);
        board.batches = board.form_batches(store, proj);
        board
    }

    // Who has each goal open, for information: an open goal stays ready, since nothing
    // claims work and the first commit wins.
    // Mirrors docs/compiler/control-plane.md#workers-and-open-work.
    fn find_open(&mut self, out: &Path) {
        self.open_by.clear();
        self.open_work.clear();
        let open = crate::control::task_leases(out);
        for g in &self.goals {
            if open.is_empty() {
                break;
            }
            let mut keys: Vec<String> = vec![g.id.clone(), g.target.clone()];
            if let Some((a, b)) = goals::pair_members(&g.target) {
                keys.push(a.to_string());
                keys.push(b.to_string());
            }
            if let Some(d) = target_doc(&g.target) {
                keys.push(d);
            }
            let mut workers: Vec<String> = open
                .iter()
                .filter(|l| keys.contains(&l.task) || l.goals.iter().any(|x| x == &g.id))
                .map(|l| l.worker.clone())
                .collect();
            workers.dedup();
            if !workers.is_empty() {
                self.open_by.insert(g.id.clone(), workers);
            }
        }
        self.held_batches = open
            .iter()
            .filter(|l| is_batch_id(&l.task))
            .map(|l| l.task.clone())
            .collect();
        match crate::open_work::active(out) {
            Ok(work) => {
                for record in &work {
                    let worker = record.identity["workerId"]
                        .as_str()
                        .unwrap_or(&record.receipt.id);
                    for goal in &record.goals {
                        let told = self.open_work.entry(goal.clone()).or_default();
                        told.push(record.summary());
                        let workers = self.open_by.entry(goal.clone()).or_default();
                        if !workers.iter().any(|w| w == worker) {
                            workers.push(worker.to_string());
                        }
                    }
                }
            }
            Err(error) => eprintln!("[jazyk] open work unavailable: {error}"),
        }
    }

    // The same for a board that a caller goes on with, since others open and close work
    // meanwhile. A batch gets a name that nobody holds.
    pub(crate) fn find_open_again(&mut self, store: &Store, proj: &Project) {
        let held = self.held_batches.clone();
        self.find_open(&store.out);
        if self.held_batches != held {
            self.batches = self.form_batches(store, proj);
        }
    }

    // Load the store, align the documents in memory, read the control plane, derive.
    // A read-only derivation never commits: the `edit` and `align` entries are a
    // build's to write (a stray argument read as a document path once emptied a
    // project's section tree through this call).
    // Mirrors docs/compiler/reconciler.md#goal-derivation.
    pub fn compute(proj: &Project, out: &Path) -> Board {
        // The browser engine's tree changes only through its own writes, and a page
        // opening asks for the board several times over one tree: a board of an
        // unchanged tree and project is the last one's copy. A board holding leases is
        // never reused, since a lease lapses with time, not with a write.
        #[cfg(target_arch = "wasm32")]
        {
            if crate::selection::current().is_some() {
                return Self::compute_uncached(proj, out);
            }
            thread_local! {
                static LAST: std::cell::RefCell<BTreeMap<String, (u64, Board)>> = const { std::cell::RefCell::new(BTreeMap::new()) };
            }
            let key = memo_key(proj, out);
            let now = crate::vfs::memory_generation();
            if let Some(board) = LAST.with(|l| {
                l.borrow()
                    .get(&key)
                    .filter(|(g, _)| *g == now)
                    .map(|(_, b)| b.clone())
            }) {
                return board;
            }
            let board = Self::compute_uncached(proj, out);
            let now = crate::vfs::memory_generation();
            LAST.with(|l| {
                let mut l = l.borrow_mut();
                l.retain(|_, (g, _)| *g == now);
                if board.open_by.is_empty() && board.held_batches.is_empty() {
                    l.insert(key, (now, board.clone()));
                }
            });
            board
        }
        #[cfg(not(target_arch = "wasm32"))]
        Self::compute_uncached(proj, out)
    }

    fn compute_uncached(proj: &Project, out: &Path) -> Board {
        Self::compute_with_committed(proj, out, |_, _, _| ()).0
    }

    pub(crate) fn compute_with_committed<T>(
        proj: &Project,
        out: &Path,
        read: impl FnOnce(&Store, &crate::reconcile::ParsedDocs, &Control) -> T,
    ) -> (Board, T) {
        Self::compute_for(proj, out, None, read)
    }

    // The board of an agent in a conversation, with the goals it has open, or of anybody
    // else. Mirrors docs/frontends/mcp.md#one-batch-for-an-edit.
    pub(crate) fn compute_for<T>(
        proj: &Project,
        out: &Path,
        conversation: Option<&BTreeSet<String>>,
        read: impl FnOnce(&Store, &crate::reconcile::ParsedDocs, &Control) -> T,
    ) -> (Board, T) {
        Self::over(&Store::load(out), proj, conversation, read)
    }

    // The same board over a store that was loaded before.
    pub(crate) fn over<T>(
        store: &Store,
        proj: &Project,
        conversation: Option<&BTreeSet<String>>,
        read: impl FnOnce(&Store, &crate::reconcile::ParsedDocs, &Control) -> T,
    ) -> (Board, T) {
        let (parsed, _) = crate::reconcile::parse_all(proj);
        let control = Control::load(proj, &store.out);
        let committed = read(store, &parsed, &control);
        let synced = (!store.holds(&parsed)).then(|| {
            let mut synced = store.clone();
            synced.sync_docs_in_memory(&parsed);
            synced
        });
        let store_now = synced.as_ref().unwrap_or(store);
        let mut board = Self::derive(store_now, proj, &control);
        board.committed_generation = store.status.generation;
        if let Some(held) = conversation {
            board.join_small(store_now, held);
        }
        (board, committed)
    }

    // The board after the store took over what this derivation found: another one over the
    // same files would say the same.
    pub(crate) fn absorbed(mut self, store: &Store) -> Board {
        self.lapsed.clear();
        self.reopened.clear();
        self.dropped_parked.clear();
        self.dropped_failed.clear();
        self.verdict = store.status.verdict.clone();
        self.open_diags = store.open_diag_counts();
        self.dangling_diags = store.has_dangling_diags();
        self
    }
}
