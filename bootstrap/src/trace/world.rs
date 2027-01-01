// The project as the trace reads it: every set's graph, links, and mappings, the documents
// and source files on disk, and the change. Mirrors docs/compiler/trace.md.
use super::candidates::CodeNames;
use super::change::{self, Baseline, Change, How, Said};
use super::components::{Component, Stated as StatedPath};
use super::files;
use super::items::{self, fold, Link, Mapping};
use super::links::{Bound, Placed, Run, State, Stated, Wording};
use super::TEXT;
use crate::document_sets::{included, Workspace};
use crate::followups::FollowUp;
use crate::gen::Ledger;
#[cfg(not(target_arch = "wasm32"))]
use crate::git::{Git, PATIENCE};
use crate::md;
use crate::model::{hash_hex, Diagnostic, Section};
use crate::project::Project;
use crate::store::Store;
use crate::vfs::VPathExt;
use serde_json::{json, Value};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

// Why a call did nothing at all.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub rule: &'static str,
    pub message: String,
}

impl Refusal {
    pub fn new(rule: &'static str, message: String) -> Refusal {
        Refusal { rule, message }
    }

    pub fn to_value(&self) -> Value {
        json!({"error": {"rule": self.rule, "message": self.message}})
    }
}

// Which project a call is about, which of its sets, and the base of its change.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub root: &'a Path,
    // The project a serving was opened on, for one without a configuration file.
    pub project: Option<&'a Project>,
    pub set: Option<&'a str>,
    pub base: Option<&'a str>,
    // Whether a first look at a project without git may be written down.
    pub looks: bool,
}

// One heading of a document with the text under it, up to the next heading.
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub section: String,
    pub title: String,
    // Its own text without the heading, line breaks folded, and that text's hash.
    pub text: String,
    pub hash: String,
    pub sentences: Vec<String>,
    // The lines of its fenced blocks.
    pub code: Vec<String>,
    // Its PlantUML blocks, which the compiler reads one by one: their references, each with
    // the hash of the block.
    pub diagrams: BTreeMap<String, String>,
    // The source text, heading included, and the same with its line breaks folded.
    pub raw: String,
    pub flat: String,
}

#[derive(Clone, Debug, Default)]
pub struct Doc {
    // The sets that select it, by their place in the world.
    pub sets: Vec<usize>,
    // In document order.
    pub parts: Vec<Part>,
}

impl Doc {
    pub fn of(sections: &BTreeMap<String, Section>) -> Doc {
        // A fenced block is a section too, and its text stays in its parent's.
        let mut found: Vec<(&String, &Section)> = sections
            .iter()
            .filter(|(_, s)| matches!(s.kind.as_str(), "preamble" | "root" | "heading"))
            .collect();
        found.sort_by_key(|(_, s)| s.lines[0]);
        let diagrams = |section: &String| {
            let inside = |(_, s): &(&String, &Section)| {
                s.kind == "diagram" && s.parent.as_ref() == Some(section)
            };
            let blocks = sections.iter().filter(inside);
            blocks.map(|(at, s)| (at.clone(), s.hash.clone())).collect()
        };
        Doc {
            sets: Vec::new(),
            parts: found
                .into_iter()
                .map(|(section, s)| {
                    let own = own_text(s);
                    let text = fold(own);
                    let (code, said) = md::stated(own).into_iter().partition(|s| s.code);
                    let texts = |all: Vec<md::Stated>| all.into_iter().map(|s| s.text).collect();
                    Part {
                        section: section.clone(),
                        title: s.title.trim_matches(['#', ' ']).to_string(),
                        hash: hash_hex(&text),
                        text,
                        sentences: texts(said),
                        code: texts(code),
                        diagrams: diagrams(section),
                        flat: fold(&s.raw),
                        raw: s.raw.clone(),
                    }
                })
                .collect(),
        }
    }

    pub fn from_bytes(path: &str, bytes: &[u8]) -> Option<Doc> {
        let path = Path::new(path);
        let text = md::project_bytes(path, bytes).ok()?;
        Some(Doc::of(&md::parse_document_checked(path, &text).ok()?))
    }

