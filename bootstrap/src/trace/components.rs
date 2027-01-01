// Components and the code they own: mappings, the paths design documents state, and the
// dependencies they deny. Mirrors docs/compiler/trace.md#components.
use super::change::is_under;
use super::files::{folder, folders, is_code, is_test, nearest};
use super::items::place;
use super::world::{Part, SetView, World};
use crate::document_sets::included;
use crate::model::SourceRef;
use crate::project::glob_match;
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet, HashMap};

// One component as the project knows it now.
#[derive(Clone, Debug)]
pub struct Component {
    pub set: usize,
    // The id its mapping is stored under.
    pub key: String,
    // What it is called in replies: the entity, else the design section.
    pub id: String,
    pub name: String,
    pub entity: Option<String>,
    // The design sections named after it.
    pub stated: Vec<(String, String)>,
    pub paths: Vec<String>,
    // The mapping's id names no entity and no section.
    pub lost: bool,
}

impl Component {
    // Whether its mapping covers the text of a section, which is named after it.
    // Mirrors docs/compiler/trace.md#components.
    pub fn covers(&self, doc: &str, section: &str) -> bool {
        !self.paths.is_empty() && self.stated.iter().any(|(d, s)| d == doc && s == section)
    }
}

// Drop the paths under a folder that is there too: the folder stands for them.
pub fn topmost(paths: &mut BTreeSet<&str>) {
    let folders: Vec<&str> = paths.iter().copied().filter(|p| p.ends_with('/')).collect();
    paths.retain(|p| !folders.iter().any(|f| f != p && p.starts_with(f)));
}

// The part of a pattern before its first wildcard: the longer, the more specific.
pub fn literal(pattern: &str) -> &str {
    let end = pattern.find(['*', '?', '[', '{']).unwrap_or(pattern.len());
    &pattern[..end]
}

// A name as headings and entities are compared: lowercase words without a leading
// article or a trailing kind word a heading adds, e.g. "The calendar module".
pub fn key_of(name: &str) -> String {
    key_and_kind(name).0
}

// The same, and whether the name said what kind of component it is.
fn key_and_kind(name: &str) -> (String, bool) {
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.len() > 1 && matches!(words[0].as_str(), "the" | "a" | "an") {
        words.remove(0);
    }
    let kind = words.len() > 1
        && matches!(
            words[words.len() - 1].as_str(),
            "module" | "component" | "service" | "package" | "layer" | "subsystem"
        );
    if kind {
        words.pop();
    }
    (words.join(" "), kind)
}

// The entities of a store by the key of each of their names. Where a concept and the module
// that keeps it share one, the module is the component.
// Mirrors docs/compiler/trace.md#components.
fn names_in(store: &Store) -> HashMap<String, BTreeSet<String>> {
    let mut names: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut modules: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (id, e) in &store.graph.entities {
        for name in std::iter::once(&e.name).chain(&e.aliases) {
            let (key, kind) = key_and_kind(name);
            if kind {
                modules.entry(key.clone()).or_default().insert(id.clone());
            }
            names.entry(key).or_default().insert(id.clone());
        }
    }
    names.extend(modules.into_iter().filter(|(_, ids)| ids.len() == 1));
    names
}

fn only_one(found: Option<&BTreeSet<String>>) -> Option<String> {
    found.filter(|ids| ids.len() == 1)?.first().cloned()
}

// The source paths each entity's mapping gives it, for its card and the views that
// draw it. Mirrors docs/consumers/docsgen.md#entity-cards.
pub fn mapped_code(store: &Store) -> BTreeMap<String, Vec<String>> {
    let mappings = super::items::load_mappings(&store.out).0;
    if mappings.is_empty() {
        return BTreeMap::new();
    }
    let names = names_in(store);
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, mapping) in &mappings {
        let entity = match key.split_once('#') {
            Some((doc, section)) => store
                .docs
                .get(doc)
                .and_then(|d| d.sections.get(section))
                .map(|s| s.title.as_str())
                .or(mapping.name.as_deref())
                .and_then(|title| only_one(names.get(&key_of(title)))),
            None => Some(store.resolve_id(key).to_string()),
        };
        let Some(entity) = entity.filter(|id| store.graph.entities.contains_key(id)) else {
            continue;
        };
        let paths = out.entry(entity).or_default();
        paths.extend(mapping.paths.iter().cloned());
        paths.sort();
        paths.dedup();
    }
    out
}

