// What probably belongs together: a file the section names, a file and a section the same
// change or the same commits edited, a file that contains a name the section writes, and a
// file whose name repeats a heading. No model finds them, and none is a link until `sync`
// records it. Mirrors docs/compiler/trace.md#candidates.
use super::change::How;
use super::components::code_spans;
use super::files::{is_test, words};
use super::items::place;
use super::links::Holder;
#[cfg(not(target_arch = "wasm32"))]
use super::world::Doc;
use super::world::{Part, World};
use super::TEXT;
use crate::store::{content_stem, is_content_token};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

// How many candidates one section or one file gets.
const SHOWN: usize = 5;
// What the reasons weigh. A commit or a change weighs one, and more the less it touched.
const NAMES_IT: f64 = 3.0;
const HOLDS_NAME: f64 = 2.0;
const HOLDS_WORD: f64 = 0.6;
// Less than this is a coincidence.
const LEAST: f64 = 0.5;
// A commit that touched more files than this says nothing about any of them.
#[cfg(not(target_arch = "wasm32"))]
const CROWDED: usize = 30;
// One commit or change alone counts when it touched few files.
const FOCUSED: usize = 5;
// A file larger than this is generated or bundled, and holds every name.
const READ_BYTES: usize = 1 << 20;

// What speaks for each candidate: the sum of its reasons, and the strongest in words.
#[derive(Default)]
struct Cases(BTreeMap<String, Case>);

#[derive(Default)]
struct Case {
    score: f64,
    strongest: f64,
    because: String,
}

impl Cases {
    fn add(&mut self, candidate: &str, score: f64, because: impl FnOnce() -> String) {
        let case = self.0.entry(candidate.to_string()).or_default();
        case.score += score;
        if score > case.strongest {
            case.strongest = score;
            case.because = because();
        }
    }

    fn best(self, key: &str) -> Vec<Value> {
        let mut list: Vec<(String, Case)> = self.0.into_iter().collect();
        list.retain(|(_, case)| case.score >= LEAST);
        // The names are in order already, and an equal score keeps them there.
        list.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
        list.into_iter()
            .take(SHOWN)
            .map(|(name, case)| json!({key: name, "because": case.because}))
            .collect()
    }
}

// The names the documents write in code spans and the ones their headings make, and the
// source files that contain each.
#[derive(Default)]
pub struct CodeNames {
    written: BTreeMap<(String, String), BTreeSet<String>>,
    titled: BTreeMap<(String, String), Vec<String>>,
    // How many sections write a name.
    sections: HashMap<String, usize>,
    held: HashMap<String, Vec<String>>,
}

// The names of a code span: `trace({paths?})` holds `trace` and `paths`.
fn names_in(span: &str) -> impl Iterator<Item = &str> {
    span.split(|c: char| !(c.is_ascii_alphanumeric() || "_-./:".contains(c)))
        .map(|name| name.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|name| name.len() > 3 && name.contains(|c: char| c.is_ascii_alphabetic()))
}

// Whether a name is none a sentence would hold: it joins words, or its case changes.
fn is_coined(name: &str) -> bool {
    let inner = name.get(1..).unwrap_or_default();
    name.contains(['_', '-', '.', '/', ':'])
        || inner.contains(|c: char| c.is_ascii_uppercase())
            && name.contains(|c: char| c.is_ascii_lowercase())
}

// The names code gives what a heading says: `quiet_hours`, `quietHours`, and so on for
// "Quiet hours". One word is too common to be such a name, and many are a sentence.
fn names_of(title: &str) -> Vec<String> {
    let mut words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words
        .first()
        .is_some_and(|w| matches!(w.as_str(), "a" | "an" | "the"))
    {
        words.remove(0);
    }
    if !(2..=4).contains(&words.len()) || !words.iter().all(|w| w.is_ascii()) {
        return Vec::new();
    }
    let humps = |words: &[String]| -> String {
        words
            .iter()
            .map(|w| w[..1].to_uppercase() + &w[1..])
            .collect()
    };
    let snake = words.join("_");
    vec![
        snake.to_uppercase(),
        snake,
        words.join("-"),
        words[0].clone() + &humps(&words[1..]),
        humps(&words),
    ]
}

