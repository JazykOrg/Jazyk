// What a link says now: where its intent stands, which of its files changed, moved, or
// went away, and what it covers. Computed on every read and never stored.
// Mirrors docs/compiler/trace.md#status.
use super::authority::{outcome, Suggestion};
use super::change::is_under;
use super::files::names_test;
use super::items::{fold, place, Link, LinkTest};
use super::world::{Doc, Part, World};
use crate::gen::GenSettings;
use crate::model::hash_hex;
use crate::vfs::VPathExt;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Current,
    IntentChanged,
    CodeChanged,
    IntentGone,
    CodeGone,
    Suggested,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Current => "current",
            Status::IntentChanged => "intent-changed",
            Status::CodeChanged => "code-changed",
            Status::IntentGone => "intent-gone",
            Status::CodeGone => "code-gone",
            Status::Suggested => "suggested",
        }
    }
}

// What became of the anchored text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Same,
    Changed,
    Gone,
    // It is a suggestion's text: nobody answered it, or somebody declined it.
    Suggested,
    Rejected,
}

#[derive(Clone, Debug)]
pub struct State {
    pub intent: Intent,
    // The document and section the anchor stands at now.
    pub at: Option<(String, Option<String>)>,
    // The implementing files whose content changed, as they are named now. In a link that
    // names tests alone, the tests are what implements it.
    pub changed: Vec<String>,
    // The other linked test files whose content changed.
    pub retested: Vec<String>,
    // Old path → new path.
    pub moved: BTreeMap<String, String>,
    pub gone: Vec<String>,
    // The named tests their file no longer contains, by its path now.
    pub lost: Vec<(String, String)>,
}

impl State {
    pub fn status(&self) -> Status {
        match self.intent {
            Intent::Gone | Intent::Rejected => Status::IntentGone,
            Intent::Suggested => Status::Suggested,
            _ if !self.gone.is_empty() => Status::CodeGone,
            Intent::Changed => Status::IntentChanged,
            Intent::Same if !self.changed.is_empty() => Status::CodeChanged,
            Intent::Same => Status::Current,
        }
    }

    pub fn place(&self) -> Option<String> {
        self.at
            .as_ref()
            .map(|(doc, section)| place(doc, section.as_deref()))
    }

    // The path a linked file has now.
    pub fn now<'a>(&'a self, path: &'a str) -> &'a str {
        self.moved.get(path).map_or(path, String::as_str)
    }

    pub fn lacks(&self, test: &LinkTest) -> bool {
        let path = self.now(&test.path);
        test.name
            .as_ref()
            .is_some_and(|name| self.lost.iter().any(|(p, n)| p == path && n == name))
    }
}

// The requirements by the document and section that state them.
#[derive(Debug, Default)]
pub struct Stated {
    on_disk: std::collections::HashMap<(String, String), Vec<(usize, String)>>,
    outdated: BTreeMap<(String, String), Vec<(usize, String)>>,
}

// A ledger row read as a link on its requirement.
// Mirrors docs/compiler/trace.md#existing-bindings.
#[derive(Clone, Debug)]
pub struct Bound {
    pub requirement: String,
    pub status: Status,
    pub files: Vec<String>,
    // The path, the test's name, and the last verdict.
    pub tests: Vec<(String, String, String)>,
}

// One test a ledger row ran, with what it stood on then.
#[derive(Clone, Debug)]
pub struct Run {
    set: usize,
    name: String,
    verdict: String,
    hash: String,
    // The files the row judged, as the ledger writes them, and their hash.
    files: Vec<String>,
    files_hash: String,
    at: Option<String>,
}

// Who covers a piece of intent or a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    Link(usize, String),
    // A ledger row, by its place in its set's list.
    Row(usize, usize),
}

impl World {
    pub fn links(&self) -> impl Iterator<Item = (usize, &String, &Link)> {
        self.sets
            .iter()
            .enumerate()
            .flat_map(|(i, s)| s.links.iter().map(move |(id, l)| (i, id, l)))
    }

    pub fn find_link(&self, id: &str) -> Option<(usize, &Link)> {
        self.links()
            .find(|(_, i, _)| i.as_str() == id)
            .map(|(set, _, link)| (set, link))
    }

