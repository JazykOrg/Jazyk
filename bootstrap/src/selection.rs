//! Selected builds: the part of one document set a build runs.
//! Mirrors docs/compiler/compilation.md#selected-builds.
use crate::model::{Goal, Provenance};
use crate::project::Project;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// One selected path: a document, a folder, lines of a document (one-based, inclusive), or
// a section of one with the sections under it, or without them.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
    // The sentences to ask for as long as nobody has read the section.
    // Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<String>>,
}

impl Item {
    // A whole document, or a folder.
    pub fn whole(path: &str) -> Item {
        Item {
            path: path.to_string(),
            ..Default::default()
        }
    }

    pub fn section(path: &str, section: &str) -> Item {
        Item {
            section: Some(section.to_string()),
            ..Item::whole(path)
        }
    }

    // The section without the ones under it: what one edit touched.
    pub fn alone(path: &str, section: &str) -> Item {
        Item {
            alone: true,
            ..Item::section(path, section)
        }
    }

    // Its text spelling. Mirrors docs/compiler/compilation.md#selected-builds.
    pub fn label(&self) -> String {
        match (&self.section, self.lines) {
            (Some(section), _) => format!("{}#{}", self.path, section),
            (None, Some([a, b])) => format!("{}:{}-{}", self.path, a, b),
            (None, None) => self.path.clone(),
        }
    }

    pub fn is_whole(&self) -> bool {
        self.lines.is_none() && self.section.is_none()
    }

    // Whether everything the other one selects is selected here too.
    fn covers(&self, other: &Item) -> bool {
        if self.is_whole() {
            return under(&other.path, &self.path);
        }
        if self.only.is_some() {
            return false;
        }
        let above = |(mine, its): (&String, &String)| match self.alone {
            true => mine == its && other.alone,
            false => mine == its || crate::trace::is_under(its, mine),
        };
        let sections = self.section.as_ref().zip(other.section.as_ref());
        self.path == other.path && sections.is_some_and(above)
    }
}

// The field of a job request: absent or null is no selection. Shape only; the paths
// are checked against a set by `validate`.
pub fn parse(value: &Value) -> Result<Option<Vec<Item>>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let items: Vec<Item> =
        serde_json::from_value(value.clone()).map_err(|e| format!("Invalid selection: {e}"))?;
    if items.is_empty() {
        return Err("Select at least one document, folder, or range.".into());
    }
    if items.len() > 1000 {
        return Err("Select at most 1000 items.".into());
    }
    let mut out: Vec<Item> = Vec::new();
    for mut item in items {
        let path = item.path.trim().trim_end_matches('/').to_string();
        if path.is_empty()
            || path.starts_with('/')
            || path.contains('\\')
            || path
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
        {
            return Err(format!(
                "`{}` is not a project-relative path.",
                item.path.trim()
            ));
        }
        if let Some([a, b]) = item.lines {
            if a == 0 || b < a {
                return Err(format!(
                    "`{}` has an invalid line range {}-{}: lines are one-based and first <= last.",
                    path, a, b
                ));
            }
            if item.section.is_some() {
                return Err(format!("`{path}` selects lines or a section, not both."));
            }
        }
        item.section = item.section.filter(|section| !section.is_empty());
        if item.only.is_some() && !item.alone {
            return Err(format!(
                "`{path}` asks for some sentences, and only a section `alone` has them."
            ));
        }
        if item.alone && item.section.is_none() {
            return Err(format!(
                "`{path}` selects no section, so nothing is under it."
            ));
        }
        item.path = path;
        out.push(item);
    }
    Ok(Some(normalize(out)))
}

// The word for the sections the change touched.
// Mirrors docs/compiler/compilation.md#selected-builds.
pub const CHANGE: &str = "change";

// `docs/a.md`, `docs/a.md:12-40`, or `docs/a.md#/a/part`: the text spelling.
pub fn parse_arg(arg: &str) -> Result<Item, String> {
    let (path, part) = split_arg(arg)?;
    let items = parse(&serde_json::json!([Item {
        path: path.to_string(),
        ..part
    }]))?;
    Ok(items.into_iter().flatten().next().unwrap())
}

