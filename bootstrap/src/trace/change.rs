// The change: what this branch and this working tree did, compared with a base. Git says
// it; a project without git compares with the hashes of its last sync.
// Mirrors docs/compiler/trace.md#the-change.
use super::items::fold;
use super::world::Doc;
use crate::model::hash_hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// A document and one of its sections.
pub type Place = (String, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Added,
    Edited,
    Deleted,
}

impl How {
    pub fn name(self) -> &'static str {
        match self {
            How::Added => "added",
            How::Edited => "edited",
            How::Deleted => "deleted",
        }
    }
}

// What a document said: for each section the hash of its own text, then the hash of each
// of its sentences, separated by spaces.
pub type Said = BTreeMap<String, String>;

pub fn sentence_hash(sentence: &str) -> String {
    hash_hex(&fold(sentence))[..10].to_string()
}

pub fn said(doc: &Doc) -> Said {
    doc.parts
        .iter()
        .map(|p| {
            let mut line = p.hash.clone();
            for s in &p.sentences {
                line.push(' ');
                line.push_str(&sentence_hash(s));
            }
            (p.section.clone(), line)
        })
        .collect()
}

fn text_of(line: &str) -> &str {
    line.split(' ').next().unwrap_or_default()
}

fn sentences_of(line: &str) -> impl Iterator<Item = &str> {
    line.split(' ').skip(1)
}

// What the base and the working tree differ in, before anyone asks what it means.
#[derive(Debug, Default)]
pub struct Diff {
    // What a reply says it compared with.
    pub base: String,
    // Whether git says it.
    pub git: bool,
    // The commit compared with. None without git.
    pub commit: Option<String>,
    // Whether a commit ends the change: the branch has nothing else to compare with.
    pub ends: bool,
    // Every changed path, relative to the project root. A renamed file is an added one
    // here, with where it came from in `moved`.
    pub paths: BTreeMap<String, How>,
    // Old path → new path.
    pub moved: BTreeMap<String, String>,
    // The files git knows and the ones it does not ignore. None without git.
    pub listing: Option<BTreeSet<String>>,
    // What each changed or deleted document said before, by its path then.
    pub said: BTreeMap<String, Said>,
    // Those documents as they were. Only git still has them.
    pub old: BTreeMap<String, Doc>,
}

impl Diff {
    // The path a document had before the change.
    fn before<'a>(&'a self, doc: &'a str) -> &'a str {
        self.moved
            .iter()
            .find(|(_, to)| *to == doc)
            .map_or(doc, |(from, _)| from)
    }

    // A document of before as it stands now, also under another path.
    fn now<'a>(&self, path: &str, docs: &'a BTreeMap<String, Doc>) -> Option<&'a Doc> {
        docs.get(path).or_else(|| docs.get(self.moved.get(path)?))
    }
}

// The text of the commits right before the base that no code followed yet.
// Mirrors docs/compiler/trace.md#waiting-text.
#[derive(Debug, Default)]
pub struct Waiting {
    // What differs from the state before them.
    pub diff: Diff,
    // The latest first, each as its short id and its subject.
    pub commits: Vec<String>,
}

// ---- git ----

#[cfg(not(target_arch = "wasm32"))]
pub mod from_git {
    use super::super::world::Refusal;
    use super::*;
    use crate::git::{self, Git};

    // Refuse to go on when an answer came too late.
    // Mirrors docs/compiler/trace.md#the-change.
    pub fn in_time(git: &Git) -> Result<(), Refusal> {
        match git.is_late() {
            true => Err(failed()),
            false => Ok(()),
        }
    }

    fn failed() -> Refusal {
        Refusal::new("git-failed", super::super::TEXT.get("git-failed").into())
    }

