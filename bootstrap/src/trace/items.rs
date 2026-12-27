// What the trace stores: links and component mappings, one file each, beside the
// ledger. Mirrors docs/compiler/trace.md#links and #components.
use super::world::Doc;
use crate::ids;
use crate::layout;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// Text compared and hashed without its line breaks and indentation.
pub fn fold(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// One piece of intent joined to the files and tests that carry it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    // Absent when the link stands for the whole document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    // The hash of the anchored text at confirmation. A quote has none: it is the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent_hash: Option<String>,
    // The same without the subsections that have a link of their own. Absent when none has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_hash: Option<String>,
    // Each path with the hash of its content at confirmation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<LinkTest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    // The suggestion the quote comes from. Mirrors docs/compiler/authority.md.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    // The hash of the text an agent wrote into a document a person owns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authored: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkTest {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub hash: String,
    // pass | fail
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    // agent | jazyk: who ran it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

// The subsections of a place that have a link of their own, out of its document's links.
pub fn linked_below<'a>(
    links: impl Iterator<Item = &'a Link>,
    section: Option<&str>,
) -> BTreeSet<&'a str> {
    links
        .filter(|l| l.implements() && l.quote.is_none())
        .filter_map(|l| l.section.as_deref())
        .filter(|s| section.is_none_or(|at| super::change::is_under(s, at)))
        .collect()
}

// The source paths one component owns, under the component's id: an entity, or a design
// section before any entity stands for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
}

// One piece of intent, as a call names it once it is resolved.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Anchor {
    Text {
        doc: String,
        section: Option<String>,
        quote: Option<String>,
    },
    Requirement(String),
}

impl Anchor {
    // The anchor in words, and a hash of all of it: two branches that link different
    // intent write different files. A requirement's id is its set's own.
    pub fn id(&self, set: &str) -> String {
        let (words, key) = match self {
            Anchor::Text {
                doc,
                section,
                quote,
            } => {
                let name = doc.rsplit('/').next().unwrap_or(doc);
                let stem = name.split('.').next().unwrap_or(name);
                let heading = section
                    .as_deref()
                    .and_then(|s| s.rsplit('/').next())
                    .filter(|s| !s.is_empty() && *s != ids::slug(stem));
                (
                    [Some(stem), heading]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" "),
                    format!(
                        "{}\n{}\n{}",
                        doc,
                        section.as_deref().unwrap_or_default(),
                        fold(quote.as_deref().unwrap_or_default())
                    ),
                )
            }
            Anchor::Requirement(id) => (
                id.trim_start_matches("req:").to_string(),
                format!("{set}\n{id}"),
            ),
        };
        format!("lnk:{}-{}", ids::slug(&words), &ids::hash_full(&key)[..8])
    }

    pub fn label(&self) -> String {
        match self {
            Anchor::Text { doc, section, .. } => place(doc, section.as_deref()),
            Anchor::Requirement(id) => id.clone(),
        }
    }
}

// A document, or a section of it, as every reply writes it.
pub fn place(doc: &str, section: Option<&str>) -> String {
    match section {
        Some(section) => format!("{doc}#{section}"),
        None => doc.to_string(),
    }
}

impl Link {
    pub fn at(anchor: &Anchor) -> Link {
        match anchor.clone() {
            Anchor::Text {
                doc,
                section,
                quote,
            } => Link {
                doc: Some(doc),
                section,
                quote,
                ..Default::default()
            },
            Anchor::Requirement(id) => Link {
                requirement: Some(id),
                ..Default::default()
            },
        }
    }

    pub fn anchor(&self) -> Anchor {
        match (&self.requirement, &self.doc) {
            (Some(id), _) => Anchor::Requirement(id.clone()),
            (None, doc) => Anchor::Text {
                doc: doc.clone().unwrap_or_default(),
                section: self.section.clone(),
                quote: self.quote.clone(),
            },
        }
    }

    // Whether it says anything carries the intent. A link can hold a `refines` or an
    // `authored` mark alone.
    pub fn implements(&self) -> bool {
        !self.files.is_empty() || !self.tests.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        !self.implements() && self.refines.is_empty() && self.authored.is_none()
    }

    // Every path it names, each once.
    pub fn paths(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.files.keys().map(String::as_str).collect();
        for t in &self.tests {
            if !out.contains(&t.path.as_str()) {
                out.push(&t.path);
            }
        }
        out
    }

    // Whether a document says what this link of a section was confirmed with: all of it, or
    // the rest when subsections have a link of their own.
    // Mirrors docs/compiler/trace.md#links.
    pub fn agrees_with(&self, doc: &Doc, linked: &BTreeSet<&str>) -> bool {
        let section = self.section.as_deref();
        let Some(hash) = &self.intent_hash else {
            return true;
        };
        *hash == doc.hash_at(section)
            || !linked.is_empty()
                && *self.own_hash.as_ref().unwrap_or(hash) == doc.hash_without(section, linked)
    }

    // Take what another copy of this link holds and this one does not.
    pub fn absorb(&mut self, other: &Link) {
        for (path, hash) in &other.files {
            self.files
                .entry(path.clone())
                .or_insert_with(|| hash.clone());
        }
        for test in &other.tests {
            if !self
                .tests
                .iter()
                .any(|t| t.path == test.path && (t.name == test.name || test.name.is_none()))
            {
                self.tests.push(test.clone());
            }
        }
        for to in &other.refines {
            if !self.refines.contains(to) {
                self.refines.push(to.clone());
            }
        }
        self.note = self.note.take().or_else(|| other.note.clone());
        self.suggestion = self.suggestion.take().or_else(|| other.suggestion.clone());
        self.authored = self.authored.take().or_else(|| other.authored.clone());
    }

    // Record one test, replacing what the link said of it before. A file whose tests it
    // names adds nothing without a name. A whole file stays beside one of its tests.
    pub fn put_test(&mut self, test: LinkTest) {
        let named = |t: &LinkTest| t.path == test.path && t.name.is_some();
        if test.name.is_none() && test.result.is_none() && self.tests.iter().any(named) {
            return;
        }
        self.tests
            .retain(|t| t.path != test.path || t.name != test.name);
        self.tests.push(test);
        self.tests
            .sort_by(|a, b| (&a.path, &a.name).cmp(&(&b.path, &b.name)));
    }
}

pub fn links_dir(out: &Path) -> PathBuf {
    layout::gen_dir(out).join("links")
}

pub fn components_dir(out: &Path) -> PathBuf {
    layout::gen_dir(out).join("components")
}

pub fn load_links(out: &Path) -> (BTreeMap<String, Link>, Vec<String>) {
    crate::store::read_side(&links_dir(out))
}

pub fn load_mappings(out: &Path) -> (BTreeMap<String, Mapping>, Vec<String>) {
    crate::store::read_side(&components_dir(out))
}

// The graph nodes that links and mappings stand on.
pub fn named_nodes(out: &Path) -> BTreeSet<String> {
    let (links, mappings) = (load_links(out).0, load_mappings(out).0);
    let refined = links.values().flat_map(|l| l.refines.iter().cloned());
    let requirements = links.values().filter_map(|l| l.requirement.clone());
    requirements
        .chain(refined)
        .chain(mappings.into_keys())
        .filter(|id| id.starts_with("req:") || id.starts_with("ent:"))
        .collect()
}