// The path an argument names, and the lines or the section of it.
pub fn split_arg(arg: &str) -> Result<(&str, Item), String> {
    if let Some((path, section)) = arg.split_once('#') {
        let section = Some(section.trim().to_string()).filter(|s| !s.is_empty());
        return Ok((
            path,
            Item {
                section,
                ..Default::default()
            },
        ));
    }
    let (path, lines) = match arg.rsplit_once(':') {
        Some((p, r)) if r.contains('-') && r.chars().all(|c| c.is_ascii_digit() || c == '-') => {
            let (a, b) = r.split_once('-').unwrap();
            let a: usize = a
                .parse()
                .map_err(|_| format!("`{arg}`: the range is <first>-<last>"))?;
            let b: usize = b
                .parse()
                .map_err(|_| format!("`{arg}`: the range is <first>-<last>"))?;
            (p, Some([a, b]))
        }
        _ => (arg, None),
    };
    Ok((
        path,
        Item {
            lines,
            ..Default::default()
        },
    ))
}

// Sorted, deduplicated; a whole document or folder absorbs what is under it, and a section
// the sections under it.
pub fn normalize(mut items: Vec<Item>) -> Vec<Item> {
    items.sort();
    items.dedup();
    let all = items.clone();
    items.retain(|i| !all.iter().any(|other| other != i && other.covers(i)));
    items
}

pub fn under(path: &str, prefix: &str) -> bool {
    path == prefix || path.starts_with(&format!("{prefix}/"))
}

// Every path names a document of the set or a folder holding one.
pub fn validate(proj: &Project, items: &[Item]) -> Result<(), String> {
    let docs: Vec<String> = proj
        .doc_files()
        .into_iter()
        .map(|f| {
            f.strip_prefix(&proj.root)
                .unwrap_or(&f)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    let parsed = match items.iter().any(|item| item.section.is_some()) {
        true => crate::reconcile::parse_all(proj).0,
        false => Default::default(),
    };
    for item in items {
        let is_doc = docs.iter().any(|d| d == &item.path);
        if !item.is_whole() && !is_doc {
            return Err(format!(
                "`{}` is not a document of set `{}`; a {} needs a document.",
                item.path,
                proj.set_id.as_deref().unwrap_or("main"),
                match item.section {
                    Some(_) => "section",
                    None => "line range",
                }
            ));
        }
        if let Some(section) = &item.section {
            let read = parsed.get(&item.path);
            if read.is_none_or(|(_, sections)| !sections.contains_key(section)) {
                return Err(format!("`{}` has no section `{section}`.", item.path));
            }
        }
        if !is_doc && !docs.iter().any(|d| under(d, &item.path)) {
            return Err(format!(
                "`{}` is not a document of set `{}` or a folder holding one.",
                item.path,
                proj.set_id.as_deref().unwrap_or("main")
            ));
        }
    }
    Ok(())
}

// The items with what they resolved to in a store: the documents and the number of
// sections each selected.
pub fn describe(store: &Store, items: &[Item]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| {
                let one = Resolved::new(store, std::slice::from_ref(item));
                let mut v = serde_json::to_value(item).unwrap();
                v["documents"] = serde_json::json!(one.docs);
                v["sections"] = serde_json::json!(one.sections.len());
                v
            })
            .collect(),
    )
}

// A selection resolved against the current store: the selected sections and the
// nodes anchored in them. Recomputed at every derivation, so nodes a session creates
// in a selected section join it.
pub struct Resolved {
    pub docs: BTreeSet<String>,
    // `<doc>#<ref>`
    pub sections: BTreeSet<String>,
    pub nodes: BTreeSet<String>,
    // The documents with a proposal for a fact that stands in a selected section.
    pub placing: BTreeSet<String>,
    // The sections nobody has read of which it asks for some sentences, with those.
    // Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
    parts: BTreeMap<String, Vec<String>>,
}

// The sections of a document that an item selects, as `<doc>#<ref>`.
fn sections_of(store: &Store, doc: &str, item: &Item) -> BTreeSet<String> {
    let rec = &store.docs[doc];
    let mut sections = BTreeSet::new();
    let owner = |r: &str| {
        let owner = crate::goals::owning_section(store, doc, r);
        format!("{doc}#{owner}")
    };
    if let Some(above) = &item.section {
        let below = |r: &&String| !item.alone && crate::trace::is_under(r, above);
        sections.extend(
            rec.sections
                .keys()
                .filter(below)
                .map(|r| format!("{doc}#{r}")),
        );
        if rec.sections.contains_key(above) {
            sections.insert(owner(above));
        }
        return sections;
    }
    match item.lines {
        None => sections.extend(rec.sections.keys().map(|r| format!("{doc}#{r}"))),
        Some([a, b]) => {
            // Section lines are zero-based and half-open.
            let (from, to) = (a - 1, b);
            for (r, s) in &rec.sections {
                let [l0, l1] = s.lines;
                let hit = if l1 > l0 {
                    l0 < to && from < l1
                } else {
                    l0 >= from && l0 < to
                };
                if hit {
                    sections.insert(owner(r));
                }
            }
        }
    }
    sections
}