    // The commit to compare with, the name a reply gives it, and whether the next commit
    // ends the change.
    fn base_of(git: &Git, named: Option<&str>) -> Result<(String, String, bool), Refusal> {
        let commit = |name: &str| {
            git.text(&[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &format!("{name}^{{commit}}"),
            ])
            .filter(|c| !c.is_empty())
        };
        let fork = |name: &str| {
            git.text(&["merge-base", name, "HEAD"])
                .and_then(|out| out.lines().next().map(str::to_string))
        };
        let Some(head) = commit("HEAD") else {
            // Nothing is committed yet, so everything is the change.
            return match (named, empty_tree(git)) {
                (None, Some(tree)) => Ok(("no commit yet".into(), tree, false)),
                _ => Err(unknown_base(named.unwrap_or("HEAD"))),
            };
        };
        if let Some(name) = named {
            let at = commit(name).ok_or_else(|| unknown_base(name))?;
            // A shallow checkout may not reach the fork: the named commit stands in.
            return Ok((name.to_string(), fork(&at).unwrap_or(at), false));
        }
        let refs = git.text(&[
            "for-each-ref",
            "--format=%(refname) %(symref)",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
            "refs/remotes/origin/master",
            "refs/heads/main",
            "refs/heads/master",
        ]);
        let refs = refs.unwrap_or_default();
        let have: BTreeMap<&str, &str> = refs
            .lines()
            .map(|l| l.split_once(' ').unwrap_or((l, "")))
            .collect();
        let default = have
            .get("refs/remotes/origin/HEAD")
            .copied()
            .filter(|to| !to.is_empty())
            .or_else(|| {
                [
                    "refs/remotes/origin/main",
                    "refs/remotes/origin/master",
                    "refs/heads/main",
                    "refs/heads/master",
                ]
                .into_iter()
                .find(|r| have.contains_key(r))
            });
        let short = |r: &str| {
            r.trim_start_matches("refs/remotes/")
                .trim_start_matches("refs/heads/")
                .to_string()
        };
        let branch = git.text(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
        let on_default = default.is_none_or(|d| {
            branch
                .as_deref()
                .is_some_and(|b| short(d).trim_start_matches("origin/") == b)
        });
        if on_default {
            // The commits nobody pushed yet, and the uncommitted edits.
            let upstream = git.text(&[
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                "@{upstream}",
            ]);
            let upstream = upstream.filter(|u| !u.is_empty());
            let most = crate::limits::UNPUSHED_COMMITS;
            let near = |at: &str| {
                let (stop, since) = (format!("-{}", most + 1), format!("{at}..HEAD"));
                let count = git.text(&["rev-list", "--count", "--first-parent", &stop, &since]);
                count.is_some_and(|n| n.parse().is_ok_and(|n: usize| n <= most))
            };
            return Ok(match upstream.and_then(|u| Some((fork(&u)?, u))) {
                Some((at, upstream)) if near(&at) => (upstream, at, false),
                _ => ("HEAD".into(), head, true),
            });
        }
        let default = short(default.unwrap_or_default());
        // The same branch on this machine can be ahead of the remote one. The later fork is
        // where the work began.
        let here = default.strip_prefix("origin/");
        let here = here.and_then(|name| Some((name, fork(&format!("refs/heads/{name}"))?)));
        let later = |there: &str, here: &str| {
            there != here && git.text(&["merge-base", there, here]).as_deref() == Some(there)
        };
        Ok(match (fork(&default), here) {
            (Some(there), Some((name, here))) if later(&there, &here) => {
                (name.to_string(), here, false)
            }
            (Some(there), _) => (default, there, false),
            (None, Some((name, here))) => (name.to_string(), here, false),
            (None, None) => ("HEAD".into(), head, true),
        })
    }

    // What stands for the state before the first commit.
    fn empty_tree(git: &Git) -> Option<String> {
        git.text(&["hash-object", "-t", "tree", "--stdin"])
    }

    fn unknown_base(name: &str) -> Refusal {
        Refusal::new(
            "unknown-base",
            super::super::TEXT.fill("unknown-base", &[("base", name)]),
        )
    }

    // None when the project is not in a repository, or the repository ignores all of it.
    pub fn read(git: &Git, named: Option<&str>) -> Result<Option<Diff>, Refusal> {
        if crate::vfs::is_scoped() {
            return Ok(None);
        }
        let listed = git.ask(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ]);
        in_time(git)?;
        let listed = listed.unwrap_or_default();
        let listing: BTreeSet<String> = git::records(&listed).map(str::to_string).collect();
        if listing.is_empty() {
            return Ok(None);
        }
        let base = base_of(git, named);
        in_time(git)?;
        let (base, commit, ends) = base?;
        let mut diff = Diff {
            base,
            git: true,
            commit: Some(commit),
            ends,
            ..Default::default()
        };
        compare(git, &mut diff).ok_or_else(failed)?;
        in_time(git)?;
        diff.listing = Some(listing);
        Ok(Some(diff))
    }