    pub fn part(&self, section: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.section == section)
    }

    pub fn has(&self, section: &str) -> bool {
        self.part(section).is_some()
    }

    // Whether another reference names the same headings as one of its sections. A repeated
    // heading has a number there, and one more in front of it moves the number on.
    pub fn is_same_heading(&self, section: &str, other: &str) -> bool {
        let numbered = |name: &str, title: &str| {
            let rest = name.strip_prefix(title);
            rest.is_some_and(|rest| {
                let number = rest.strip_prefix('-').unwrap_or_default();
                rest.is_empty() || !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
            })
        };
        let mut above = String::new();
        section.split('/').count() == other.split('/').count()
            && section
                .split('/')
                .zip(other.split('/'))
                .skip(1)
                .all(|(name, was)| {
                    above = format!("{above}/{name}");
                    name == was
                        || self.part(&above).is_some_and(|p| {
                            let title = md::slug(&p.title);
                            numbered(name, &title) && numbered(was, &title)
                        })
                })
    }

    // A section and everything under its heading, or the whole document.
    pub fn under<'a>(&'a self, section: Option<&'a str>) -> impl Iterator<Item = &'a Part> {
        self.parts.iter().filter(move |p| {
            section.is_none_or(|s| p.section == s || change::is_under(&p.section, s))
        })
    }

    // The hash of what an anchor at a section stands for. Its own heading stays out, so
    // renaming it changes nothing.
    pub fn hash_at(&self, section: Option<&str>) -> String {
        self.hash_without(section, &BTreeSet::new())
    }

    // The same without some of the subsections.
    pub fn hash_without(&self, section: Option<&str>, without: &BTreeSet<&str>) -> String {
        let mut text: Vec<&str> = Vec::new();
        let stays = |p: &&Part| {
            !without
                .iter()
                .any(|w| p.section == *w || change::is_under(&p.section, w))
        };
        for p in self.under(section).filter(stays) {
            if section != Some(p.section.as_str()) {
                text.push(&p.title);
            }
            text.push(&p.text);
        }
        text.retain(|t| !t.is_empty());
        hash_hex(&text.join("\n"))
    }

    pub fn is_blank(&self, section: Option<&str>) -> bool {
        self.under(section).all(|p| p.text.is_empty())
    }
}

// A section's text after its heading, whatever the format marks a heading with.
pub(crate) fn own_text(s: &Section) -> &str {
    if !matches!(s.kind.as_str(), "root" | "heading") {
        return &s.raw;
    }
    let bare = |line: &str| line.trim_matches(['#', '=', ' ', '\t']).to_string();
    // An underline, an overline, or a rule: one punctuation character repeated.
    let ruled = |line: &str| {
        let line = line.trim();
        let first = line.chars().next();
        line.len() > 1
            && first.is_some_and(|c| c.is_ascii_punctuation() && line.chars().all(|x| x == c))
    };
    let title = bare(&s.title);
    let mut rest = s.raw.as_str();
    let mut titled = false;
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        if !titled && bare(line) == title && !ruled(line) {
            titled = true;
        } else if !ruled(line) {
            break;
        }
        rest = after;
    }
    rest
}

pub struct SetView {
    pub id: String,
    pub name: String,
    pub project: Project,
    pub store: Store,
    pub links: BTreeMap<String, Link>,
    pub mappings: BTreeMap<String, Mapping>,
    // The ledger's rows, read as links on their requirements.
    pub bound: Vec<Bound>,
    // The sections somebody marked as stating nothing to implement. An edit takes the
    // mark away until the next extraction, and an introduction stays one.
    pub quiet: BTreeSet<String>,
    // The open questions and suggestions as the store holds them. The graph itself is read
    // against the documents on disk, which can have moved their sections.
    pub asked: BTreeMap<String, Diagnostic>,
    ledger: OnceCell<Rc<Ledger>>,
}

impl SetView {
    // A set with nothing read beside its graph.
    pub fn of(project: Project, store: Store) -> SetView {
        SetView {
            id: project.set_id.clone().unwrap_or_default(),
            name: project.set_name.clone().unwrap_or_default(),
            store,
            links: BTreeMap::new(),
            mappings: BTreeMap::new(),
            bound: Vec::new(),
            quiet: BTreeSet::new(),
            asked: BTreeMap::new(),
            ledger: OnceCell::new(),
            project,
        }
    }