impl Resolved {
    pub fn new(store: &Store, items: &[Item]) -> Resolved {
        let mut sections = BTreeSet::new();
        let mut parts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for doc in store.docs.keys() {
            for item in items.iter().filter(|item| under(doc, &item.path)) {
                let found = sections_of(store, doc, item);
                let Some(wrote) = &item.only else {
                    sections.extend(found);
                    continue;
                };
                for at in found {
                    match crate::goals::part_to_read(store, &at, wrote) {
                        Some(only) => parts.entry(at).or_default().extend(only),
                        None => _ = sections.insert(at),
                    }
                }
            }
        }
        parts.retain(|at, _| !sections.contains(at));
        sections.extend(parts.keys().cloned());
        let docs: BTreeSet<String> = sections
            .iter()
            .filter_map(|s| s.split_once('#').map(|(d, _)| d.to_string()))
            .collect();
        let in_sel = |doc: &str, sec: &str| sections.contains(&format!("{doc}#{sec}"));
        let g = &store.graph;
        let mut nodes: BTreeSet<String> = BTreeSet::new();
        for (id, r) in &g.requirements {
            if r.sources
                .first()
                .as_ref()
                .is_some_and(|s| in_sel(&s.doc, &s.section))
            {
                nodes.insert(id.clone());
            }
        }
        for (id, e) in &g.entities {
            if e.mentions.iter().any(|m| in_sel(&m.doc, &m.section)) {
                nodes.insert(id.clone());
            }
        }
        for (id, c) in &g.criteria {
            if nodes.contains(&c.requirement) {
                nodes.insert(id.clone());
            }
        }
        // One step of derived provenance: a node built from a selected node.
        let from_selected = |p: &Option<Provenance>| match p {
            Some(Provenance::Derived { from, .. }) => from.iter().any(|f| nodes.contains(f)),
            _ => false,
        };
        let mut derived: Vec<String> = Vec::new();
        for (id, r) in &g.requirements {
            if from_selected(&r.provenance) {
                derived.push(id.clone());
            }
        }
        for (id, e) in &g.entities {
            if from_selected(&e.provenance) {
                derived.push(id.clone());
            }
        }
        for (id, c) in &g.criteria {
            if from_selected(&c.provenance) {
                derived.push(id.clone());
            }
        }
        nodes.extend(derived);
        let waits = |block: &&crate::model::DocAlignment| {
            let mut proposals = block.proposals.iter();
            proposals.any(|proposal| sections.contains(&proposal.from))
        };
        let placing = store.status.alignment.iter().filter(waits);
        let placing = placing.map(|block| block.doc.clone()).collect();
        Resolved {
            docs,
            sections,
            nodes,
            placing,
            parts,
        }
    }

    // Leave in a goal what the selection asks for of its section.
    pub fn narrow(&self, goal: &mut Goal) {
        if goal.kind != "reconcile-section" {
            return;
        }
        if let Some(only) = self.parts.get(&goal.target) {
            crate::goals::narrow(goal, only);
        }
    }

    pub fn holds_target(&self, target: &str) -> bool {
        if target.starts_with("scope:") {
            return false;
        }
        if let Some((a, b)) = crate::goals::pair_members(target) {
            return self.nodes.contains(a) || self.nodes.contains(b);
        }
        if [&self.sections, &self.docs, &self.placing]
            .iter()
            .any(|part| part.contains(target))
        {
            return true;
        }
        self.nodes.contains(target)
    }

    pub fn holds(&self, goal: &Goal) -> bool {
        if goal.kind == "diagram-coverage" {
            return goal.change["candidates"]
                .as_object()
                .is_some_and(|c| c.keys().any(|id| self.holds_target(id)));
        }
        if goal.kind == "reconcile-section" {
            if let Some(only) = self.parts.get(&goal.target) {
                return !only.is_empty() || crate::goals::has_left(goal);
            }
        }
        self.holds_target(&goal.target)
    }

