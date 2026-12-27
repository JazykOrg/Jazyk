// The part of the documents a call names, as the items of a selection.
// Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
use super::change::{sentence_hash, Place};
use super::items::place;
use super::report::listed;
use super::resolve::{relative, Reject};
use super::world::{Doc, World};
use super::TEXT;
use crate::selection::{self, Item};
use std::collections::BTreeMap;

impl World {
    // The items that names stand for. A name can be shorter than a reference, as every
    // other one of the loop. A change that touched no section stands for none.
    pub fn select(&self, names: &[String]) -> Result<Vec<Item>, Reject> {
        let mut items = Vec::new();
        for name in names {
            items.extend(self.selected(name.trim().trim_matches('`'))?);
        }
        Ok(selection::normalize(items))
    }

    fn selected(&self, name: &str) -> Result<Vec<Item>, Reject> {
        let path = relative(&self.root, name).unwrap_or_default();
        let holds = |doc: &String| !path.is_empty() && selection::under(doc, &path);
        if self.docs.keys().any(holds) {
            return Ok(vec![Item::whole(&path)]);
        }
        if name == selection::CHANGE {
            return Ok(self.changed());
        }
        let (path, part) = selection::split_arg(name).map_err(Reject::new)?;
        let path = self.find_doc(path)?;
        let section = part.section.as_deref();
        let section = section.map(|name| self.find_section(&path, name));
        Ok(vec![Item {
            section: section.transpose()?,
            path,
            ..part
        }])
    }

    // The PlantUML blocks of a section that it did not hold before.
    fn new_diagrams(&self, (doc, section): &Place, before: Option<&Doc>) -> Vec<Item> {
        let part = self.docs.get(doc).and_then(|d| d.part(section));
        let stood = |hash: &String| {
            let mut parts = before.iter().flat_map(|d| &d.parts);
            parts.any(|part| part.diagrams.values().any(|was| was == hash))
        };
        let blocks = part.iter().flat_map(|part| &part.diagrams);
        let new = blocks.filter(|(_, hash)| !stood(hash));
        new.map(|(at, _)| Item::alone(doc, at)).collect()
    }

    // What the change itself wrote or implemented, and the places it took text away from.
    // What stands under them is somebody else's, and so is the rest of a section that nobody
    // has read: each item names its sentences. Without git a sync ends the change before its
    // text is compiled, so what it left unread is here too.
    pub fn changed(&self) -> Vec<Item> {
        let own = self.change.own_sections();
        let own = own.flat_map(|at| self.new_diagrams(at, self.change.found(&at.0)));
        let implemented = self.implemented_text();
        let implemented =
            implemented.flat_map(|(at, _)| self.new_diagrams(at, self.change.old(&at.0)));
        let diagrams: Vec<Item> = own.chain(implemented).collect();
        let mut wrote: BTreeMap<Place, Vec<String>> = BTreeMap::new();
        let mut add = |at: &Place, sentences: &[String]| {
            let known = wrote.entry(at.clone()).or_default();
            known.extend(sentences.iter().cloned());
        };
        for at in self.change.own_sections() {
            add(at, self.change.own_sentences(at));
        }
        for (at, sentences) in self.implemented_text() {
            add(at, sentences);
        }
        let baseline = self.baseline.as_ref();
        let left = baseline.filter(|_| !self.change.diff.git);
        for (at, hashes) in left.iter().flat_map(|b| &b.unread) {
            let there = at.split_once('#').and_then(|(doc, section)| {
                let part = self.docs.get(doc)?.part(section)?;
                Some(((doc.to_string(), section.to_string()), &part.sentences))
            });
            if let Some((at, sentences)) = there {
                let own = |s: &&String| hashes.contains(&sentence_hash(s));
                let own: Vec<String> = sentences.iter().filter(own).cloned().collect();
                add(&at, &own);
            }
        }
        let read = |at: &str, s: &str| {
            let read = baseline.and_then(|b| b.read.get(at));
            read.is_some_and(|hashes| hashes.contains(&sentence_hash(s)))
        };
        let sections = wrote.into_iter().map(|((doc, section), mut only)| {
            let mut item = Item::alone(&doc, &section);
            only.retain(|s| !read(&item.label(), s));
            item.only = Some(only);
            item
        });
        let gone = self.change.own_dropped().filter_map(|s| s.split_once('#'));
        let gone = gone.map(|(doc, section)| Item::alone(doc, section));
        sections.chain(gone).chain(diagrams).collect()
    }

    // Why the change selects nothing, and how to name text that belongs to the work.
    // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
    pub fn empty_change(&self) -> String {
        let waiting = self.change.sections.keys();
        let waiting: Vec<String> = waiting.map(|(doc, s)| place(doc, Some(s))).collect();
        if !waiting.is_empty() {
            let sections = listed(&waiting);
            return TEXT.fill("change-waits", &[("sections", &sections)]);
        }
        let why = match (self.fresh, self.change.diff.ends) {
            (true, _) => "change-unknown",
            (_, true) => "change-committed",
            _ => "change-empty",
        };
        TEXT.get(why).to_string()
    }
}