    pub fn ledger(&self) -> &Ledger {
        self.ledger
            .get_or_init(|| Rc::new(Ledger::load(self.out())))
    }

    pub fn out(&self) -> &Path {
        &self.project.out
    }
}

pub struct World {
    pub root: PathBuf,
    pub sets: Vec<SetView>,
    pub docs: BTreeMap<String, Doc>,
    // The source and test files.
    pub files: BTreeSet<String>,
    pub change: Change,
    pub baseline: Option<Baseline>,
    // Whether this is the first look at a project without git.
    pub fresh: bool,
    hashes: RefCell<HashMap<String, Option<String>>>,
    pub(super) states: RefCell<HashMap<String, Rc<State>>>,
    pub(super) by_hash: OnceCell<HashMap<String, Vec<(String, Option<String>)>>>,
    // Where the text of the sections the change took away stands now.
    pub(super) moves: OnceCell<super::moves::Moves>,
    // The sections that are gone, by the new one that took over their text.
    pub(super) taken: OnceCell<HashMap<change::Place, Vec<change::Place>>>,
    // The sentences of the documents somebody looked for a nearest one in.
    pub(super) wordings: RefCell<HashMap<String, Rc<Vec<Wording>>>>,
    pub(super) stated: OnceCell<Stated>,
    // The sentences that read in place of linked ones.
    pub(super) replacing: OnceCell<Placed<String>>,
    // The requirements a link stands on, by set and id.
    pub(super) on_requirement: OnceCell<BTreeSet<(usize, String)>>,
    // The text of the files somebody looked into.
    pub(super) texts: RefCell<HashMap<String, Rc<str>>>,
    pub(super) component_list: OnceCell<Vec<Component>>,
    // Each file's component, by its place in the list.
    pub(super) owners: OnceCell<HashMap<String, usize>>,
    // Per set, the entities by the key of their names.
    pub(super) names: OnceCell<Vec<HashMap<String, BTreeSet<String>>>>,
    pub(super) path_ends: OnceCell<HashMap<String, BTreeSet<String>>>,
    // The source paths the documents name.
    pub(super) stated_list: OnceCell<Vec<StatedPath>>,
    // The source files by the stems of their names (true) and folders (false).
    pub(super) name_words: OnceCell<HashMap<String, Vec<(String, bool)>>>,
    // The names the documents write in code spans, and the files that contain them.
    pub(super) code_names: OnceCell<CodeNames>,
    // The Markdown links between sections, from and to.
    pub(super) prose_links: OnceCell<Vec<(String, String)>>,
    // The tests the ledgers ran, by their files.
    pub(super) runs: OnceCell<HashMap<String, Vec<Run>>>,
    // What the edited files of the last report also implement.
    pub(super) edited: RefCell<BTreeMap<String, Edited>>,
    // What somebody accepted of the text that waits no more for that. Their decisions hold
    // for as long as the commits would count.
    pub(super) accepted: Vec<(usize, FollowUp)>,
}

// The text an edited file implements beside what the change is about, and its tests.
pub(super) struct Edited {
    pub places: Vec<String>,
    pub tests: BTreeSet<String>,
}

impl World {
    // What links alone need: no change, no baseline, and no ledger read before a link
    // asks for one of its tests.
    pub fn bare(
        root: PathBuf,
        sets: Vec<SetView>,
        docs: BTreeMap<String, Doc>,
        files: BTreeSet<String>,
    ) -> World {
        World {
            root,
            sets,
            docs,
            files,
            change: Change::default(),
            baseline: None,
            fresh: false,
            hashes: Default::default(),
            states: Default::default(),
            by_hash: Default::default(),
            moves: Default::default(),
            taken: Default::default(),
            wordings: Default::default(),
            stated: Default::default(),
            replacing: Default::default(),
            on_requirement: Default::default(),
            texts: Default::default(),
            component_list: Default::default(),
            owners: Default::default(),
            names: Default::default(),
            path_ends: Default::default(),
            stated_list: Default::default(),
            name_words: Default::default(),
            code_names: Default::default(),
            prose_links: Default::default(),
            runs: Default::default(),
            edited: Default::default(),
            accepted: Vec::new(),
        }
    }

