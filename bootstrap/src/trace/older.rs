// Edits of linked files that are older than the change and that nobody confirmed. A
// confirmation of the link covers them too. Mirrors docs/compiler/trace.md#confirming.
use super::items::links_dir;
use super::report::{listed, listed_to, READ};
use super::world::World;
use std::collections::{BTreeMap, BTreeSet};

// How much of a commit id a command in a reply shows.
const SHOWN_COMMIT: usize = 10;
// The most files such a command names.
const SHOWN_PATHS: usize = 3;
// The most commits a reply names by their subject, and how much of each.
const SHOWN_SUBJECTS: usize = 3;
const SUBJECT_CHARS: usize = 80;

// A linked file that changed since somebody last confirmed its link: its path and hash
// then, and its path now.
type Drift = (String, String, String);

// The commit that confirmed a link last, and how many of its kind are later.
type Since = Option<(usize, String)>;

// The files of a link that changed since then. `at` is where a confirmed link stands.
pub struct Drifted {
    pub set: usize,
    pub id: String,
    pub at: String,
    files: BTreeSet<Drift>,
}

// What to read of some older edits: the files as they are called now, what their commits say
// they did, and the arguments of the `git log` that shows them.
pub struct ToRead {
    pub files: String,
    pub said: String,
    pub commits: String,
    pub paths: String,
}

impl World {
    // The changed files of a link the change did not record. The hash of any other can be
    // from within the change, and so can that of a link git does not hold.
    pub fn drifted(&self, set: usize, id: &str) -> Drifted {
        let mut out = Drifted {
            set,
            id: id.to_string(),
            at: String::new(),
            files: BTreeSet::new(),
        };
        let records = self.change.records.as_ref();
        if records.is_none_or(|known| known.contains(id)) {
            return out;
        }
        let link = &self.sets[set].links[id];
        let state = self.state(set, id, link);
        let files = link.files.iter();
        let tests = link.tests.iter().map(|t| (&t.path, &t.hash));
        out.files = files
            .chain(tests)
            .map(|(path, hash)| (path.clone(), hash.clone(), state.now(path).to_string()))
            .filter(|(_, _, now)| state.changed.contains(now))
            .collect();
        out
    }

    // Keep the files that had drifted before the change already.
    pub fn older_edits(&self, mut drifted: Vec<Drifted>) -> Vec<Drifted> {
        let files = drifted.iter().flat_map(|d| &d.files);
        let before = self.hashes_before(&files.map(|(path, ..)| path.clone()).collect());
        for d in &mut drifted {
            let differs = |(path, hash, _): &Drift| before.get(path).is_some_and(|was| was != hash);
            d.files.retain(differs);
        }
        drifted.retain(|d| !d.files.is_empty());
        drifted
    }

    // The commit that wrote each of some links, and its place among them, the latest first.
    // What happened to the files of a link came after it. None where one of them was not
    // what the link recorded there already.
    fn confirmed_in(&self, older: &[Drifted]) -> Option<BTreeMap<(usize, String), Since>> {
        if older.len() > READ {
            return None;
        }
        let mut written: BTreeMap<String, &Drifted> = BTreeMap::new();
        for d in older {
            let dir = links_dir(self.sets[d.set].out());
            let file = crate::store::side_file(&dir, &d.id);
            let file = file.strip_prefix(&self.root).ok()?.to_string_lossy();
            written.insert(file.replace('\\', "/"), d);
        }
        let commits = self.last_writes(&written.keys().cloned().collect())?;
        let mut out = BTreeMap::new();
        for (n, (commit, links)) in commits.into_iter().enumerate() {
            let links: Vec<&Drifted> = links.iter().map(|link| written[link]).collect();
            let files = links.iter().flat_map(|d| &d.files);
            let had = self.hashes_in(&commit, &files.map(|(path, ..)| path.clone()).collect());
            for d in links {
                let mut files = d.files.iter();
                let held = files.all(|(path, hash, _)| had.get(path) == Some(hash));
                out.insert((d.set, d.id.clone()), held.then(|| (n, commit.clone())));
            }
        }
        Some(out)
    }

    // What to read of some older edits, all of them at once.
    pub fn to_read(&self, older: &[Drifted]) -> ToRead {
        let all: Option<Vec<(usize, String)>> = self.begins(older).into_iter().collect();
        let first = all.and_then(|all| all.into_iter().max());
        self.command(older.iter().flat_map(|d| &d.files), first)
    }

    // The same for each link.
    pub fn each_to_read(&self, older: &[Drifted]) -> Vec<ToRead> {
        let begins = older.iter().zip(self.begins(older));
        begins
            .map(|(d, since)| self.command(&d.files, since))
            .collect()
    }

    // The commit after which the older edits of each link began.
    fn begins(&self, older: &[Drifted]) -> Vec<Since> {
        let mut known = self.confirmed_in(older).unwrap_or_default();
        let since = |d: &Drifted| known.remove(&(d.set, d.id.clone())).flatten();
        older.iter().map(since).collect()
    }

    fn command<'a>(&self, files: impl IntoIterator<Item = &'a Drift>, since: Since) -> ToRead {
        let files = files.into_iter().map(|(_, _, now)| now.as_str());
        let files: BTreeSet<&str> = files.collect();
        let short = |commit: &str| commit.chars().take(SHOWN_COMMIT).collect::<String>();
        let base = short(self.change.diff.commit.as_deref().unwrap_or("HEAD"));
        let (commits, subjects) = match since {
            Some((_, since)) => {
                let commits = format!("{}..{base}", short(&since));
                let subjects = self.subjects(&commits, &files);
                (commits, subjects)
            }
            // The whole history says nothing about these edits.
            None => (base, Vec::new()),
        };
        let quoted = |subject: &String| {
            let subject = crate::llm::truncate(subject, SUBJECT_CHARS);
            format!("\"{subject}\"")
        };
        let said = listed_to(SHOWN_SUBJECTS, subjects.iter().map(quoted));
        let paths: Vec<&str> = files.iter().take(SHOWN_PATHS).copied().collect();
        ToRead {
            files: listed(&files),
            said: match said.is_empty() {
                true => said,
                false => format!(" ({said})"),
            },
            commits,
            paths: paths.join(" "),
        }
    }
}
