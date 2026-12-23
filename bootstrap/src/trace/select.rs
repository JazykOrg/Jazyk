// The part of the documents a call names, as the items of a selection.
// Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
use super::resolve::{relative, Reject};
use super::world::World;
use super::TEXT;
use crate::selection::{self, Item};

impl World {
    // The items that names stand for. A name can be shorter than a reference, as every
    // other one of the loop.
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
            let changed = self.changed();
            let repair = TEXT.get("nothing-changed-repair");
            let nothing = Reject::new(TEXT.get("nothing-changed").into()).repair(repair.into());
            return Some(changed)
                .filter(|items| !items.is_empty())
                .ok_or(nothing);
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

    // What the change itself wrote, and the places it took text away from.
    pub fn changed(&self) -> Vec<Item> {
        let sections = self.change.own_sections().map(|(doc, s)| (&**doc, &**s));
        let gone = self.change.own_dropped().filter_map(|s| s.split_once('#'));
        let places = sections.chain(gone);
        places
            .map(|(doc, section)| Item::section(doc, section))
            .collect()
    }
}
