use super::*;

// ---- rejudge-pair ----

pub struct RejudgePair;

fn shared_entity(store: &Store, a: &Requirement, b: &Requirement) -> Option<String> {
    let bs: BTreeSet<&str> = b.entities.iter().map(|e| store.resolve_id(e)).collect();
    a.entities
        .iter()
        .map(|e| store.resolve_id(e))
        .find(|e| bs.contains(e))
        .map(String::from)
}

// Whether a finding names a statement beside these two. It may be the one in conflict.
// Mirrors docs/compiler/goals/rejudge-pair.md#gate.
pub fn names_third(store: &Store, finding: &Diagnostic, a: &str, b: &str) -> bool {
    let (a, b) = (store.resolve_id(a), store.resolve_id(b));
    let mut subjects = finding.subjects.iter().map(|s| store.resolve_id(s));
    subjects.any(|s| s.starts_with("req:") && s != a && s != b)
}

// A pair the cap holds back: it derives no goal until a slot frees on the full side.
#[derive(Clone, Debug, PartialEq)]
pub struct WaitingPair {
    pub target: String,
    pub score: usize,
    // The side or sides holding `pairs-per-requirement` open pairs.
    pub full: Vec<String>,
    pub cause: Cause,
}

// The pair board: the open pair goals with their scores by goal id, and the pairs waiting
// under the cap.
#[derive(Debug, Default)]
pub struct PairPlan {
    pub open: Vec<Goal>,
    pub scores: BTreeMap<String, usize>,
    pub waiting: BTreeMap<String, WaitingPair>,
}

impl PairPlan {
    // The waiting pair for a goal id or a pair target.
    pub fn waiting_for(&self, id_or_target: &str) -> Option<&WaitingPair> {
        let id = if id_or_target.starts_with("g:rejudge-pair:") {
            id_or_target.to_string()
        } else {
            goal_id("rejudge-pair", id_or_target)
        };
        self.waiting.get(&id)
    }
}