    pub fn state(&self, set: usize, id: &str, link: &Link) -> Rc<State> {
        if let Some(known) = self.states.borrow().get(id) {
            return known.clone();
        }
        let state = Rc::new(self.read_state(set, link));
        self.states
            .borrow_mut()
            .insert(id.to_string(), state.clone());
        state
    }

    fn read_state(&self, set: usize, link: &Link) -> State {
        let (intent, at) = match &link.requirement {
            Some(id) => self.requirement_intent(set, id, link.intent_hash.as_deref()),
            None => self.text_intent(set, link),
        };
        let mut state = State {
            intent,
            at,
            changed: Vec::new(),
            retested: Vec::new(),
            moved: BTreeMap::new(),
            gone: Vec::new(),
            lost: Vec::new(),
        };
        let files = link.files.iter().map(|(path, hash)| (path, hash, None));
        let tests = link.tests.iter().map(|t| (&t.path, &t.hash, Some(t)));
        for (path, hash, test) in files.chain(tests) {
            if state.gone.contains(path) {
                continue;
            }
            let now = if self.exists(path) {
                path.clone()
            } else if let Some(to) = state.moved.get(path) {
                to.clone()
            } else if let Some(to) = self.moved_to(path, hash) {
                state.moved.insert(path.clone(), to.clone());
                to
            } else {
                state.gone.push(path.clone());
                continue;
            };
            if self.hash_of(&now).is_none_or(|h| h == *hash) {
                continue;
            }
            // A name that was there when somebody recorded it is missing only from a file
            // that changed since.
            if let Some(name) = test.and_then(|t| t.name.as_ref()) {
                if !self.contains_test(&now, name) {
                    state.lost.push((now, name.clone()));
                    continue;
                }
            }
            let list = if test.is_none() || link.files.is_empty() {
                &mut state.changed
            } else {
                &mut state.retested
            };
            if !list.contains(&now) {
                list.push(now);
            }
        }
        state
    }

    // Whether a test file holds a test of this name.
    pub fn contains_test(&self, path: &str, name: &str) -> bool {
        let mut texts = self.texts.borrow_mut();
        let text = texts.entry(path.to_string()).or_insert_with(|| {
            let bytes = crate::vfs::read(self.root.join(path)).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned().into()
        });
        names_test(text, name)
    }

    // Where a file went: git saw the rename, or one file of the same name has the content
    // the link recorded.
    fn moved_to(&self, path: &str, hash: &str) -> Option<String> {
        if let Some(to) = self.change.diff.moved.get(path) {
            if self.exists(to) {
                return Some(to.clone());
            }
        }
        let name = path.rsplit('/').next()?;
        let mut same = self.files.iter().filter(|f| {
            f.rsplit('/').next() == Some(name) && self.hash_of(f).as_deref() == Some(hash)
        });
        match (same.next(), same.next()) {
            (Some(to), None) => Some(to.clone()),
            _ => None,
        }
    }

    // ---- the text ----

    fn text_intent(&self, set: usize, link: &Link) -> (Intent, Option<(String, Option<String>)>) {
        let Some(doc) = link.doc.as_deref() else {
            return (Intent::Gone, None);
        };
        // A renamed document answers under its new path.
        let doc = match self.change.diff.moved.get(doc) {
            Some(to) if !self.docs.contains_key(doc) => to.as_str(),
            _ => doc,
        };
        let section = link.section.as_deref();
        let there = self
            .docs
            .get(doc)
            .filter(|d| section.is_none_or(|s| d.has(s)));
        let here = || Some((doc.to_string(), section.map(str::to_string)));
        if let Some(quote) = &link.quote {
            let flat = fold(quote);
            if let Some(part) =
                there.and_then(|d| d.under(section).find(|p| p.flat.contains(&flat)))
            {
                return (
                    Intent::Same,
                    Some((doc.to_string(), Some(part.section.clone()))),
                );
            }
            if let Some(at) = self.only_place(&flat) {
                return (Intent::Same, Some(at));
            }
            if let Some(id) = &link.suggestion {
                return match outcome(&self.sets[set].store, id) {
                    Suggestion::Open => (Intent::Suggested, here()),
                    Suggestion::Declined => (Intent::Rejected, here()),
                    // It landed, and the text moved on since.
                    Suggestion::Landed if there.is_some() => (Intent::Changed, here()),
                    Suggestion::Landed => (Intent::Gone, None),
                };
            }
            return match there {
                Some(_) => (Intent::Changed, here()),
                None => (Intent::Gone, None),
            };
        }
        let hash = link.intent_hash.as_deref();
        if let Some(d) = there {
            let same = hash.is_none_or(|h| h == d.hash_at(section));
            return (if same { Intent::Same } else { Intent::Changed }, here());
        }
        if let Some(at) = hash.and_then(|h| self.moved_text(doc, h)) {
            return (Intent::Same, Some(at));
        }
        match link
            .suggestion
            .as_ref()
            .map(|id| outcome(&self.sets[set].store, id))
        {
            Some(Suggestion::Open) => (Intent::Suggested, here()),
            Some(Suggestion::Declined) => (Intent::Rejected, here()),
            Some(Suggestion::Landed) | None => (Intent::Gone, None),
        }
    }