    // The entities and requirements a ledger action targets.
    pub fn entities(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| n.starts_with("ent:"))
            .cloned()
            .collect()
    }
    pub fn requirements(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| n.starts_with("req:"))
            .cloned()
            .collect()
    }
}

// The selection a job holds: shared between the build that reads it at every
// derivation and the server that widens it. `None` items is the whole set.
#[derive(Default)]
pub struct Handle {
    items: Mutex<Option<Vec<Item>>>,
    // Set when the job leaves its first action: later requests queue instead.
    // Changed only under the `items` lock, so a widening never lands after it.
    sealed: AtomicBool,
    // Widenings not yet reported on the trace.
    widened: Mutex<Vec<Vec<Item>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Widen {
    // The job took the items.
    Widened,
    // The job already covers them.
    Covered,
    // The job left the action a selection steers: queue a new job.
    Sealed,
}

impl Handle {
    pub fn new(items: Option<Vec<Item>>) -> Arc<Handle> {
        Arc::new(Handle {
            items: Mutex::new(items),
            ..Default::default()
        })
    }
    pub fn items(&self) -> Option<Vec<Item>> {
        self.items.lock().unwrap().clone()
    }
    pub fn seal(&self) {
        let _items = self.items.lock().unwrap();
        self.sealed.store(true, Ordering::SeqCst);
    }
    // Seal unless a widening waits to be applied: the build loop's last check
    // before it ends its sessions.
    pub fn seal_unless_widened(&self) -> bool {
        let _items = self.items.lock().unwrap();
        if !self.widened.lock().unwrap().is_empty() {
            return false;
        }
        self.sealed.store(true, Ordering::SeqCst);
        true
    }
    pub fn sealed(&self) -> bool {
        self.sealed.load(Ordering::SeqCst)
    }
    // Take more items. `None` widens to the whole set.
    pub fn widen(&self, add: Option<Vec<Item>>) -> Widen {
        let mut items = self.items.lock().unwrap();
        if self.sealed.load(Ordering::SeqCst) {
            return Widen::Sealed;
        }
        let Some(current) = items.as_mut() else {
            return Widen::Covered;
        };
        match add {
            None => {
                *items = None;
                self.widened.lock().unwrap().push(Vec::new());
                Widen::Widened
            }
            Some(add) => {
                let before = current.clone();
                let mut next = before.clone();
                next.extend(add.iter().cloned());
                let next = normalize(next);
                if next == before {
                    return Widen::Covered;
                }
                let added: Vec<Item> = add.into_iter().filter(|i| !before.contains(i)).collect();
                *current = next;
                self.widened.lock().unwrap().push(added);
                Widen::Widened
            }
        }
    }
    pub fn take_widened(&self) -> Vec<Vec<Item>> {
        std::mem::take(&mut *self.widened.lock().unwrap())
    }
}

thread_local! { static CURRENT: RefCell<Option<Arc<Handle>>> = const { RefCell::new(None) }; }

// The selection in force on this thread while the guard lives.
pub struct Guard(Option<Arc<Handle>>);
pub fn enter(handle: Arc<Handle>) -> Guard {
    Guard(CURRENT.with(|c| c.replace(Some(handle))))
}
impl Drop for Guard {
    fn drop(&mut self) {
        let prev = self.0.take();
        CURRENT.with(|c| *c.borrow_mut() = prev);
    }
}
pub fn handle() -> Option<Arc<Handle>> {
    CURRENT.with(|c| c.borrow().clone())
}
// The items in force, or `None` for the whole set.
pub fn current() -> Option<Vec<Item>> {
    handle().and_then(|h| h.items())
}
// Run `f` with `items` in force (a read such as the selected board).
pub fn with<T>(items: Vec<Item>, f: impl FnOnce() -> T) -> T {
    let _g = enter(Handle::new(Some(items)));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes() {
        let v = serde_json::json!([
            {"path": "docs/a.md", "lines": [3, 9]},
            {"path": "docs/"},
            {"path": "other/b.md", "lines": [1, 1]},
            {"path": "other/b.md", "lines": [1, 1]}
        ]);
        let items = parse(&v).unwrap().unwrap();
        assert_eq!(
            items,
            vec![
                Item::whole("docs"),
                Item {
                    lines: Some([1, 1]),
                    ..Item::whole("other/b.md")
                },
            ]
        );
        assert!(parse(&Value::Null).unwrap().is_none());
        assert!(parse(&serde_json::json!([])).is_err());
        assert!(parse(&serde_json::json!([{"path": "../x.md"}])).is_err());
        assert!(parse(&serde_json::json!([{"path": "a.md", "lines": [0, 2]}])).is_err());
        assert!(parse(&serde_json::json!([{"path": "a.md", "lines": [5, 2]}])).is_err());
        assert!(parse(&serde_json::json!([{"path": "a.md", "extra": 1}])).is_err());
    }

    #[test]
    fn parses_cli_arguments() {
        assert_eq!(
            parse_arg("docs/a.md:12-40").unwrap(),
            Item {
                lines: Some([12, 40]),
                ..Item::whole("docs/a.md")
            }
        );
        assert_eq!(parse_arg("docs").unwrap().lines, None);
        assert!(parse_arg("docs/a.md:9-2").is_err());
        let section = parse_arg("docs/a.md#/a/part").unwrap();
        assert_eq!(section, Item::section("docs/a.md", "/a/part"));
        assert_eq!(section.label(), "docs/a.md#/a/part");
        assert_eq!(parse_arg("docs/a.md#").unwrap(), Item::whole("docs/a.md"));
    }

    // Mirrors docs/compiler/compilation.md#selected-builds.
    #[test]
    fn a_section_takes_in_the_ones_under_it() {
        let items = ["/a/part", "/a/part/deep", "/a/part-two"];
        let items: Vec<Item> = (items.iter())
            .map(|section| Item::section("docs/a.md", section))
            .collect();
        let kept = [items[0].clone(), items[2].clone()];
        assert_eq!(normalize(items.clone()), kept);
        let with_doc = [items, vec![Item::whole("docs/a.md")]].concat();
        assert_eq!(normalize(with_doc), [Item::whole("docs/a.md")]);
        let both = serde_json::json!([{"path": "a.md", "lines": [1, 2], "section": "/a"}]);
        assert!(parse(&both).is_err());
        // One alone leaves them where they are.
        let alone = Item::alone("docs/a.md", "/a/part");
        let below = Item::section("docs/a.md", "/a/part/deep");
        let apart = [alone.clone(), below.clone()];
        assert_eq!(normalize(apart.to_vec()), apart);
        let whole = Item::section("docs/a.md", "/a/part");
        assert_eq!(normalize(vec![alone.clone(), whole.clone()]), [whole]);
        let json = serde_json::to_value([&alone]).unwrap();
        assert_eq!(parse(&json).unwrap(), Some(vec![alone]));
        let nothing = serde_json::json!([{"path": "a.md", "alone": true}]);
        assert!(parse(&nothing).is_err());
    }

    // Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
    #[test]
    fn some_sentences_of_a_section_are_not_the_section() {
        let part = |only: &[&str]| Item {
            only: Some(only.iter().map(|s| s.to_string()).collect()),
            ..Item::alone("docs/a.md", "/a")
        };
        let one = part(&["It opens."]);
        let whole = Item::alone("docs/a.md", "/a");
        assert_eq!(normalize(vec![one.clone(), whole.clone()]), [whole]);
        assert_eq!(one.label(), "docs/a.md#/a");
        // An empty list is one too: nothing of the section is left to ask for.
        for item in [one, part(&[])] {
            let json = serde_json::to_value([&item]).unwrap();
            assert_eq!(parse(&json).unwrap(), Some(vec![item]));
        }
        let below = serde_json::json!([{"path": "a.md", "section": "/a", "only": ["It opens."]}]);
        assert!(parse(&below).is_err());
    }

    #[test]
    fn widening_merges_and_reports() {
        let doc = |p: &str| Item::whole(p);
        let h = Handle::new(Some(vec![Item {
            lines: Some([1, 4]),
            ..Item::whole("docs/a.md")
        }]));
        assert_eq!(h.widen(Some(vec![doc("docs/b.md")])), Widen::Widened);
        assert_eq!(h.widen(Some(vec![doc("docs/b.md")])), Widen::Covered);
        assert_eq!(h.items().unwrap().len(), 2);
        assert!(!h.seal_unless_widened());
        assert_eq!(h.take_widened().len(), 1);
        assert_eq!(h.widen(None), Widen::Widened);
        assert!(h.items().is_none());
        assert_eq!(h.widen(Some(vec![doc("docs/c.md")])), Widen::Covered);
        h.take_widened();
        assert!(h.seal_unless_widened());
        assert_eq!(h.widen(Some(vec![doc("docs/c.md")])), Widen::Sealed);
    }
}
