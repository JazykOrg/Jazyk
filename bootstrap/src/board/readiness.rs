// The readiness queries the kinds ask, the counts, and the verdict the board implies.
// Mirrors docs/compiler/reconciler.md#readiness.
use super::*;

impl Board {
    // ---- readiness queries the kinds ask ----

    // The extraction goals open on what a goal rests on.
    // Mirrors docs/compiler/reconciler.md#sources-of-a-goal.
    pub fn held_by(&self, goal_id: &str) -> &[String] {
        self.held_by.get(goal_id).map_or(&[], Vec::as_slice)
    }

    // The newest generation a goal's evidence is from.
    // Mirrors docs/compiler/reconciler.md#batch-order.
    pub(super) fn age(&self, goal_id: &str) -> u64 {
        self.ages.get(goal_id).copied().unwrap_or(0)
    }

    pub(crate) fn mandatory_abstraction_open_on(&self, target: &str) -> bool {
        self.goal(&goals::goal_id("abstract-entity", target))
            .is_some_and(|g| g.mandatory && is_open(g))
    }

    // Whether a goal waits for text somebody asked for alone.
    fn waits_as_asked(&self, goal: &Goal) -> bool {
        !self.unasked.contains(&goal.id)
    }

    // Whether an alignment goal is open or parked that a reconcile goal waits for.
    pub fn waits_for_placing(&self, goal: &Goal) -> bool {
        let mut placing = self.placing.holding(self.waits_as_asked(goal));
        placing.next().is_some()
    }

    // The document that refers to a whole-file input and is read before it.
    // Mirrors docs/compiler/goals/reconcile-section.md#whole-file-inputs.
    pub fn waits_for_referring(&self, goal: &Goal) -> Option<&String> {
        let doc = target_doc(&goal.target)?;
        let mut referring = self.blob_inputs.get(&doc)?.iter();
        referring.find(|doc| self.reading.holds(doc, self.waits_as_asked(goal)))
    }

    // The earlier level a first extraction waits for: levels order documents the graph
    // does not know yet. Mirrors docs/compiler/reconciler.md#link-levels.
    pub fn waits_for_level(&self, goal: &Goal) -> Option<usize> {
        let doc = target_doc(&goal.target)?;
        if self.known_docs.contains(&doc) || self.named.contains(&goal.id) {
            return None;
        }
        let mine = *self.doc_levels.get(&doc)?;
        self.never_read
            .holding(self.waits_as_asked(goal))
            .filter_map(|d| self.doc_levels.get(d))
            .filter(|l| **l < mine)
            .min()
            .copied()
    }

    pub fn bind_open_for_entity(&self, entity: &str) -> usize {
        self.bind_open_by_entity.get(entity).copied().unwrap_or(0)
    }

    pub fn open(&self, goal_id: &str) -> bool {
        self.goal(goal_id).is_some_and(is_open)
    }

    // Whether an open goal of the kind stands on the target.
    pub fn open_kind_on(&self, kind: &str, target: &str) -> bool {
        self.open_kinds
            .contains(&(kind.to_string(), target.to_string()))
    }

    // The open compile goals in a GC goal's cone.
    pub fn cone_blockers(&self, goal_id: &str) -> Vec<String> {
        self.cone_blockers.get(goal_id).cloned().unwrap_or_default()
    }

    // The level a split-view target belongs to, when it is a level view or a lifted
    // flow view of one. Mirrors docs/compiler/reconciler.md#gc-gating.
    pub fn view_level(&self, view_id: &str) -> Option<&str> {
        self.view_levels.get(view_id).map(String::as_str)
    }

    pub fn goal(&self, id: &str) -> Option<&Goal> {
        // The index is built when the goals are final; a scan stands in for a board
        // whose goals moved under it.
        match self.by_id.get(id).and_then(|i| self.goals.get(*i)) {
            Some(g) if g.id == id => Some(g),
            _ => self.goals.iter().find(|g| g.id == id),
        }
    }

    // The change record ids a goal stands on.
    pub fn records_of(&self, goal_id: &str) -> Vec<String> {
        self.records.get(goal_id).cloned().unwrap_or_default()
    }

    // The pair waiting under the degree cap for a goal id or a pair target.
    pub fn waiting_pair(&self, id_or_target: &str) -> Option<&goals::WaitingPair> {
        let id = if id_or_target.starts_with("g:rejudge-pair:") {
            id_or_target.to_string()
        } else {
            goals::goal_id("rejudge-pair", id_or_target)
        };
        self.waiting.get(&id)
    }