    pub fn load(at: &At) -> Result<World, Refusal> {
        let mut sets = open_sets(at)?;
        let docs = read_docs(&mut sets);
        let is_doc = |path: &str| {
            docs.contains_key(path)
                || sets.iter().any(|s| {
                    included(&s.project.docs_glob, path) && md::supported_format(Path::new(path))
                })
        };
        let selects: Vec<&[String]> = sets.iter().map(|s| s.project.gen_code.as_slice()).collect();
        let is_source = |path: &str| {
            crate::document_sets::eligible(path)
                && !is_doc(path)
                && selects.iter().any(|patterns| {
                    if patterns.is_empty() {
                        files::is_code(path)
                    } else {
                        included(patterns, path)
                    }
                })
        };
        let local = local_dir(at.root, sets.first().map(SetView::out));
        let mut baseline = Baseline::load(&local);
        #[cfg(not(target_arch = "wasm32"))]
        let asked = Git::new(at.root, PATIENCE);
        #[cfg(not(target_arch = "wasm32"))]
        let git = change::from_git::read(&asked, at.base)?;
        #[cfg(target_arch = "wasm32")]
        let git: Option<change::Diff> = None;
        if git.is_none() && at.base.is_some() {
            return Err(Refusal::new("no-git", TEXT.get("base-without-git").into()));
        }
        let listing: BTreeSet<String> = match &git {
            Some(diff) => diff.listing.clone().unwrap_or_default(),
            None => files::listed(at.root, &selects),
        };
        // The files of a project inside this one are that project's.
        let nested: Vec<String> = listing
            .iter()
            .filter_map(|p| p.strip_suffix(crate::document_sets::CONFIG))
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        let sources: BTreeSet<String> = listing
            .iter()
            .filter(|p| {
                is_source(p)
                    && !nested.iter().any(|n| p.starts_with(n.as_str()))
                    && at.root.join(p).vis_file()
            })
            .cloned()
            .collect();
        let hashes = RefCell::new(HashMap::new());
        let mut fresh = false;
        let diff = match git {
            #[cfg(not(target_arch = "wasm32"))]
            Some(mut diff) => {
                change::from_git::read_old_docs(&asked, &mut diff, is_doc);
                change::from_git::in_time(&asked)?;
                diff
            }
            #[cfg(target_arch = "wasm32")]
            Some(diff) => diff,
            None => {
                let now = baseline_now(at.root, &docs, &sources, &hashes);
                let known = baseline
                    .as_ref()
                    .is_some_and(|b| !b.docs.is_empty() || !b.files.is_empty());
                if !known {
                    // The first look: from here on the change is what differs.
                    fresh = true;
                    let first = Baseline {
                        docs: now.docs.clone(),
                        files: now.files.clone(),
                        ..baseline.take().unwrap_or_default()
                    };
                    if at.looks {
                        first.save(&local).ok();
                    }
                    baseline = Some(first);
                }
                baseline
                    .as_ref()
                    .unwrap_or(&now)
                    .diff(&now.docs, &now.files)
            }
        };
        let mut change = Change::of(diff, &docs);
        change.files = change
            .diff
            .paths
            .iter()
            .filter(|(path, how)| match how {
                How::Deleted => is_source(path),
                _ => sources.contains(*path),
            })
            .map(|(path, how)| (path.clone(), *how))
            .collect();
        change.nodes = changed_items(at.root, &sets, &["graph"], &listing, &change);
        change.records = changed_items(
            at.root,
            &sets,
            &["gen/links", "gen/components"],
            &listing,
            &change,
        );
        // Mirrors docs/compiler/trace.md#compiling-the-change.
        if let (None, Some(base)) = (&change.records, &change.diff.commit) {
            let wrote = baseline.as_ref().and_then(|b| b.wrote.get(base));
            change.written.extend(wrote.into_iter().flatten().cloned());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if at.base.is_none() && !sources.is_empty() {
            let text = change::from_git::waiting(&asked, &change.diff, is_doc, is_source);
            change::from_git::in_time(&asked)?;
            if let Some(text) = text {
                change.take_in(text, &docs);
            }
        }
        for set in &mut sets {
            set.links = items::load_links(set.out()).0;
            set.mappings = items::load_mappings(set.out()).0;
        }
        let mut world = World {
            change,
            baseline,
            fresh,
            hashes,
            ..World::bare(at.root.to_path_buf(), sets, docs, sources)
        };
        world.read_ledgers();
        Ok(world.without_followed_text())
    }

    fn read_ledgers(&mut self) {
        for i in 0..self.sets.len() {
            self.sets[i].bound = self.read_ledger(i);
        }
    }

    // The same project with less in its change. What was read so far was read with all of it.
    pub(super) fn keep_waiting(self, rest: change::Rest) -> World {
        let mut world = World {
            change: self.change.keep_waiting(rest),
            baseline: self.baseline,
            fresh: self.fresh,
            hashes: self.hashes,
            ..World::bare(self.root, self.sets, self.docs, self.files)
        };
        world.read_ledgers();
        world
    }

    // The set a node or a document answers to, for ids that need one.
    pub fn several(&self) -> bool {
        self.sets.len() > 1
    }

    // A graph id as a reply writes it.
    pub fn wire(&self, set: usize, id: &str) -> String {
        if self.several() {
            crate::webapi::sets::qualify(id, &self.sets[set].id)
        } else {
            id.to_string()
        }
    }

    // The set and the id a caller names, qualified or not. An unqualified id goes to the
    // first set that has it.
    pub fn local(&self, id: &str) -> (Option<usize>, String) {
        let (set, id) = crate::webapi::sets::unqualify(id.trim());
        let named = set.and_then(|s| self.sets.iter().position(|v| v.id == s));
        let holder = named.or_else(|| {
            self.sets.iter().position(|v| {
                v.store.holds_node(v.store.resolve_id(&id)) || v.mappings.contains_key(&id)
            })
        });
        (holder, id)
    }

    // The set a document's links live in: the first that selects it.
    pub fn home(&self, doc: &str) -> usize {
        self.docs
            .get(doc)
            .and_then(|d| d.sets.first().copied())
            .unwrap_or(0)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.files.contains(path) || self.root.join(path).vis_file()
    }

    // The hash of a file's content as links record it. Line endings do not count, so a
    // checkout on another system reads the same.
    pub fn hash_of(&self, path: &str) -> Option<String> {
        if let Some(known) = self.hashes.borrow().get(path) {
            return known.clone();
        }
        let hash = content_hash(&self.root.join(path));
        self.hashes
            .borrow_mut()
            .insert(path.to_string(), hash.clone());
        hash
    }

    // The hashes some files had where the change begins, by their paths then.
    pub fn hashes_before(&self, paths: &BTreeSet<String>) -> HashMap<String, String> {
        let commit = self.change.diff.commit.as_ref();
        commit.map_or(HashMap::new(), |commit| self.hashes_in(commit, paths))
    }

    // The same for any commit. Only git still has them.
    pub(super) fn hashes_in(
        &self,
        commit: &str,
        paths: &BTreeSet<String>,
    ) -> HashMap<String, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if !paths.is_empty() {
            let paths: Vec<String> = paths.iter().cloned().collect();
            let git = Git::new(&self.root, PATIENCE);
            let old = change::from_git::files_at(&git, commit, &paths);
            let old = paths.into_iter().zip(old);
            let had = old.filter_map(|(path, bytes)| Some((path, hash_of_bytes(&bytes?))));
            return had.collect();
        }
        let _ = (commit, paths);
        HashMap::new()
    }

