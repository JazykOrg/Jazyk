// What names a section goes where the section goes, and what quotes a requirement's
// sentence goes where the requirement goes.
// Mirrors docs/compiler/alignment.md#what-goes-along.
use super::*;
use crate::align::{AlignPlan, Full, Went};

// The anchors a placement decides about, by node, section, and quote.
type Asked = BTreeSet<(String, String, String)>;

// What each requirement said and where it stood, before the operations of a commit.
pub(super) type Stood = BTreeMap<String, (String, Vec<SourceRef>)>;

fn place(s: &SourceRef) -> Full {
    Full::new(&s.doc, &s.section)
}

fn go(s: &mut SourceRef, to: &Full) {
    s.doc = to.doc.clone();
    s.section = to.section.clone();
}

fn same_sentence(a: &SourceRef, b: &SourceRef) -> bool {
    a.doc == b.doc && a.section == b.section && collapsed(&a.quote) == collapsed(&b.quote)
}

impl Store {
    // Rewrite every reference the edit moved. Each moves once, so sections that trade
    // places keep their own.
    pub(super) fn follow_sections(&mut self, plan: &AlignPlan, asked: &Asked) {
        let same = plan.exact_moves.iter().chain(&plan.renames);
        let same: BTreeMap<&Full, &Full> = same.map(|(from, to)| (from, to)).collect();
        let mut moved = same.clone();
        moved.extend(plan.carried.iter().map(|(from, to)| (from, to)));
        let along: BTreeMap<(&str, &str, &Full), &Full> = (plan.along.iter())
            .map(|a| ((a.id.as_str(), a.quote.as_str(), &a.from), &a.to))
            .collect();
        // A sentence goes with every node that quotes it there, e.g. with the mentions that
        // its requirement gave to its entities.
        let mut placed: BTreeMap<&Full, Vec<&Went>> = BTreeMap::new();
        for went in &plan.placed {
            placed.entry(&went.from).or_default().push(went);
        }
        if moved.is_empty() && along.is_empty() && placed.is_empty() {
            return;
        }
        let placed = |quote: &str, at: &Full| {
            let mut left = placed.get(at)?.iter();
            Some(&left.find(|went| same_quote(&went.quote, quote))?.to)
        };
        // The quotes a placement keeps where they are, by the entities it speaks for.
        let mut kept = Asked::new();
        for (id, r) in &mut self.graph.requirements {
            for s in &mut r.sources {
                let at = place(s);
                let to = placed(&s.quote, &at);
                let Some(to) = to.or_else(|| moved.get(&at).copied()) else {
                    continue;
                };
                if asked.contains(&(id.clone(), at.render(), s.quote.clone())) {
                    let named = r.entities.iter();
                    kept.extend(named.map(|e| (e.clone(), at.render(), collapsed(&s.quote))));
                    continue;
                }
                let flagged = self.status.reevaluate_sources.iter_mut();
                flagged
                    .filter(|f| f.requirement == *id && f.source == *s)
                    .for_each(|f| go(&mut f.source, to));
                go(s, to);
            }
        }
        for (id, e) in &mut self.graph.entities {
            for m in &mut e.mentions {
                let at = place(m);
                let to = placed(&m.quote, &at);
                let Some(to) = to.or_else(|| moved.get(&at).copied()) else {
                    continue;
                };
                let key = |quote: String| (id.clone(), at.render(), quote);
                let waits = asked.contains(&key(m.quote.clone()));
                if !waits && !kept.contains(&key(collapsed(&m.quote))) {
                    go(m, to);
                }
            }
            for s in e.attribute_quotes_mut() {
                let at = place(s);
                let key = (id.clone(), at.render(), collapsed(&s.quote));
                let to = (same.get(&at).filter(|_| !kept.contains(&key)))
                    .or_else(|| along.get(&(id.as_str(), s.quote.as_str(), &at)));
                if let Some(to) = to {
                    go(s, to);
                }
            }
        }
        for (id, c) in &mut self.graph.criteria {
            let Some(s) = &mut c.source else { continue };
            let at = place(s);
            let key = (c.requirement.clone(), at.render(), s.quote.clone());
            let to = (same.get(&at).filter(|_| !asked.contains(&key)))
                .or_else(|| along.get(&(id.as_str(), s.quote.as_str(), &at)));
            if let Some(to) = to {
                go(s, to);
            }
        }
        for d in self.graph.diagnostics.values_mut() {
            d.follow(|doc, section| moved.get(&Full::new(doc, section)).copied().cloned());
        }
    }

    pub(super) fn stood(&self) -> Stood {
        let requirements = self.graph.requirements.iter();
        requirements
            .map(|(id, r)| (id.clone(), (r.statement.clone(), r.sources.clone())))
            .collect()
    }

