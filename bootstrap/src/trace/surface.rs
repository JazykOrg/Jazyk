// What an editor shows of the trace: every link at the text and the files it joins, the
// follow-ups about each document and file, and the component each file belongs to. Plain
// data, so an editor's server reads it on a thread of its own.
// Mirrors docs/frontends/lsp.md#capabilities.
use super::items::Link;
use super::links::Bound;
use super::report::Item;
use super::world::{At, Refusal, World};
use crate::followups::Severity;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub links: Vec<ShownLink>,
    pub marks: Vec<Mark>,
    pub components: Vec<ShownComponent>,
    // Each owned file's component, by its place in the list.
    pub owners: BTreeMap<String, usize>,
}

// A piece of text: a document, a section of it, and the sentence that counts there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spot {
    pub path: String,
    pub section: Option<String>,
    pub title: String,
    pub quote: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownLink {
    pub id: String,
    pub status: &'static str,
    pub spots: Vec<Spot>,
    // The files and tests under the names they have now.
    pub files: Vec<String>,
    pub tests: Vec<ShownTest>,
    // It is a requirement only the ledger binds, under the requirement's id. The document
    // shows it as that requirement.
    pub bound: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownTest {
    pub path: String,
    pub name: Option<String>,
    // How it last ran, and whether only an agent said so.
    pub result: Option<String>,
    pub reported: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownComponent {
    pub id: String,
    pub name: String,
    pub paths: Vec<String>,
    // The section that describes it, else its entity's defining sentence.
    pub spot: Option<Spot>,
}

// One follow-up at the documents and files it is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: String,
    pub kind: String,
    pub severity: Severity,
    pub note: String,
    pub action: String,
    pub excerpt: Option<String>,
    pub spots: Vec<Spot>,
    // What somebody can confirm to close it: a link, a requirement, or a file.
    pub confirms: Option<String>,
}

pub fn surface(at: &At) -> Result<Surface, Refusal> {
    let world = World::load(at)?;
    let components: Vec<ShownComponent> = world
        .components()
        .iter()
        .map(|c| ShownComponent {
            id: world.wire(c.set, &c.id),
            name: c.name.clone(),
            paths: c.paths.clone(),
            spot: match c.stated.first() {
                Some((doc, section)) => Some(world.spot(doc, Some(section), None)),
                None => c.entity.as_ref().and_then(|e| world.defined_at(c.set, e)),
            },
        })
        .collect();
    let places: BTreeMap<(usize, &str), usize> = world
        .components()
        .iter()
        .enumerate()
        .map(|(i, c)| ((c.set, c.key.as_str()), i))
        .collect();
    let owners = world
        .files
        .iter()
        .filter_map(|path| {
            let c = world.owner(path)?;
            Some((path.clone(), places[&(c.set, c.key.as_str())]))
        })
        .collect();
    let bound = world.sets.iter().enumerate().flat_map(|(set, view)| {
        let world = &world;
        let alone = move |row: &&Bound| !world.has_link(set, &row.requirement);
        view.bound
            .iter()
            .filter(alone)
            .map(move |row| world.shown_row(set, row))
    });
    Ok(Surface {
        links: world
            .links()
            .filter(|(_, _, link)| link.implements())
            .map(|(set, id, link)| world.shown_link(set, id, link))
            .chain(bound)
            .collect(),
        marks: world
            .report()
            .iter()
            // A stored finding is published from the graph it is stored in, and so is a
            // suggestion. The editor checks links to documents while somebody types.
            .filter(|i| i.f.id.starts_with("f:") && i.f.kind != "pending-suggestion")
            .filter(|i| i.f.kind != "broken-link" || i.f.target.contains('#'))
            .filter(|i| i.change || i.f.severity < Severity::Info)
            .map(|i| world.mark(i))
            .filter(|m| !m.spots.is_empty())
            .collect(),
        components,
        owners,
    })
}

impl World {
    fn spot(&self, path: &str, section: Option<&str>, quote: Option<&str>) -> Spot {
        let title = section
            .and_then(|s| self.docs.get(path)?.part(s))
            .map(|p| p.title.clone())
            .unwrap_or_default();
        Spot {
            path: path.to_string(),
            section: section.map(str::to_string),
            title,
            quote: quote.map(str::to_string),
        }
    }

    fn defined_at(&self, set: usize, entity: &str) -> Option<Spot> {
        let m = self.sets[set]
            .store
            .graph
            .entities
            .get(entity)?
            .mentions
            .first()?;
        let (doc, section) = self.locate(&m.doc, &m.section, &m.quote)?;
        Some(self.spot(&doc, Some(&section), Some(&m.quote)))
    }

    fn shown_link(&self, set: usize, id: &str, link: &Link) -> ShownLink {
        let state = self.state(set, id, link);
        let now = |path: &String| state.moved.get(path).unwrap_or(path).clone();
        let mut spots = match &link.requirement {
            Some(req) => self.stated_at(set, req),
            None => Vec::new(),
        };
        if let Some((doc, section)) = state.at.as_ref().filter(|_| spots.is_empty()) {
            spots.push(self.spot(doc, section.as_deref(), link.quote.as_deref()));
        }
        ShownLink {
            id: id.to_string(),
            status: state.status().name(),
            spots,
            files: link.files.keys().map(now).collect(),
            tests: link
                .tests
                .iter()
                .map(|t| {
                    let (result, source) = self.result_of(&state, t);
                    ShownTest {
                        path: now(&t.path),
                        name: t.name.clone(),
                        result,
                        reported: source.as_deref() == Some("agent"),
                    }
                })
                .collect(),
            bound: false,
        }
    }

    // The sentences on disk that state a requirement, else the one that reads in their
    // place.
    fn stated_at(&self, set: usize, requirement: &str) -> Vec<Spot> {
        if let Some((doc, section, sentence)) = self.reads_now(set, requirement) {
            return vec![self.spot(&doc, Some(&section), Some(&sentence))];
        }
        let store = &self.sets[set].store;
        let stated = store.graph.requirements.get(store.resolve_id(requirement));
        stated
            .into_iter()
            .flat_map(|r| &r.sources)
            .filter_map(|s| {
                let (doc, section) = self.locate(&s.doc, &s.section, &s.quote)?;
                Some(self.spot(&doc, Some(&section), Some(&s.quote)))
            })
            .collect()
    }

    fn shown_row(&self, set: usize, row: &Bound) -> ShownLink {
        ShownLink {
            id: self.wire(set, &row.requirement),
            status: row.status.name(),
            spots: self.stated_at(set, &row.requirement),
            files: row.files.clone(),
            tests: row
                .tests
                .iter()
                .map(|t| ShownTest {
                    path: t.path.clone(),
                    name: Some(t.name.clone()).filter(|n| !n.is_empty()),
                    result: Some(t.verdict.clone()).filter(|v| !v.is_empty()),
                    reported: false,
                })
                .collect(),
            bound: true,
        }
    }

    fn mark(&self, item: &Item) -> Mark {
        let f = &item.f;
        let mut spots: Vec<Spot> = Vec::new();
        for (doc, section) in f.about.iter().filter_map(|what| what.split_once('#')) {
            if self.docs.contains_key(doc) {
                let section = Some(section).filter(|s| !s.is_empty());
                spots.push(self.spot(doc, section, None));
            }
        }
        for path in &f.about {
            let named = spots.iter().any(|s| s.path == *path);
            if !named && (self.docs.contains_key(path) || self.files.contains(path)) {
                spots.push(self.spot(path, None, None));
            }
        }
        // A person can wave an edited file through, although nobody asks for it.
        let confirms = match f.kind.as_str() {
            "code-changed" => Some(f.target.as_str()),
            _ => f.confirms.as_deref(),
        };
        Mark {
            id: self.wire_id(item),
            kind: f.kind.clone(),
            severity: f.severity,
            note: f.note.clone(),
            action: f.action.clone(),
            excerpt: f.excerpt.clone(),
            spots,
            confirms: confirms.map(str::to_string),
        }
    }
}