impl World {
    pub fn components(&self) -> &[Component] {
        self.component_list.get_or_init(|| {
            let mut out = Vec::new();
            for (set, view) in self.sets.iter().enumerate() {
                for (key, mapping) in &view.mappings {
                    out.push(self.component_of(set, key, mapping.name.as_deref(), &mapping.paths));
                }
            }
            out
        })
    }

    pub(super) fn component_of(
        &self,
        set: usize,
        key: &str,
        name: Option<&str>,
        paths: &[String],
    ) -> Component {
        let store = &self.sets[set].store;
        let mut stated = Vec::new();
        let (entity, title) = match key.split_once('#') {
            Some((doc, section)) => match self.docs.get(doc).and_then(|d| d.part(section)) {
                Some(part) => {
                    stated.push((doc.to_string(), section.to_string()));
                    (self.entity_of(set, doc, part), Some(part.title.clone()))
                }
                None => (name.and_then(|n| self.entity_named(set, n)), None),
            },
            None => {
                let id = store.resolve_id(key).to_string();
                (store.graph.entities.contains_key(&id).then_some(id), None)
            }
        };
        let lost = entity.is_none() && stated.is_empty();
        let name = entity
            .as_ref()
            .and_then(|id| store.graph.entities.get(id))
            .map(|e| e.name.clone())
            .or(title)
            .or_else(|| name.map(str::to_string))
            .unwrap_or_else(|| key.to_string());
        for at in self.sections_named(set, entity.as_deref(), &name) {
            if !stated.contains(&at) {
                stated.push(at);
            }
        }
        Component {
            set,
            key: key.to_string(),
            id: entity.clone().unwrap_or_else(|| key.to_string()),
            name,
            entity,
            stated,
            paths: paths.to_vec(),
            lost,
        }
    }

    fn names(&self, set: usize) -> &HashMap<String, BTreeSet<String>> {
        &self
            .names
            .get_or_init(|| self.sets.iter().map(|v| names_in(&v.store)).collect())[set]
    }

    // The one entity that goes by a name.
    pub fn entity_named(&self, set: usize, name: &str) -> Option<String> {
        only_one(self.names(set).get(&key_of(name)))
    }

    // The entity a design section reads as: the one that goes by its heading, once the graph
    // has read the section. One it knows from elsewhere only can be a concept of that name.
    // Mirrors docs/compiler/trace.md#components.
    pub fn entity_of(&self, set: usize, doc: &str, part: &Part) -> Option<String> {
        let id = self.entity_named(set, &part.title)?;
        let store = &self.sets[set].store;
        let record = store.docs.get(doc);
        let here = |s: &SourceRef| s.doc == doc && s.section == part.section;
        // Requirements that came with a sentence do not say that somebody read the section.
        let edit = crate::goals::section_dirty_detail(store, doc, &part.section);
        if edit.is_some_and(|d| d["wasMarked"].is_null() && !d["movedHere"].is_null()) {
            return None;
        }
        let read = record.is_some_and(|d| d.coverage.contains_key(&part.section))
            || store.graph.entities[&id].mentions.iter().any(here)
            || (store.graph.requirements.values())
                .any(|r| r.entities.contains(&id) && r.sources.iter().any(here));
        read.then_some(id)
    }