    // One line for a waiting pair: that it waits, its score, the full side.
    pub(super) fn explain_waiting(&self, store: &Store, w: &goals::WaitingPair) -> String {
        let mandatory = match goals::is_close(w.score) {
            true => "mandatory",
            false => "optional",
        };
        let mut s = format!(
            "g:rejudge-pair:{}  rejudge-pair, compile, {}, waiting under the cap\n",
            w.target, mandatory
        );
        s.push_str(&format!(
            "  waits:  score {}; {} hold(s) {} open pairs ({})\n",
            w.score,
            w.full.join(" and "),
            crate::limits::PAIRS_PER_REQUIREMENT_CAP,
            crate::limits::PAIRS_PER_REQUIREMENT
        ));
        s.push_str(&format!(
            "  cause:  g{} mutation {} via {}\n",
            w.cause.generation, w.cause.mutation, w.cause.via
        ));
        if let Some((a, b)) = goals::pair_members(&w.target) {
            for c in store.status.changes.iter().filter(|c| {
                goals::record_kinds("rejudge-pair").contains(&c.kind.as_str())
                    && (c.subject == a || c.subject == b)
            }) {
                s.push_str(&format!("  record: {}\n", c.id));
            }
        }
        s
    }

    pub fn is_ready(&self, goal_id: &str) -> bool {
        self.readiness.get(goal_id).is_some_and(|r| r.is_ready()) && !self.gated.contains(goal_id)
    }

    pub fn ready_goals(&self) -> Vec<&Goal> {
        self.goals
            .iter()
            .filter(|g| is_open(g) && self.is_ready(&g.id))
            .collect()
    }

