use super::*;

// What the repeated-call guard and the feedback cap remember, carried between the
// per-call sessions of a serving with no open batch
// (docs/compiler/sessions.md#repeated-calls).
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CallMemory {
    repeats: std::collections::BTreeMap<String, u32>,
    last_answers: std::collections::BTreeMap<String, (String, (u64, usize))>,
    feedback_count: usize,
    loaded: Option<LoadedSet>,
    skills: Option<SkillState>,
    generation: Option<u64>,
    file_hashes: std::collections::BTreeMap<String, String>,
}

impl CallMemory {
    // A new unit starts a fresh guard, but the file versions the serving last saw
    // stay valid: a literal edit after a new ledger claim still applies to them.
    // Mirrors docs/compiler/goals/generate.md#file-and-command-tools.
    pub fn for_new_unit(&self) -> CallMemory {
        CallMemory {
            file_hashes: self.file_hashes.clone(),
            ..Default::default()
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolSession {
    // Shared: the batch, its saved record, and its commit all hold the store it read.
    #[serde(default)]
    pub snapshot: std::sync::Arc<Store>,
    pub scope: WorkScope,
    pub staged: Vec<Op>,
    pub done: Option<String>,
    #[serde(default)]
    pub checkpoint: bool,
    // The session's working set, re-rendered condensed on every mutating reply.
    pub loaded: LoadedSet,
    // The skills rendered this session, active or inactive, capped.
    pub skills: SkillState,
    // Resolved [gen] settings for the generation and verification tools.
    pub gen: crate::gen::GenSettings,
    // Who is driving this session, recorded on every feedback entry so a record names
    // its caller. Set by the harness that owns the session.
    pub caller: crate::feedback::Caller,
    // Goal outcomes the session recorded: resolved with a justification, or failed.
    pub(super) outcomes: std::collections::BTreeMap<String, GoalOutcome>,
    // The claims of a refused `done` that were not at fault, by goal. The next one takes
    // them again. Mirrors docs/compiler/sessions.md#commit.
    #[serde(default)]
    pub(super) claims: std::collections::BTreeMap<String, Value>,
    // The repeated-call guard, keyed per open batch: the same call with the same
    // arguments has the same answer (docs/compiler/sessions.md#repeated-calls).
    pub(super) repeats: std::collections::BTreeMap<String, u32>,
    // The last answer per repeat key, with the generation and staged-mutation count it
    // was given under: a repeat whose answer changed is no repeat.
    pub(super) last_answers: std::collections::BTreeMap<String, (String, (u64, usize))>,
    pub(super) refusals: u32,
    // Feedback entries this session already recorded; capped so a confused model
    // cannot flood the log (docs/compiler/tools.md#feedback-tool).
    pub(super) feedback_count: usize,
    // What an external agent reported its run billed for this batch, (tokens, cached);
    // the commit takes it when the harness measured nothing
    // (docs/compiler/tools.md#spend-tool).
    pub(super) reported_spend: Option<(u64, u64)>,
    // What a review's word-match verdicts staged, said once on the mark's reply.
    pub(super) review_staged_note: Option<String>,
    // Goal lines already previewed this session: a repeat is counted, not repeated.
    pub(super) previewed: std::collections::BTreeSet<String>,
    pub(super) mutation_limit: usize,
    // Staged entities (id -> entity) so lookup-before-create sees this session's own creates.
    pub(super) staged_entities: std::collections::BTreeMap<String, Entity>,
    // The session's own staged findings, by their stage-minted ids: reads see
    // them, and a re-report answers with the id it updates.
    pub(super) staged_diags: std::collections::BTreeMap<String, Diagnostic>,
    pub(super) staged_reqs: BTreeSet<String>,
    // Staged views (id -> view) so a repeated upsert lands on the staged one and
    // update_view sees this session's own creates.
    pub(super) staged_views: std::collections::BTreeMap<String, View>,
    // Parents this session set on existing entities: the cycle gate reads them.
    pub(super) staged_parents: std::collections::BTreeMap<String, String>,
    pub(super) taken_ids: BTreeSet<String>,
    // The condensed status block as last rendered on a reply: an unchanged set
    // answers with one line instead of the same listing again.
    last_condensed: std::cell::RefCell<String>,
    // True only while finish_implicit drives `done`: the implicit path commits around
    // an unmarked dirty section instead of bouncing (docs/compiler/sessions.md#budgets).
    pub(super) implicit_done: bool,
    // The project's lint rules, numbered as the project block renders them: a review
    // names each one in its evidence (docs/compiler/goals/review-entity.md#gate).
    pub lint: crate::project::Linting,
    // The session's opening prompt carries the task execution contract and, for a
    // batch holding a generate goal, the generation contract: begin_binding and
    // begin_generation answer as they do to an owned worker
    // (docs/compiler/goals/generate.md#what-the-model-sees).
    #[serde(default)]
    pub opening_contracts: bool,
    // The whole-file hash each file tool path last returned to this session: the
    // version a literal edit without expectedHash applies to.
    // Mirrors docs/compiler/goals/generate.md#file-and-command-tools.
    #[serde(default)]
    pub(super) file_hashes: std::collections::BTreeMap<String, String>,
    // What a violated gate does: a batch refuses the mutation, a conversational edit
    // applies it. Mirrors docs/compiler/graph.md#validation-gates.
    #[serde(default)]
    pub policy: crate::store::EditPolicy,
    // An agent in a conversation holds the batch.
    // Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
    #[serde(default)]
    pub conversation: bool,
    // The names of the graph came with a search that found nothing.
    // Mirrors docs/compiler/tools.md#read-tools.
    #[serde(default)]
    pub(super) names_told: std::cell::Cell<bool>,
    // The store the batch opened on, when other commits came since. Set while a commit
    // checks the claims of its batch.
    // Mirrors docs/compiler/goals/review-entity.md#gate.
    #[serde(skip)]
    pub opened: Option<std::sync::Arc<Store>>,
    // The gate messages of the current call that did not refuse it.
    // Mirrors docs/compiler/follow-ups.md#edit-replies.
    #[serde(default)]
    pub(super) advice: Vec<Value>,
}

// A begin_binding or begin_generation reply to a session whose opening prompt
// already carries the task execution contract: the binding contract alone, and the
// generation contract only when the opening did not carry it. One rule for an owned
// MCP worker and an in-process session. Mirrors docs/compiler/goals/bind.md#what-the-model-sees.
pub fn opened_package(name: &str, value: &mut Value, generation_in_prompt: bool) {
    match name {
        "begin_binding" => value["instructions"] = json!(crate::bind::contract()),
        "begin_generation" if generation_in_prompt => {
            if let Some(o) = value.as_object_mut() {
                o.remove("instructions");
            }
        }
        "begin_generation" => value["instructions"] = json!(crate::gen::contract()),
        _ => {}
    }
}

impl ToolSession {
    pub fn new(
        snapshot: impl Into<std::sync::Arc<Store>>,
        scope: WorkScope,
        mutation_limit: usize,
        default_budget: usize,
    ) -> ToolSession {
        let snapshot = snapshot.into();
        // Placeholder; sessions that reach the gen tools (MCP, the runner) overwrite
        // it with the project-resolved settings.
        let gen = crate::gen::GenSettings::from_out(&snapshot.out);
        // The batch's goal kinds activate their skills from the first round.
        let mut skills = SkillState::new();
        for g in &scope.goals {
            for s in crate::goals::skills_for(&g.kind, &snapshot, &g.target) {
                skills.pin(s);
            }
        }
        // A caps split earns the moves it needs (docs/compiler/sessions.md#budgets).
        let mutation_limit = mutation_limit.max(scope.mutation_budget());
        ToolSession {
            loaded: LoadedSet::new(default_budget),
            skills,
            snapshot,
            scope,
            staged: Vec::new(),
            done: None,
            checkpoint: false,
            gen,
            caller: Default::default(),
            outcomes: Default::default(),
            claims: Default::default(),
            repeats: Default::default(),
            last_answers: Default::default(),
            refusals: 0,
            feedback_count: 0,
            reported_spend: None,
            review_staged_note: None,
            previewed: std::collections::BTreeSet::new(),
            mutation_limit,
            staged_entities: Default::default(),
            staged_diags: Default::default(),
            staged_reqs: Default::default(),
            staged_views: Default::default(),
            staged_parents: Default::default(),
            taken_ids: Default::default(),
            last_condensed: Default::default(),
            implicit_done: false,
            lint: Default::default(),
            opening_contracts: false,
            file_hashes: Default::default(),
            policy: Default::default(),
            conversation: false,
            names_told: Default::default(),
            opened: None,
            advice: Vec::new(),
        }
    }

    // The store of a fixture that changes after its session opened.
    #[cfg(test)]
    pub(crate) fn snapshot_mut(&mut self) -> &mut Store {
        std::sync::Arc::make_mut(&mut self.snapshot)
    }

    // A session whose writes are conversational edits.
    pub fn conversational(mut self) -> ToolSession {
        self.policy = crate::store::EditPolicy::Open;
        self
    }

    pub(super) fn open(&self) -> bool {
        self.policy.open()
    }

    // A gate that protects the graph from a weak extraction. A batch is refused. A
    // conversational edit goes on, and the reply carries the message as advice.
    pub(super) fn gate(&mut self, error: ToolError) -> Result<(), ToolError> {
        if !self.open() {
            return Err(error);
        }
        self.advise(&error.rule, &error.message);
        Ok(())
    }

    pub(super) fn advise(&mut self, rule: &str, message: &str) {
        let entry = json!({"rule": rule, "message": message.trim()});
        if !self.advice.contains(&entry) {
            self.advice.push(entry);
        }
    }

    // Continue the guard and the feedback cap of earlier calls in the same unit.
    pub fn adopt_memory(&mut self, memory: CallMemory) {
        self.repeats = memory.repeats;
        self.last_answers = memory.last_answers;
        self.feedback_count = memory.feedback_count;
        if memory.generation == Some(self.snapshot.status.generation) {
            if let Some(loaded) = memory.loaded {
                self.loaded = loaded;
            }
        }
        if let Some(skills) = memory.skills {
            self.skills = skills;
        }
        self.file_hashes = memory.file_hashes;
    }

    pub fn memory(&self) -> CallMemory {
        CallMemory {
            repeats: self.repeats.clone(),
            last_answers: self.last_answers.clone(),
            feedback_count: self.feedback_count,
            loaded: Some(self.loaded.for_next_snapshot()),
            skills: Some(self.skills.clone()),
            generation: Some(self.snapshot.status.generation),
            file_hashes: self.file_hashes.clone(),
        }
    }

    // The commit this session lands as: kind `session`, the batch's goal ids, and the
    // resolutions with their justifications. Mirrors docs/compiler/graph.md#journal.
    // Whether a goal of the batch has its outcome.
    pub(crate) fn settled(&self, goal: &str) -> bool {
        self.outcomes.contains_key(goal)
    }

    pub fn commit(&self, rounds: u32, tokens: Option<u64>) -> crate::store::Commit {
        let resolved = self
            .outcomes
            .iter()
            .filter_map(|(goal, o)| match o {
                GoalOutcome::Done {
                    justification,
                    evidence,
                } => Some(Resolved {
                    goal: goal.clone(),
                    justification: justification.clone(),
                    evidence: evidence.clone(),
                }),
                GoalOutcome::Failed { .. } => None,
            })
            .collect();
        // The harness's measurement wins; an external agent's own report fills in
        // when there is none (docs/compiler/tools.md#spend-tool).
        let (tokens, cached, tokens_source) = match (tokens, self.reported_spend) {
            (Some(t), _) => (Some(t), None, None),
            (None, Some((t, c))) => (
                Some(t),
                (c > 0).then_some(c),
                Some(crate::model::TOKENS_SOURCE_AGENT.to_string()),
            ),
            (None, None) => (None, None, None),
        };
        crate::store::Commit {
            kind: "session".to_string(),
            batch: self.scope.goal_ids(),
            resolved,
            rounds,
            tokens,
            cached,
            tokens_source,
            all_or_nothing: false,
            rebased_from: None,
            policy: self.policy,
            base: Some(self.snapshot.clone()),
            intake: None,
            actor: serde_json::to_value(&self.caller).ok(),
            work_id: None,
            validation: None,
            progress: None,
        }
    }

    pub fn unstage(&mut self, indices: &BTreeSet<usize>) -> Result<(), ToolError> {
        let creates: BTreeSet<String> = self
            .staged
            .iter()
            .enumerate()
            .filter(|(i, _)| indices.contains(i))
            .filter_map(|(_, op)| match op {
                Op::CreateEntity { id, .. }
                | Op::CreateRequirement { id, .. }
                | Op::CreateCriterion { id, .. }
                | Op::CreateView { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect();
        fn refers(value: &Value, ids: &BTreeSet<String>) -> bool {
            match value {
                Value::String(s) => ids.contains(s),
                Value::Array(a) => a.iter().any(|v| refers(v, ids)),
                Value::Object(m) => m.values().any(|v| refers(v, ids)),
                _ => false,
            }
        }
        for (i, op) in self.staged.iter().enumerate() {
            if !indices.contains(&i)
                && refers(&serde_json::to_value(op).unwrap_or_default(), &creates)
            {
                return Err(ToolError::new(
                    "unstage-dependencies",
                    format!(
                        include_str!(concat!(
                            env!("OUT_DIR"),
                            "/payloads/goals/prompts/inline/open-work/unstage-dependency.md"
                        )),
                        i
                    ),
                ));
            }
        }
        let mut i = 0;
        self.staged.retain(|_| {
            let keep = !indices.contains(&i);
            i += 1;
            keep
        });
        // A claim kept from a refused finish stood on the staged work too.
        // Mirrors docs/compiler/sessions.md#commit.
        self.outcomes.clear();
        self.claims.clear();
        self.done = None;
        self.staged_entities.clear();
        self.staged_diags.clear();
        self.staged_reqs.clear();
        self.staged_views.clear();
        self.staged_parents.clear();
        self.taken_ids.clear();
        for op in &self.staged {
            match op {
                Op::CreateEntity { id, entity } => {
                    self.staged_entities.insert(id.clone(), entity.clone());
                    self.taken_ids.insert(id.clone());
                }
                Op::CreateRequirement { id, .. } => {
                    self.staged_reqs.insert(id.clone());
                    self.taken_ids.insert(id.clone());
                }
                Op::CreateCriterion { id, .. } => {
                    self.taken_ids.insert(id.clone());
                }
                Op::CreateView { id, view } => {
                    self.staged_views.insert(id.clone(), view.clone());
                    self.taken_ids.insert(id.clone());
                }
                Op::ReportDiagnostic { id, diagnostic } => {
                    self.staged_diags.insert(id.clone(), diagnostic.clone());
                }
                Op::UpdateEntity {
                    id,
                    parent: Some(parent),
                    ..
                } => {
                    self.staged_parents.insert(id.clone(), parent.clone());
                }
                _ => {}
            }
        }
        self.repeats.clear();
        self.last_answers.clear();
        self.previewed.clear();
        Ok(())
    }

    pub(crate) fn unfinished_goals(&self) -> Vec<&GoalScope> {
        self.scope
            .goals
            .iter()
            .filter(|goal| !self.outcomes.contains_key(&goal.goal))
            .collect()
    }

    // The goals the session failed, with their reasons, for the serving to record.
    pub fn failed_goals(&self) -> Vec<(String, String)> {
        self.outcomes
            .iter()
            .filter_map(|(goal, o)| match o {
                GoalOutcome::Failed { reason } => Some((goal.clone(), reason.clone())),
                _ => None,
            })
            .collect()
    }

    fn pinned_targets(&self) -> BTreeSet<String> {
        let mut p: BTreeSet<String> = self.scope.goals.iter().map(|g| g.target.clone()).collect();
        for g in &self.scope.goals {
            p.extend(g.stale_anchors.iter().cloned());
            if let Some(d) = &g.doc {
                for s in &g.sections {
                    p.insert(format!("{}#{}", d, s));
                }
            }
        }
        p
    }

    pub fn render_status_full(&self) -> String {
        self.with_staged_notes(self.loaded.render_status(
            &self.skills.index_line(),
            self.skills.rendered_chars(),
            &self.pinned_targets(),
        ))
    }

    // The staged note per loaded item: the listing renders the committed snapshot,
    // and a line a staged mutation touches says so, so the model never mistakes
    // its own pending work for a lost write (a Codex session read the old statement
    // under updated: true as a lost edit). Mirrors docs/compiler/context.md#the-loaded-set.
    fn staged_notes(&self) -> BTreeMap<String, &'static str> {
        let mut notes: BTreeMap<String, &'static str> = BTreeMap::new();
        for op in &self.staged {
            let (id, note) = match op {
                Op::UpdateRequirement { id, statement, .. } => (
                    id.clone(),
                    if statement.is_some() {
                        "statement revised"
                    } else {
                        "revised"
                    },
                ),
                Op::UpdateEntity { id, .. }
                | Op::UpdateCriterion { id, .. }
                | Op::UpdateView { id, .. } => (id.clone(), "revised"),
                Op::DeleteEntity { id, .. }
                | Op::DeleteRequirement { id, .. }
                | Op::DeleteCriterion { id, .. }
                | Op::DeleteView { id, .. } => (id.clone(), "delete"),
                _ => continue,
            };
            notes.insert(id, note);
        }
        notes
    }

    fn with_staged_notes(&self, listing: String) -> String {
        let notes = self.staged_notes();
        if notes.is_empty() {
            return listing;
        }
        listing
            .lines()
            .map(|line| {
                if let Some(rest) = line.strip_prefix("- ") {
                    let id = rest.split_whitespace().next().unwrap_or("");
                    if let Some(n) = notes.get(id) {
                        return format!("{}   (staged: {})", line.trim_end(), n);
                    }
                }
                line.to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    // The opening of the batch showed the set as it is now.
    pub fn loaded_shown(&self) {
        self.last_condensed.replace(self.condensed_listing());
    }

    fn condensed_listing(&self) -> String {
        self.with_staged_notes(self.loaded.render_condensed(self.skills.rendered_chars()))
    }

    pub(super) fn condensed_status(&self) -> String {
        // Only the lines that changed: twenty-six updates echoing the same two thousand
        // characters was repetition. Mirrors docs/compiler/context.md#rendering.
        let listing = self.condensed_listing();
        let last = self.last_condensed.replace(listing.clone());
        if last == listing {
            return format!(
                "## Loaded: unchanged ({} items, {} of {} chars; skills {} besides, uncounted; graph_status renders it in full)",
                self.loaded.items.len(),
                crate::context::fmt_k(self.loaded.used()),
                crate::context::fmt_k(self.loaded.budget),
                crate::context::fmt_k(self.skills.rendered_chars())
            );
        }
        let known: BTreeSet<&str> = last.lines().skip(1).collect();
        let mut lines = listing.lines();
        let mut shown = lines.next().unwrap_or_default().to_string() + "\n";
        let mut same = 0;
        for line in lines {
            if known.contains(line) {
                same += 1;
            } else {
                shown.push_str(line);
                shown.push('\n');
            }
        }
        if same > 0 {
            shown.push_str(&format!(
                "{same} more as before; graph_status renders them\n"
            ));
        }
        shown
    }

    // Past the high-water mark, load and expand are refused with the unload
    // candidates named, until something is unloaded. Mirrors docs/compiler/context.md#policy.
    pub(super) fn refuse_past_high_water(
        &self,
        what: &str,
        target: Option<&str>,
    ) -> Result<(), ToolError> {
        // Skills show in the total but never trigger the refusal: measured over the
        // items alone. A target already held makes room for itself, so its own chars never
        // count against it. Mirrors docs/compiler/context.md#the-loaded-set.
        let held = target
            .and_then(|t| self.loaded.items.iter().find(|i| i.target == t))
            .map(|i| i.chars)
            .unwrap_or(0);
        if self.loaded.used().saturating_sub(held) <= self.loaded.high_water {
            return Ok(());
        }
        let pinned = self.pinned_targets();
        // The thing being loaded is never the thing to unload.
        let mut others: Vec<&crate::context::LoadedItem> = self.loaded.items.iter().collect();
        others.retain(|i| Some(i.target.as_str()) != target);
        others.sort_by_key(|i| std::cmp::Reverse(i.chars));
        let mut candidates = self.loaded.unload_candidates(&pinned);
        candidates.retain(|c| Some(c.as_str()) != target);
        // Without a stale item it is a large one, and one an open goal names comes last.
        for free in [true, false] {
            if candidates.is_empty() {
                let fits = others
                    .iter()
                    .filter(|i| !free || !pinned.contains(&i.target));
                let largest = fits.take(crate::limits::UNLOAD_NAMES);
                candidates = largest.map(|i| i.target.clone()).collect();
            }
        }
        Err(ToolError::new(
            "context-full",
            format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-session/context-full.md"
                )),
                what,
                candidates.join(", "),
                self.loaded.used() + self.skills.rendered_chars(),
                self.loaded.high_water,
                self.loaded.budget,
            ),
        ))
    }

    // ---- the per-goal gates ----

    // Implicit done: commit valid staged work when the model forgot the finish
    // contract or ran out of rounds. One dishonest `covered` claim must not sink the
    // rest of the turn's work: drop the offending coverage marks (those sections stay
    // unprocessed; the next build resumes them) and try once more. Mirrors
    // docs/compiler/sessions.md#budgets.
    pub fn finish_implicit(&mut self, summary: &str) -> bool {
        if self.staged.is_empty() {
            return false;
        }
        self.implicit_done = true;
        if self.dispatch("done", &json!({"summary": summary})).is_ok() {
            return true;
        }
        let staged_req_sources: Vec<(String, String)> = self
            .staged
            .iter()
            .filter_map(|o| match o {
                Op::CreateRequirement { requirement, .. } => requirement
                    .sources
                    .first()
                    .as_ref()
                    .map(|s| (s.doc.clone(), s.section.clone())),
                _ => None,
            })
            .collect();
        let snap = &self.snapshot;
        self.staged.retain(|op| match op {
            Op::SetCoverage {
                doc,
                section,
                state,
                ..
            } if state == "covered" => {
                snap.graph
                    .requirements
                    .values()
                    .any(|r| r.anchored_at(doc, section))
                    || staged_req_sources
                        .iter()
                        .any(|(d, s)| d == doc && s == section)
            }
            _ => true,
        });
        !self.staged.is_empty() && self.dispatch("done", &json!({"summary": summary})).is_ok()
    }

    pub(super) fn stage(&mut self, op: Op) -> Result<(), ToolError> {
        if self.staged.len() >= self.mutation_limit {
            return Err(ToolError::new(
                "mutation-budget",
                format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-session/the-changeset-s-mutation-budget-is-exhausted-5319c.md"
                    )),
                    self.mutation_limit
                ),
            ));
        }
        self.staged.push(op);
        Ok(())
    }
}