    // The paths git keeps out of the project. One that is not there counts too, e.g. a folder
    // that only a build makes.
    pub(super) fn ignored_by_git(&self, paths: &BTreeSet<&str>) -> BTreeSet<String> {
        #[cfg(not(target_arch = "wasm32"))]
        if !paths.is_empty() {
            // A pattern for a folder fits what lies in it, and the folder itself only when it
            // is there.
            let inside = |path: &str| path.trim_end_matches('/').to_string() + "/-";
            let asked = paths
                .iter()
                .flat_map(|path| [path.to_string(), inside(path)]);
            let told = Git::new(&self.root, PATIENCE).ignored(asked);
            let paths = paths.iter().map(|path| path.to_string());
            return paths
                .filter(|path| told.contains(path) || told.contains(&inside(path)))
                .collect();
        }
        let _ = paths;
        BTreeSet::new()
    }

    // The commits before the change that wrote some files last, the latest first, each with
    // the ones it wrote. None when one of them is in no commit.
    pub(super) fn last_writes(
        &self,
        files: &BTreeSet<String>,
    ) -> Option<Vec<(String, Vec<String>)>> {
        let commit = self.change.diff.commit.as_deref()?;
        #[cfg(not(target_arch = "wasm32"))]
        return change::from_git::last_writes(&Git::new(&self.root, PATIENCE), commit, files);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (commit, files);
            None
        }
    }

    // The subjects of the commits in a range that wrote some files, the latest first.
    pub(super) fn subjects(&self, commits: &str, files: &BTreeSet<&str>) -> Vec<String> {
        #[cfg(not(target_arch = "wasm32"))]
        return change::from_git::subjects(&Git::new(&self.root, PATIENCE), commits, files);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (commits, files);
            Vec::new()
        }
    }

    // Whether a person writes a document, so the agent only suggests text for it.
    // Mirrors docs/compiler/authority.md.
    pub fn is_human(&self, doc: &str) -> bool {
        let home = self.docs.get(doc).and_then(|d| d.sets.first());
        self.sets
            .get(home.copied().unwrap_or(0))
            .is_some_and(|s| s.project.authority.is_human(doc))
    }

    pub fn is_quiet(&self, doc: &str, section: &str) -> bool {
        let at = items::place(doc, Some(section));
        self.sets.iter().any(|s| s.quiet.contains(&at))
    }

    // Where the local files of the trace live: beside the sets, not in one of them.
    pub fn local_dir(&self) -> PathBuf {
        local_dir(&self.root, self.sets.first().map(SetView::out))
    }

    // The baseline as the project stands now.
    pub fn baseline_now(&self) -> Baseline {
        baseline_now(&self.root, &self.docs, &self.files, &self.hashes)
    }

    // The change as every reply names it.
    pub fn change_line(&self) -> Value {
        let own = self.change.own_sections().count();
        let mut v = json!({
            "root": self.root.to_string_lossy(),
            "base": self.change.diff.base,
            "sections": own,
            "files": self.change.files.len(),
        });
        if self.fresh {
            v["note"] = json!(TEXT.get("first-look"));
        } else if let Some(commits) = self.change.waiting_commits() {
            let what = match self.change.sections.len() - own {
                0 => TEXT.get("waiting-removed").to_string(),
                1 => TEXT.get("waiting-one").to_string(),
                n => TEXT.fill("waiting-several", &[("count", &n.to_string())]),
            };
            v["waiting"] = json!(self.change.sections.len() - own);
            let commits = super::report::listed(commits);
            let about = [("what", what.as_str()), ("commits", &commits)];
            v["note"] = json!(TEXT.fill("waiting-text", &about));
        } else if self.change.diff.ends && self.change.diff.paths.is_empty() {
            v["note"] = json!(TEXT.get("nothing-uncommitted"));
        }
        v
    }

    // Everything computed from the links is stale once they change.
    pub fn forget_links(&mut self) {
        self.states.borrow_mut().clear();
        self.replacing = Default::default();
        self.on_requirement = Default::default();
        self.component_list = Default::default();
        self.owners = Default::default();
    }
}