    // Whether a goal of a kind is left for later when nobody names it. While changed
    // sections wait to be read, that is every judgment and every restructuring: the
    // graph they work on has yet to take that text in.
    // Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    pub(crate) fn left_for_later(&self) -> impl Fn(&str) -> bool {
        let waits = self.unread() > 0 || self.elsewhere().0 > 0;
        move |kind| waits && !goals::is_extraction(kind) && !on_request(kind)
    }

    // The ready goals that wake a worker: neither changed text nobody asked for, nor what
    // is left for later because of changed text.
    // Mirrors docs/frontends/cli.md#changed-text-nobody-asked-for.
    pub fn due_goals(&self) -> Vec<&Goal> {
        let later = self.left_for_later();
        let mut due = self.ready_goals();
        due.retain(|g| !later(&g.kind) && !self.unasked.contains(&g.id));
        due
    }

    // Open or parked goals, both classes.
    pub fn open_goals(&self) -> Vec<&Goal> {
        self.goals.iter().filter(|g| is_open(g)).collect()
    }

    // The open goals a selected build runs: every open goal without a selection.
    pub fn selected_open_goals(&self) -> Vec<&Goal> {
        self.goals
            .iter()
            .filter(|g| is_open(g) && !self.outside.contains(&g.id))
            .collect()
    }

    // Keep only the named goals runnable. The others stay on the board as they are, and
    // the batches re-form without them.
    // Mirrors docs/consumers/gen.md#command.
    pub(crate) fn focus(&mut self, only: &BTreeSet<String>, store: &Store, proj: &Project) {
        for g in self.goals.iter().filter(|g| !only.contains(&g.id)) {
            self.outside.insert(g.id.clone());
            self.readiness.insert(
                g.id.clone(),
                Ready::Blocked("outside the work this run does".into()),
            );
        }
        self.batches = self.form_batches(store, proj);
    }

    // Mandatory goals still open or parked, the backlog included.
    pub fn open_mandatory(&self) -> usize {
        self.goals
            .iter()
            .filter(|g| is_open(g) && g.mandatory)
            .count()
    }

    // Open goals of the named kinds; the graph kinds are everything but the ledger's.
    pub fn open_of(&self, kinds: &[&str]) -> usize {
        self.goals
            .iter()
            .filter(|g| is_open(g) && kinds.contains(&g.kind.as_str()))
            .count()
    }

    pub fn ready_of(&self, kinds: &[&str]) -> usize {
        self.goals
            .iter()
            .filter(|g| is_open(g) && kinds.contains(&g.kind.as_str()) && self.is_ready(&g.id))
            .count()
    }

    pub fn gated_of(&self, kinds: &[&str]) -> usize {
        self.goals
            .iter()
            .filter(|g| kinds.contains(&g.kind.as_str()) && self.gated.contains(&g.id))
            .count()
    }

    // The extraction goals still open or parked: nobody has read their sections, so the
    // graph does not reflect the documents. Mirrors docs/compiler/compilation.md#convergence.
    pub fn unread(&self) -> usize {
        self.goals
            .iter()
            .filter(|g| goals::is_extraction(&g.kind) && is_open(g))
            .count()
    }

    // The extraction goals of the selection in any state: what somebody still has to read.
    // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
    pub fn to_read(&self) -> usize {
        let reads = |g: &&Goal| goals::is_extraction(&g.kind);
        let selected = |g: &&Goal| !self.outside.contains(&g.id);
        self.goals.iter().filter(reads).filter(selected).count()
    }

    // Every goal on the board that waits to read a section, for a reader or another goal. A
    // failed one waits for a change.
    // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
    pub fn waiting_to_read(&self) -> BTreeSet<String> {
        let waits = |g: &&Goal| {
            goals::is_extraction(&g.kind) && !matches!(g.state, GoalState::Failed { .. })
        };
        let goals = self.goals.iter().filter(waits);
        goals.map(|g| g.id.clone()).collect()
    }

    // The ones outside it, and how many of them are sections.
    pub fn elsewhere(&self) -> (usize, usize) {
        let outside = self.outside.iter().filter_map(|id| self.goal(id));
        let reads = outside.filter(|g| goals::is_extraction(&g.kind));
        reads.fold(self.read_elsewhere, |(all, sections), goal| {
            let section = goal.kind == "reconcile-section";
            (all + 1, sections + usize::from(section))
        })
    }

    // Take the goals outside the selection off the board.
    pub fn keep_selected(&mut self) {
        self.read_elsewhere = self.elsewhere();
        let outside = std::mem::take(&mut self.outside);
        self.goals.retain(|g| !outside.contains(&g.id));
        self.gated.retain(|id| !outside.contains(id));
        self.unasked.retain(|id| !outside.contains(id));
        self.open_by.retain(|id, _| !outside.contains(id));
        let ids = self.goals.iter().enumerate();
        self.by_id = ids.map(|(i, g)| (g.id.clone(), i)).collect();
    }

    pub fn graph_kinds() -> Vec<&'static str> {
        REGISTRY
            .iter()
            .map(|k| k.kind())
            .filter(|k| !LEDGER_KINDS.contains(k))
            .collect()
    }

    // The blocked goals by what they wait for: a release, and a person.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    pub fn blocked_on(&self) -> (usize, usize) {
        let (mut release, mut person) = (0, 0);
        for g in &self.goals {
            match &g.state {
                GoalState::Blocked { on } if on.starts_with("human") => person += 1,
                GoalState::Blocked { .. } => release += 1,
                _ => {}
            }
        }
        (release, person)
    }

    // The counts of the board, which are the ones of the verdict: an unread section is open
    // work here, and not one of the goals that only wait on a human.
    // Mirrors docs/compiler/compilation.md#convergence.
    pub fn counts(&self) -> Counts {
        let mut c = Counts {
            unread: self.unread(),
            ..Counts::default()
        };
        for g in &self.goals {
            match &g.state {
                GoalState::Blocked { .. } => c.blocked += 1,
                GoalState::Failed { .. } => {
                    if g.mandatory {
                        c.failed += 1;
                    } else {
                        c.optional += 1;
                    }
                }
                _ => {
                    if g.mandatory {
                        c.open += 1;
                        if !goals::is_extraction(&g.kind) {
                            c.backlog += 1;
                        }
                    } else {
                        c.optional += 1;
                    }
                    if matches!(g.state, GoalState::Parked) {
                        c.parked += 1;
                    }
                    *c.by_class.entry(g.class.clone()).or_insert(0) += 1;
                    *c.by_kind.entry(g.kind.clone()).or_insert(0) += 1;
                    // ready counts mandatory goals like open does; an optional ready
                    // batch stays under optional (docs/frontends/mcp.md#compilation-over-mcp).
                    if g.mandatory && self.is_ready(&g.id) {
                        c.ready += 1;
                        c.backlog_ready += usize::from(!goals::is_extraction(&g.kind));
                    }
                }
            }
        }
        c.gated = self.gated.len();
        c.claimed = self.open_by.len();
        c
    }

    // The verdict the board implies: converged once the graph reflects the documents
    // and nothing mandatory failed, with the backlog beside it.
    // Mirrors docs/compiler/compilation.md#convergence.
    pub fn verdict(&self) -> Verdict {
        let c = self.counts();
        Verdict {
            state: if c.open == c.backlog && c.failed == 0 {
                "converged".into()
            } else {
                "incomplete".into()
            },
            open: c.open as u64,
            backlog: c.backlog as u64,
            failed: c.failed as u64,
            blocked: c.blocked as u64,
            optional: c.optional as u64,
        }
    }

    // `compile: N goals (k kind, ...), b blocked`. Mirrors docs/frontends/cli.md#jazyk-compile.
    pub fn summary_line(&self) -> String {
        let c = self.counts();
        let total: usize = c.by_kind.values().sum();
        let mut kinds: Vec<(&String, &usize)> = c.by_kind.iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let per_kind: Vec<String> = kinds.iter().map(|(k, n)| format!("{} {}", n, k)).collect();
        let mut s = format!("compile: {} goals", total);
        if !per_kind.is_empty() {
            s.push_str(&format!(" ({})", per_kind.join(", ")));
        }
        if c.blocked > 0 {
            s.push_str(&format!(", {} blocked", c.blocked));
        }
        if !self.waiting.is_empty() {
            s.push_str(&format!(
                ", {} pair(s) waiting under the cap",
                self.waiting.len()
            ));
        }
        s
    }
}