    // Fill in the paths that differ from the commit of a diff.
    fn compare(git: &Git, diff: &mut Diff) -> Option<()> {
        let changed = git.ask(&[
            "diff",
            "--relative",
            "--no-ext-diff",
            "--name-status",
            "-z",
            "-M",
            diff.commit.as_deref()?,
            "--",
        ])?;
        let mut records = git::records(&changed);
        while let (Some(status), Some(path)) = (records.next(), records.next()) {
            match status.as_bytes()[0] {
                b'R' => {
                    let Some(to) = records.next() else { break };
                    diff.moved.insert(path.into(), to.into());
                    diff.paths.insert(path.into(), How::Deleted);
                    diff.paths.insert(to.into(), How::Added);
                }
                b'C' => {
                    let Some(to) = records.next() else { break };
                    diff.paths.insert(to.into(), How::Added);
                }
                b'A' => {
                    diff.paths.insert(path.into(), How::Added);
                }
                b'D' => {
                    diff.paths.insert(path.into(), How::Deleted);
                }
                _ => {
                    diff.paths.insert(path.into(), How::Edited);
                }
            }
        }
        let untracked = git.ask(&["ls-files", "-z", "--others", "--exclude-standard"]);
        for path in git::records(&untracked.unwrap_or_default()) {
            diff.paths.insert(path.into(), How::Added);
        }
        Some(())
    }

    // The commits right before the base that touched documents and no source file. None
    // when the last one already touched code. Mirrors docs/compiler/trace.md#waiting-text.
    pub fn waiting(
        git: &Git,
        own: &Diff,
        is_doc: impl Fn(&str) -> bool,
        is_source: impl Fn(&str) -> bool,
    ) -> Option<Waiting> {
        let count = crate::limits::WAITING_COMMITS.to_string();
        let log = git.ask(&[
            "log",
            "-n",
            &count,
            "--first-parent",
            "-m",
            "--no-ext-diff",
            "--relative",
            "--name-only",
            "-z",
            "--format=%x01%h%x09%P%x09%s",
            own.commit.as_deref()?,
            "--",
        ])?;
        let log = String::from_utf8_lossy(&log);
        let mut before: Option<&str> = None;
        let mut commits = Vec::new();
        for commit in log.split('\u{1}').skip(1) {
            let (head, names) = commit.split_once('\0').unwrap_or((commit, ""));
            let mut names = names
                .split('\0')
                .map(|n| n.trim_start_matches('\n'))
                .filter(|n| !n.is_empty());
            if names.clone().any(&is_source) {
                break;
            }
            if !names.any(&is_doc) {
                continue;
            }
            let (id, rest) = head.split_once('\t')?;
            let (parents, subject) = rest.split_once('\t')?;
            before = Some(parents.split(' ').next().unwrap_or_default());
            commits.push(format!("{id} {subject}"));
        }
        // The first commit of a history has no parent.
        let before = match before? {
            "" => empty_tree(git)?,
            parent => parent.to_string(),
        };
        let mut diff = Diff {
            base: own.base.clone(),
            git: true,
            commit: Some(before),
            ends: own.ends,
            ..Default::default()
        };
        compare(git, &mut diff)?;
        read_old_docs(git, &mut diff, is_doc);
        Some(Waiting { diff, commits })
    }

    // The commits up to one that wrote some files last, the latest first, each with the ones
    // it wrote. None when one of them is in no commit.
    pub fn last_writes(
        git: &Git,
        commit: &str,
        files: &BTreeSet<String>,
    ) -> Option<Vec<(String, Vec<String>)>> {
        let mut args = vec![
            "log",
            "--no-ext-diff",
            "--relative",
            "--name-only",
            "-z",
            "--format=%x01%H",
            commit,
            "--",
        ];
        args.extend(files.iter().map(String::as_str));
        let log = git.ask(&args)?;
        let log = String::from_utf8_lossy(&log);
        let mut left = files.clone();
        let mut out = Vec::new();
        for commit in log.split('\u{1}').skip(1) {
            let mut names = commit.split('\0').map(|n| n.trim_start_matches('\n'));
            let id = names.next()?.to_string();
            let own: Vec<String> = names.filter_map(|n| left.take(n)).collect();
            if !own.is_empty() {
                out.push((id, own));
            }
        }
        left.is_empty().then_some(out)
    }

