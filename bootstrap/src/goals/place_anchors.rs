use super::*;

// ---- the per-goal gate helpers, over the store plus the staged work ----

// Proposals a place-anchors goal leaves undecided: still pending, and neither placed nor
// orphaned. Mirrors docs/compiler/goals/place-anchors.md#gate.
pub fn undecided_proposals(store: &Store, staged: &[Op], proposals: &[String]) -> Vec<String> {
    let pending: BTreeSet<&str> = store
        .pending_placements()
        .map(|p| p.anchor.as_str())
        .collect();
    proposals
        .iter()
        .filter(|a| pending.contains(a.as_str()))
        .filter(|a| {
            !staged.iter().any(|o| {
                matches!(o, Op::PlaceAnchor { id, .. } | Op::OrphanAnchor { id, .. } if id == *a)
            })
        })
        .cloned()
        .collect()
}

// Stale anchors are a contract. Each must be re-anchored (its quote locates
// again), re-recorded under its natural key, revised, or deleted. An anchor
// flagged for re-evaluation owes a decision even though its quote locates.
pub fn untouched_stale(
    store: &Store,
    staged: &[Op],
    anchors: &[String],
    scopes: &[(&str, &[String])],
) -> Vec<String> {
    let mut untouched: Vec<String> = Vec::new();
    let in_scope = |src: &SourceRef| {
        scopes.is_empty()
            || scopes.iter().any(|(doc, sections)| {
                *doc == src.doc
                    && (sections.is_empty()
                        || sections.contains(&src.section)
                        || sections.contains(&owning_section(store, doc, &src.section)))
            })
    };
    // Commit revalidates the gate against the current store. Include flags
    // introduced since this scope was opened, even if its stale list was empty.
    let mut anchors: BTreeSet<&str> = anchors.iter().map(String::as_str).collect();
    if !scopes.is_empty() {
        anchors.extend(
            store
                .status
                .reevaluate_sources
                .iter()
                .filter(|entry| in_scope(&entry.source))
                .map(|entry| entry.requirement.as_str()),
        );
        anchors.extend(store.status.reevaluate.iter().map(String::as_str));
    }
    untouched.extend(untouched_criteria(store, staged, &anchors, in_scope));
    for a in anchors {
        let Some(r) = store.graph.requirements.get(a) else {
            continue;
        };
        for src in &r.sources {
            if !in_scope(src)
                || (store.quote_locates(&src.doc, &src.section, &src.quote)
                    && !store.source_needs_reevaluation(a, src))
            {
                continue;
            }
            let addressed = staged.iter().any(|o| match o {
                Op::RemoveRequirementSource { id, source, .. } => id == a && source == src,
                Op::AddRequirementSource { id, source } => id == a && source == src,
                Op::PlaceAnchor { id, from, .. } | Op::OrphanAnchor { id, from, .. } => {
                    id == a && from == src
                }
                Op::UpdateRequirement {
                    id,
                    source: Some(source),
                    ..
                } => id == a && source.doc == src.doc && source.section == src.section,
                Op::UpdateRequirement { id, .. } => {
                    id == a && store.quote_locates(&src.doc, &src.section, &src.quote)
                }
                Op::DeleteRequirement { id, .. } => id == a,
                // A staged create that resolved to the anchor carries its id; the
                // statement-equality fallback covers pre-resolution stages.
                Op::CreateRequirement { id, requirement } => {
                    id == a
                        || (requirement.anchored_at(&src.doc, &src.section)
                            && store::normalize_statement(&requirement.statement)
                                == store::normalize_statement(&r.statement))
                }
                _ => false,
            });
            if !addressed {
                untouched.push(a.to_owned());
            }
        }
    }
    untouched.sort();
    untouched.dedup();
    untouched
}

// The criteria a changeset leaves on a sentence that is gone: the stale ones it was given,
// and the ones on the sentence of a requirement whose statement it changes.
// Mirrors docs/compiler/goals/reconcile-section.md#gate.
fn untouched_criteria(
    store: &Store,
    staged: &[Op],
    stale: &BTreeSet<&str>,
    in_scope: impl Fn(&SourceRef) -> bool,
) -> Vec<String> {
    let restated = |requirement: &str| {
        let said = store.graph.requirements.get(requirement);
        staged.iter().any(|op| {
            let now = match op {
                Op::UpdateRequirement {
                    id,
                    statement: Some(statement),
                    ..
                } if id == requirement => statement,
                Op::CreateRequirement {
                    id,
                    requirement: now,
                } if id == requirement => &now.statement,
                _ => return false,
            };
            let changed = |r: &Requirement| {
                store::normalize_statement(&r.statement) != store::normalize_statement(now)
            };
            said.is_some_and(changed)
        })
    };
    let quoted = store.graph.criteria.iter().filter(|(_, c)| {
        let gone = |s: &SourceRef| !store.quote_locates(&s.doc, &s.section, &s.quote);
        c.source.as_ref().is_some_and(|s| in_scope(s) && gone(s))
    });
    let untouched = quoted.filter(|(id, c)| {
        // One that shares the sentence takes the requirement's new quote, revised or not.
        let shared = store.shares_sentence(c);
        let owed = match shared {
            true => restated(&c.requirement),
            false => stale.contains(id.as_str()),
        };
        let settled = |op: &Op| match op {
            Op::PlaceAnchor { id: x, .. } | Op::DeleteCriterion { id: x, .. } => x == *id,
            Op::CreateCriterion { id: x, criterion } => {
                x == *id && (shared || criterion.source.is_some())
            }
            Op::UpdateCriterion { id: x, .. } => shared && x == *id,
            Op::DeleteRequirement { id: x, .. } => *x == c.requirement,
            _ => false,
        };
        owed && !staged.iter().any(settled)
    });
    untouched.map(|(id, _)| id.clone()).collect()
}

