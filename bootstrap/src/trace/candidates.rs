// What probably belongs together: files and sections that changed in the same commits,
// and files whose name repeats a heading. No model finds them, and none is a link until
// `sync` records it. Mirrors docs/compiler/trace.md#candidates.
use super::files::{is_test, words};
use super::items::place;
#[cfg(not(target_arch = "wasm32"))]
use super::world::Doc;
use super::world::{Part, World};
use super::TEXT;
use crate::store::{content_stem, is_content_token};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

// How many candidates one section or one file gets.
const SHOWN: usize = 3;
// A commit that touched more files than this says nothing about any of them.
#[cfg(not(target_arch = "wasm32"))]
const CROWDED: usize = 30;
// One commit alone counts when it touched few files.
#[cfg(not(target_arch = "wasm32"))]
const FOCUSED: usize = 5;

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

// The telling words of a name, reduced to their stems.
fn stems(text: &str) -> BTreeSet<String> {
    words(text)
        .iter()
        .filter(|w| w.len() > 2 && is_content_token(w))
        .map(|w| content_stem(w))
        .collect()
}

impl World {
    // The files that probably implement a section, best first.
    pub fn candidate_files(&self, part: &Part, history: &[Commit]) -> Vec<Value> {
        let mut scored: BTreeMap<&str, (f64, String)> = BTreeMap::new();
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
                scored.insert(file, (1.0 + s.weight, because_history(s.commits)));
            }
        }
        for (file, score, word) in self.named_like(&part.title) {
            let because = TEXT.fill("because-name", &[("word", &word)]);
            scored
                .entry(file)
                .and_modify(|held| held.0 += score)
                .or_insert((score, because));
        }
        best(scored, "file")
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
        for word in &want {
            let Some(files) = index.get(word).filter(|f| f.len() <= limit) else {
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
                for word in &own {
                    index
                        .entry(word.clone())
                        .or_default()
                        .push((file.clone(), true));
                }
                for word in last.difference(&own) {
                    index
                        .entry(word.clone())
                        .or_default()
                        .push((file.clone(), false));
                }
            }
            index
        })
    }

    // The sections a file probably implements, best first.
    pub fn candidate_sections(&self, file: &str) -> Vec<Value> {
        let mut scored: BTreeMap<String, (f64, String)> = BTreeMap::new();
        for (at, s) in self.shared_sections(file) {
            if s.commits > 1 || s.focused {
                scored.insert(at, (1.0 + s.weight, because_history(s.commits)));
            }
        }
        let name = file.rsplit('/').next().unwrap_or(file);
        let own = stems(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
        if !own.is_empty() {
            for (path, d) in &self.docs {
                for part in d.parts.iter().filter(|p| !p.text.is_empty()) {
                    let want = stems(&part.title);
                    let both: Vec<&String> = want.intersection(&own).collect();
                    let Some(word) = both.first() else { continue };
                    let score = both.len() as f64 / want.len().max(own.len()) as f64;
                    if score < 0.5 {
                        continue;
                    }
                    let because = TEXT.fill("because-heading", &[("word", word)]);
                    scored
                        .entry(place(path, Some(&part.section)))
                        .and_modify(|held| held.0 += score)
                        .or_insert((score, because));
                }
            }
        }
        best(scored, "section")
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

    // The commits that touched a path and not much else, each with its files.
    #[cfg(not(target_arch = "wasm32"))]
    fn commits_of(&self, path: &str) -> Vec<(String, Vec<String>)> {
        let count = crate::limits::HISTORY_COMMITS.to_string();
        let Some(log) = crate::git::ask(
            &self.root,
            &[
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
            ],
        ) else {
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
        let prefix =
            crate::git::text(&self.root, &["rev-parse", "--show-prefix"]).unwrap_or_default();
        let names: Vec<String> = wanted
            .iter()
            .flat_map(|(id, doc)| {
                [
                    format!("{id}^:{prefix}{doc}"),
                    format!("{id}:{prefix}{doc}"),
                ]
            })
            .collect();
        let Some(texts) = crate::git::objects(&self.root, &names) else {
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

#[cfg(target_arch = "wasm32")]
const FOCUSED: usize = 5;

fn add(shared: &mut Shared, size: usize) {
    shared.commits += 1;
    shared.weight += 1.0 / size.max(1) as f64;
    shared.focused |= size <= FOCUSED;
}

fn best<K: AsRef<str>>(
    scored: impl IntoIterator<Item = (K, (f64, String))>,
    key: &str,
) -> Vec<Value> {
    let mut list: Vec<(K, f64, String)> = scored
        .into_iter()
        .map(|(k, (score, because))| (k, score, because))
        .collect();
    list.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.as_ref().cmp(b.0.as_ref()))
    });
    list.into_iter()
        .take(SHOWN)
        .map(|(k, _, because)| json!({key: k.as_ref(), "because": because}))
        .collect()
}