    // The one section of all documents a quote locates in.
    fn only_place(&self, flat: &str) -> Option<(String, Option<String>)> {
        let mut found = self.docs.iter().flat_map(|(path, d)| {
            d.parts
                .iter()
                .filter(|p| p.flat.contains(flat))
                .map(move |p| (path.clone(), Some(p.section.clone())))
        });
        match (found.next(), found.next()) {
            (Some(at), None) => Some(at),
            _ => None,
        }
    }

    // The one place that holds the text a link was confirmed with, in its own document
    // first. A renamed heading is such a move.
    fn moved_text(&self, doc: &str, hash: &str) -> Option<(String, Option<String>)> {
        let index = self.by_hash.get_or_init(|| {
            let mut index: std::collections::HashMap<String, Vec<(String, Option<String>)>> =
                Default::default();
            for (path, d) in &self.docs {
                for p in d.parts.iter().filter(|p| !d.is_blank(Some(&p.section))) {
                    index
                        .entry(d.hash_at(Some(&p.section)))
                        .or_default()
                        .push((path.clone(), Some(p.section.clone())));
                }
            }
            index
        });
        let places = index.get(hash)?;
        let own: Vec<_> = places.iter().filter(|(d, _)| d == doc).collect();
        match (own.as_slice(), places.as_slice()) {
            ([one], _) => Some((*one).clone()),
            ([], [one]) => Some(one.clone()),
            _ => None,
        }
    }

    // ---- a requirement ----

    fn requirement_intent(
        &self,
        set: usize,
        id: &str,
        hash: Option<&str>,
    ) -> (Intent, Option<(String, Option<String>)>) {
        let store = &self.sets[set].store;
        let Some(r) = store.graph.requirements.get(store.resolve_id(id)) else {
            return (Intent::Gone, None);
        };
        let places: Vec<_> = r
            .sources
            .iter()
            .filter_map(|s| self.locate(&s.doc, &s.section, &s.quote))
            .collect();
        let at = places
            .first()
            .cloned()
            .or_else(|| {
                r.sources
                    .first()
                    .map(|s| (s.doc.clone(), s.section.clone()))
            })
            .map(|(doc, section)| (doc, Some(section)));
        let restated = hash.is_some_and(|h| h != hash_hex(&fold(&r.statement)));
        let unstated = !r.sources.is_empty() && places.is_empty();
        if restated || unstated {
            (Intent::Changed, at)
        } else {
            (Intent::Same, at)
        }
    }

    // Where a quote stands on disk: its own section, else the one place it moved to.
    pub fn locate(&self, doc: &str, section: &str, quote: &str) -> Option<(String, String)> {
        let flat = fold(quote);
        if flat.is_empty() {
            return None;
        }
        let holds = |p: &Part| p.flat.contains(&flat);
        if let Some(d) = self.docs.get(doc) {
            if d.part(section).is_some_and(holds) {
                return Some((doc.to_string(), section.to_string()));
            }
            if let Some(p) = d.parts.iter().find(|p| holds(p)) {
                return Some((doc.to_string(), p.section.clone()));
            }
        }
        self.only_place(&flat)
            .map(|(doc, section)| (doc, section.unwrap_or_default()))
    }