// Every candidate pair from the created, revised, and node-deleted records, placed
// in one deterministic order and opened while both sides have a slot: pinned pairs
// first (sticky, a dead diagnostic subject, parked, failed; a failed pair holds no
// slot), then by score, highest first, ties by target. The rest wait and derive no
// goal. Mirrors docs/compiler/reconciler.md#pairs.
pub fn pair_plan(store: &Store) -> PairPlan {
    let _scope = store::ReadScope::within(store);
    let mut pairs: BTreeMap<String, PairWork> = BTreeMap::new();
    // The scorer's inputs once for the pass (docs/compiler/reconciler.md#pairs).
    let scoring = store.pair_scoring();
    for rec in records_of(
        store,
        &[store::CHANGE_REQ_CREATED, store::CHANGE_REQ_REVISED],
    ) {
        let rid = &rec.subject;
        if !store.graph.requirements.contains_key(rid) {
            continue;
        }
        for (nbr, score) in store.pair_review_candidates_with(rec, &scoring) {
            if !store.graph.requirements.contains_key(&nbr) {
                continue;
            }
            let tied = !findings_on_pair(store, rid, &nbr).is_empty();
            let cause = Cause {
                generation: rec.generation,
                mutation: rec.mutation,
                via: "entities".into(),
            };
            match pairs.entry(pair_target(rid, &nbr)) {
                // The same pair from the other side: the earliest cause names the
                // goal, the score is the same from either side.
                std::collections::btree_map::Entry::Occupied(mut pair) => {
                    let p = pair.get_mut();
                    p.score = p.score.max(score);
                    p.tied |= tied;
                    if (cause.generation, cause.mutation) < (p.cause.generation, p.cause.mutation) {
                        p.cause = cause;
                        p.origin = Origin::Changed(rec, nbr);
                    }
                }
                std::collections::btree_map::Entry::Vacant(pair) => {
                    pair.insert(PairWork {
                        origin: Origin::Changed(rec, nbr),
                        cause,
                        score,
                        tied,
                        pinned: false,
                    });
                }
            }
        }
    }
    // A surviving subject of an open pair diagnostic whose partner died.
    for rec in records_of(store, &[store::CHANGE_NODE_DELETED]) {
        if rec.via != "subjects" || !rec.subject.starts_with("req:") {
            continue;
        }
        if !store.graph.requirements.contains_key(&rec.subject) {
            continue;
        }
        let deleted = str_list(&rec.detail["deleted"]);
        let Some(dead) = deleted.first() else {
            continue;
        };
        let did = rec.detail["diagnostic"].as_str().unwrap_or("").to_string();
        if !store
            .graph
            .diagnostics
            .get(&did)
            .is_some_and(|d| d.lifecycle == "open")
        {
            continue;
        }
        let target = pair_target(&rec.subject, dead);
        if let Some(p) = pairs.get_mut(&target) {
            p.tied = true;
            continue;
        }
        let hints = vec![
            format!(
                "{} (deleted in g{}); {} names it",
                dead, rec.generation, did
            ),
            format!("load {}", rec.subject),
            "skill judgment; resolve_diagnostic when the finding died with the requirement, report_diagnostic to refile it".into(),
        ];
        pairs.insert(
            target,
            PairWork {
                origin: Origin::Survived(
                    json!({"deleted": deleted, "diagnostic": did, "survivor": rec.subject}),
                    hints,
                ),
                cause: rec.cause(),
                score: 0,
                tied: true,
                pinned: false,
            },
        );
    }
    // A parked or failed pair is pinned: it stays on the board with its state. A
    // failed pair holds no slot. Mirrors docs/compiler/reconciler.md#parked-and-failed.
    let parked: BTreeSet<&str> = store
        .status
        .parked
        .iter()
        .filter(|g| g.goal.kind == "rejudge-pair")
        .map(|g| g.goal.target.as_str())
        .collect();
    let failed: BTreeSet<&str> = store
        .status
        .failed
        .iter()
        .filter(|f| f.goal.kind == "rejudge-pair")
        .map(|f| f.goal.target.as_str())
        .collect();
    for (target, p) in pairs.iter_mut() {
        p.pinned = p.tied || parked.contains(target.as_str()) || failed.contains(target.as_str());
    }

    // The order: pinned by target, then score descending, ties by target.
    let mut order: Vec<(&String, &PairWork)> = pairs.iter().collect();
    order.sort_by(|(ta, a), (tb, b)| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| {
                if a.pinned {
                    std::cmp::Ordering::Equal
                } else {
                    b.score.cmp(&a.score)
                }
            })
            .then_with(|| ta.cmp(tb))
    });
    let cap = limits::PAIRS_PER_REQUIREMENT_CAP;
    let mut degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut opened: Vec<&String> = Vec::new();
    let mut waiting: BTreeMap<String, WaitingPair> = BTreeMap::new();
    let mut waiting_by_side: BTreeMap<String, usize> = BTreeMap::new();
    for (target, p) in order {
        let Some((a, b)) = pair_members(target) else {
            continue;
        };
        let full: Vec<String> = [a, b]
            .iter()
            .filter(|s| degree.get(**s).copied().unwrap_or(0) >= cap)
            .map(|s| s.to_string())
            .collect();
        if p.pinned || full.is_empty() {
            opened.push(target);
            if !failed.contains(target.as_str()) {
                *degree.entry(a).or_insert(0) += 1;
                *degree.entry(b).or_insert(0) += 1;
            }
        } else {
            for s in [a, b] {
                *waiting_by_side.entry(s.to_string()).or_insert(0) += 1;
            }
            waiting.insert(
                goal_id("rejudge-pair", target),
                WaitingPair {
                    target: target.clone(),
                    score: p.score,
                    full,
                    cause: p.cause.clone(),
                },
            );
        }
    }
    // What a goal says about its pair is written for the open ones alone.
    let kind = &RejudgePair;
    let mut evidence = Evidence {
        store,
        scoring: &scoring,
        questions: open_questions(store),
        words: BTreeMap::new(),
    };
    let mut scores = BTreeMap::new();
    let open = opened
        .into_iter()
        .map(|target| {
            let p = &pairs[target];
            scores.insert(goal_id("rejudge-pair", target), p.score);
            let (change, mut hints) = match &p.origin {
                Origin::Changed(rec, nbr) => evidence.of(rec, nbr),
                Origin::Survived(change, hints) => (change.clone(), hints.clone()),
            };
            if let Some((a, b)) = pair_members(target) {
                let side = |s: &str| match waiting_by_side.get(s).copied().unwrap_or(0) {
                    0 => format!("{}: none waiting", s),
                    n => format!("{}: {} pair(s) waiting", s, n),
                };
                hints.push(format!("score {}; {}, {}", p.score, side(a), side(b)));
            }
            let mandatory = p.tied || is_close(p.score);
            build_goal(
                kind,
                target,
                mandatory,
                change,
                Some(p.cause.clone()),
                hints,
            )
        })
        .collect();
    PairPlan {
        open,
        scores,
        waiting,
    }
}

