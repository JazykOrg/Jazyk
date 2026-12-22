// What an editor shows of the trace: every link at the text and the files it joins, the
// follow-ups about each document and file, and the component each file belongs to. Plain
// data, so an editor's server reads it on a thread of its own.
// Mirrors docs/frontends/lsp.md#capabilities.
use super::items::Link;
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownTest {
    pub path: String,
    pub name: Option<String>,
    pub result: Option<String>,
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
    Ok(Surface {
        links: world
            .links()
            .filter(|(_, _, link)| link.implements())
            .map(|(set, id, link)| world.shown_link(set, id, link))
            .collect(),
        marks: world
            .report()
            .iter()
            // A stored finding is published from the graph it is stored in, and so is a
            // suggestion.
            .filter(|i| i.f.id.starts_with("f:") && i.f.kind != "pending-suggestion")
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
        let mut spots = Vec::new();
        if let Some(req) = &link.requirement {
            let store = &self.sets[set].store;
            let sources = store.graph.requirements.get(store.resolve_id(req));
            for s in sources.into_iter().flat_map(|r| &r.sources) {
                if let Some((doc, section)) = self.locate(&s.doc, &s.section, &s.quote) {
                    spots.push(self.spot(&doc, Some(&section), Some(&s.quote)));
                }
            }
        }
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
                .map(|t| ShownTest {
                    path: now(&t.path),
                    name: t.name.clone(),
                    result: self.result_of(&state, t).0,
                })
                .collect(),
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
        let confirms = f
            .call
            .as_ref()
            .and_then(|c| c["sync"]["confirm"][0].as_str());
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