fn by_first<'n>(names: impl IntoIterator<Item = &'n String>) -> HashMap<&'n str, Vec<&'n str>> {
    let mut by_first: HashMap<&str, Vec<&str>> = HashMap::new();
    for name in names {
        let end = name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        let first = &name[..end.unwrap_or(name.len())];
        by_first.entry(first).or_default().push(name);
    }
    by_first
}

// The names a text contains, each found by its first word.
fn contained<'n>(text: &str, by_first: &HashMap<&'n str, Vec<&'n str>>) -> BTreeSet<&'n str> {
    let bytes = text.as_bytes();
    let of_word = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    };
    let mut found = BTreeSet::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        while of_word(at) {
            at += 1;
        }
        if at == start {
            at += 1;
            continue;
        }
        for name in by_first.get(&text[start..at]).into_iter().flatten() {
            let whole = bytes[start..].starts_with(name.as_bytes()) && !of_word(start + name.len());
            if whole {
                found.insert(*name);
            }
        }
    }
    found
}

#[derive(Clone, Debug, Default)]
struct Shared {
    commits: usize,
    weight: f64,
    focused: bool,
}

// One commit of a document's history: the files it touched, and the sections of the
// document whose text it changed.
#[derive(Clone, Debug, Default)]
pub struct Commit {
    pub files: Vec<String>,
    pub sections: BTreeSet<String>,
}

fn because_history(commits: usize) -> String {
    if commits == 1 {
        TEXT.get("because-commit").into()
    } else {
        TEXT.fill("because-commits", &[("count", &commits.to_string())])
    }
}

// The telling words of a name, by their stems.
fn stems(text: &str) -> BTreeMap<String, String> {
    words(text)
        .into_iter()
        .filter(|w| w.len() > 2 && is_content_token(w))
        .map(|w| (content_stem(&w), w))
        .collect()
}

impl World {
    // The files that probably implement a section, best first.
    pub fn candidate_files(&self, doc: &str, part: &Part, history: &[Commit]) -> Vec<Value> {
        let mut cases = Cases::default();
        for file in self.files_named_at(doc, part) {
            cases.add(&file, NAMES_IT, || TEXT.get("because-names-it").into());
        }
        let left = self.files_of_links(&self.took_over(doc, part).links);
        for file in left.iter().filter(|f| !is_test(f)) {
            cases.add(file, NAMES_IT, || TEXT.get("because-linked-before").into());
        }
        let edited = self.change.how(doc, &part.section).is_some();
        if let Some(weight) = self.change_weight().filter(|_| edited) {
            for file in self.changed_code() {
                cases.add(file, weight, || TEXT.get("because-change").into());
            }
        }
        for (name, files) in self.held_names(doc, &part.section) {
            let score = held_weight(name) / files.len() as f64;
            for file in files {
                cases.add(file, score, || {
                    TEXT.fill("because-contains", &[("name", name)])
                });
            }
        }
        for (file, name, score) in self.titled_in(doc, &part.section) {
            cases.add(file, score, || {
                TEXT.fill("because-contains", &[("name", name)])
            });
        }
        let mut shared: BTreeMap<&str, Shared> = BTreeMap::new();
        for commit in history
            .iter()
            .filter(|c| c.sections.contains(&part.section))
        {
            for file in &commit.files {
                if let Some(file) = self.files.get(file).filter(|f| !is_test(f)) {
                    add(shared.entry(file).or_default(), commit.files.len());
                }
            }
        }
        for (file, s) in shared {
            if s.commits > 1 || s.focused {
                cases.add(file, 1.0 + s.weight, || because_history(s.commits));
            }
        }
        for (file, score, word) in self.named_like(&part.title) {
            cases.add(file, score, || {
                TEXT.fill("because-name", &[("word", &word)])
            });
        }
        for linked in self.linked_files(doc, &part.section) {
            cases.0.remove(&linked);
        }
        cases.best("file")
    }

    // The files the links and the ledger rows of a section name.
    fn linked_files(&self, doc: &str, section: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for holder in self.holders_at(doc, section) {
            match holder {
                Holder::Link(set, id) => {
                    let link = &self.sets[set].links[&id];
                    let state = self.state(set, &id, link);
                    out.extend(link.paths().iter().map(|p| state.now(p).to_string()));
                }
                Holder::Row(set, n) => out.extend(self.sets[set].bound[n].files.iter().cloned()),
            }
        }
        out
    }

    // The source files the change edited.
    fn changed_code(&self) -> impl Iterator<Item = &String> {
        let edited = self.change.files.iter();
        edited
            .filter(|(path, how)| **how != How::Deleted && !is_test(path))
            .map(|(path, _)| path)
    }