    // The subjects of the commits in a range that wrote some files, the latest first.
    pub fn subjects(git: &Git, commits: &str, files: &BTreeSet<&str>) -> Vec<String> {
        let mut args = vec!["log", "--no-ext-diff", "-z", "--format=%s", commits, "--"];
        args.extend(files);
        let log = git.ask(&args).unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let subjects = log.split('\0').map(str::trim).filter(|s| !s.is_empty());
        subjects.map(String::from).collect()
    }

    // The files a commit holds at some paths, each None where it holds none.
    pub fn files_at(git: &Git, commit: &str, paths: &[String]) -> Vec<Option<Vec<u8>>> {
        let prefix = git.text(&["rev-parse", "--show-prefix"]);
        let prefix = prefix.unwrap_or_default();
        let names: Vec<String> = paths
            .iter()
            .map(|path| format!("{commit}:{prefix}{path}"))
            .collect();
        git.objects(&names).unwrap_or_default()
    }

    // What the documents among the changed paths said at the base.
    pub fn read_old_docs(git: &Git, diff: &mut Diff, is_doc: impl Fn(&str) -> bool) {
        let Some(commit) = diff.commit.clone() else {
            return;
        };
        let docs: Vec<String> = diff
            .paths
            .iter()
            .filter(|(path, how)| **how != How::Added && is_doc(path))
            .map(|(path, _)| path.clone())
            .collect();
        let old = files_at(git, &commit, &docs);
        for (path, bytes) in docs.into_iter().zip(old) {
            if let Some(doc) = bytes.and_then(|b| Doc::from_bytes(&path, &b)) {
                diff.said.insert(path.clone(), super::said(&doc));
                diff.old.insert(path, doc);
            }
        }
    }
}

// ---- without git ----

// The hashes of the documents and source files when they were last synced.
// Mirrors docs/compiler/trace.md#without-git.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub docs: BTreeMap<String, Said>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, String>,
    // The changed sections `sync` already asked the author of, each with its text's
    // hash. Kept with git too. Mirrors docs/compiler/authority.md#edits-by-hand.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub asked: BTreeMap<String, String>,
    // The sections a sync took out of the change before the graph read them, each with the
    // hashes of the sentences the change wrote there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unread: BTreeMap<String, BTreeSet<String>>,
    // The sentences a compile of a part of a section asked for, by that section. Kept with git
    // too. Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub read: BTreeMap<String, BTreeSet<String>>,
    // The links and mappings a change recorded in a repository that ignores them, by the
    // commit it is compared with. Mirrors docs/compiler/trace.md#compiling-the-change.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wrote: BTreeMap<String, BTreeSet<String>>,
}

impl Baseline {
    pub fn file(local: &Path) -> PathBuf {
        local.join("sync.yaml")
    }

    pub fn load(local: &Path) -> Option<Baseline> {
        let bytes = crate::vfs::read(Self::file(local)).ok()?;
        serde_norway::from_slice(&bytes).ok()
    }

    pub fn save(&self, local: &Path) -> Result<(), String> {
        let path = Self::file(local);
        crate::store::write_local_yaml(&path, self)
            .map_err(|e| format!("cannot write {}: {}", path.display(), e))
    }

    // What the project holds now, compared with the baseline.
    pub fn diff(&self, docs: &BTreeMap<String, Said>, files: &BTreeMap<String, String>) -> Diff {
        let mut diff = Diff {
            base: super::TEXT.get("base-last-sync").into(),
            ..Default::default()
        };
        fn compare<T: PartialEq>(
            old: &BTreeMap<String, T>,
            new: &BTreeMap<String, T>,
            diff: &mut Diff,
        ) {
            for (path, now) in new {
                match old.get(path) {
                    None => {
                        // The same content under a path that is gone: the file moved.
                        let from = old
                            .iter()
                            .find(|(p, was)| *was == now && !new.contains_key(*p))
                            .map(|(p, _)| p.clone());
                        if let Some(from) = from {
                            diff.moved.insert(from, path.clone());
                        }
                        diff.paths.insert(path.clone(), How::Added);
                    }
                    Some(was) if was != now => {
                        diff.paths.insert(path.clone(), How::Edited);
                    }
                    _ => {}
                }
            }
            for path in old.keys().filter(|p| !new.contains_key(*p)) {
                diff.paths.insert(path.clone(), How::Deleted);
            }
        }
        compare(&self.docs, docs, &mut diff);
        compare(&self.files, files, &mut diff);
        diff.said = self
            .docs
            .iter()
            .filter(|(path, _)| matches!(diff.paths.get(*path), Some(How::Edited | How::Deleted)))
            .map(|(path, said)| (path.clone(), said.clone()))
            .collect();
        diff
    }
}

