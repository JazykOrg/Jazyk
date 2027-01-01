// What a link says now: where its intent stands, which of its files changed, moved, or
// went away, and what it covers. Computed on every read and never stored.
// Mirrors docs/compiler/trace.md#status.
use super::authority::{outcome, Suggestion};
use super::change::is_under;
use super::files::names_test;
use super::items::{self, fold, place, Link, LinkTest};
use super::world::{Doc, Part, World};
use crate::gen::GenSettings;
use crate::model::hash_hex;
use crate::vfs::VPathExt;
use memchr::memmem::Finder;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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
    on_disk: Placed<(usize, String)>,
    outdated: BTreeMap<(String, String), Vec<(usize, String)>>,
    // The outdated ones by set and id.
    lost: BTreeSet<(usize, String)>,
}

// What stands at a document and section.
pub type Placed<T> = HashMap<(String, String), Vec<T>>;

// A test of a ledger row, its last verdict, and the day it ran.
#[derive(Clone, Debug, PartialEq)]
pub struct BoundTest {
    pub path: String,
    pub name: String,
    pub verdict: String,
    pub ran: Option<String>,
}

// A ledger row read as a link on its requirement.
// Mirrors docs/compiler/trace.md#existing-bindings.
#[derive(Clone, Debug)]
pub struct Bound {
    pub requirement: String,
    pub status: Status,
    pub files: Vec<String>,
    pub tests: Vec<BoundTest>,
    // Whether its files are not what the ledger recorded, and whether git saw one move.
    pub edited: bool,
    pub moved: bool,
}