    // What it says that the change edited a file and a section. None when it edited many.
    fn change_weight(&self) -> Option<f64> {
        let files = self.changed_code().count();
        let sections = self.change.sections.len();
        let few = (1..=FOCUSED).contains(&files) && (1..=2 * FOCUSED).contains(&sections);
        few.then(|| 1.0 + 1.0 / (files * sections) as f64)
    }

    // The names a section writes that few files contain, with those files.
    fn held_names(&self, doc: &str, section: &str) -> Vec<(&str, &Vec<String>)> {
        let names = self.code_names();
        let written = names.written.get(&(doc.to_string(), section.to_string()));
        written
            .into_iter()
            .flatten()
            .filter_map(|name| Some((name.as_str(), names.held.get(name)?)))
            .collect()
    }

    // The files that contain a section's heading as a name, each with that name and what it
    // says.
    fn titled_in(&self, doc: &str, section: &str) -> Vec<(&String, &str, f64)> {
        let names = self.code_names();
        let at = (doc.to_string(), section.to_string());
        let written = names.written.get(&at);
        let mut found: BTreeMap<&String, &str> = BTreeMap::new();
        for name in names.titled.get(&at).into_iter().flatten() {
            // A name in a code span counts already.
            if !written.is_some_and(|own| own.contains(name)) {
                for file in names.held.get(name).into_iter().flatten() {
                    found.entry(file).or_insert(name);
                }
            }
        }
        let score = HOLDS_NAME / found.len().max(1) as f64;
        let found = found.into_iter();
        found.map(|(file, name)| (file, name, score)).collect()
    }

