// What a build reports: the build report with its verdict line, and the per-kind
// and GC burst counts the build trace prints.
use super::*;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildReport {
    pub verdict: String,
    // Goals the board derived when the build opened.
    pub goals: usize,
    pub sessions: u32,
    pub applied: usize,
    pub parked: usize,
    pub failed: usize,
    pub blocked: usize,
    pub optional: usize,
    pub errors: usize,
    pub warnings: usize,
    pub coverage_pct: u32,
    pub tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspend_reason: Option<String>,
    // Why the build ended before its sessions reached every open goal: a cap, or an endpoint
    // that answers only errors. Mirrors docs/compiler/reconciler.md#a-build-that-stops-early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_early: Option<String>,
    // It only ran out of the sessions its command allows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out_of_sessions: bool,
    // What its sessions said about jazyk, as the feedback log holds it.
    // Mirrors docs/compiler/tools.md#feedback-tool.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feedback: Vec<serde_json::Value>,
    // Session-owned tasks the build's sweep removed.
    // Mirrors docs/consumers/gen.md#session-tasks-are-swept-when-unused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_tasks: Vec<String>,
    // The goals that read what was saved while the build ran, which it left to the next one.
    // Mirrors docs/compiler/compilation.md#a-build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub later: Vec<String>,
    // Why the verdict write was refused: the verdict and the parked goals never reached
    // disk. Mirrors docs/compiler/graph.md#concurrency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<String>,
}

impl BuildReport {
    // A build whose verdict was not saved never counts as converged.
    // Mirrors docs/compiler/compilation.md#convergence.
    pub fn converged(&self) -> bool {
        self.unsaved.is_none() && self.verdict.starts_with("converged")
    }

    // The printed verdict, naming why the build stopped early and a refused verdict write.
    // Mirrors docs/frontends/cli.md#jazyk-compile.
    pub fn verdict_line(&self) -> String {
        let mut line = self.verdict.clone();
        if let Some(why) = &self.stopped_early {
            let what = match self.converged() {
                true => "backlog left",
                false => "stopped early",
            };
            line.push_str(&format!(" ({what}: {why})"));
        }
        if let Some(why) = &self.unsaved {
            line.push_str(&format!(" (not saved: {why})"));
        }
        line
    }

    // A build that only ran out of sessions tells so, because its command goes on from there.
    // Mirrors docs/frontends/cli.md#jazyk-compile.
    pub fn exit_code(&self) -> i32 {
        let fine = self.failed + self.parked == 0 && self.unsaved.is_none();
        match (self.converged(), self.out_of_sessions && fine) {
            (true, _) => 0,
            (false, true) => 3,
            (false, false) => 1,
        }
    }

    // One line per thing its sessions said about jazyk.
    pub fn feedback_lines(&self) -> Vec<String> {
        const START: usize = 160;
        let line = |entry: &serde_json::Value| {
            let text = |key: &str| entry[key].as_str().unwrap_or_default();
            let about = match text("subject") {
                "" => String::new(),
                subject => format!(", {subject}"),
            };
            let message = text("message").split_whitespace().collect::<Vec<_>>();
            let message = crate::llm::truncate(&message.join(" "), START);
            format!("{} {}{about}: {message}", text("target"), text("kind"))
        };
        self.feedback.iter().map(line).collect()
    }
}

// What a build goes on from. The generation counts the commits of this checkout, so a fresh one
// of a compiled project says 0 beside the whole graph.
// Mirrors docs/frontends/cli.md#jazyk-compile.
pub(super) fn graph_line(store: &Store, generation: u64) -> String {
    let (requirements, entities) = (&store.graph.requirements, &store.graph.entities);
    if requirements.is_empty() && entities.is_empty() {
        return "graph: empty".into();
    }
    let (read, total) = goals::extracted(store);
    format!(
        "graph: {} requirements, {} entities, {read} of {total} sections read, local generation {generation}",
        requirements.len(),
        entities.len()
    )
}

// The count per kind of the selected open goals, largest first.
pub(super) fn selected_kinds_line(board: &Board) -> Vec<(String, usize)> {
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for g in board.selected_open_goals() {
        *by_kind.entry(g.kind.clone()).or_insert(0) += 1;
    }
    let mut kinds: Vec<(String, usize)> = by_kind.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    kinds
}

pub(super) fn kinds_line(board: &Board) -> Vec<(String, usize)> {
    let c = board.counts();
    let mut kinds: Vec<(String, usize)> = c.by_kind.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    kinds
}

// The `gc burst:` count against the limit for one GC goal.
pub(super) fn burst_measure(g: &Goal) -> (u64, u64, String) {
    if let Some(l) = g.change["limits"].as_array().and_then(|a| a.first()) {
        return (
            l["count"].as_u64().unwrap_or(0),
            l["soft"].as_u64().unwrap_or(0),
            l["limit"].as_str().unwrap_or("").to_string(),
        );
    }
    // The fan-out variant: `{fan_out, limit: {soft, hard}}`
    // (docs/compiler/goals/abstract-entity.md#the-change).
    if let Some(n) = g.change["fan_out"].as_u64() {
        return (
            n,
            g.change["limit"]["soft"].as_u64().unwrap_or(0),
            crate::limits::CHILDREN_PER_ENTITY.to_string(),
        );
    }
    match g.kind.as_str() {
        "declare-edges" => (
            g.change["entities"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0) as u64,
            1,
            "entities without edges".into(),
        ),
        "dedupe-candidates" => (
            (g.change["score"].as_f64().unwrap_or(0.0) * 100.0) as u64,
            (crate::limits::LOOKALIKE_THRESHOLD * 100.0) as u64,
            "lookalike score, percent".into(),
        ),
        _ => (
            g.change["matched"].as_array().map(|a| a.len()).unwrap_or(0) as u64,
            0,
            "matched nodes".into(),
        ),
    }
}