// One sentence of a document, by its part and its place there, with its telling words.
#[derive(Debug)]
pub struct Wording {
    part: usize,
    sentence: usize,
    words: Vec<u64>,
    // Whether the document held it before the change.
    stood: bool,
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
        let doc = self.path_now(doc);
        let section = link.section.as_deref();
        let there = self
            .docs
            .get(doc)
            .filter(|d| section.is_none_or(|s| d.has(s)));
        let here = || Some((doc.to_string(), section.map(str::to_string)));
        // The section is gone. Its text can stand elsewhere in other words.
        let left = || match section.and_then(|s| self.went_to(doc, s)) {
            Some((doc, section)) => (Intent::Changed, Some((doc, Some(section)))),
            None => (Intent::Gone, None),
        };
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
                    Suggestion::Landed => left(),
                };
            }
            return match there {
                Some(_) => (Intent::Changed, here()),
                None => left(),
            };
        }
        let hash = link.intent_hash.as_deref();
        if let Some(d) = there {
            let same = self.says_the_same(set, link, doc, d);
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
            Some(Suggestion::Landed) | None => left(),
        }
    }

    // Whether a document says at a link's section what the link was confirmed with.
    pub(super) fn says_the_same(&self, set: usize, link: &Link, path: &str, doc: &Doc) -> bool {
        link.agrees_with(doc, &BTreeSet::new()) || {
            let linked = items::linked_below(self.links_in(set, path), link.section.as_deref());
            link.agrees_with(doc, &linked)
        }
    }

    // The links of a set that stand on a document's text.
    pub(super) fn links_in<'a>(
        &'a self,
        set: usize,
        path: &'a str,
    ) -> impl Iterator<Item = &'a Link> {
        let stands = move |l: &&Link| l.doc.as_deref().is_some_and(|d| self.path_now(d) == path);
        self.sets[set].links.values().filter(stands)
    }

    // A renamed document answers under its new path.
    pub fn path_now<'a>(&'a self, doc: &'a str) -> &'a str {
        match self.change.diff.moved.get(doc) {
            Some(to) if !self.docs.contains_key(doc) => to,
            _ => doc,
        }
    }

    // The one section of all documents a quote locates in.
    fn only_place(&self, flat: &str) -> Option<(String, Option<String>)> {
        // Prepared once, because it looks into every section of every document.
        let sought = Finder::new(flat);
        let holds = |p: &&Part| sought.find(p.flat.as_bytes()).is_some();
        let mut found = self.docs.iter().flat_map(|(path, d)| {
            (d.parts.iter().filter(holds)).map(move |p| (path.clone(), Some(p.section.clone())))
        });
        match (found.next(), found.next()) {
            (Some(at), None) => Some(at),
            _ => None,
        }
    }

    // The one place that holds the text a link was confirmed with, in its own document
    // first. A renamed heading is such a move.
    pub(super) fn moved_text(&self, doc: &str, hash: &str) -> Option<(String, Option<String>)> {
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
        let r = store.graph.requirements.get(store.resolve_id(id));
        let (Some(r), Some(found)) = (r, self.sentences_of(set, id)) else {
            return (Intent::Gone, None);
        };
        let at = r
            .sources
            .iter()
            .find_map(|s| self.locate(&s.doc, &s.section, &s.quote))
            .or_else(|| r.sources.first().map(|s| self.standing(s)))
            .map(|(doc, section)| (doc, Some(section)));
        let restated = hash.is_some_and(|h| h != hash_hex(&fold(&r.statement)));
        (if restated { Intent::Changed } else { found }, at)
    }

    // Whether the sentences of a requirement stand in the documents, or only a section
    // that held one. None when neither does, or the graph lacks the requirement.
    fn sentences_of(&self, set: usize, id: &str) -> Option<Intent> {
        let store = &self.sets[set].store;
        let r = store.graph.requirements.get(store.resolve_id(id))?;
        if self.is_stated(set, id) {
            return Some(Intent::Same);
        }
        let left = |s: &crate::model::SourceRef| {
            let (doc, section) = self.standing(s);
            self.docs.get(&doc).is_some_and(|d| d.has(&section))
        };
        r.sources.iter().any(left).then_some(Intent::Changed)
    }

    // Where the graph saw a sentence, under the name its document has now.
    fn remembered(&self, s: &crate::model::SourceRef) -> (String, String) {
        (self.path_now(&s.doc).to_string(), s.section.clone())
    }

    // Whether the documents still hold a sentence of a requirement. One without sources
    // has none to lose.
    pub fn is_stated(&self, set: usize, requirement: &str) -> bool {
        let store = &self.sets[set].store;
        let id = store.resolve_id(requirement).to_string();
        store.graph.requirements.contains_key(&id) && !self.stated().lost.contains(&(set, id))
    }

    // The same, unless the documents still state the requirement.
    pub fn reads_now(&self, set: usize, requirement: &str) -> Option<(String, String, String)> {
        match self.is_stated(set, requirement) {
            true => None,
            false => self.reworded(set, requirement),
        }
    }

    // The sentence that reads in place of a requirement's own: its document, its section,
    // and its text. Mirrors docs/compiler/trace.md#status.
    pub fn reworded(&self, set: usize, requirement: &str) -> Option<(String, String, String)> {
        let store = &self.sets[set].store;
        let r = store
            .graph
            .requirements
            .get(store.resolve_id(requirement))?;
        r.sources.iter().find_map(|s| {
            let (doc, section) = self.standing(s);
            let sentence = self.nearest_sentence(&doc, Some(&section), &s.quote)?;
            let (doc, section) = self.locate(&doc, &section, &sentence)?;
            Some((doc, section, sentence))
        })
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
                        let held = out.outdated.entry(self.remembered(s)).or_default();
                        held.push((i, id.clone()));
                        out.lost.insert((i, id.clone()));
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
        let moved = |path: &str| {
            let path = self.deliverable_file(&gs, path);
            let to = self.change.diff.moved.get(&path)?;
            (!self.exists(&path) && self.exists(to)).then_some(to)
        };
        let relative = |path: &str| match moved(path) {
            Some(to) => to.clone(),
            None => self.deliverable_file(&gs, path),
        };
        // The ledger hashes its files under the names they had.
        let hash = |path: &str| match moved(path) {
            Some(to) => crate::gen::hash_file(&self.root.join(to)),
            None => crate::gen::hash_file(&gs.deliverable.join(path)),
        };
        ledger
            .requirements
            .iter()
            .map(|(id, row)| {
                let files: Vec<String> = row.files.iter().map(|f| relative(f)).collect();
                let mut tests: Vec<BoundTest> = Vec::new();
                let headline = (&row.test, &row.verdict, &row.last_run);
                let criteria = row.tests.values();
                let criteria = criteria.map(|t| (&t.test, &t.verdict, &t.last_run));
                for (test, verdict, at) in std::iter::once(headline).chain(criteria) {
                    let one = BoundTest {
                        path: relative(&test.artifact),
                        name: test.name.clone(),
                        verdict: verdict.clone(),
                        ran: at.as_deref().and_then(|at| at.get(..10)).map(String::from),
                    };
                    let known = |t: &BoundTest| {
                        (&t.path, &t.name, &t.verdict) == (&one.path, &one.name, &one.verdict)
                    };
                    // A judged test lives in the store, not among the project's files.
                    if test.kind != "llm" && !test.artifact.is_empty() && !tests.iter().any(known) {
                        tests.push(one);
                    }
                }
                let said = self.sentences_of(set, id);
                let reworded = said == Some(Intent::Changed);
                let restated = view
                    .store
                    .graph
                    .requirements
                    .get(view.store.resolve_id(id))
                    .is_some_and(|r| hash_hex(&r.statement) != row.hashes.requirement);
                let implementing = crate::gen::implementing_files(ledger, &row.files);
                let edited = crate::gen::hash_files_with(&implementing, hash) != row.hashes.files;
                let status = if said.is_none() || reworded && self.reworded(set, id).is_none() {
                    Status::IntentGone
                } else if files
                    .iter()
                    .chain(tests.iter().map(|t| &t.path))
                    .any(|f| !self.root.join(f).vexists())
                {
                    Status::CodeGone
                } else if restated || reworded {
                    Status::IntentChanged
                } else if edited {
                    Status::CodeChanged
                } else {
                    Status::Current
                };
                Bound {
                    requirement: id.clone(),
                    status,
                    files,
                    tests,
                    edited,
                    moved: row.files.iter().any(|f| moved(f).is_some()),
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
                let names =
                    row.files.iter().any(|f| f == path) || row.tests.iter().any(|t| t.path == path);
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

    // The links and rows that stand at a section, or above it. A requirement stands at
    // each section that states it, and at none below. One that no section states any more
    // stands where the graph remembers it.
    pub fn holders_at(&self, doc: &str, section: &str) -> Vec<Holder> {
        let mut out = Vec::new();
        let stated = self.requirements_at(doc, section);
        let outdated = self.outdated().get(&(doc.to_string(), section.to_string()));
        for (set, id, link) in self.links() {
            let state = self.state(set, id, link);
            let here =
                |at: &(String, Option<String>)| at.0 == doc && at.1.as_deref() == Some(section);
            let reaches = match (&link.requirement, &state.at) {
                (Some(req), at) => {
                    let req = self.sets[set].store.resolve_id(req);
                    stated.iter().any(|(s, r)| *s == set && r == req)
                        || at.as_ref().is_some_and(here)
                }
                (None, Some((d, None))) => d == doc,
                (None, Some((d, Some(s)))) => {
                    d == doc && (s == section || (link.quote.is_none() && is_under(section, s)))
                }
                (None, None) => false,
            };
            if reaches {
                out.push(Holder::Link(set, id.clone()));
            }
        }
        for (set, req) in stated.iter().chain(outdated.into_iter().flatten()) {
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
        let mut quotes: Vec<String> = self.replacing(doc, &part.section).to_vec();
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

    // The sentences of a section that read in place of the ones a link or a ledger row was
    // recorded for. The follow-up of that link or row asks about them.
    // Mirrors docs/compiler/trace.md#coverage.
    fn replacing(&self, doc: &str, section: &str) -> &[String] {
        let found = self.replacing.get_or_init(|| {
            let quoted = self.links().filter_map(|(set, id, link)| {
                let state = self.state(set, id, link);
                if state.intent != Intent::Changed || !link.implements() {
                    return None;
                }
                if let Some(req) = &link.requirement {
                    return self.reads_now(set, req);
                }
                let (doc, section) = state.at.as_ref()?;
                let quote = link.quote.as_ref()?;
                let sentence = self.nearest_sentence(doc, section.as_deref(), quote)?;
                let (doc, section) =
                    self.locate(doc, section.as_deref().unwrap_or_default(), &sentence)?;
                Some((doc, section, sentence))
            });
            let rows = self.sets.iter().enumerate().flat_map(|(set, view)| {
                let rows = view.bound.iter();
                rows.filter_map(move |row| self.reads_now(set, &row.requirement))
            });
            let mut out = Placed::new();
            for (doc, section, sentence) in quoted.chain(rows) {
                out.entry((doc, section)).or_default().push(sentence);
            }
            out
        });
        found
            .get(&(doc.to_string(), section.to_string()))
            .map_or(&[], Vec::as_slice)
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
        let (want, wordings) = (hashed(quote), self.wordings_of(doc, d));
        // What stood beside a sentence the change took out is another sentence.
        let took = self.change.held(doc, quote);
        let nearest = |within: Option<&str>| {
            let inside =
                |p: &Part| within.is_none_or(|top| p.section == top || is_under(&p.section, top));
            let mut best: Option<(usize, &Wording)> = None;
            for w in wordings.iter() {
                if took && w.stood || !inside(&d.parts[w.part]) {
                    continue;
                }
                let shared = in_both(&want, &w.words);
                if !reads_as(shared, want.len(), w.words.len()) {
                    continue;
                }
                if best.is_none_or(|(n, _)| shared > n) {
                    best = Some((shared, w));
                }
            }
            best.map(|(_, w)| d.parts[w.part].sentences[w.sentence].clone())
        };
        nearest(section).or_else(|| nearest(None))
    }

    fn wordings_of(&self, doc: &str, d: &Doc) -> Rc<Vec<Wording>> {
        if let Some(known) = self.wordings.borrow().get(doc) {
            return known.clone();
        }
        let sentences = d.parts.iter().enumerate().flat_map(|(part, p)| {
            let own = p.sentences.iter().enumerate();
            own.map(move |(sentence, text)| Wording {
                part,
                sentence,
                words: hashed(text),
                stood: self.change.stood(doc, text),
            })
        });
        let found = Rc::new(sentences.collect::<Vec<_>>());
        self.wordings
            .borrow_mut()
            .insert(doc.to_string(), found.clone());
        found
    }
}

// The words that count when two sentences are compared. Any two share a `the`.
pub fn telling(text: &str) -> BTreeSet<String> {
    let mut words: BTreeSet<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_lowercase)
        .collect();
    let says = |w: &String| !crate::store::CONTENT_STOP.contains(&w.as_str());
    if words.iter().any(says) {
        words.retain(says);
    }
    words
}

// Whether two sentences with so many telling words together, and so many of them in both,
// are two versions of one: they share half of what they say. A stray match is no hint.
pub fn is_version(shared: usize, words: usize) -> bool {
    shared > 0 && shared * 4 >= words
}

// Whether a sentence is what a lost quote reads as: a version of it, or a longer sentence
// that took all of its words in. Two words can meet in any sentence.
// Mirrors docs/compiler/trace.md#status.
fn reads_as(shared: usize, quote: usize, sentence: usize) -> bool {
    is_version(shared, quote + sentence) || (shared == quote && quote > 2)
}

// The same as `is_version` for two texts.
pub fn resembles(a: &str, b: &str) -> bool {
    let (a, b) = (hashed(a), hashed(b));
    is_version(in_both(&a, &b), a.len() + b.len())
}

// The sentence that says most of what a quote says, when one is a version of it.
pub fn version_of<'a>(
    quote: &str,
    among: impl IntoIterator<Item = &'a String>,
) -> Option<&'a String> {
    let want = hashed(quote);
    let mut best: Option<(usize, &String)> = None;
    for sentence in among {
        let words = hashed(sentence);
        let shared = in_both(&want, &words);
        let version = reads_as(shared, want.len(), words.len());
        if version && best.is_none_or(|(most, _)| shared > most) {
            best = Some((shared, sentence));
        }
    }
    best.map(|(_, sentence)| sentence)
}

// The same as sorted numbers, to compare one text with many.
fn hashed(text: &str) -> Vec<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let number = |word: &String| {
        let mut hasher = DefaultHasher::new();
        word.hash(&mut hasher);
        hasher.finish()
    };
    let mut out: Vec<u64> = telling(text).iter().map(number).collect();
    out.sort_unstable();
    out
}

fn in_both(a: &[u64], b: &[u64]) -> usize {
    a.iter().filter(|n| b.binary_search(n).is_ok()).count()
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