    // The requirements each section on disk states, by set and id.
    pub fn requirements_at(&self, doc: &str, section: &str) -> &[(usize, String)] {
        self.stated()
            .on_disk
            .get(&(doc.to_string(), section.to_string()))
            .map_or(&[], Vec::as_slice)
    }

    // The requirements none of whose sentences stands in the documents any more, by the
    // place the graph remembers.
    pub fn outdated(&self) -> &BTreeMap<(String, String), Vec<(usize, String)>> {
        &self.stated().outdated
    }

    fn stated(&self) -> &Stated {
        self.stated.get_or_init(|| {
            let mut out = Stated::default();
            for (i, set) in self.sets.iter().enumerate() {
                for (id, r) in &set.store.graph.requirements {
                    let mut stands = r.sources.is_empty();
                    for s in &r.sources {
                        if let Some(at) = self.locate(&s.doc, &s.section, &s.quote) {
                            stands = true;
                            let held = out.on_disk.entry(at).or_default();
                            if !held.contains(&(i, id.clone())) {
                                held.push((i, id.clone()));
                            }
                        }
                    }
                    if let Some(s) = r.sources.first().filter(|_| !stands) {
                        out.outdated
                            .entry((s.doc.clone(), s.section.clone()))
                            .or_default()
                            .push((i, id.clone()));
                    }
                }
            }
            out
        })
    }

    // ---- the ledger ----