    // The sections whose heading is a component's name.
    fn sections_named(
        &self,
        set: usize,
        entity: Option<&str>,
        name: &str,
    ) -> Vec<(String, String)> {
        let mut names = BTreeSet::from([key_of(name)]);
        if let Some(e) = entity.and_then(|id| self.sets[set].store.graph.entities.get(id)) {
            names.extend(e.aliases.iter().map(|a| key_of(a)));
        }
        self.docs
            .iter()
            .filter(|(_, d)| d.sets.contains(&set))
            .flat_map(|(path, d)| {
                d.parts
                    .iter()
                    .filter(|p| !p.title.is_empty() && names.contains(&key_of(&p.title)))
                    .map(move |p| (path.clone(), p.section.clone()))
            })
            .collect()
    }

    // The component a file belongs to: the one with the most specific pattern.
    pub fn owner(&self, path: &str) -> Option<&Component> {
        let owners = self.owners.get_or_init(|| {
            self.files
                .iter()
                .filter_map(|f| Some((f.clone(), self.match_owner(f)?)))
                .collect()
        });
        let at = match owners.get(path) {
            Some(at) => *at,
            // A file that is gone, or one no set selects.
            None if self.files.contains(path) => return None,
            None => self.match_owner(path)?,
        };
        self.components().get(at)
    }

