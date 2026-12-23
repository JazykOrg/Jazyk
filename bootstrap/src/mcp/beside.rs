// What a commit wrote beside the edits of its batch, in one line for each kind of it.
// Mirrors docs/frontends/mcp.md#what-a-commit-writes.
use super::*;
use crate::model::Diagnostic;
use crate::store::Op;

// The first names of a list, and how many more there are.
pub(super) fn first_names(names: impl ExactSizeIterator<Item = String>) -> Vec<String> {
    let more = names.len().saturating_sub(crate::limits::TOOK_IN_NAMES);
    let mut first: Vec<String> = names.take(crate::limits::TOOK_IN_NAMES).collect();
    if more > 0 {
        first.push(format!("{more} more"));
    }
    first
}

// Each name once, with how often it came.
fn counted<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    let counts = counts.into_iter();
    counts
        .map(|(name, count)| format!("{name} ({count})"))
        .collect()
}

// Some findings by their rule. One alone comes with what it is about.
fn by_rule<'a>(findings: impl Iterator<Item = &'a Diagnostic>) -> Vec<String> {
    let mut rules: BTreeMap<&str, Vec<&Diagnostic>> = BTreeMap::new();
    for d in findings {
        rules.entry(&d.rule).or_default().push(d);
    }
    let rules = rules.into_iter();
    rules
        .map(|(rule, findings)| match findings.as_slice() {
            [d] if !d.subjects.is_empty() => format!("{rule} on {}", d.subjects.join(" and ")),
            _ => format!("{rule} ({})", findings.len()),
        })
        .collect()
}

fn strings(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(text) => {
            out.insert(text.clone());
        }
        Value::Array(entries) => entries.iter().for_each(|v| strings(v, out)),
        Value::Object(fields) => fields.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

// The judgments on file, each by its kind and what it is about. An entity keeps the ones
// about the requirements that only share a word with it.
fn judgments(store: &Store) -> BTreeSet<[&str; 3]> {
    fn of<'a>(kind: &'a str) -> impl Fn(&'a String) -> [&'a str; 3] {
        move |id| [kind, id, ""]
    }
    let d = &store.decisions;
    let entities = store.graph.entities.iter();
    let words = entities.flat_map(|(id, e)| {
        let ruled_out = e.not_about.iter();
        ruled_out.map(move |r| ["word match", id, r])
    });
    (d.pairs.keys().map(of("pair")))
        .chain(d.reviews.keys().map(of("review")))
        .chain(d.conformance.keys().map(of("conformance")))
        .chain(d.structure.keys().map(of("structure")))
        .chain(d.curation.keys().map(of("curation")))
        .chain(d.diagram_coverage.keys().map(of("diagram coverage")))
        .chain(words)
        .collect()
}

fn open_findings(store: &Store) -> BTreeMap<&String, &Diagnostic> {
    let all = store.graph.diagnostics.iter();
    all.filter(|(_, d)| d.lifecycle == "open").collect()
}

// The placement questions of a store, each with the document it stands under.
fn placements(store: &Store) -> BTreeMap<[&str; 3], &str> {
    let blocks = store.status.alignment.iter();
    let asked = blocks.flat_map(|b| b.proposals.iter().map(move |p| (p, b.doc.as_str())));
    asked
        .map(|(p, doc)| ([p.anchor.as_str(), &p.from, &p.quote], doc))
        .collect()
}

// The store a commit found, the targets of its batch, and everything its edits name.
pub(super) struct Beside {
    before: Store,
    targets: BTreeSet<String>,
    named: BTreeSet<String>,
}

impl Beside {
    pub(super) fn new(before: Store, goals: &[Goal], staged: &[Op]) -> Beside {
        let targets = goals.iter().map(|goal| goal.target.clone()).collect();
        let mut named = BTreeSet::new();
        for op in staged {
            strings(&serde_json::to_value(op).unwrap_or_default(), &mut named);
        }
        Beside {
            before,
            targets,
            named,
        }
    }