    // A path of a set's ledger, relative to the project instead of the deliverable.
    fn deliverable_file(&self, gs: &GenSettings, path: &str) -> String {
        let base = gs
            .deliverable
            .strip_prefix(&self.root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let path = path.trim_start_matches("./");
        match base.trim_matches(['.', '/']) {
            "" => path.to_string(),
            base => format!("{base}/{path}"),
        }
    }

    // A link's test and what it said last: the ledger's run over the files as they are
    // now, else what the agent reported. The result and who ran it. A pass of a test file
    // that changed since says nothing, and a failure stands until a newer result.
    // Mirrors docs/compiler/trace.md#what-a-link-settles.
    pub fn result_of(&self, state: &State, test: &LinkTest) -> (Option<String>, Option<String>) {
        if state.lacks(test) {
            return (Some("gone".into()), None);
        }
        let now = state.now(&test.path);
        let told = || {
            let stands = test.result.as_deref() == Some("fail")
                || self.hash_of(now).is_some_and(|h| h == test.hash);
            if stands {
                (test.result.clone(), test.source.clone())
            } else {
                (None, None)
            }
        };
        let Some(name) = test.name.as_deref() else {
            return told();
        };
        // A runner's name can carry the module path the agent left out.
        let same = |a: &str, b: &str| {
            a == b || a.ends_with(&format!("::{b}")) || b.ends_with(&format!("::{a}"))
        };
        let latest = self
            .runs()
            .get(&test.path)
            .into_iter()
            .flatten()
            .filter(|run| same(&run.name, name) && self.is_fresh(&test.path, run))
            .max_by(|a, b| a.at.cmp(&b.at));
        match latest {
            Some(run) => (Some(run.verdict.clone()), Some("jazyk".into())),
            None => told(),
        }
    }

    fn is_fresh(&self, path: &str, run: &Run) -> bool {
        let view = &self.sets[run.set];
        let gs = GenSettings::resolve(&view.project);
        crate::gen::hash_file(&self.root.join(path)) == run.hash
            && crate::gen::hash_implementing_in(view.ledger(), &gs, &run.files) == run.files_hash
    }

    fn runs(&self) -> &std::collections::HashMap<String, Vec<Run>> {
        self.runs.get_or_init(|| {
            let mut runs: std::collections::HashMap<String, Vec<Run>> = Default::default();
            for (set, view) in self.sets.iter().enumerate() {
                let gs = GenSettings::resolve(&view.project);
                for row in view.ledger().requirements.values() {
                    let headline = (&row.test, &row.verdict, &row.hashes.test, &row.last_run);
                    let criteria = row
                        .tests
                        .values()
                        .map(|t| (&t.test, &t.verdict, &t.test_hash, &t.last_run));
                    for (test, verdict, hash, at) in std::iter::once(headline).chain(criteria) {
                        if test.kind == "llm" || !matches!(verdict.as_str(), "pass" | "fail") {
                            continue;
                        }
                        runs.entry(self.deliverable_file(&gs, &test.artifact))
                            .or_default()
                            .push(Run {
                                set,
                                name: test.name.clone(),
                                verdict: verdict.clone(),
                                hash: hash.clone(),
                                files: row.files.clone(),
                                files_hash: row.hashes.files.clone(),
                                at: at.clone(),
                            });
                    }
                }
            }
            runs
        })
    }

    pub(super) fn read_ledger(&self, set: usize) -> Vec<Bound> {
        let view = &self.sets[set];
        let ledger = view.ledger();
        if ledger.requirements.is_empty() {
            return Vec::new();
        }
        let gs = GenSettings::resolve(&view.project);
        let relative = |path: &str| self.deliverable_file(&gs, path);
        ledger
            .requirements
            .iter()
            .map(|(id, row)| {
                let files: Vec<String> = row.files.iter().map(|f| relative(f)).collect();
                let mut tests = Vec::new();
                for (test, verdict) in std::iter::once((&row.test, &row.verdict))
                    .chain(row.tests.values().map(|t| (&t.test, &t.verdict)))
                {
                    // A judged test lives in the store, not among the project's files.
                    let one = (relative(&test.artifact), test.name.clone(), verdict.clone());
                    if test.kind != "llm" && !test.artifact.is_empty() && !tests.contains(&one) {
                        tests.push(one);
                    }
                }
                let (intent, _) = self.requirement_intent(set, id, None);
                let restated = view
                    .store
                    .graph
                    .requirements
                    .get(view.store.resolve_id(id))
                    .is_some_and(|r| hash_hex(&r.statement) != row.hashes.requirement);
                let status = if intent == Intent::Gone {
                    Status::IntentGone
                } else if files
                    .iter()
                    .chain(tests.iter().map(|(path, _, _)| path))
                    .any(|f| !self.root.join(f).vexists())
                {
                    Status::CodeGone
                } else if restated || intent == Intent::Changed {
                    Status::IntentChanged
                } else if crate::gen::hash_implementing_in(ledger, &gs, &row.files)
                    != row.hashes.files
                {
                    Status::CodeChanged
                } else {
                    Status::Current
                };
                Bound {
                    requirement: id.clone(),
                    status,
                    files,
                    tests,
                }
            })
            .collect()
    }

    // ---- coverage ----

    // The links and rows that name a file.
    pub fn holders_of_file(&self, path: &str) -> Vec<Holder> {
        let mut out: Vec<Holder> = self
            .links()
            .filter(|(set, id, link)| {
                link.paths().contains(&path)
                    || self
                        .state(*set, id, link)
                        .moved
                        .values()
                        .any(|to| to == path)
            })
            .map(|(set, id, _)| Holder::Link(set, id.clone()))
            .collect();
        for (i, set) in self.sets.iter().enumerate() {
            for (n, row) in set.bound.iter().enumerate() {
                let names = row.files.iter().any(|f| f == path)
                    || row.tests.iter().any(|(t, _, _)| t == path);
                if names && !self.has_link(i, &row.requirement) {
                    out.push(Holder::Row(i, n));
                }
            }
        }
        out
    }

    // Whether a link stands on this very requirement, so its ledger row says nothing more.
    pub fn has_link(&self, set: usize, requirement: &str) -> bool {
        let linked = self.on_requirement.get_or_init(|| {
            self.links()
                .filter(|(_, _, link)| link.implements())
                .filter_map(|(set, _, link)| {
                    let id = link.requirement.as_deref()?;
                    Some((set, self.sets[set].store.resolve_id(id).to_string()))
                })
                .collect()
        });
        let id = self.sets[set].store.resolve_id(requirement).to_string();
        linked.contains(&(set, id))
    }

    // The links and rows that stand at a section, or above it.
    pub fn holders_at(&self, doc: &str, section: &str) -> Vec<Holder> {
        let mut out = Vec::new();
        for (set, id, link) in self.links() {
            let state = self.state(set, id, link);
            let Some((d, s)) = &state.at else { continue };
            let reaches = d == doc
                && match s.as_deref() {
                    None => true,
                    Some(s) => s == section || (link.quote.is_none() && is_under(section, s)),
                };
            if reaches {
                out.push(Holder::Link(set, id.clone()));
            }
        }
        for (set, req) in self.requirements_at(doc, section) {
            if self.has_link(*set, req) {
                continue;
            }
            let rows = &self.sets[*set].bound;
            if let Some(n) = rows
                .iter()
                .position(|b| self.sets[*set].store.resolve_id(&b.requirement) == req.as_str())
            {
                out.push(Holder::Row(*set, n));
            }
        }
        out
    }

    // The sentences of a section no link and no ledger row covers. Empty when a link
    // stands for the section or for one above it.
    pub fn uncovered(&self, doc: &str, part: &Part, sentences: &[String]) -> Vec<String> {
        let mut quotes: Vec<String> = Vec::new();
        for holder in self.holders_at(doc, &part.section) {
            match holder {
                Holder::Link(set, id) => {
                    let link = &self.sets[set].links[&id];
                    if !link.implements() {
                        continue;
                    }
                    match (&link.requirement, &link.quote) {
                        (Some(req), _) => quotes.extend(self.quotes_of(set, req)),
                        (None, Some(quote)) => quotes.push(quote.clone()),
                        (None, None) => return Vec::new(),
                    }
                }
                Holder::Row(set, n) => {
                    let req = self.sets[set].bound[n].requirement.clone();
                    quotes.extend(self.quotes_of(set, &req));
                }
            }
        }
        sentences
            .iter()
            .filter(|s| !quotes.iter().any(|q| overlap(q, s)))
            .cloned()
            .collect()
    }

    pub fn quotes_of(&self, set: usize, requirement: &str) -> Vec<String> {
        let store = &self.sets[set].store;
        store
            .graph
            .requirements
            .get(store.resolve_id(requirement))
            .into_iter()
            .flat_map(|r| r.sources.iter().map(|s| s.quote.clone()))
            .collect()
    }

    // The sentence of a section, or of the document, that says most of what a quote says.
    pub fn nearest_sentence(
        &self,
        doc: &str,
        section: Option<&str>,
        quote: &str,
    ) -> Option<String> {
        let d = self.docs.get(doc)?;
        nearest_sentence(d, section, quote).or_else(|| nearest_sentence(d, None, quote))
    }
}

// The words that count when two sentences are compared.
pub fn telling(text: &str) -> std::collections::BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_lowercase)
        .collect()
}