// ---- what it means ----

// The sections and source files the change touched.
#[derive(Debug, Default)]
pub struct Change {
    pub diff: Diff,
    // The changed sections, each with the sentences that are new there. One that another
    // section lost is not.
    pub sections: BTreeMap<Place, Vec<String>>,
    // The places of before that a sentence left, by its hash.
    pub left: BTreeMap<String, Vec<Place>>,
    // `document#section` references the change took away.
    pub dropped: BTreeSet<String>,
    // The changed source and test files.
    pub files: BTreeMap<String, How>,
    // The graph nodes whose files changed. None when the repository does not hold the
    // graph, so nobody can tell.
    pub nodes: Option<BTreeSet<String>>,
    // The same for the links and the mappings.
    pub records: Option<BTreeSet<String>>,
    // The links and mappings this very call wrote, and the ones that earlier calls of the change
    // wrote where git does not hold them.
    pub written: BTreeSet<String>,
    // What of the text is the change's own. None when nothing waited before it.
    pub own: Option<Own>,
    // The text that was committed before the change by its section, also what waits no more.
    pub committed: BTreeMap<Place, Vec<String>>,
}

// What the change itself did, beside the waiting text it takes in.
#[derive(Debug, Default)]
pub struct Own {
    sections: BTreeMap<Place, Vec<String>>,
    left: BTreeMap<String, Vec<Place>>,
    dropped: BTreeSet<String>,
    diff: Diff,
    // The commits the waiting text came with.
    commits: Vec<String>,
    // Whether they took sections away whose text no other one has.
    pub(super) removed: bool,
}

// What of the waiting text still waits.
pub struct Rest {
    pub sections: BTreeSet<Place>,
    pub removed: bool,
}

impl Change {
    // Read the sections off the documents as they stand and as they were.
    // Mirrors docs/compiler/trace.md#what-changed.
    pub fn of(diff: Diff, docs: &BTreeMap<String, Doc>) -> Change {
        let mut dropped = BTreeSet::new();
        let mut left: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        // The texts of the sections that are gone.
        let mut gone: BTreeSet<&str> = BTreeSet::new();
        for (path, said) in &diff.said {
            let now = diff.now(path, docs);
            let moved = !docs.contains_key(path);
            for (section, line) in said {
                let part = now.and_then(|d| d.part(section));
                if moved || part.is_none() {
                    dropped.insert(format!("{path}#{section}"));
                }
                let has: BTreeSet<String> = match part {
                    Some(part) if part.hash == text_of(line) => continue,
                    Some(part) => part.sentences.iter().map(|s| sentence_hash(s)).collect(),
                    None => {
                        gone.insert(text_of(line));
                        BTreeSet::new()
                    }
                };
                for hash in sentences_of(line).filter(|h| !has.contains(*h)) {
                    let places = left.entry(hash.to_string()).or_default();
                    places.push((path.clone(), section.clone()));
                }
            }
        }
        let mut sections = BTreeMap::new();
        for path in diff.paths.keys() {
            let Some(doc) = docs.get(path) else { continue };
            let was = diff.said.get(diff.before(path));
            for part in doc.parts.iter().filter(|p| !p.text.is_empty()) {
                let own = was.and_then(|said| said.get(&part.section));
                let same = |line: &String| text_of(line) == part.hash;
                let moved = own.is_none() && gone.contains(part.hash.as_str());
                let counted_on = || {
                    let mut said = was.into_iter().flatten();
                    said.any(|(s, line)| same(line) && doc.is_same_heading(&part.section, s))
                };
                if own.is_some_and(same) || moved || counted_on() {
                    continue;
                }
                let had: BTreeSet<&str> = own.into_iter().flat_map(|l| sentences_of(l)).collect();
                let is_new = |sentence: &&String| {
                    let hash = sentence_hash(sentence);
                    !had.contains(hash.as_str()) && !left.contains_key(&hash)
                };
                let added = part.sentences.iter().filter(is_new).cloned().collect();
                sections.insert((path.clone(), part.section.clone()), added);
            }
        }
        Change {
            sections,
            left,
            dropped,
            diff,
            ..Default::default()
        }
    }

