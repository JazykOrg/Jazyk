// What a goal rests on: the sections its target comes from, the extraction still open
// on them, and the documents a first extraction has not reached.
// Mirrors docs/compiler/reconciler.md#sources-of-a-goal and #link-levels.
use super::*;

// The documents that extraction still has to read, each with whether somebody asked for any
// of it. Text nobody asked for holds only other such text.
// Mirrors docs/compiler/reconciler.md#tiers.
#[derive(Clone, Debug, Default)]
pub(super) struct Unread(BTreeMap<String, bool>);

impl Unread {
    fn of<'a>(
        goals: impl Iterator<Item = (&'a String, &'a String)>,
        unasked: &BTreeSet<String>,
    ) -> Unread {
        let mut documents = BTreeMap::new();
        for (doc, goal) in goals {
            *documents.entry(doc.clone()).or_insert(false) |= !unasked.contains(goal);
        }
        Unread(documents)
    }

    // The documents a goal waits for: `asked` when somebody asked for the text it reads.
    pub(super) fn holding(&self, asked: bool) -> impl Iterator<Item = &String> {
        let holds = move |(_, by): &(&String, &bool)| **by || !asked;
        self.0.iter().filter(holds).map(|(doc, _)| doc)
    }

    pub(super) fn holds(&self, doc: &str, asked: bool) -> bool {
        self.0.get(doc).is_some_and(|by| *by || !asked)
    }
}

// The open and parked extraction goals of a board, by what they read.
#[derive(Default)]
pub(super) struct Extraction {
    // Document to its alignment goal.
    placing: BTreeMap<String, String>,
    // (document, section) to its reconcile goal.
    reading: BTreeMap<(String, String), String>,
}

impl Extraction {
    pub(super) fn add(&mut self, goal: &Goal) {
        match goal.kind.as_str() {
            "place-anchors" => {
                self.placing.insert(goal.target.clone(), goal.id.clone());
            }
            "reconcile-section" => {
                if let Some(section) = split_section_ref(&goal.target) {
                    self.reading.insert(section, goal.id.clone());
                }
            }
            _ => {}
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.placing.is_empty() && self.reading.is_empty()
    }

    // The extraction goals a goal waits for, in id order.
    pub(super) fn holding(&self, store: &Store, goal: &Goal) -> Vec<String> {
        let mut out = BTreeSet::new();
        for (doc, section) in Sources::of(store, goal).sections {
            out.extend(self.placing.get(&doc).cloned());
            out.extend(self.reading.get(&(doc, section)).cloned());
        }
        out.into_iter().collect()
    }

    // The documents an open alignment goal places anchors in.
    pub(super) fn placing(&self, unasked: &BTreeSet<String>) -> Unread {
        Unread::of(self.placing.iter(), unasked)
    }

    // The documents with an open reconcile goal.
    pub(super) fn reading(&self, unasked: &BTreeSet<String>) -> Unread {
        let goals = self.reading.iter().map(|((doc, _), goal)| (doc, goal));
        Unread::of(goals, unasked)
    }

    // The documents of an open reconcile goal on a section the graph holds nothing from:
    // what a first extraction of a later level waits for.
    pub(super) fn never_read(&self, store: &Store, unasked: &BTreeSet<String>) -> Unread {
        if self.reading.is_empty() {
            return Unread::default();
        }
        let anchored = anchored_sections(store);
        let known = |(doc, section): &(String, String)| {
            anchored.contains(&(doc.clone(), section.clone()))
                || (store.docs.get(doc)).is_some_and(|r| r.coverage.contains_key(section))
        };
        let goals = self.reading.iter().filter(|(section, _)| !known(section));
        Unread::of(goals.map(|((doc, _), goal)| (doc, goal)), unasked)
    }
}

// The documents the graph knows: one of their sections carries a coverage mark, or a
// fact is anchored in it.
pub(super) fn known_docs(store: &Store) -> BTreeSet<String> {
    store
        .docs
        .iter()
        .filter(|(_, r)| !r.coverage.is_empty())
        .map(|(d, _)| d.clone())
        .chain(anchored_sections(store).into_iter().map(|(d, _)| d))
        .collect()
}

// Every section a fact is anchored in, a fenced block through the section that owns it.
fn anchored_sections(store: &Store) -> BTreeSet<(String, String)> {
    let requirements = store.graph.requirements.values().flat_map(|r| &r.sources);
    let mentions = store.graph.entities.values().flat_map(|e| &e.mentions);
    requirements
        .chain(mentions)
        .map(|s| {
            (
                s.doc.clone(),
                goals::owning_section(store, &s.doc, &s.section),
            )
        })
        .collect()
}

// The sections a walk over the facts of a goal reaches.
struct Sources<'a> {
    store: &'a Store,
    seen: BTreeSet<String>,
    sections: BTreeSet<(String, String)>,
}

impl<'a> Sources<'a> {
    fn of(store: &'a Store, goal: &Goal) -> Sources<'a> {
        let mut s = Sources {
            store,
            seen: BTreeSet::new(),
            sections: BTreeSet::new(),
        };
        if goal.kind == "diagram-coverage" {
            match goal.target.strip_prefix("source:") {
                Some(section) => s.fact(section),
                None => {
                    for id in goal.change["candidates"].as_object().into_iter().flatten() {
                        s.fact(id.0);
                    }
                }
            }
            return s;
        }
        match goals::pair_members(&goal.target) {
            Some((a, b)) => {
                s.fact(a);
                s.fact(b);
            }
            None => s.fact(&goal.target),
        }
        if goal.kind == "conform-instance" {
            if let Some(ty) = goal.change["type"].as_str() {
                s.fact(ty);
            }
        }
        s
    }

    fn section(&mut self, doc: &str, section: &str) {
        self.sections.insert((
            doc.to_string(),
            goals::owning_section(self.store, doc, section),
        ));
    }

    // A fact no section states rests on the facts it was derived from.
    fn derived(&mut self, provenance: Option<&Provenance>) {
        if let Some(Provenance::Derived { from, .. }) = provenance {
            for f in from {
                self.fact(f);
            }
        }
    }

    // A node of any kind, or a section reference. An id the graph lost rests on nothing.
    fn fact(&mut self, id: &str) {
        let store = self.store;
        let id = store.resolve_id(id);
        if !self.seen.insert(id.to_string()) {
            return;
        }
        if let Some(r) = store.graph.requirements.get(id) {
            for s in &r.sources {
                self.section(&s.doc, &s.section);
            }
            if r.sources.is_empty() {
                self.derived(r.provenance.as_ref());
            }
        } else if let Some(e) = store.graph.entities.get(id) {
            for m in &e.mentions {
                self.section(&m.doc, &m.section);
            }
            if e.mentions.is_empty() {
                self.derived(e.provenance.as_ref());
            }
            for r in store.requirements_referencing(id) {
                self.fact(&r);
            }
        } else if let Some(v) = store.graph.views.get(id) {
            for m in &v.members {
                self.fact(m);
            }
        } else if let Some(c) = store.graph.criteria.get(id) {
            if let Some(s) = &c.source {
                self.section(&s.doc, &s.section);
            }
            self.fact(&c.requirement);
        } else if let Some((doc, section)) = split_section_ref(id) {
            self.section(&doc, &section);
        }
    }
}
