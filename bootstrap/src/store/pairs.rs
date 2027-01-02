// The pairs of requirements that open findings tie, and who judged them.
// Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
use super::v5::pair_key;
use super::*;

// Whether a finding says that statements conflict or repeat each other.
fn ties_statements(finding: &Diagnostic) -> bool {
    let rule = finding.rule.as_str();
    finding.lifecycle == "open" && matches!(rule, "contradiction" | "duplicate-requirement")
}

// Whether merges, each given as the kept and the absorbed requirement, leave one statement
// of all that such a finding ties. The finding is over then.
// Mirrors docs/compiler/model/diagnostic.md#lifecycle-and-triage.
pub(crate) fn merged_into_one<'a>(finding: &'a Diagnostic, merges: &[(&'a str, &'a str)]) -> bool {
    let statement = |id: &&str| id.starts_with("req:") || id.starts_with("crit:");
    let named = finding.subjects.iter().map(String::as_str);
    let mut named: BTreeSet<&str> = named.filter(statement).collect();
    let before = named.len();
    for (keep, absorb) in merges {
        if named.remove(absorb) {
            named.insert(keep);
        }
    }
    ties_statements(finding) && before > 1 && named.len() == 1
}

impl Store {
    // The pairs that a finding ties: its first requirement, by id, with each other one. So
    // a change of any of them touches one of its pairs.
    pub(crate) fn tied_by(&self, finding: &Diagnostic) -> Vec<(String, String)> {
        if !ties_statements(finding) {
            return Vec::new();
        }
        let named = finding.subjects.iter().map(|s| self.resolve_id(s));
        let living: BTreeSet<&str> = named
            .filter(|id| self.graph.requirements.contains_key(*id))
            .collect();
        let mut living = living.into_iter().map(String::from);
        let Some(first) = living.next() else {
            return Vec::new();
        };
        living.map(|other| (first.clone(), other)).collect()
    }

    // Every pair that open findings tie, with the findings.
    pub(crate) fn tied_pairs(&self) -> BTreeMap<(String, String), Vec<String>> {
        let mut out = BTreeMap::<_, Vec<String>>::new();
        for (id, finding) in &self.graph.diagnostics {
            for pair in self.tied_by(finding) {
                out.entry(pair).or_default().push(id.clone());
            }
        }
        out
    }

    // The ones of them that nobody judged as both statements are now.
    pub(crate) fn unjudged_pairs(&self) -> BTreeMap<(String, String), Vec<String>> {
        let mut pairs = self.tied_pairs();
        pairs.retain(|(a, b), _| !self.is_judged(a, b));
        pairs
    }

    // Whether somebody judged two statements as they are now.
    pub(crate) fn is_judged(&self, a: &str, b: &str) -> bool {
        let decision = self.decisions.pairs.get(&pair_key(a, b));
        decision.is_some_and(|decision| self.holds_both(decision, a, b))
    }

    pub(super) fn holds_both(&self, decision: &PairDecision, a: &str, b: &str) -> bool {
        let holds = |id: &str| {
            let then = decision.statements.get(id);
            then.is_some() && then == self.statement_hash_of(id).as_ref()
        };
        holds(a) && holds(b)
    }

    // Whether an open finding says that two statements conflict or repeat each other.
    pub(crate) fn are_tied(&self, a: &str, b: &str) -> bool {
        let names = |finding: &Diagnostic, id: &str| finding.subjects.iter().any(|s| s == id);
        let mut findings = self.graph.diagnostics.values();
        findings.any(|d| ties_statements(d) && names(d, a) && names(d, b))
    }

    // The findings that a merge ends.
    pub(super) fn ended_by_merge(&self, keep: &str, absorb: &str) -> Vec<String> {
        let findings = self.graph.diagnostics.iter();
        let ended = findings.filter(|(_, finding)| merged_into_one(finding, &[(keep, absorb)]));
        ended.map(|(id, _)| id.clone()).collect()
    }

    // Whether the reviews of one entity read both statements as they are now.
    pub(crate) fn were_compared(&self, a: &str, b: &str) -> bool {
        let Some(requirement) = self.graph.requirements.get(a) else {
            return false;
        };
        let named = requirement.entities.iter().map(|e| self.resolve_id(e));
        let mut reviews = named.filter_map(|entity| self.decisions.reviews.get(entity));
        reviews.any(|review| {
            let read = |id: &str| {
                let then = review.read.get(id);
                then.is_some() && then == self.statement_hash_of(id).as_ref()
            };
            read(a) && read(b)
        })
    }

    // What a commit judged about pairs: the verdicts of its goals, the findings it filed,
    // and the ones that its reviews let stand. `saw` tells whether its session had a
    // statement as the graph held it.
    // Mirrors docs/compiler/goals/rejudge-pair.md#created-when.
    pub(super) fn mark_pairs_judged(
        &mut self,
        resolved: &[Resolved],
        applied: &[Op],
        saw: impl Fn(&str) -> bool,
    ) {
        let mut judged: Vec<(String, String, &str)> = Vec::new();
        let mut standing: BTreeSet<&str> = applied
            .iter()
            .filter_map(|op| match op {
                Op::ReportDiagnostic { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        for r in resolved {
            let Some((kind, target)) = crate::goals::parse_goal_id(&r.goal) else {
                continue;
            };
            let list = |key: &str| r.evidence[key].as_array().into_iter().flatten();
            match kind {
                "consolidate-requirements" => {
                    let sides = list("distinct").map(|pair| (&pair["a"], &pair["b"]));
                    let sides = sides.filter_map(|(a, b)| Some((a.as_str()?, b.as_str()?)));
                    judged.extend(sides.map(|(a, b)| (a.into(), b.into(), "distinct")));
                }
                "review-entity" => {
                    let stand = list("diagnostics").filter(|d| d["verdict"] == "stands");
                    standing.extend(stand.filter_map(|d| d["id"].as_str()));
                }
                "rejudge-pair" => {
                    let named = r.evidence.as_str();
                    let named = named.or_else(|| r.evidence["verdict"].as_str());
                    let verdict = match named.map(str::trim) {
                        Some("consistent") => "consistent",
                        Some("contradiction") => "diagnosed",
                        _ => continue,
                    };
                    let sides = crate::goals::pair_members(target).into_iter();
                    judged.extend(sides.map(|(a, b)| (a.into(), b.into(), verdict)));
                }
                _ => {}
            }
        }
        let standing = standing.into_iter().map(|id| self.resolve_id(id));
        for finding in standing.filter_map(|id| self.graph.diagnostics.get(id)) {
            let tied = self.tied_by(finding).into_iter();
            judged.extend(tied.map(|(a, b)| (a, b, "diagnosed")));
        }
        for (a, b, verdict) in judged {
            if saw(&a) && saw(&b) {
                self.write_pair_decision(&a, &b, verdict);
            }
        }
    }

    fn write_pair_decision(&mut self, a: &str, b: &str, verdict: &str) {
        let (Some(left), Some(right)) = (self.statement_hash_of(a), self.statement_hash_of(b))
        else {
            return;
        };
        if a == b {
            return;
        }
        let decision = PairDecision {
            verdict: verdict.into(),
            statements: BTreeMap::from([(a.into(), left), (b.into(), right)]),
        };
        self.decisions.pairs.insert(pair_key(a, b), decision);
    }
}