// Whether two statements are close enough that the verdict waits for their judgment.
// Mirrors docs/compiler/reconciler.md#pairs.
pub fn is_close(score: usize) -> bool {
    score >= limits::PAIR_CLOSE_SCORE
}

// A pair on its way to the board, with the one record or finding that names its goal.
struct PairWork<'a> {
    origin: Origin<'a>,
    cause: Cause,
    score: usize,
    // An open finding names both sides, or the one that is left.
    tied: bool,
    // It opens before the others, whatever its score.
    pinned: bool,
}

enum Origin<'a> {
    // A created or revised requirement, and the other side.
    Changed(&'a ChangeRecord, String),
    // The side a deletion left: the goal's change and its hints.
    Survived(Value, Vec<String>),
}

// The open contradiction and duplicate findings that name both sides.
fn findings_on_pair(store: &Store, a: &str, b: &str) -> Vec<String> {
    open_diags_naming(store, &[a, b])
        .into_iter()
        .filter(|(_, d)| {
            (d.rule == "contradiction" || d.rule == "duplicate-requirement")
                && d.subjects.iter().any(|s| s == a)
                && d.subjects.iter().any(|s| s == b)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

// The content words of one statement, in order and as a set of stems.
struct Words {
    said: Vec<(String, String)>,
    stems: BTreeSet<String>,
}

// What the goals of a pass say about their pairs. Each statement's words are read once.
struct Evidence<'a> {
    store: &'a Store,
    scoring: &'a store::PairScoring,
    questions: Vec<(&'a String, &'a Diagnostic)>,
    words: BTreeMap<&'a str, Words>,
}

impl<'a> Evidence<'a> {
    fn read(&mut self, id: &'a str) {
        let store = self.store;
        self.words.entry(id).or_insert_with(|| {
            let r = &store.graph.requirements[id];
            let said = content_token_words(store, &r.statement, &r.entities);
            let stems = said.iter().map(|(stem, _)| stem.clone()).collect();
            Words { said, stems }
        });
    }

    // The change of a pair and the hints on it, seen from the requirement that changed.
    fn of(&mut self, rec: &'a ChangeRecord, nbr: &str) -> (Value, Vec<String>) {
        let store = self.store;
        let rid = &rec.subject;
        let (Some(req), Some((nbr, other))) = (
            store.graph.requirements.get(rid),
            store.graph.requirements.get_key_value(nbr),
        ) else {
            return (Value::Null, Vec::new());
        };
        self.read(rid);
        self.read(nbr);
        let shared_ent = shared_entity(store, req, other);
        // The words both statements share, minus the shared entities' boilerplate
        // the scorer dropped (docs/compiler/reconciler.md#pairs).
        let boilerplate = store.pair_boilerplate_with(req, other, self.scoring);
        let mut tokens: Vec<String> = Vec::new();
        for (stemmed, word) in &self.words[rid.as_str()].said {
            if self.words[nbr.as_str()].stems.contains(stemmed)
                && !boilerplate.contains(&store::content_stem(word))
                && !tokens.contains(stemmed)
            {
                tokens.push(stemmed.clone());
            }
        }
        let sticky = findings_on_pair(store, rid, nbr);
        let verb = if rec.kind == store::CHANGE_REQ_CREATED {
            "created"
        } else {
            "revised"
        };
        let change = json!({
            verb: rid,
            "fields": rec.detail["fields"],
            "shared": {"entity": shared_ent, "tokens": tokens},
            "sticky": sticky,
        });
        let same_doc = match (req.sources.first(), other.sources.first()) {
            (Some(a), Some(b)) => a.doc == b.doc,
            _ => false,
        };
        let mut hints = vec![format!(
            "{} {} in g{}{}{}",
            verb,
            rid,
            rec.generation,
            shared_ent
                .as_ref()
                .map(|e| format!("; shares {}", e))
                .unwrap_or_default(),
            if tokens.is_empty() {
                String::new()
            } else {
                format!(" and tokens {}", tokens.join(", "))
            }
        )];
        if !sticky.is_empty() {
            hints.push(format!("sticky: {}", sticky.join(", ")));
        }
        hints.push(format!("same document: {}", same_doc));
        let diags = open_diags_naming(store, &[rid, nbr]);
        if diags.is_empty() {
            hints.push("no open diagnostic on either side".into());
        } else {
            // A diagnostic naming both sides is on the pair; one naming one side
            // is context, and the hint says which.
            for (id, d) in diags {
                let on_pair =
                    d.subjects.iter().any(|s| s == rid) && d.subjects.iter().any(|s| s == nbr);
                let where_ = if on_pair {
                    "on the pair".to_string()
                } else if d.subjects.iter().any(|s| s == rid) {
                    format!("on {} only", rid)
                } else {
                    format!("on {} only", nbr)
                };
                hints.push(format!(
                    "open {} {} ({}, {}): {}",
                    id,
                    where_,
                    d.rule,
                    d.severity,
                    truncate(&d.message, 100)
                ));
            }
        }
        for (id, d) in &self.questions {
            if about(store, d, &[rid, nbr]) {
                hints.push(format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/goals-rejudge_pair/open-question.md"
                    )),
                    id,
                    d.subjects.join(", "),
                    truncate(&d.message, 160)
                ));
            }
        }
        hints.push(format!("load {}; load {}", rid, nbr));
        if sticky.is_empty() {
            hints.push(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/goals-rejudge_pair/verdict-tools.md"
                ))
                .into(),
            );
        } else {
            // The standing finding is the verdict's carrier: no second filing.
            // Mirrors docs/compiler/goals/rejudge-pair.md#tools.
            let on_the_pair_alone = sticky.iter().any(|id| {
                (store.graph.diagnostics.get(id)).is_some_and(|d| !names_third(store, d, rid, nbr))
            });
            let findings = sticky.join(", ");
            hints.push(if on_the_pair_alone {
                format!(
                    "skill judgment; {} already stands on the pair: settle_pairs verdict contradiction (or duplicate) carries it and files nothing, resolved closes it when the conflict is gone, consistent is wrong while it stands",
                    findings
                )
            } else {
                let hint = format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/goals-rejudge_pair/on-another-statement-too.md"
                    )),
                    findings
                );
                hint.trim().to_string()
            });
        }
        (change, hints)
    }
}

