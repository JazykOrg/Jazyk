// The text of the change that the graph has not read: what an agent compiles as the last
// step of its work. Mirrors docs/compiler/trace.md#compiling-the-change.
use super::change::{sentence_hash, Baseline};
use super::world::{local_dir, At, World};
use super::TEXT;
use crate::board::Board;
use crate::document_sets::Workspace;
use crate::goals;
use crate::limits::UNREAD_IN_REPLY;
use crate::selection::{Item, Resolved, CHANGE};
use crate::store::Store;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

impl World {
    // The sections somebody still has to read, and the first set that has one.
    fn left_to_read(&self) -> (BTreeSet<String>, Option<&str>) {
        let items = self.changed();
        let mut sections = BTreeSet::new();
        let mut set = None;
        for view in self.readable().filter(|_| !items.is_empty()) {
            let part = Resolved::new(&view.store, &items);
            let mut goals = Board::unread_goals(&view.store, &view.project);
            goals.retain(|goal| part.holds(goal));
            if !goals.is_empty() {
                set.get_or_insert(view.id.as_str());
            }
            sections.extend(goals.into_iter().map(|goal| goal.target));
        }
        (sections, set)
    }

    // What a sync takes out of the change although nobody has read it: its sentences there,
    // by section. Mirrors docs/compiler/trace.md#without-git.
    pub fn unread_text(&self) -> BTreeMap<String, BTreeSet<String>> {
        let (sections, _) = self.left_to_read();
        let hashes = |item: Item| {
            item.only
                .iter()
                .flatten()
                .map(|s| sentence_hash(s))
                .collect()
        };
        let items = self.changed().into_iter().map(|item| (item.label(), item));
        items
            .filter(|(at, _)| sections.contains(at))
            .map(|(at, item)| (at, hashes(item)))
            .collect()
    }

    // Those sections as a reply names them, with the call that opens them. None when the
    // graph holds the whole change.
    pub fn unread(&self, at: &At) -> Option<Value> {
        let (sections, set) = self.left_to_read();
        let set = set?;
        // A later call cannot tell which links this one wrote when git does not hold them.
        let unseen = self.change.diff.git && self.change.records.is_none();
        let implemented = self.implemented_text().map(|(at, _)| at);
        let implemented = implemented.filter(|at| unseen && !self.change.is_own(at));
        let named = implemented.map(|(doc, section)| format!("{doc}#{section}"));
        let mut select = vec![CHANGE.to_string()];
        select.extend(named.filter(|at| sections.contains(at)));
        let mut call = json!({ "select": select });
        if needs_set(at) {
            call["setId"] = json!(set);
        }
        let named: Vec<&String> = sections.iter().take(UNREAD_IN_REPLY).collect();
        Some(json!({
            "count": sections.len(),
            "sections": named,
            "note": TEXT.get("unread-note"),
            "call": {"begin_goals": call},
        }))
    }
}

// Keep the sentences that a compile asked for of sections nobody else has read. One without a
// fact leaves nothing in the graph, and the change would ask for it again.
// Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
pub fn remember_read(
    root: &Path,
    store: &Store,
    parts: &[(String, Vec<String>)],
) -> Result<(), String> {
    let local = local_dir(root, Some(&store.out));
    let mut baseline = Baseline::load(&local).unwrap_or_default();
    for (at, only) in parts {
        let read = baseline.read.entry(at.clone()).or_default();
        read.extend(only.iter().map(|s| sentence_hash(s)));
    }
    // Once somebody reads the section, its mark says it.
    baseline.read.retain(|at, _| {
        let elsewhere = (at.split_once('#')).is_some_and(|(doc, _)| !store.docs.contains_key(doc));
        elsewhere || goals::part_left(store, at, &[]).is_some()
    });
    baseline.save(&local)
}

// Whether a call on one set has to say which: a serving of a whole project with several.
fn needs_set(at: &At) -> bool {
    let of_one = at.project.is_some_and(|project| project.set_id.is_some());
    !of_one && Workspace::load(at.root).is_ok_and(|project| project.sets.len() > 1)
}