fn open_sets(at: &At) -> Result<Vec<SetView>, Refusal> {
    let workspace =
        Workspace::load(at.root).map_err(|(_, m)| Refusal::new("project-unloadable", m))?;
    let wanted = at
        .set
        .map(str::to_string)
        .or_else(|| at.project.and_then(|p| p.set_id.clone()));
    let mut projects = Vec::new();
    if workspace.exists && !workspace.sets.is_empty() {
        let ids: Vec<String> = match wanted {
            Some(set) => vec![workspace
                .select(&set)
                .map_err(|(_, m)| Refusal::new("unknown-set", m))?
                .id
                .clone()],
            None => workspace.sets.iter().map(|s| s.id.clone()).collect(),
        };
        for id in ids {
            projects.push(
                workspace
                    .resolve(Some(&id))
                    .map_err(|(_, m)| Refusal::new("unknown-set", m))?,
            );
        }
    } else if let Some(project) = at.project.filter(|p| !p.docs_glob.is_empty()) {
        projects.push(project.clone());
    } else {
        return Err(Refusal::new(
            "no-document-set",
            TEXT.get("no-document-set").into(),
        ));
    }
    Ok(projects
        .into_iter()
        .map(|project| {
            let store = Store::load(&project.out);
            SetView::of(project, store)
        })
        .collect())
}