    fn match_owner(&self, path: &str) -> Option<usize> {
        self.components()
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                c.paths
                    .iter()
                    .filter(|p| glob_match(p, path))
                    .map(|p| literal(p).len())
                    .max()
                    .map(|len| (len, std::cmp::Reverse(i)))
            })
            .max()
            .map(|(_, i)| i.0)
    }

    pub fn files_of(&self, component: &Component) -> Vec<&str> {
        self.files
            .iter()
            .filter(|f| {
                self.owner(f)
                    .is_some_and(|c| c.key == component.key && c.set == component.set)
            })
            .map(String::as_str)
            .collect()
    }

    // An entity and everything it contains.
    pub fn subtree(&self, set: usize, entity: &str) -> BTreeSet<String> {
        let entities = &self.sets[set].store.graph.entities;
        let mut out = BTreeSet::from([entity.to_string()]);
        loop {
            let more: Vec<String> = entities
                .iter()
                .filter(|(id, e)| {
                    !out.contains(*id) && e.parent.as_ref().is_some_and(|p| out.contains(p))
                })
                .map(|(id, _)| id.clone())
                .collect();
            if more.is_empty() {
                return out;
            }
            out.extend(more);
        }
    }

    // The mapped component an entity belongs to, itself or the nearest one above it.
    pub fn mapped_above(&self, set: usize, entity: &str) -> Option<&Component> {
        let entities = &self.sets[set].store.graph.entities;
        let mut at = Some(entity.to_string());
        let mut seen = BTreeSet::new();
        while let Some(id) = at.filter(|id| seen.insert(id.clone())) {
            if let Some(c) = self
                .components()
                .iter()
                .find(|c| c.set == set && c.entity.as_deref() == Some(id.as_str()))
            {
                return Some(c);
            }
            at = entities.get(&id).and_then(|e| e.parent.clone());
        }
        None
    }

    // What a component uses and what uses it, by the requirements' own directions. The
    // other end is the mapped component it belongs to, else the entity itself.
    pub fn neighbours(&self, component: &Component) -> (BTreeSet<String>, BTreeSet<String>) {
        let (mut uses, mut used_by) = (BTreeSet::new(), BTreeSet::new());
        let Some(entity) = &component.entity else {
            return (uses, used_by);
        };
        let own = self.subtree(component.set, entity);
        let lifted = |id: &str| {
            self.mapped_above(component.set, id)
                .map_or_else(|| id.to_string(), |c| c.id.clone())
        };
        for r in self.sets[component.set].store.graph.requirements.values() {
            for e in &r.edges {
                match (own.contains(&e.a), own.contains(&e.b)) {
                    (true, false) => uses.insert(lifted(&e.b)),
                    (false, true) => used_by.insert(lifted(&e.a)),
                    _ => false,
                };
            }
        }
        for side in [&mut uses, &mut used_by] {
            side.remove(&component.id);
        }
        (uses, used_by)
    }

    // The requirements a component's entities carry, by the section on disk that states
    // them.
    pub fn intent_of(&self, component: &Component) -> BTreeMap<String, Vec<String>> {
        let mut out = match &component.entity {
            Some(entity) => self.intent_of_entity(component.set, entity),
            None => BTreeMap::new(),
        };
        for (doc, section) in &component.stated {
            out.entry(place(doc, Some(section))).or_default();
        }
        out
    }

    pub fn intent_of_entity(&self, set: usize, entity: &str) -> BTreeMap<String, Vec<String>> {
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let own = self.subtree(set, entity);
        for (id, r) in &self.sets[set].store.graph.requirements {
            if !r.entities.iter().any(|e| own.contains(e)) {
                continue;
            }
            for s in &r.sources {
                if let Some((doc, section)) = self.locate(&s.doc, &s.section, &s.quote) {
                    let held = out.entry(place(&doc, Some(&section))).or_default();
                    if !held.contains(id) {
                        held.push(id.clone());
                    }
                }
            }
        }
        out
    }

    // ---- stated paths ----

    // The source paths the documents name in code spans.
    pub fn stated_paths(&self) -> &[Stated] {
        self.stated_list.get_or_init(|| self.read_stated_paths())
    }

    // The sections that name a source file, by its path or the end of one.
    pub fn named_in(&self, path: &str) -> Vec<String> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut out = Vec::new();
        for (doc, d) in &self.docs {
            for part in d.parts.iter().filter(|p| p.raw.contains(name)) {
                let named = code_spans(&part.raw).into_iter().any(|span| {
                    span == name || self.resolve_path(doc, span).path().as_deref() == Some(path)
                });
                if named {
                    out.push(place(doc, Some(&part.section)));
                }
            }
        }
        out
    }

    // The source files a section names, by a path or by a name only one file has.
    pub fn files_named_at(&self, doc: &str, part: &Part) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for span in part.sentences.iter().flat_map(|s| code_spans(s)) {
            if let Some(path) = self.resolve_path(doc, span).path() {
                out.insert(path);
            } else if let Some(paths) = self.by_last_segment().get(span) {
                out.extend(paths.iter().filter(|_| paths.len() == 1).cloned());
            }
        }
        out.retain(|path| !path.ends_with('/') && !super::files::is_test(path));
        out
    }

    fn read_stated_paths(&self) -> Vec<Stated> {
        let mut out: Vec<Stated> = Vec::new();
        for (doc, d) in &self.docs {
            for part in &d.parts {
                let of_tests = is_about_tests(&part.section);
                for sentence in &part.sentences {
                    for span in code_spans(sentence) {
                        let leads = sentence
                            .trim_start_matches(['|', ' ', '*', '-'])
                            .starts_with(&format!("`{span}`"));
                        // A folder named in full is where something lives. A file, and the
                        // end of a path, are only mentioned unless the sentence starts with
                        // them.
                        let found = match self.resolve_path(doc, span) {
                            Resolved::Missing => None,
                            _ if of_tests => continue,
                            Resolved::Found(path) if leads || path.ends_with('/') => Some(path),
                            Resolved::Ends(path) if leads => Some(path),
                            _ => continue,
                        };
                        let whole = |p: &str| self.holds_documents(p) || self.holds_all_code(p);
                        if found.as_deref().is_some_and(whole) {
                            continue;
                        }
                        if out.iter().any(|s| {
                            s.doc == *doc
                                && s.section == part.section
                                && s.span == span
                                && s.found == found
                        }) {
                            continue;
                        }
                        let set = self.home(doc);
                        let component = self
                            .entity_of(set, doc, part)
                            .or_else(|| self.entity_owning(set, sentence, span))
                            .unwrap_or_else(|| place(doc, Some(&part.section)));
                        out.push(Stated {
                            set,
                            doc: doc.clone(),
                            section: part.section.clone(),
                            sentence: sentence.clone(),
                            span: span.to_string(),
                            found,
                            component,
                        });
                    }
                }
            }
        }
        let lost = out.iter().filter(|s| s.found.is_none());
        let ignored = self.ignored_by_git(&lost.map(|s| s.span.as_str()).collect());
        out.retain(|s| s.found.is_some() || !ignored.contains(&s.span));
        out
    }

    // Whether a folder is one of documents: several right in it, and no source file beside
    // them.
    fn holds_documents(&self, path: &str) -> bool {
        let Some(top) = path.strip_suffix('/') else {
            return false;
        };
        let inside = |f: &&String| f.starts_with(path);
        let mut files = self.files.range(path.to_string()..).take_while(inside);
        self.docs.keys().filter(|doc| folder(doc) == top).count() > 1
            && !files.any(|f| folder(f) == top)
    }

    // Whether a folder is the home of all code, split into several folders. Tests can lie
    // beside it.
    fn holds_all_code(&self, path: &str) -> bool {
        let mut folders = BTreeSet::new();
        for file in self.files.iter().filter(|f| is_code(f) && !is_test(f)) {
            let Some(rest) = file.strip_prefix(path) else {
                return false;
            };
            folders.extend(rest.split_once('/').map(|(folder, _)| folder));
        }
        path.ends_with('/') && folders.len() > 1
    }

    // The entity a sentence gives a path to: the one it starts with, else the one it names
    // right after the path. What it mentions further on it only mentions, and a path is no
    // name. Mirrors docs/compiler/trace.md#stated-paths.
    fn entity_owning(&self, set: usize, sentence: &str, span: &str) -> Option<String> {
        let (before, after) = sentence.split_once(&format!("`{span}`"))?;
        let words = |text: &str| -> Vec<String> {
            let text = text.split('`').next().unwrap_or(text);
            let words = key_words(text);
            words.split_whitespace().map(str::to_string).collect()
        };
        self.leading_entity(set, &words(before), &ARTICLES)
            .or_else(|| self.leading_entity(set, &words(after), &HOLDS))
    }

    // The entity a text names first, after words that only lead to it, by the longest name
    // that fits.
    fn leading_entity(&self, set: usize, words: &[String], leads: &[&str]) -> Option<String> {
        let names = self.names(set);
        let start = words.iter().position(|w| !leads.contains(&w.as_str()))?;
        let words = &words[start..];
        let found = (1..=words.len().min(4))
            .rev()
            .find_map(|n| names.get(&words[..n].join(" ")))?;
        only_one(Some(found))
    }

    // Every source file and every folder that holds one, by the last segment of its path.
    fn by_last_segment(&self) -> &HashMap<String, BTreeSet<String>> {
        self.path_ends.get_or_init(|| {
            let mut ends: HashMap<String, BTreeSet<String>> = HashMap::new();
            for file in &self.files {
                let mut path = file.as_str();
                let mut slash = "";
                while !path.is_empty() {
                    let last = path.rsplit('/').next().unwrap_or(path);
                    let new = ends
                        .entry(last.to_string())
                        .or_default()
                        .insert(format!("{path}{slash}"));
                    if !new {
                        break;
                    }
                    path = folder(path);
                    slash = "/";
                }
            }
            ends
        })
    }

    // What a code span names. A folder ends in `/`, or is one that holds source.
    fn resolve_path(&self, doc: &str, span: &str) -> Resolved {
        let shaped = span.contains('/')
            && !span.starts_with(['/', '-', '@', '$', '~'])
            && !span.contains("//")
            && !span.contains(|c: char| c.is_whitespace() || "()<>{}|=:;,\"'\\*?#%&+!".contains(c));
        if !shaped {
            return Resolved::Other;
        }
        let folder_named = span.ends_with('/');
        let bare = span.trim_start_matches("./").trim_matches('/');
        if bare.is_empty() || bare.split('/').any(|s| s == "." || s == "..") {
            return Resolved::Other;
        }
        let known = |path: &str| -> Option<String> {
            if !folder_named && self.files.contains(path) {
                return Some(path.to_string());
            }
            let folder = format!("{path}/");
            self.files
                .range(folder.clone()..)
                .next()
                .is_some_and(|f| f.starts_with(&folder))
                .then_some(folder)
        };
        if let Some(path) = known(bare) {
            return Resolved::Found(path);
        }
        if let Some(path) = crate::md::resolve_rel(doc, bare).and_then(|p| known(&p)) {
            return Resolved::Found(path);
        }
        // The unique folder or file whose path ends in it, or that fits around the folders
        // it leaves out.
        let mut ends = self.ending_in(bare);
        ends.retain(|p| !folder_named || p.ends_with('/'));
        for gap in ["/.../", "/…/"] {
            if let Some((from, to)) = bare.split_once(gap) {
                let (from, to) = (format!("{from}/"), format!("/{to}"));
                let below = self.files.range(from.clone()..);
                let below = below.take_while(|file| file.starts_with(&from));
                ends.extend(below.filter(|file| file.ends_with(&to)));
            }
        }
        if let [one] = ends.as_slice() {
            return Resolved::Ends((*one).clone());
        }
        // Something else on disk answers to it: a document, an asset, an ignored folder.
        // Or it would be a document.
        let documents = |view: &SetView| included(&view.project.docs_glob, bare);
        if !ends.is_empty() || self.exists_at_all(bare) || self.sets.iter().any(documents) {
            return Resolved::Other;
        }
        // A path is one the project lost only when it starts in a source folder it has.
        let top = bare.split('/').next().unwrap_or_default();
        let starts = format!("{top}/");
        if self.files.iter().any(|f| f.starts_with(&starts)) {
            Resolved::Missing
        } else {
            Resolved::Other
        }
    }

    // The files and the folders whose path ends in a name. The path of a folder ends in `/`.
    pub(super) fn ending_in(&self, name: &str) -> Vec<&String> {
        let bare = name.trim_matches('/');
        let last = bare.rsplit('/').next().unwrap_or(bare);
        let tail = format!("/{bare}");
        let named = self.by_last_segment().get(last).into_iter().flatten();
        named
            .filter(|path| path.trim_end_matches('/').ends_with(&tail))
            .collect()
    }

    fn exists_at_all(&self, path: &str) -> bool {
        use crate::vfs::VPathExt;
        self.root.join(path).vexists()
    }

    // The nearest thing to a stated path the project does have.
    pub fn nearest_path(&self, path: &str) -> Option<String> {
        let bare = path.trim_matches('/');
        nearest(bare, self.files.iter().map(String::as_str)).or_else(|| {
            let all: BTreeSet<&str> = self.files.iter().flat_map(|f| folders(f)).collect();
            nearest(bare, all.into_iter()).map(|f| format!("{f}/"))
        })
    }

    // Whether a mapping owns a stated path.
    pub fn confirmed(&self, path: &str) -> bool {
        self.components().iter().any(|c| {
            c.paths.iter().any(|p| match path.strip_suffix('/') {
                Some(folder) => {
                    p.trim_end_matches("/**") == folder
                        || (p.ends_with("/**")
                            && is_under(
                                &format!("/{folder}"),
                                &format!("/{}", literal(p).trim_matches('/')),
                            ))
                }
                None => glob_match(p, path),
            })
        })
    }

    // ---- dependency rules ----

    // The dependencies the documents deny between mapped components.
    // Mirrors docs/compiler/trace.md#dependency-rules.
    pub fn denied(&self) -> Vec<Denied> {
        let mapped: Vec<&Component> = self.components().iter().filter(|c| !c.lost).collect();
        if mapped.len() < 2 {
            return Vec::new();
        }
        let mut out: Vec<Denied> = Vec::new();
        let mut state =
            |from: Option<&Component>, text: &str, target: String, about: Vec<String>| {
                for (a, b) in denials(text, &mapped, from) {
                    if !out.iter().any(|d| d.from == a.key && d.to == b.key) {
                        out.push(Denied {
                            from: a.key.clone(),
                            to: b.key.clone(),
                            rule: text.to_string(),
                            stated: target.clone(),
                            about: about.clone(),
                        });
                    }
                }
            };
        for (doc, d) in &self.docs {
            for part in &d.parts {
                let at = place(doc, Some(&part.section));
                // A sentence without a subject of its own speaks of the component its
                // section is about, e.g. "Never imports the mail module."
                let own = mapped
                    .iter()
                    .copied()
                    .find(|c| c.stated.iter().any(|(d, s)| d == doc && *s == part.section));
                for sentence in &part.sentences {
                    state(own, sentence, at.clone(), vec![at.clone()]);
                }
            }
        }
        for view in &self.sets {
            for (id, r) in &view.store.graph.requirements {
                let about = r
                    .sources
                    .iter()
                    .map(|s| place(&s.doc, Some(&s.section)))
                    .collect();
                state(None, &r.statement, id.clone(), about);
            }
        }
        out
    }

    // The import lines of one component's files that refer to another's path: file, line
    // number, and text.
    pub fn violations(&self, from: &Component, to: &Component) -> Vec<(String, usize, String)> {
        let targets: Vec<Vec<String>> = to
            .paths
            .iter()
            .map(|p| literal(p).trim_matches('/'))
            .filter(|p| !p.is_empty())
            .map(|p| {
                // A file's extension is not part of what an import names.
                let p = match p.rsplit_once('.') {
                    Some((stem, ext)) if !ext.contains('/') => stem,
                    _ => p,
                };
                p.split('/').map(str::to_lowercase).collect()
            })
            .collect();
        let mut out = Vec::new();
        for file in self.files_of(from) {
            let Ok(text) = crate::vfs::read_to_string(self.root.join(file)) else {
                continue;
            };
            for (n, line) in text.lines().enumerate() {
                if is_import(line) && targets.iter().any(|t| refers(line, t, file)) {
                    out.push((file.to_string(), n + 1, line.trim().to_string()));
                }
            }
        }
        out
    }
}

