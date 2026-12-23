// What a link settles beside the ledger: the requirements it covers need no row, so the
// board, the statuses, and the unclaimed report read them from here.
// Mirrors docs/compiler/trace.md#what-a-link-settles.
use super::items;
use super::world::{Doc, SetView, World};
use crate::document_sets::Workspace;
use crate::gen::GenSettings;
use crate::model::{hash_hex, DocRecord, Graph};
use crate::project::Project;
use crate::store::{ScopeIndex, Store};
use crate::vfs::VPathExt;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

// The link that settles a requirement. Its paths are relative to the deliverable, like
// the ledger's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linked {
    pub link: String,
    pub files: Vec<String>,
    pub tests: Vec<LinkedTest>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkedTest {
    pub path: String,
    pub name: Option<String>,
    // pass | fail
    pub result: Option<String>,
}

pub type Settled = BTreeMap<String, Linked>;

impl Linked {
    // Mirrors docs/consumers/gen.md#status-is-derived-never-stored.
    pub fn reason(&self) -> &'static str {
        let result = |t: &LinkedTest| t.result.clone().unwrap_or_default();
        if self.tests.iter().any(|t| result(t) == "fail") {
            "test-failed"
        } else if !self.tests.is_empty() && self.tests.iter().all(|t| result(t) == "pass") {
            "tests-passed"
        } else {
            "untested"
        }
    }
}

// The requirements of a store that a link settles, by id. A derivation asks many times
// and reads the links once.
pub fn settled(store: &Store, gs: &GenSettings) -> Rc<Settled> {
    match ScopeIndex::of(store) {
        Some(scope) => scope.settled(|| read(store, gs)),
        None => Rc::new(read(store, gs)),
    }
}

// Every file and test that a link of the project names, relative to its root.
pub fn linked_paths(root: &Path, out: &Path) -> BTreeSet<String> {
    sets_of(root, out)
        .iter()
        .flat_map(|set| items::load_links(&set.out).0.into_values())
        .flat_map(|link| {
            link.paths()
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

// The project's sets, the one at `out` first. A folder no configuration names stands
// alone.
fn sets_of(root: &Path, out: &Path) -> Vec<Project> {
    let mut sets: Vec<Project> = Workspace::load(root)
        .map(|w| {
            w.sets
                .iter()
                .filter_map(|set| w.resolve(Some(&set.id)).ok())
                .collect()
        })
        .unwrap_or_default();
    match sets.iter().position(|p| p.out == out) {
        Some(at) => sets.swap(0, at),
        None => sets.insert(
            0,
            Project {
                root: root.to_path_buf(),
                out: out.to_path_buf(),
                ..Project::default()
            },
        ),
    }
    sets
}

fn read(store: &Store, gs: &GenSettings) -> Settled {
    let root =
        crate::project::find_root(&store.out).unwrap_or_else(|| gs.deliverable.to_path_buf());
    let mut views: Vec<SetView> = sets_of(&root, &store.out)
        .into_iter()
        .map(|project| {
            let mut view = SetView::of(project, Store::default());
            view.links = items::load_links(view.out()).0;
            view
        })
        .collect();
    let links = || views.iter().flat_map(|v| v.links.values());
    if !links().any(|l| l.implements()) {
        return Settled::new();
    }
    // Only a file that is no longer where its link names it is looked for.
    let gone = links()
        .flat_map(|l| l.paths())
        .any(|path| !root.join(path).vis_file());
    let files: BTreeSet<String> = if gone {
        let sources: Vec<&[String]> = views
            .iter()
            .map(|v| v.project.gen_code.as_slice())
            .collect();
        super::files::listed(&root, &sources)
    } else {
        BTreeSet::new()
    };
    // The links stand on the requirements, not on the rest of the graph.
    views[0].store = Store {
        out: store.out.clone(),
        graph: Graph {
            requirements: store.graph.requirements.clone(),
            redirects: store.graph.redirects.clone(),
            diagnostics: store
                .graph
                .diagnostics
                .iter()
                .filter(|(_, d)| d.rule == super::SUGGESTION)
                .map(|(id, d)| (id.clone(), d.clone()))
                .collect(),
            ..Graph::default()
        },
        ..Store::default()
    };
    let docs = store
        .docs
        .iter()
        .filter_map(|(path, rec)| {
            let mut doc = read_doc(&root, path, rec)?;
            doc.sets.push(0);
            Some((path.clone(), doc))
        })
        .collect();
    let world = World::bare(root, views, docs, files);
    world
        .linked_requirements()
        .into_iter()
        .filter(|((set, _), _)| *set == 0)
        .filter_map(|((_, requirement), id)| Some((requirement, world.linked(&id, gs)?)))
        .collect()
}

// A document as it stands on disk. The store holds the sections of the text it last read.
fn read_doc(root: &Path, path: &str, rec: &DocRecord) -> Option<Doc> {
    // An asset holds no text of its own.
    if rec.sections.values().all(|s| s.kind == "blob") {
        return None;
    }
    let bytes = crate::vfs::read(root.join(path)).ok()?;
    match std::str::from_utf8(&bytes) {
        Ok(text) if hash_hex(text) != rec.content_hash => Doc::from_bytes(path, &bytes),
        // A packaged document is read again when its set is.
        _ => Some(Doc::of(&rec.sections)),
    }
}

impl World {
    // What a link names, as the ledger writes paths.
    fn linked(&self, id: &str, gs: &GenSettings) -> Option<Linked> {
        let (set, link) = self.find_link(id)?;
        let state = self.state(set, id, link);
        let in_deliverable = |path: &str| {
            let path: PathBuf = self.root.join(state.moved.get(path).map_or(path, |to| to));
            path.strip_prefix(&gs.deliverable)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        };
        Some(Linked {
            link: id.to_string(),
            files: link
                .files
                .keys()
                .filter_map(|p| in_deliverable(p))
                .collect(),
            tests: link
                .tests
                .iter()
                .filter_map(|t| {
                    Some(LinkedTest {
                        path: in_deliverable(&t.path)?,
                        name: t.name.clone(),
                        result: self.result_of(&state, t).0,
                    })
                })
                .collect(),
        })
    }
}