// The documents as they stand on disk, and each set's graph read against them: a quote that
// moved is found where it is now, and nothing of it is written.
fn read_docs(sets: &mut [SetView]) -> BTreeMap<String, Doc> {
    let mut docs: BTreeMap<String, Doc> = BTreeMap::new();
    for (i, set) in sets.iter_mut().enumerate() {
        for (doc, rec) in &set.store.docs {
            for (section, mark) in &rec.coverage {
                if mark.state == "non-normative" {
                    set.quiet.insert(items::place(doc, Some(section)));
                }
            }
        }
        let asked = set.store.graph.diagnostics.iter().filter(|(_, d)| {
            d.lifecycle == "open" && [super::QUESTION, super::SUGGESTION].contains(&d.rule.as_str())
        });
        set.asked = asked.map(|(id, d)| (id.clone(), d.clone())).collect();
        let (parsed, _) = crate::reconcile::parse_all(&set.project);
        set.store.sync_docs_in_memory(&parsed);
        for (path, (_, sections)) in parsed {
            if let Some(doc) = docs.get_mut(&path) {
                doc.sets.push(i);
                continue;
            }
            // An asset holds no text of its own.
            if sections.values().all(|s| s.kind == "blob") {
                continue;
            }
            let mut doc = Doc::of(&sections);
            doc.sets.push(i);
            docs.insert(path, doc);
        }
    }
    docs
}

fn content_hash(file: &Path) -> Option<String> {
    crate::vfs::read(file)
        .ok()
        .map(|bytes| hash_of_bytes(&bytes))
}

fn hash_of_bytes(bytes: &[u8]) -> String {
    hash_hex(&String::from_utf8_lossy(bytes).replace("\r\n", "\n"))
}

pub(super) fn local_dir(root: &Path, set: Option<&Path>) -> PathBuf {
    let jazyk = root.join(".jazyk");
    match set {
        // A project served without a configuration keeps everything in its own folder.
        Some(out) if !out.starts_with(&jazyk) => crate::layout::local_dir(out),
        _ => crate::layout::project_local_dir(&jazyk),
    }
}

fn baseline_now(
    root: &Path,
    docs: &BTreeMap<String, Doc>,
    sources: &BTreeSet<String>,
    hashes: &RefCell<HashMap<String, Option<String>>>,
) -> Baseline {
    let docs: BTreeMap<String, Said> = docs
        .iter()
        .map(|(path, doc)| (path.clone(), change::said(doc)))
        .collect();
    let mut known = hashes.borrow_mut();
    let files = sources
        .iter()
        .filter_map(|path| {
            let hash = known
                .entry(path.clone())
                .or_insert_with(|| content_hash(&root.join(path)));
            hash.clone().map(|h| (path.clone(), h))
        })
        .collect();
    Baseline {
        docs,
        files,
        ..Default::default()
    }
}

// What the change touched of the items the sets keep under a folder, one file each. None
// when the repository holds none of them.
fn changed_items(
    root: &Path,
    sets: &[SetView],
    kept: &[&str],
    listing: &BTreeSet<String>,
    change: &Change,
) -> Option<BTreeSet<String>> {
    change.diff.commit.as_ref()?;
    let folders: Vec<String> = sets
        .iter()
        .filter_map(|s| s.out().strip_prefix(root).ok())
        .map(|out| out.to_string_lossy().replace('\\', "/"))
        .flat_map(|out| kept.iter().map(move |k| format!("{out}/{k}/")))
        .collect();
    let held = |path: &str| folders.iter().find(|f| path.starts_with(f.as_str()));
    listing.iter().find(|p| held(p).is_some())?;
    Some(
        change
            .diff
            .paths
            .keys()
            .filter(|p| held(p).is_some())
            .filter_map(|p| p.rsplit('/').next()?.strip_suffix(".yaml"))
            .filter_map(crate::store::id_from_file)
            .collect(),
    )
}