    // Count waiting text in, and remember what the change itself did.
    pub fn take_in(&mut self, waiting: Waiting, docs: &BTreeMap<String, Doc>) {
        let all = Change::of(waiting.diff, docs);
        let mut own = Own {
            sections: self.sections.clone(),
            left: std::mem::replace(&mut self.left, all.left),
            dropped: self.dropped.clone(),
            diff: std::mem::replace(&mut self.diff, all.diff),
            commits: waiting.commits,
            removed: false,
        };
        self.committed = all.sections.clone();
        self.sections.extend(all.sections);
        self.dropped.extend(all.dropped);
        own.removed = self.dropped.len() > own.dropped.len();
        self.own = Some(own);
    }

    // The waiting text by its section: the sentences that are new there and not the
    // change's own. It can have edited the section too.
    pub(super) fn waiting_text(&self) -> Vec<(Place, Vec<String>)> {
        let Some(own) = &self.own else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (at, added) in &self.sections {
            let mut added = added.clone();
            if let Some(mine) = own.sections.get(at) {
                added.retain(|sentence| !mine.contains(sentence));
                if added.is_empty() {
                    continue;
                }
            }
            out.push((at.clone(), added));
        }
        out
    }

    // The sections the waiting text took away.
    pub(super) fn waiting_dropped(&self) -> impl Iterator<Item = &String> {
        let own = self.own.iter();
        own.flat_map(|own| self.dropped.difference(&own.dropped))
    }

    // Let go of the waiting text that waits no more. The change is what it itself did when
    // none is left.
    pub(super) fn keep_waiting(mut self, rest: Rest) -> Change {
        let Some(mut own) = self.own.take() else {
            return self;
        };
        if rest.sections.is_empty() && !rest.removed {
            self.sections = own.sections;
            self.left = own.left;
            self.dropped = own.dropped;
            self.diff = own.diff;
            return self;
        }
        let stays = |at: &Place| own.sections.contains_key(at) || rest.sections.contains(at);
        self.sections.retain(|at, _| stays(at));
        own.removed = rest.removed;
        self.own = Some(own);
        self
    }

    pub(super) fn is_own(&self, at: &Place) -> bool {
        let own = self.own.as_ref();
        own.is_none_or(|own| own.sections.contains_key(at))
    }

    // The sections the change itself touched.
    pub fn own_sections(&self) -> impl Iterator<Item = &Place> {
        self.sections.keys().filter(|at| self.is_own(at))
    }

    // The sentences the change itself wrote in one of them.
    pub(super) fn own_sentences(&self, at: &Place) -> &[String] {
        let own = self
            .own
            .as_ref()
            .map_or(&self.sections, |own| &own.sections);
        own.get(at).map_or(&[], Vec::as_slice)
    }

    // The references of the sections the change itself took away.
    pub(super) fn own_dropped(&self) -> impl Iterator<Item = &String> {
        let own = self.own.as_ref();
        own.map_or(&self.dropped, |own| &own.dropped).iter()
    }

    // The commits of the text that waits, when the change did not write all of it anew.
    pub fn waiting_commits(&self) -> Option<&[String]> {
        let own = self.own.as_ref()?;
        let waits = own.removed || self.sections.len() > own.sections.len();
        waits.then_some(&own.commits)
    }

    // Every changed section, the change's own before the waiting ones.
    pub fn sections_in_order(&self) -> impl Iterator<Item = &Place> {
        let waiting = self.sections.keys().filter(|at| !self.is_own(at));
        self.own_sections().chain(waiting)
    }

    // The path a document had before the change.
    pub(super) fn before<'a>(&'a self, doc: &'a str) -> &'a str {
        self.diff.before(doc)
    }

    // What a section of before said, as the hashes of its text and its sentences.
    fn line_before(&self, doc: &str, section: &str) -> Option<&String> {
        self.diff.said.get(self.before(doc))?.get(section)
    }

    // Whether a section stood before the change edited its document.
    pub(super) fn had(&self, doc: &str, section: &str) -> bool {
        self.line_before(doc, section).is_some()
    }