fn nearest_sentence(d: &Doc, section: Option<&str>, quote: &str) -> Option<String> {
    let want = telling(quote);
    let mut best: Option<(usize, &String)> = None;
    for sentence in d.under(section).flat_map(|p| &p.sentences) {
        let have = telling(sentence);
        let shared = want.intersection(&have).count();
        // At least half the words of either side, so a stray match is no hint.
        if shared == 0 || shared * 4 < want.len() + have.len() {
            continue;
        }
        if best.is_none_or(|(n, _)| shared > n) {
            best = Some((shared, sentence));
        }
    }
    best.map(|(_, s)| s.clone())
}

// Whether a quote and a sentence share text: one holds the other, or the end of one is
// the start of the other.
pub fn overlap(quote: &str, sentence: &str) -> bool {
    // Punctuation and the marks of a list item or an emphasis are no text, so a clause
    // of a sentence covers it.
    let plain = |t: &str| -> Vec<String> {
        t.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (q, s) = (plain(quote), plain(sentence));
    if q.is_empty() || s.is_empty() {
        return false;
    }
    // A script without spaces has no word boundaries to compare at.
    let (flat, whole) = (fold(quote), fold(sentence));
    if whole.contains(&flat) || flat.contains(&whole) {
        return true;
    }
    let holds = |long: &[String], short: &[String]| long.windows(short.len()).any(|w| w == short);
    if holds(&q, &s) || holds(&s, &q) {
        return true;
    }
    let meets =
        |a: &[String], b: &[String]| (3..a.len().min(b.len())).any(|n| a[a.len() - n..] == b[..n]);
    meets(&q, &s) || meets(&s, &q)
}