    // Take the criteria and quoted attributes whose text is gone to the place their
    // requirement went to since it `stood`. A new statement leaves the old evidence behind,
    // unless `applied` revised it too. `build` is the commit that moved them. Without one an
    // edit of the documents did, which marks no node.
    pub(super) fn follow_requirements(
        &mut self,
        stood: &Stood,
        applied: &[Op],
        build: Option<&str>,
    ) {
        let went: BTreeMap<&str, (&str, &[SourceRef], &Requirement)> = stood
            .iter()
            .filter_map(|(id, (said, was))| {
                let now = self.graph.requirements.get(id)?;
                let moved = (id.as_str(), (said.as_str(), was.as_slice(), now));
                (now.sources != *was).then_some(moved)
            })
            .collect();
        if went.is_empty() {
            return;
        }
        let revised = |id: &str| {
            applied.iter().any(|op| match op {
                Op::CreateCriterion { id: x, .. } | Op::UpdateCriterion { id: x, .. } => x == id,
                _ => false,
            })
        };
        let next = |id: &str, source: &SourceRef, owner: &(&str, &[SourceRef], &Requirement)| {
            let (said, was, now) = *owner;
            let elsewhere = place(source);
            let distance = |s: &SourceRef| (place(s) != elsewhere, s.doc != source.doc);
            if was.iter().any(|s| same_sentence(s, source)) {
                let still = now.sources.iter().any(|s| same_sentence(s, source));
                let restated = normalize_statement(said) != normalize_statement(&now.statement);
                if still || (restated && !revised(id)) {
                    return None;
                }
                let to = now.sources.iter();
                return to.min_by_key(|s| (was.contains(s), distance(s))).cloned();
            }
            if !was.iter().any(|s| place(s) == elsewhere) {
                return None;
            }
            let mut fresh: Vec<&SourceRef> =
                now.sources.iter().filter(|s| !was.contains(s)).collect();
            fresh.sort_by_key(|s| distance(s));
            let holds = |s: &&&SourceRef| self.quote_locates(&s.doc, &s.section, &source.quote);
            let to = fresh.iter().find(holds).or_else(|| {
                let gone = !self.has_section(&source.doc, &source.section);
                gone.then(|| fresh.first()).flatten()
            })?;
            let mut moved = source.clone();
            go(&mut moved, &place(to));
            Some(moved)
        };
        let dead = |s: &SourceRef| !self.quote_locates(&s.doc, &s.section, &s.quote);
        let mut moves: Vec<(String, SourceRef, SourceRef)> = Vec::new();
        for (id, c) in &self.graph.criteria {
            let Some(owner) = went.get(c.requirement.as_str()) else {
                continue;
            };
            let source = c.source.as_ref().filter(|s| dead(s));
            if let Some((source, to)) = source.and_then(|s| Some((s, next(id, s, owner)?))) {
                moves.push((id.clone(), source.clone(), to));
            }
        }
        let mut named: BTreeMap<&str, Vec<&(&str, &[SourceRef], &Requirement)>> = BTreeMap::new();
        for owner in went.values() {
            for e in &owner.2.entities {
                named.entry(e.as_str()).or_default().push(owner);
            }
        }
        for (id, owners) in named {
            let Some(e) = self.graph.entities.get(id) else {
                continue;
            };
            for a in &e.attributes {
                let Provenance::Quote(source) = &a.provenance else {
                    continue;
                };
                if !dead(source) {
                    continue;
                }
                if let Some(to) = owners.iter().find_map(|owner| next(id, source, owner)) {
                    moves.push((id.to_string(), source.clone(), to));
                }
            }
        }
        for (id, from, to) in moves {
            let mark = |updated: &mut Option<String>| {
                if let Some(build) = build {
                    *updated = Some(build.to_string());
                }
            };
            if let Some(c) = self.graph.criteria.get_mut(&id) {
                c.source = Some(to);
                mark(&mut c.updated);
            } else if let Some(e) = self.graph.entities.get_mut(&id) {
                mark(&mut e.updated);
                let quotes = e.attribute_quotes_mut();
                quotes.filter(|s| **s == from).for_each(|s| *s = to.clone());
            }
        }
    }

    // Whether a criterion quotes the sentence its requirement quotes.
    pub fn shares_sentence(&self, criterion: &Criterion) -> bool {
        let source = criterion.source.as_ref();
        let owner = self.graph.requirements.get(&criterion.requirement);
        source
            .zip(owner)
            .is_some_and(|(source, owner)| (owner.sources.iter()).any(|s| same_sentence(s, source)))
    }

    // The criteria on a sentence of a requirement, for the sources `of` picks.
    pub fn criteria_along(&self, requirement: &str, of: impl Fn(&&SourceRef) -> bool) -> Vec<&str> {
        let criteria = self.graph.criteria.iter().filter(|(_, c)| {
            c.requirement == requirement
                && c.source.as_ref().is_some_and(|s| of(&s))
                && self.shares_sentence(c)
        });
        criteria.map(|(id, _)| id.as_str()).collect()
    }

    // Whether a pending placement decides where a quote of a criterion or an attribute
    // goes.
    pub(crate) fn waits_for_placement(&self, id: &str, source: &SourceRef) -> bool {
        let pending = self.pending_placements();
        let mut deciding = crate::align::deciding(&self.graph, pending, id, &place(source));
        deciding.next().is_some()
    }

    // The quoted criteria of a document whose sentence is gone, apart from the ones that go
    // along with their requirement.
    pub fn stale_criteria(&self, doc: &str) -> Vec<(&String, &SourceRef)> {
        let quoted = self.graph.criteria.iter().filter_map(|(id, c)| {
            let source = c.source.as_ref().filter(|s| s.doc == doc)?;
            (!self.shares_sentence(c)).then_some((id, source))
        });
        quoted
            .filter(|(_, s)| !self.quote_locates(&s.doc, &s.section, &s.quote))
            .filter(|(id, s)| !self.waits_for_placement(id, s))
            .collect()
    }
}