    // Whether a file contains one of some headings as a name.
    pub(super) fn holds_title(&self, path: &str, titles: &[String]) -> bool {
        let names: Vec<String> = titles.iter().flat_map(|title| names_of(title)).collect();
        if names.is_empty() {
            return false;
        }
        let bytes = crate::vfs::read(self.root.join(path)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        bytes.len() <= READ_BYTES && !contained(&text, &by_first(&names)).is_empty()
    }

    // Read once, when the first candidate is asked for: every source file for every name.
    fn code_names(&self) -> &CodeNames {
        self.code_names.get_or_init(|| {
            let mut names = CodeNames::default();
            for (doc, d) in &self.docs {
                for part in &d.parts {
                    let spans = part.sentences.iter().flat_map(|s| code_spans(s));
                    let own: BTreeSet<String> =
                        spans.flat_map(names_in).map(str::to_string).collect();
                    let titled = names_of(&part.title);
                    for name in own
                        .iter()
                        .chain(titled.iter().filter(|n| !own.contains(*n)))
                    {
                        *names.sections.entry(name.clone()).or_default() += 1;
                    }
                    let at = (doc.clone(), part.section.clone());
                    if !titled.is_empty() {
                        names.titled.insert(at.clone(), titled);
                    }
                    if !own.is_empty() {
                        names.written.insert(at, own);
                    }
                }
            }
            let by_first = by_first(names.sections.keys());
            // A name that many files contain says nothing about any of them.
            let few = (self.files.len() / 20).clamp(3, 10);
            let mut held: HashMap<String, Vec<String>> = HashMap::new();
            for file in self.files.iter().filter(|f| !is_test(f)) {
                let bytes = crate::vfs::read(self.root.join(file)).unwrap_or_default();
                if bytes.len() > READ_BYTES {
                    continue;
                }
                for name in contained(&String::from_utf8_lossy(&bytes), &by_first) {
                    let files = held.entry(name.to_string()).or_default();
                    if files.len() <= few {
                        files.push(file.clone());
                    }
                }
            }
            held.retain(|_, files| files.len() <= few);
            names.held = held;
            names
        })
    }

    // The files whose name or folder repeats the words of a heading, each with the word.
    fn named_like(&self, title: &str) -> Vec<(&str, f64, String)> {
        let want = stems(title);
        if want.is_empty() {
            return Vec::new();
        }
        let index = self.name_words();
        let limit = (self.files.len() / 4).max(3);
        let mut held: HashMap<&str, (f64, String)> = HashMap::new();
        for (stem, word) in &want {
            let Some(files) = index.get(stem).filter(|f| f.len() <= limit) else {
                continue;
            };
            for (file, in_name) in files {
                // The file's own name says more than its folder's.
                let score = if *in_name { 1.0 } else { 0.5 };
                let entry = held.entry(file).or_insert((0.0, word.clone()));
                entry.0 += score / want.len() as f64;
            }
        }
        held.into_iter()
            .filter(|(_, (score, _))| *score >= 0.5)
            .map(|(file, (score, word))| (file, score, word))
            .collect()
    }

    // Every source file by the stems of its name (true) and of its folder (false).
    fn name_words(&self) -> &HashMap<String, Vec<(String, bool)>> {
        self.name_words.get_or_init(|| {
            let mut index: HashMap<String, Vec<(String, bool)>> = HashMap::new();
            for file in self.files.iter().filter(|f| !is_test(f)) {
                let (folder, name) = file.rsplit_once('/').unwrap_or(("", file));
                let own = stems(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
                let last = stems(folder.rsplit('/').next().unwrap_or_default());
                for stem in own.keys() {
                    let files = index.entry(stem.clone()).or_default();
                    files.push((file.clone(), true));
                }
                for stem in last.keys().filter(|stem| !own.contains_key(*stem)) {
                    let files = index.entry(stem.clone()).or_default();
                    files.push((file.clone(), false));
                }
            }
            index
        })
    }

    // The sections a file probably implements, best first.
    pub fn candidate_sections(&self, file: &str) -> Vec<Value> {
        let mut cases = Cases::default();
        let edited = self.changed_code().any(|f| f == file);
        if let Some(weight) = self.change_weight().filter(|_| edited) {
            for (doc, section) in self.change.sections.keys() {
                cases.add(&place(doc, Some(section)), weight, || {
                    TEXT.get("because-change").into()
                });
            }
        }
        let names = self.code_names();
        for ((doc, section), written) in &names.written {
            for name in written {
                let Some(files) = names.held.get(name) else {
                    continue;
                };
                if files.iter().any(|f| f == file) {
                    let spread = files.len() * names.sections[name];
                    let score = held_weight(name) / spread as f64;
                    cases.add(&place(doc, Some(section)), score, || {
                        TEXT.fill("because-named", &[("name", name)])
                    });
                }
            }
        }
        for ((doc, section), titled) in &names.titled {
            let own = names.written.get(&(doc.clone(), section.clone()));
            let held = titled.iter().find_map(|name| {
                let files = names.held.get(name)?;
                let new = !own.is_some_and(|own| own.contains(name));
                (new && files.iter().any(|f| f == file)).then_some((name, files.len()))
            });
            if let Some((name, files)) = held {
                let score = HOLDS_NAME / (files * names.sections[name]) as f64;
                cases.add(&place(doc, Some(section)), score, || {
                    TEXT.fill("because-titled", &[("name", name)])
                });
            }
        }
        for (at, s) in self.shared_sections(file) {
            if s.commits > 1 || s.focused {
                cases.add(&at, 1.0 + s.weight, || because_history(s.commits));
            }
        }
        let name = file.rsplit('/').next().unwrap_or(file);
        let own = stems(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
        if !own.is_empty() {
            for (path, d) in &self.docs {
                for part in d.parts.iter().filter(|p| !p.text.is_empty()) {
                    let want = stems(&part.title);
                    let shared = want.iter().filter(|(stem, _)| own.contains_key(*stem));
                    let both: Vec<&String> = shared.map(|(_, word)| word).collect();
                    let Some(word) = both.first() else { continue };
                    let score = both.len() as f64 / want.len().max(own.len()) as f64;
                    if score < 0.5 {
                        continue;
                    }
                    cases.add(&place(path, Some(&part.section)), score, || {
                        TEXT.fill("because-heading", &[("word", word)])
                    });
                }
            }
        }
        cases.best("section")
    }

    #[cfg(target_arch = "wasm32")]
    pub fn history_of(&self, _doc: &str) -> Vec<Commit> {
        Vec::new()
    }

    #[cfg(target_arch = "wasm32")]
    fn shared_sections(&self, _file: &str) -> BTreeMap<String, Shared> {
        BTreeMap::new()
    }

    // The latest commits of a document, with what each changed in it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn history_of(&self, doc: &str) -> Vec<Commit> {
        if !self.change.diff.git {
            return Vec::new();
        }
        let commits = self.commits_of(doc);
        let wanted: Vec<(String, &str)> = commits.iter().map(|(id, _)| (id.clone(), doc)).collect();
        let sections = self.changed_in(&wanted);
        commits
            .into_iter()
            .zip(sections)
            .map(|((_, files), sections)| Commit { files, sections })
            .collect()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn shared_sections(&self, file: &str) -> BTreeMap<String, Shared> {
        let mut out: BTreeMap<String, Shared> = BTreeMap::new();
        if !self.change.diff.git {
            return out;
        }
        let commits = self.commits_of(file);
        let pairs: Vec<(String, &str, usize)> = commits
            .iter()
            .flat_map(|(id, files)| {
                files
                    .iter()
                    .filter_map(|f| self.docs.get_key_value(f))
                    .map(move |(doc, _)| (id.clone(), doc.as_str(), files.len()))
            })
            .take(4 * crate::limits::HISTORY_COMMITS)
            .collect();
        let wanted: Vec<(String, &str)> = pairs.iter().map(|(id, d, _)| (id.clone(), *d)).collect();
        for ((_, doc, size), sections) in pairs.iter().zip(self.changed_in(&wanted)) {
            // Many sections in one commit say little about each of them.
            for section in sections.iter().filter(|_| sections.len() <= CROWDED) {
                if self.docs[*doc].has(section) {
                    add(
                        out.entry(place(doc, Some(section))).or_default(),
                        size * sections.len().max(1),
                    );
                }
            }
        }
        out
    }

    // What the history says is a hint, so nobody waits long for it.
    #[cfg(not(target_arch = "wasm32"))]
    fn history(&self) -> crate::git::Git<'_> {
        crate::git::Git::new(&self.root, crate::git::LIMIT)
    }

    // The commits that touched a path and not much else, each with its files.
    #[cfg(not(target_arch = "wasm32"))]
    fn commits_of(&self, path: &str) -> Vec<(String, Vec<String>)> {
        let count = crate::limits::HISTORY_COMMITS.to_string();
        let Some(log) = self.history().ask(&[
            "log",
            "-n",
            &count,
            "--no-merges",
            "--full-diff",
            "--relative",
            "--name-only",
            "--format=%x01%H",
            "-z",
            "--",
            path,
        ]) else {
            return Vec::new();
        };
        String::from_utf8_lossy(&log)
            .split('\u{1}')
            .filter_map(|record| {
                let mut fields = record.split('\0').map(str::trim).filter(|f| !f.is_empty());
                let id = fields.next()?.to_string();
                let files: Vec<String> = fields.map(str::to_string).collect();
                (files.len() <= CROWDED).then_some((id, files))
            })
            .collect()
    }

    // The sections of a document each commit gave new text.
    #[cfg(not(target_arch = "wasm32"))]
    fn changed_in(&self, wanted: &[(String, &str)]) -> Vec<BTreeSet<String>> {
        let git = self.history();
        let prefix = git
            .text(&["rev-parse", "--show-prefix"])
            .unwrap_or_default();
        let names: Vec<String> = wanted
            .iter()
            .flat_map(|(id, doc)| {
                [
                    format!("{id}^:{prefix}{doc}"),
                    format!("{id}:{prefix}{doc}"),
                ]
            })
            .collect();
        let Some(texts) = git.objects(&names) else {
            return vec![BTreeSet::new(); wanted.len()];
        };
        texts
            .chunks(2)
            .zip(wanted)
            .map(|(pair, (_, doc))| {
                let read = |bytes: &Option<Vec<u8>>| -> Option<Doc> {
                    Doc::from_bytes(doc, bytes.as_deref()?)
                };
                let was = read(&pair[0]).unwrap_or_default();
                let Some(now) = read(&pair[1]) else {
                    return BTreeSet::new();
                };
                let old: BTreeSet<&str> = was.parts.iter().map(|p| p.hash.as_str()).collect();
                now.parts
                    .iter()
                    .filter(|p| !p.text.is_empty() && !old.contains(p.hash.as_str()))
                    .map(|p| p.section.clone())
                    .collect()
            })
            .collect()
    }
}

fn add(shared: &mut Shared, size: usize) {
    shared.commits += 1;
    shared.weight += 1.0 / size.max(1) as f64;
    shared.focused |= size <= FOCUSED;
}

// How much it says that one file alone contains a name.
fn held_weight(name: &str) -> f64 {
    if is_coined(name) {
        HOLDS_NAME
    } else {
        HOLDS_WORD
    }
}
