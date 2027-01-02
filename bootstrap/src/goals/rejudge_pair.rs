use super::*;

// ---- rejudge-pair ----

pub struct RejudgePair;

fn shared_entity(store: &Store, a: &str, b: &str) -> Option<String> {
    let named = |id: &str| {
        let requirement = &store.graph.requirements[id];
        requirement.entities.iter().map(|e| store.resolve_id(e))
    };
    let others: BTreeSet<&str> = named(b).collect();
    named(a).find(|e| others.contains(e)).map(String::from)
}

// Whether a finding names a statement beside these two. It may be the one in conflict.
// Mirrors docs/compiler/goals/rejudge-pair.md#gate.
pub fn names_third(store: &Store, finding: &Diagnostic, a: &str, b: &str) -> bool {
    let (a, b) = (store.resolve_id(a), store.resolve_id(b));
    let mut subjects = finding.subjects.iter().map(|s| store.resolve_id(s));
    subjects.any(|s| s.starts_with("req:") && s != a && s != b)
}

// Two statements that open findings tie, and that nobody judged as they are now.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
fn tied_goal(
    store: &Store,
    (a, b): (&str, &str),
    findings: &[String],
    questions: &[(&String, &Diagnostic)],
) -> Goal {
    let shared = shared_entity(store, a, b);
    let records = records_of(
        store,
        &[store::CHANGE_REQ_CREATED, store::CHANGE_REQ_REVISED],
    );
    let records: Vec<&ChangeRecord> = (records.into_iter())
        .filter(|rec| rec.subject == a || rec.subject == b)
        .collect();
    let changed: BTreeSet<&str> = records.iter().map(|rec| rec.subject.as_str()).collect();
    let change = json!({
        "findings": findings,
        "changed": changed,
        "shared": {"entity": shared},
    });

    let mut why = vec![format!("tied by {}", findings.join(", "))];
    for rec in &records {
        why.push(format!("{} changed in g{}", rec.subject, rec.generation));
    }
    why.extend(shared.map(|entity| format!("shares {entity}")));
    let document = |id: &str| {
        let sources = &store.graph.requirements[id].sources;
        sources.first().map(|source| source.doc.as_str())
    };
    let same_document = document(a).is_some() && document(a) == document(b);
    let mut hints = vec![why.join("; "), format!("same document: {same_document}")];
    // A diagnostic naming one side only is context, and the hint says which side.
    for (id, d) in open_diags_naming(store, &[a, b]) {
        let names = |side: &str| d.subjects.iter().any(|s| s == side);
        let place = match (names(a), names(b)) {
            (true, true) => "on the pair".to_string(),
            (true, false) => format!("on {a} only"),
            _ => format!("on {b} only"),
        };
        hints.push(format!(
            "open {} {} ({}, {}): {}",
            id,
            place,
            d.rule,
            d.severity,
            truncate(&d.message, 100)
        ));
    }
    for (id, d) in questions {
        if about(store, d, &[a, b]) {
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
    hints.push(format!("load {a}; load {b}"));
    // The standing finding carries the verdict: no second filing.
    // Mirrors docs/compiler/goals/rejudge-pair.md#tools.
    let on_the_pair_alone = (findings.iter())
        .filter_map(|id| store.graph.diagnostics.get(id))
        .any(|d| !names_third(store, d, a, b));
    let verdicts = match on_the_pair_alone {
        true => include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/goals-rejudge_pair/on-the-pair.md"
        )),
        false => include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/goals-rejudge_pair/on-another-statement-too.md"
        )),
    };
    hints.push(verdicts.trim().replace("{}", &findings.join(", ")));
    let target = pair_target(a, b);
    build_goal(
        &RejudgePair,
        &target,
        true,
        change,
        earliest_cause(&records),
        hints,
    )
}

// The statement that a deletion left in an open finding, with the deleted one.
fn survivor_goal(store: &Store, rec: &ChangeRecord) -> Option<Goal> {
    let survivor = &rec.subject;
    let deleted = str_list(&rec.detail["deleted"]);
    let dead = deleted.first()?;
    let finding = rec.detail["diagnostic"].as_str()?;
    let open = store.graph.diagnostics.get(finding)?.lifecycle == "open";
    if rec.via != "subjects" || !open || !store.graph.requirements.contains_key(survivor) {
        return None;
    }
    let hints = vec![
        format!(
            "{dead} (deleted in g{}); {finding} names it",
            rec.generation
        ),
        format!("load {survivor}"),
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/goals-rejudge_pair/on-a-deleted-statement.md"
        ))
        .trim()
        .to_string(),
    ];
    let change = json!({"deleted": deleted, "diagnostic": finding, "survivor": survivor});
    let target = pair_target(survivor, dead);
    Some(build_goal(
        &RejudgePair,
        &target,
        true,
        change,
        Some(rec.cause()),
        hints,
    ))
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
        let _scope = store::ReadScope::within(store);
        // A review that is due settles the findings on the statements of its entity.
        let due = records_of(store, &[store::CHANGE_ENTITY]).into_iter();
        let due: BTreeSet<&str> = due.map(|rec| rec.subject.as_str()).collect();
        let under_review = |id: &str| {
            let requirement = store.graph.requirements.get(id);
            let named = requirement.into_iter().flat_map(|r| &r.entities);
            named.map(|e| store.resolve_id(e)).any(|e| due.contains(e))
        };
        let questions = open_questions(store);
        let mut out = Vec::new();
        for ((a, b), findings) in store.unjudged_pairs() {
            if !under_review(&a) && !under_review(&b) {
                out.push(tied_goal(store, (&a, &b), &findings, &questions));
            }
        }
        for rec in records_of(store, &[store::CHANGE_NODE_DELETED]) {
            if !under_review(&rec.subject) {
                out.extend(survivor_goal(store, rec));
            }
        }
        out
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