// ---- place-anchors ----

pub struct PlaceAnchors;

impl GoalKind for PlaceAnchors {
    fn kind(&self) -> &'static str {
        "place-anchors"
    }
    fn class(&self) -> Class {
        Class::Compile
    }
    fn unit(&self) -> &'static str {
        "document"
    }
    fn derive_goals(&self, store: &Store, _gen: &GenSettings) -> Vec<Goal> {
        let mut out = Vec::new();
        for rec in records_of(store, &[store::CHANGE_ALIGNMENT_PENDING]) {
            let Some(block) = store.status.alignment.iter().find(|b| b.doc == rec.subject) else {
                continue;
            };
            if block.proposals.is_empty() {
                continue;
            }
            let mut ops: BTreeMap<String, usize> = BTreeMap::new();
            for c in &block.changes {
                *ops.entry(c.op.clone()).or_insert(0) += 1;
            }
            let anchors: BTreeSet<String> =
                block.proposals.iter().map(|p| p.anchor.clone()).collect();
            let change = json!({
                "proposals": block.proposals.len(),
                "ops": ops,
                "anchors": anchors,
            });
            let ops_line: Vec<String> = ops.iter().map(|(k, n)| format!("{} {}", n, k)).collect();
            let mut hints = vec![format!(
                "{} proposal(s){}; aligned in g{}",
                block.proposals.len(),
                if ops_line.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", ops_line.join(", "))
                },
                rec.generation
            )];
            let mut loads: Vec<String> = Vec::new();
            for p in &block.proposals {
                let kind = if store.graph.requirements.contains_key(&p.anchor) {
                    "requirement"
                } else {
                    "mention"
                };
                let best = p.candidates.first();
                hints.push(format!(
                    "{} ({}): {} candidate(s), quote locates in the best: {}",
                    p.anchor,
                    kind,
                    p.candidates.len(),
                    match best {
                        Some(c) if c.quote_locates => "yes",
                        Some(_) => "no",
                        None => "no candidate (homeless)",
                    }
                ));
                if let Some(c) = best {
                    if !loads.contains(&c.section) && loads.len() < 6 {
                        loads.push(c.section.clone());
                    }
                }
            }
            hints.extend(loads.iter().map(|s| format!("load {}", s)));
            hints.push("place_anchor with reevaluate; orphan_anchor".into());
            out.push(build_goal(
                self,
                &rec.subject,
                true,
                change,
                Some(rec.cause()),
                hints,
            ));
        }
        out
    }
    fn ready(&self, _goal: &Goal, _board: &Board) -> Ready {
        Ready::Ready
    }
    fn pack(&self, store: &Store, batch: &[Goal]) -> String {
        let mut lines = Vec::new();
        for g in batch {
            lines.push(format!("- alignment:{} full", g.target));
            if let Some(block) = store.status.alignment.iter().find(|b| b.doc == g.target) {
                let mut seen = BTreeSet::new();
                for p in &block.proposals {
                    for c in &p.candidates {
                        if seen.insert(c.section.clone()) {
                            lines.push(format!("- {} stub", c.section));
                        }
                    }
                }
            }
        }
        lines.join("\n")
    }
    fn toolset(&self) -> &'static [&'static str] {
        &["place_anchor", "orphan_anchor"]
    }
    fn gates(&self, store: &Store, staged: &[Op]) -> Vec<Violation> {
        // Every proposal of a document the changeset touches is decided.
        let decided: BTreeSet<(String, String, String)> = staged
            .iter()
            .filter_map(|o| match o {
                Op::PlaceAnchor { id, from, .. } | Op::OrphanAnchor { id, from } => Some((
                    id.clone(),
                    format!("{}#{}", from.doc, from.section),
                    from.quote.clone(),
                )),
                _ => None,
            })
            .collect();
        let docs: BTreeSet<&str> = staged
            .iter()
            .filter_map(|o| match o {
                Op::PlaceAnchor { from, .. } | Op::OrphanAnchor { from, .. } => {
                    Some(from.doc.as_str())
                }
                _ => None,
            })
            .collect();
        let mut out = Vec::new();
        for b in store
            .status
            .alignment
            .iter()
            .filter(|b| docs.contains(b.doc.as_str()))
        {
            let undecided: Vec<String> = b
                .proposals
                .iter()
                .filter(|p| !decided.contains(&(p.anchor.clone(), p.from.clone(), p.quote.clone())))
                .map(|p| p.anchor.clone())
                .collect();
            if !undecided.is_empty() {
                out.push(Violation::new(
                    "undecided-proposal",
                    format!(
                        "{} still has undecided proposal(s): {}; place_anchor or orphan_anchor each",
                        b.doc,
                        undecided.join(", ")
                    ),
                ));
            }
        }
        out
    }
    // Every proposal of the goal is placed or orphaned.
    // Mirrors docs/compiler/goals/place-anchors.md#gate.
    fn goal_gate(&self, cx: &GateContext) -> Option<Violation> {
        let undecided = undecided_proposals(cx.store, cx.staged, &cx.goal.proposals);
        (!undecided.is_empty()).then(|| {
            Violation::new(
                "undecided-proposal",
                format!(
                    "{}: proposals left undecided: {}; place_anchor or orphan_anchor each",
                    cx.goal.goal,
                    undecided.join(", ")
                ),
            )
        })
    }
    fn prompt(&self) -> &'static str {
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/goals/place-anchors.md"
        ))
    }
}