    // How a section changed. None when the change left its text alone.
    pub fn how(&self, doc: &str, section: &str) -> Option<How> {
        if !self
            .sections
            .contains_key(&(doc.to_string(), section.to_string()))
        {
            return None;
        }
        Some(if self.had(doc, section) {
            How::Edited
        } else {
            How::Added
        })
    }

    // The hash of the text a section had before the change edited or removed it.
    pub fn text_before(&self, doc: &str, section: &str) -> Option<&str> {
        self.line_before(doc, section).map(|line| text_of(line))
    }

    // The hashes of its sentences. Known without git too.
    pub(super) fn hashes_before(&self, doc: &str, section: &str) -> impl Iterator<Item = &str> {
        let line = self.line_before(doc, section);
        line.into_iter().flat_map(|line| sentences_of(line))
    }

    // A document as it was before the change. None when nobody kept it.
    pub(super) fn old(&self, doc: &str) -> Option<&Doc> {
        self.diff.old.get(self.before(doc))
    }

    // The same as the change itself found it, after the text that waited before it.
    pub(super) fn found(&self, doc: &str) -> Option<&Doc> {
        let diff = self.own.as_ref().map_or(&self.diff, |own| &own.diff);
        diff.old.get(diff.before(doc))
    }

    // The sentences a section had before the change. Empty when nobody kept them.
    pub fn sentences_before(&self, doc: &str, section: &str) -> &[String] {
        let part = self.old(doc).and_then(|d| d.part(section));
        part.map_or(&[], |p| &p.sentences)
    }

    // Whether a document held a sentence before the change edited it.
    pub fn stood(&self, doc: &str, sentence: &str) -> bool {
        let hash = sentence_hash(sentence);
        self.diff.said.get(self.before(doc)).is_some_and(|said| {
            let mut lines = said.values();
            lines.any(|line| sentences_of(line).any(|h| h == hash))
        })
    }

    // The same for a text that may be a part of a sentence, or several of them.
    pub fn held(&self, doc: &str, text: &str) -> bool {
        let flat = fold(text);
        let says = |d: &Doc| {
            let mut parts = d.parts.iter();
            parts.any(|p| fold(&p.sentences.join(" ")).contains(&flat))
        };
        self.stood(doc, text) || self.old(doc).is_some_and(says)
    }

    // Whether the change touched one of the things a follow-up is about: a file, a graph
    // node, a section, or something under it.
    pub fn touches<'a>(&self, about: impl IntoIterator<Item = &'a String>) -> bool {
        about.into_iter().any(|what| {
            self.wrote(what)
                || is_dropped(&self.dropped, what)
                || is_among(self.sections.keys(), what)
        })
    }

    // The same without the waiting text.
    pub fn touches_itself<'a>(&self, about: impl IntoIterator<Item = &'a String>) -> bool {
        let Some(own) = &self.own else {
            return self.touches(about);
        };
        about.into_iter().any(|what| {
            self.wrote(what)
                || is_dropped(&own.dropped, what)
                || is_among(own.sections.keys(), what)
        })
    }

    // Whether the change wrote a file or an item of the graph.
    pub(super) fn wrote(&self, what: &String) -> bool {
        self.files.contains_key(what)
            || self.nodes.as_ref().is_some_and(|n| n.contains(what))
            || self.records.as_ref().is_some_and(|r| r.contains(what))
            || self.written.contains(what)
    }
}

// Whether a reference names one of some sections, or something above it.
fn is_among<'a>(mut sections: impl Iterator<Item = &'a Place>, what: &str) -> bool {
    let Some((doc, section)) = what.split_once('#') else {
        return false;
    };
    // `document#` stands for the whole document.
    sections.any(|(d, s)| d == doc && (section.is_empty() || s == section || is_under(s, section)))
}

// The same for the references of sections that are gone.
fn is_dropped(dropped: &BTreeSet<String>, what: &str) -> bool {
    let whole = what.ends_with('#');
    let near = dropped.range(what.to_string()..);
    near.map_while(|gone| gone.strip_prefix(what))
        .any(|rest| whole || rest.is_empty() || rest.starts_with('/'))
}

pub fn is_under(section: &str, above: &str) -> bool {
    section
        .strip_prefix(above)
        .is_some_and(|rest| rest.starts_with('/') && above != "/")
}