// A dependency a document denies.
#[derive(Clone, Debug)]
pub struct Denied {
    pub from: String,
    pub to: String,
    pub rule: String,
    // The section or the requirement that says so.
    pub stated: String,
    pub about: Vec<String>,
}

// A path a document names, and the component it names it for.
#[derive(Clone, Debug)]
pub struct Stated {
    pub set: usize,
    pub doc: String,
    pub section: String,
    pub sentence: String,
    pub span: String,
    // The file, or the folder with a trailing slash. None when the project lacks it.
    pub found: Option<String>,
    pub component: String,
}

// What a code span names. The path of a folder ends in `/`.
enum Resolved {
    // By its path from the root or from the document's folder.
    Found(String),
    // The only one whose path ends in it.
    Ends(String),
    Missing,
    // Not a source path at all.
    Other,
}

impl Resolved {
    fn path(self) -> Option<String> {
        match self {
            Resolved::Found(path) | Resolved::Ends(path) => Some(path),
            Resolved::Missing | Resolved::Other => None,
        }
    }
}

// Whether a section or one above it is about tests, by the words of their headings.
fn is_about_tests(section: &str) -> bool {
    let mut words = section.split(['/', '-']);
    words.any(|word| matches!(word, "test" | "tests" | "testing"))
}

pub(super) fn code_spans(sentence: &str) -> impl Iterator<Item = &str> {
    sentence
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

const ARTICLES: [&str; 3] = ["the", "a", "an"];
// What stands between a path and what the path holds, e.g. "`calendar/` is the package of
// the Calendar".
const HOLDS: [&str; 24] = [
    "the",
    "a",
    "an",
    "is",
    "are",
    "holds",
    "contains",
    "implements",
    "houses",
    "hosts",
    "has",
    "defines",
    "of",
    "for",
    "in",
    "this",
    "all",
    "code",
    "source",
    "file",
    "folder",
    "directory",
    "package",
    "module",
];

fn key_words(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

const DENIALS: [&str; 11] = [
    "must not",
    "must never",
    "may not",
    "may never",
    "does not",
    "do not",
    "should not",
    "should never",
    "cannot",
    "can not",
    "never",
];
const USES: [&str; 14] = [
    "depend on",
    "depends on",
    "import",
    "imports",
    "use",
    "uses",
    "call",
    "calls",
    "access",
    "accesses",
    "reference",
    "references",
    "reach into",
    "know about",
];

// The pairs a sentence forbids: the component named before the denial, and the ones named
// right after the verb.
fn denials<'a>(
    text: &str,
    components: &[&'a Component],
    own: Option<&'a Component>,
) -> Vec<(&'a Component, &'a Component)> {
    if !["not", "never", "Never"].iter().any(|no| text.contains(no)) {
        return Vec::new();
    }
    let flat = format!(" {} ", key_words(text));
    // The denial, with its verb at most one word on: "must not directly import".
    let Some((start, end)) = DENIALS.iter().find_map(|no| {
        let at = flat.find(&format!(" {no} "))?;
        let after = at + no.len() + 1;
        let rest = &flat[after..];
        USES.iter().find_map(|verb| {
            let v = rest.find(&format!(" {verb} "))?;
            (rest[..v].split_whitespace().count() <= 1).then_some((at, after + v + verb.len() + 1))
        })
    }) else {
        return Vec::new();
    };
    let names = |c: &Component| -> Vec<String> {
        [key_of(&c.name), key_words(&c.name)]
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect()
    };
    let named = |part: &str, c: &Component| {
        names(c)
            .iter()
            .filter_map(|n| part.rfind(&format!(" {n} ")).map(|at| (at, n.len())))
            .max()
    };
    // The nearest name before the denial is its subject.
    let before = format!("{} ", &flat[..start]);
    let subject = components
        .iter()
        .copied()
        .filter_map(|c| named(&before, c).map(|at| (at, c)))
        .max_by_key(|(at, _)| *at)
        .map(|(_, c)| c)
        .or(own);
    let Some(subject) = subject else {
        return Vec::new();
    };
    // Its object stands before the next clause.
    let after = &flat[end..];
    let stop = [
        " because ",
        " but ",
        " when ",
        " unless ",
        " so ",
        " instead ",
    ]
    .iter()
    .filter_map(|w| after.find(w))
    .min()
    .unwrap_or(after.len());
    let after = format!(" {} ", after[..stop].trim());
    components
        .iter()
        .copied()
        .filter(|c| c.key != subject.key && named(&after, c).is_some())
        .map(|c| (subject, c))
        .collect()
}

// Whether a line brings other code in, in the languages that say so on a line.
fn is_import(line: &str) -> bool {
    let line = line.trim_start();
    let starts = [
        "import ",
        "import(",
        "import\"",
        "from ",
        "use ",
        "pub use ",
        "using ",
        "require",
        "include",
        "#include",
        "@import",
        "@use",
        "mod ",
        "extern crate ",
        "export * from",
        "export {",
        "open ",
        "load(",
    ];
    starts.iter().any(|s| line.starts_with(s))
        || line.contains("require(")
        || line.contains(" import(")
        // A line of a grouped import: a path in quotes and nothing else.
        || (line.starts_with('"') || line.starts_with('\''))
            && line.trim_end().trim_end_matches(',').ends_with(['"', '\''])
}

// Whether an import line names a path: the whole of it, or its last two segments, or for a
// relative import its last one.
fn refers(line: &str, target: &[String], file: &str) -> bool {
    let words: Vec<String> = line
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let needed = target.len().min(2);
    let tail = &target[target.len() - needed..];
    if words.windows(needed).any(|w| w == tail) {
        // One segment alone says little, unless it is the whole path.
        return needed == 2 || line.contains('/') || line.contains("::") || line.contains('.');
    }
    // A relative import from beside the target, e.g. `../mail/client`.
    let beside = target.len() > 1
        && file
            .to_lowercase()
            .starts_with(&target[..target.len() - 1].join("/"));
    let last = &target[target.len() - 1];
    beside
        && (line.contains("../")
            || line.contains("super::")
            || line.contains("crate::")
            || line.contains(".."))
        && words.contains(last)
}