impl GoalKind for RejudgePair {
    fn kind(&self) -> &'static str {
        "rejudge-pair"
    }
    fn class(&self) -> Class {
        Class::Compile
    }
    fn unit(&self) -> &'static str {
        "pair"
    }
    fn derive_goals(&self, store: &Store, _gen: &GenSettings) -> Vec<Goal> {
        pair_plan(store).open
    }
    fn ready(&self, goal: &Goal, board: &Board) -> Ready {
        sources_ready(goal, board)
    }
    fn pack(&self, _store: &Store, batch: &[Goal]) -> String {
        let mut lines = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for g in batch {
            if let Some((a, b)) = pair_members(&g.target) {
                for id in [a, b] {
                    if seen.insert(id.to_string()) {
                        lines.push(format!("- {} full", id));
                    }
                }
            }
            if let Some(e) = g.change["shared"]["entity"].as_str() {
                if seen.insert(e.to_string()) {
                    lines.push(format!("- {} stub", e));
                }
            }
        }
        lines.join("\n")
    }
    fn toolset(&self) -> &'static [&'static str] {
        &[
            "update_requirement",
            "delete_requirement",
            "merge_requirements",
            "update_entity",
            "report_diagnostic",
            "resolve_diagnostic",
            crate::tools::PAIR_SETTLE_TOOL,
        ]
    }
    fn gates(&self, store: &Store, staged: &[Op]) -> Vec<Violation> {
        let mut out = Vec::new();
        for op in staged {
            if let Op::ReportDiagnostic { diagnostic, .. } = op {
                for s in &diagnostic.subjects {
                    let exists = store.graph.requirements.contains_key(s)
                        || store.graph.entities.contains_key(s)
                        || staged
                            .iter()
                            .any(|o| matches!(o, Op::CreateRequirement { id, .. } if id == s));
                    if !exists {
                        out.push(Violation::new(
                            "unknown-id",
                            format!("diagnostic subject {} does not exist", s),
                        ));
                    }
                }
            }
            if let Op::DeleteRequirement { id, reason } = op {
                if reason.trim().is_empty() {
                    out.push(Violation::new(
                        "reason-required",
                        format!("delete_requirement {} carries no reason", id),
                    ));
                }
            }
        }
        out
    }
    fn prompt(&self) -> &'static str {
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/goals/rejudge-pair.md"
        ))
    }
}