    // Say it in the reply. A later call replaces what an earlier one said.
    pub(super) fn tell(&self, now: &Store, reply: &mut Value) {
        let lines = self.lines(now);
        if !lines.is_empty() {
            reply["alsoWrote"] = json!(lines);
        }
    }

    fn lines(&self, now: &Store) -> Vec<String> {
        let other = |id: &str| !self.named.contains(id);
        let (was, is) = (&self.before.graph, &now.graph);
        let (mut followed, mut stale) = (Vec::new(), Vec::new());
        for (id, r) in is.requirements.iter().filter(|(id, _)| other(id)) {
            let old = was.requirements.get(id);
            if old.is_some_and(|old| old.sources != r.sources || old.statement != r.statement) {
                followed.push(id.clone());
            }
        }
        for (id, c) in is.criteria.iter().filter(|(id, _)| other(id)) {
            let Some(old) = was.criteria.get(id) else {
                continue;
            };
            if c.stale && !old.stale {
                stale.push(id.clone());
            } else if old.source != c.source || old.statement != c.statement {
                followed.push(id.clone());
            }
        }
        let (said, says) = (self.before.own_mentions(), now.own_mentions());
        let mentions = says.iter().filter(|(id, _)| other(id));
        let mentions = mentions.filter(|(id, says)| said.get(*id).is_some_and(|s| s != *says));
        let mentions: Vec<String> = mentions.map(|(id, _)| id.to_string()).collect();
        let diagrams = is.views.iter().filter(|(id, _)| other(id));
        let diagrams = diagrams.filter(|(id, view)| {
            let old = was.views.get(*id);
            old.is_some_and(|old| old.members != view.members)
        });
        let diagrams: Vec<String> = diagrams.map(|(id, _)| id.clone()).collect();

        let still = placements(now);
        let answered = placements(&self.before).into_iter();
        let answered = answered.filter(|(asked, doc)| {
            other(asked[0]) && !self.targets.contains(*doc) && !still.contains_key(asked)
        });
        let answered = counted(answered.map(|(_, doc)| doc));

        let (stood, stands) = (open_findings(&self.before), open_findings(now));
        let settled = stood.iter().filter(|(id, _)| other(id));
        let settled = settled.filter(|(id, _)| !stands.contains_key(*id));
        // Such a finding also goes when nothing asks for the criterion any more.
        let still_none =
            |r: &String| is.requirements.contains_key(r) && now.criteria_of(r).is_empty();
        let unasked =
            |d: &&Diagnostic| d.rule == "criterion-missing" && d.subjects.iter().all(still_none);
        let (unasked, settled): (Vec<&Diagnostic>, Vec<&Diagnostic>) =
            settled.map(|(_, d)| *d).partition(unasked);
        let unasked = unasked.iter().flat_map(|d| d.subjects.clone()).collect();
        let (mut filed, mut reworded) = (Vec::new(), Vec::new());
        for (id, d) in stands.iter().filter(|(id, _)| other(id)) {
            match stood.get(*id) {
                // `ratificationNote` speaks for these.
                None if d.rule == crate::answer::RATIFICATION => {}
                None => filed.push(*d),
                Some(old) if old.message != d.message => reworded.push(*d),
                Some(_) => {}
            }
        }
        let kept = judgments(now);
        let dropped = judgments(&self.before);
        let dropped = dropped.iter().filter(|key| !kept.contains(*key));
        let dropped = counted(dropped.map(|[kind, ..]| *kind));

        let lines = [
            ("also-followed", followed),
            ("also-mentions", mentions),
            ("also-stale", stale),
            ("also-diagrams", diagrams),
            ("also-placed", answered),
            ("also-settled", by_rule(settled.into_iter())),
            ("also-unasked", unasked),
            ("also-filed", by_rule(filed.into_iter())),
            ("also-reworded", by_rule(reworded.into_iter())),
            ("also-judged", dropped),
        ];
        let lines = lines.into_iter().filter(|(_, names)| !names.is_empty());
        lines
            .map(|(marker, names)| {
                let names = first_names(names.into_iter()).join(", ");
                SERVING.fill(marker, &[("names", &names)])
            })
            .collect()
    }
}
