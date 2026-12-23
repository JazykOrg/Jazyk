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
    let words = entities.flat_map(|(id, e)| e.not_about.iter().map(move |r| ["word", id, r]));
    (d.pairs.keys().map(of("pair")))
        .chain(d.reviews.keys().map(of("review")))
        .chain(d.conformance.keys().map(of("conformance")))
        .chain(d.structure.keys().map(of("structure")))
        .chain(d.curation.keys().map(of("curation")))
        .chain(d.diagram_coverage.keys().map(of("coverage")))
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
        let settled = counted(settled.map(|(_, d)| d.rule.as_str()));
        let (mut filed, mut reworded) = (Vec::new(), Vec::new());
        for (id, d) in stands.iter().filter(|(id, _)| other(id)) {
            match stood.get(*id) {
                // `ratificationNote` speaks for these.
                None if d.rule == crate::answer::RATIFICATION => {}
                None => filed.push(d.rule.as_str()),
                Some(old) if old.message != d.message => reworded.push(d.rule.as_str()),
                Some(_) => {}
            }
        }
        let kept = judgments(now);
        let dropped = judgments(&self.before);
        let dropped = dropped.iter().filter(|key| !kept.contains(*key)).count();
        let dropped = (dropped > 0).then(|| dropped.to_string());

        let lines = [
            ("also-followed", followed),
            ("also-mentions", mentions),
            ("also-stale", stale),
            ("also-diagrams", diagrams),
            ("also-placed", answered),
            ("also-settled", settled),
            ("also-filed", counted(filed.into_iter())),
            ("also-reworded", counted(reworded.into_iter())),
            ("also-judged", dropped.into_iter().collect()),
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
