// What the change and the project left open between the documents and the code, beside
// what the graph itself holds broken. Mirrors docs/compiler/follow-ups.md#catalog.
use super::change::How;
use super::components::{Component, Stated};
use super::files::{folder, folders, is_test, nearest};
use super::items::{self, place, Anchor, Link};
use super::links::{Bound, Holder, Intent, State, Status};
use super::world::World;
use super::TEXT;
use crate::followups::{self, Dismissals, FollowUp, Severity};
use crate::model::hash_hex;
use serde_json::{json, Value};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

// How many names one note spells out.
const NAMED: usize = 3;

// One follow-up in its project: the set whose folder keeps its dismissal, whether the
// change touched what it is about, and whether it was open before all the same.
#[derive(Clone, Debug)]
pub struct Item {
    pub set: usize,
    pub change: bool,
    pub before: bool,
    pub f: FollowUp,
}

pub fn listed<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> String {
    let names: Vec<S> = names.into_iter().collect();
    let mut out = names
        .iter()
        .take(NAMED)
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > NAMED {
        out = TEXT.fill(
            "and-more",
            &[
                ("named", &out),
                ("count", &(names.len() - NAMED).to_string()),
            ],
        );
    }
    out
}

impl World {
    // Every follow-up nobody accepted: the ones the change opened, then the older ones
    // where it worked, then the rest, each the most severe first.
    // Mirrors docs/compiler/follow-ups.md#reading-follow-ups.
    pub fn report(&self) -> Vec<Item> {
        let mut out = self.open();
        let dismissed: Vec<Dismissals> = self
            .sets
            .iter()
            .map(|view| Dismissals::load(view.out()))
            .collect();
        out.retain(|(set, f)| !dismissed[*set].covers(f));
        let mut items: Vec<Item> = out
            .into_iter()
            .map(|(set, f)| {
                let change = self.is_of_change(&f);
                Item {
                    before: change && self.was_open(&f),
                    change,
                    set,
                    f,
                }
            })
            .collect();
        items.sort_by(|a, b| {
            (!a.change, a.before, a.f.severity, &a.f.kind, &a.f.id, a.set).cmp(&(
                !b.change,
                b.before,
                b.f.severity,
                &b.f.kind,
                &b.f.id,
                b.set,
            ))
        });
        items
    }

    // Whether a finding of the graph is older than the change, which only worked on the
    // same section. Nobody can tell when the repository does not hold the graph.
    fn was_open(&self, f: &FollowUp) -> bool {
        let Some(nodes) = &self.change.nodes else {
            return false;
        };
        let stored = f.id.starts_with("diag:");
        let of_graph = matches!(
            f.kind.as_str(),
            "dangling-reference" | "unquoted-fact" | "unattached-requirement" | "doc-graph-drift"
        );
        let edited = |id: &String| {
            nodes.contains(id)
                || self.change.written.contains(id)
                || self.change.records.as_ref().is_some_and(|r| r.contains(id))
        };
        (stored || of_graph) && !edited(&f.id) && !f.about.iter().any(edited)
    }

    // One set's follow-ups, the accepted ones among them.
    pub fn open_ids(&self, set: usize) -> Vec<FollowUp> {
        self.open()
            .into_iter()
            .filter(|(s, _)| *s == set)
            .map(|(_, f)| f)
            .collect()
    }

    fn open(&self) -> Vec<(usize, FollowUp)> {
        let mut out: Vec<(usize, FollowUp)> = Vec::new();
        for (i, view) in self.sets.iter().enumerate() {
            // A graph that does not read whole would only look broken.
            if !view.store.load_errors.is_empty() {
                continue;
            }
            let broken = followups::integrity(&view.store);
            let findings = followups::findings(&view.store, &broken);
            out.extend(broken.into_iter().chain(findings).map(|f| (i, f)));
        }
        let settled = if self.sets.iter().all(|view| view.bound.is_empty()) {
            BTreeMap::new()
        } else {
            self.linked_requirements()
        };
        self.of_links(&mut out);
        self.of_rows(&settled, &mut out);
        self.of_edits(&settled, &mut out);
        let offered = self.of_code(&mut out);
        self.of_text(&offered, &mut out);
        self.of_design(&offered, &mut out);
        self.of_authority(&mut out);
        joined(out)
    }

    // Nobody can tell which edit broke a graph the repository does not hold, or when a
    // test failed, so what is broken there always counts.
    fn is_of_change(&self, f: &FollowUp) -> bool {
        let untold = match f.kind.as_str() {
            "dangling-reference" => self.change.nodes.is_none(),
            "failing-test" => self.change.records.is_none(),
            _ => false,
        };
        untold || self.change.touches(&f.about)
    }

    // ---- links ----

    // What a link's follow-ups are about: the text it stands for, its files, and its
    // requirement.
    fn about_link(&self, set: usize, link: &Link, state: &State) -> Vec<String> {
        // `document#` stands for the whole document.
        let whole =
            |doc: &str, section: Option<&str>| place(doc, Some(section.unwrap_or_default()));
        let mut about = Vec::new();
        match link.anchor() {
            Anchor::Requirement(id) => {
                about.extend(self.places_of(set, &id));
                about.push(self.sets[set].store.resolve_id(&id).to_string());
                about.push(id);
            }
            Anchor::Text { doc, section, .. } => about.push(whole(&doc, section.as_deref())),
        }
        if let Some((doc, section)) = &state.at {
            about.push(whole(doc, section.as_deref()));
        }
        about.extend(link.paths().into_iter().map(str::to_string));
        about.extend(state.moved.values().cloned());
        about
    }

    // The sections on disk that state a requirement.
    pub fn places_of(&self, set: usize, requirement: &str) -> Vec<String> {
        let store = &self.sets[set].store;
        let mut out = Vec::new();
        for s in store
            .graph
            .requirements
            .get(store.resolve_id(requirement))
            .into_iter()
            .flat_map(|r| &r.sources)
        {
            let at = match self.locate(&s.doc, &s.section, &s.quote) {
                Some((doc, section)) => place(&doc, Some(&section)),
                None => place(&s.doc, Some(&s.section)),
            };
            if !out.contains(&at) {
                out.push(at);
            }
        }
        out
    }

    // What the change wrote where a link stands, else what stands there.
    pub fn excerpt_at(&self, state: &State) -> String {
        let Some((doc, section)) = &state.at else {
            return String::new();
        };
        let Some(d) = self.docs.get(doc) else {
            return String::new();
        };
        let parts: Vec<_> = d.under(section.as_deref()).collect();
        parts
            .iter()
            .filter_map(|p| self.change.sections.get(&(doc.clone(), p.section.clone())))
            .flatten()
            .next()
            .or_else(|| parts.iter().flat_map(|p| &p.sentences).next())
            .cloned()
            .unwrap_or_default()
    }

    fn of_links(&self, out: &mut Vec<(usize, FollowUp)>) {
        for (set, id, link) in self.links() {
            let state = self.state(set, id, link);
            let about = self.about_link(set, link, &state);
            let new = |kind: &str, severity: Severity| {
                FollowUp::new(kind, severity, id).about(about.iter().cloned())
            };
            let files = files_named(link);
            let at = state.place().unwrap_or_else(|| link.anchor().label());
            let quote = link.quote.as_deref().unwrap_or_default();
            match state.intent {
                Intent::Rejected => {
                    out.push((
                        set,
                        new("rejected-intent", Severity::Error)
                            .says(
                                TEXT.fill("rejected-note", &[("place", &at), ("files", &files)]),
                                TEXT.get("rejected-do").into(),
                            )
                            .excerpt(quote)
                            .part(quote),
                    ));
                    continue;
                }
                Intent::Gone if link.implements() => {
                    let store = &self.sets[set].store;
                    let mut f = lost_link(store, id, link).about(about).excerpt(quote);
                    // Text and code went together: only the link is left.
                    if link
                        .paths()
                        .iter()
                        .all(|p| state.gone.iter().any(|g| g == p))
                    {
                        let was = named_anchor(store, link);
                        f.severity = Severity::Info;
                        f = f
                            .says(
                                TEXT.fill("both-gone-note", &[("place", &was), ("files", &files)]),
                                TEXT.get("both-gone-do").into(),
                            )
                            .synced_by(json!({"unlink": [id]}));
                    }
                    out.push((set, f));
                    continue;
                }
                Intent::Gone => continue,
                _ => {}
            }
            if !state.gone.is_empty() {
                let near = self.nearest_file(&state.gone[0]);
                let mut f = new("code-gone", Severity::Error).says(
                    TEXT.fill("code-gone-note", &[("files", &listed(&state.gone))]),
                    match &near {
                        Some(file) => TEXT.fill("code-gone-near-do", &[("file", file)]),
                        None => TEXT.get("code-gone-do").into(),
                    },
                );
                f.parts = state.gone.iter().cloned().collect();
                if let Some(file) = near {
                    let mut item = json!({"intent": self.wire(set, &link.anchor().label())});
                    if link.quote.is_some() {
                        item["quote"] = json!(quote);
                    }
                    item["files"] = json!([file]);
                    f = f.synced_by(json!({"links": [item]}));
                }
                out.push((set, f));
            }
            if !state.lost.is_empty() {
                let lost: Vec<String> = state
                    .lost
                    .iter()
                    .map(|(path, name)| test_label(path, name))
                    .collect();
                let mut f = new("test-gone", Severity::Warning)
                    .says(
                        TEXT.fill(
                            "test-gone-note",
                            &[("place", &at), ("tests", &listed(&lost))],
                        ),
                        TEXT.get("test-gone-do").into(),
                    )
                    .synced_by(json!({"unlink": [{"intent": id, "tests": lost}]}));
                f.parts = lost.into_iter().collect();
                out.push((set, f));
            }
            if state.intent == Intent::Changed && link.implements() {
                let f = self.intent_changed(id, link, &state, new, &files, &at);
                out.push((set, f));
            }
            let failed: Vec<String> = link
                .tests
                .iter()
                .filter(|t| self.result_of(&state, t).0.as_deref() == Some("fail"))
                .map(|t| test_label(state.now(&t.path), t.name.as_deref().unwrap_or_default()))
                .collect();
            if !failed.is_empty() {
                let mut f = new("failing-test", Severity::Error).says(
                    TEXT.fill(
                        "failing-test-note",
                        &[("tests", &listed(&failed)), ("place", &at)],
                    ),
                    TEXT.get("failing-test-do").into(),
                );
                f.parts = failed.into_iter().collect();
                out.push((set, f));
            }
            if link.tests.is_empty()
                && !link.files.is_empty()
                && state.intent == Intent::Same
                && self
                    .change
                    .touches(&about.iter().cloned().collect::<BTreeSet<_>>())
            {
                out.push((
                    set,
                    new("untested", Severity::Info)
                        .says(
                            TEXT.fill("untested-note", &[("files", &files), ("place", &at)]),
                            TEXT.get("untested-do").into(),
                        )
                        .part(files.clone()),
                ));
            }
        }
    }

    fn intent_changed(
        &self,
        id: &str,
        link: &Link,
        state: &State,
        new: impl Fn(&str, Severity) -> FollowUp,
        files: &str,
        at: &str,
    ) -> FollowUp {
        // Both sides moved: whoever changed them has to say that they still agree.
        let both = !state.changed.is_empty();
        let severity = if both {
            Severity::Info
        } else {
            Severity::Warning
        };
        let now = state
            .at
            .as_ref()
            .and_then(|(doc, section)| Some(self.docs.get(doc)?.hash_at(section.as_deref())))
            .unwrap_or_default();
        let f = new("intent-changed", severity).part(now);
        let changed = [("place", at), ("files", files)];
        if let Some(quote) = &link.quote {
            let near = state
                .at
                .as_ref()
                .and_then(|(doc, section)| self.nearest_sentence(doc, section.as_deref(), quote));
            let f = match &near {
                Some(_) => f.synced_by(json!({"confirm": [id]})),
                None => f,
            };
            return f
                .says(
                    TEXT.fill("quote-changed-note", &[("place", at)]),
                    match near {
                        Some(sentence) => TEXT.fill(
                            "quote-changed-near-do",
                            &[
                                ("sentence", &crate::llm::truncate(&sentence, 240)),
                                ("files", files),
                            ],
                        ),
                        None => TEXT.get("quote-changed-do").into(),
                    },
                )
                .excerpt(quote);
        }
        let note = if both {
            "intent-changed-both-note"
        } else {
            "intent-changed-note"
        };
        let action = if both {
            "intent-changed-both-do"
        } else {
            "intent-changed-do"
        };
        f.says(TEXT.fill(note, &changed), TEXT.get(action).into())
            .synced_by(json!({"confirm": [id]}))
            .excerpt(&self.excerpt_at(state))
    }

    pub fn nearest_file(&self, path: &str) -> Option<String> {
        nearest(path, self.files.iter().map(String::as_str))
    }

    // ---- ledger rows ----

    // The requirements a link settles, each with the link that says the most about it.
    // Mirrors docs/compiler/trace.md#what-a-link-settles.
    pub fn linked_requirements(&self) -> BTreeMap<(usize, String), String> {
        let mut links: Vec<(usize, &String, &Link)> = self
            .links()
            .filter(|(set, id, link)| {
                link.implements()
                    && matches!(
                        self.state(*set, id, link).status(),
                        Status::Current | Status::CodeChanged
                    )
            })
            .collect();
        // The requirement itself, then a quote, then the deepest section.
        links.sort_by_key(|(_, _, link)| {
            let section = link.section.as_deref().unwrap_or_default();
            (
                link.requirement.is_none(),
                link.quote.is_none(),
                std::cmp::Reverse(section.matches('/').count()),
            )
        });
        let mut out = BTreeMap::new();
        for (set, id, link) in links {
            let state = self.state(set, id, link);
            if let Some(req) = &link.requirement {
                let req = self.sets[set].store.resolve_id(req).to_string();
                out.entry((set, req)).or_insert_with(|| id.clone());
                continue;
            }
            let Some((doc, section)) = &state.at else {
                continue;
            };
            let Some(d) = self.docs.get(doc) else {
                continue;
            };
            for part in d.under(section.as_deref()) {
                for (at, req) in self.requirements_at(doc, &part.section) {
                    let covered = link.quote.as_ref().is_none_or(|q| {
                        self.quotes_of(*at, req)
                            .iter()
                            .any(|s| super::links::overlap(q, s))
                    });
                    if covered {
                        out.entry((*at, req.clone())).or_insert_with(|| id.clone());
                    }
                }
            }
        }
        out
    }

    // The ledger rows no link says again, each with its requirement.
    pub fn lone_rows<'a>(
        &'a self,
        settled: &'a BTreeMap<(usize, String), String>,
    ) -> impl Iterator<Item = (usize, usize, &'a Bound, String)> {
        self.sets.iter().enumerate().flat_map(move |(set, view)| {
            view.bound.iter().enumerate().filter_map(move |(n, row)| {
                let req = view.store.resolve_id(&row.requirement).to_string();
                let said = settled.contains_key(&(set, req.clone())) || self.has_link(set, &req);
                (!said).then_some((set, n, row, req))
            })
        })
    }

    // What `bind` and `generate` recorded, until a link says it again.
    fn of_rows(
        &self,
        settled: &BTreeMap<(usize, String), String>,
        out: &mut Vec<(usize, FollowUp)>,
    ) {
        for (set, _, row, req) in self.lone_rows(settled) {
            self.of_row(set, row, &req, out);
        }
    }

    // ---- edited code ----

    // Whether the change edited a source file. Editing a test says nothing about the code.
    pub fn is_edited(&self, path: &str) -> bool {
        !is_test(path) && matches!(self.change.files.get(path), Some(How::Added | How::Edited))
    }

    // The ledger rows whose code the change edited and that nobody looked at since.
    pub fn edited_rows(&self, settled: &BTreeMap<(usize, String), String>) -> Vec<(usize, usize)> {
        self.lone_rows(settled)
            .filter(|(_, _, row, _)| {
                row.status == Status::CodeChanged && row.files.iter().any(|f| self.is_edited(f))
            })
            .map(|(set, n, _, _)| (set, n))
            .collect()
    }

    // One question per edited file, whatever number of sections it implements.
    // Mirrors docs/compiler/trace.md#sync.
    fn of_edits(
        &self,
        settled: &BTreeMap<(usize, String), String>,
        out: &mut Vec<(usize, FollowUp)>,
    ) {
        // Each file with the places it is linked to, and everything else it is about.
        let mut edited: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
        let mut note = |path: &str, at: String, ids: Vec<String>| {
            let held = edited.entry(path.to_string()).or_default();
            held.0.insert(at);
            held.1.extend(ids);
        };
        for (set, id, link) in self.links() {
            let state = self.state(set, id, link);
            if !link.implements() || state.status() != Status::CodeChanged {
                continue;
            }
            let at = state.place().unwrap_or_else(|| link.anchor().label());
            for path in state.changed.iter().filter(|p| self.is_edited(p)) {
                note(path, at.clone(), vec![id.clone()]);
            }
        }
        for (set, n) in self.edited_rows(settled) {
            let row = &self.sets[set].bound[n];
            let places = self.places_of(set, &row.requirement);
            let at = places
                .first()
                .cloned()
                .unwrap_or_else(|| self.wire(set, &row.requirement));
            for path in row.files.iter().filter(|p| self.is_edited(p)) {
                note(path, at.clone(), vec![row.requirement.clone()]);
            }
        }
        for (path, (places, ids)) in edited {
            out.push((
                0,
                FollowUp::new("code-changed", Severity::Info, &path)
                    .says(
                        TEXT.fill("code-changed-note", &[("places", &listed(&places))]),
                        TEXT.get("code-changed-do").into(),
                    )
                    .synced_by(json!({"confirm": [path]}))
                    .part(self.hash_of(&path).unwrap_or_default())
                    .about(places)
                    .about(ids),
            ));
        }
    }

    fn of_row(&self, set: usize, row: &Bound, req: &str, out: &mut Vec<(usize, FollowUp)>) {
        let paths: BTreeSet<String> = row
            .files
            .iter()
            .chain(row.tests.iter().map(|(path, _, _)| path))
            .cloned()
            .collect();
        let places = self.places_of(set, req);
        let new = |kind: &str, severity: Severity| {
            FollowUp::new(kind, severity, req)
                .about(places.iter().cloned())
                .about(paths.iter().cloned())
        };
        let statement = self.sets[set]
            .store
            .graph
            .requirements
            .get(req)
            .map(|r| r.statement.clone())
            .unwrap_or_default();
        match row.status {
            Status::CodeGone => {
                let gone: Vec<&String> = paths.iter().filter(|p| !self.exists(p)).collect();
                let mut f = new("code-gone", Severity::Error)
                    .says(
                        TEXT.fill("code-gone-note", &[("files", &listed(&gone))]),
                        TEXT.get("bound-code-gone-do").into(),
                    )
                    .excerpt(&statement);
                f.parts = gone.into_iter().cloned().collect();
                out.push((set, f));
            }
            Status::IntentChanged => out.push((
                set,
                new("intent-changed", Severity::Warning)
                    .says(
                        TEXT.fill("bound-changed-note", &[("files", &listed(&row.files))]),
                        TEXT.get("bound-changed-do").into(),
                    )
                    .synced_by(json!({"confirm": [self.wire(set, req)]}))
                    .excerpt(&statement)
                    .part(hash_hex(&statement)),
            )),
            // A row of a deleted requirement goes with the next audit.
            _ => {}
        }
        let failed: Vec<String> = row
            .tests
            .iter()
            .filter(|(_, _, verdict)| verdict == "fail")
            .map(|(path, name, _)| test_label(path, name))
            .collect();
        if !failed.is_empty() && row.status != Status::IntentGone {
            let at = places.first().cloned().unwrap_or_else(|| req.to_string());
            let mut f = new("failing-test", Severity::Error)
                .says(
                    TEXT.fill(
                        "failing-test-note",
                        &[("tests", &listed(&failed)), ("place", &at)],
                    ),
                    TEXT.get("bound-failing-do").into(),
                )
                .excerpt(&statement);
            f.parts = failed.into_iter().collect();
            out.push((set, f));
        }
    }

    // ---- the change's code ----

    // The folders the change added source to that had none before, the topmost ones that
    // hold no mapped file.
    fn new_folders(&self) -> BTreeMap<String, Vec<String>> {
        #[derive(Default)]
        struct Held {
            files: usize,
            added: usize,
            owned: usize,
        }
        let mut held: BTreeMap<&str, Held> = BTreeMap::new();
        for file in self.files.iter().filter(|f| !is_test(f)) {
            let added = self.change.files.get(file) == Some(&How::Added);
            let owned = self.owner(file).is_some();
            for f in folders(file) {
                let h = held.entry(f).or_default();
                h.files += 1;
                h.added += usize::from(added);
                h.owned += usize::from(owned);
            }
        }
        let before: BTreeSet<&str> = self
            .change
            .files
            .iter()
            .filter(|(_, how)| **how == How::Deleted)
            .flat_map(|(path, _)| folders(path))
            .collect();
        let bare = |f: &str| {
            held.get(f)
                .is_some_and(|h| h.added == h.files && h.owned == 0 && !before.contains(f))
        };
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in self.files.iter().filter(|f| !is_test(f)) {
            if let Some(top) = folders(file).take_while(|f| bare(f)).last() {
                out.entry(top.to_string()).or_default().push(file.clone());
            }
        }
        out
    }

    // The document that says who owns each of some files: the one that names the file,
    // else the one that names the nearest folder above it. None when a file has none.
    fn stated_owners(&self, files: &[String]) -> Option<Vec<&Stated>> {
        let mut out: Vec<&Stated> = Vec::new();
        for file in files {
            let nearest = self
                .stated_paths()
                .iter()
                .filter(|s| {
                    s.found.as_deref().is_some_and(|path| {
                        path == file || path.ends_with('/') && file.starts_with(path)
                    })
                })
                .max_by_key(|s| s.found.as_ref().map_or(0, String::len))?;
            if !out.iter().any(|s| std::ptr::eq(*s, nearest)) {
                out.push(nearest);
            }
        }
        Some(out).filter(|o| !o.is_empty())
    }

    // What a document says some code is for is the first thing to offer.
    fn offer(
        &self,
        f: FollowUp,
        note: String,
        files: &[String],
        otherwise: &str,
        offered: &mut Offered,
    ) -> FollowUp {
        let Some(owners) = self.stated_owners(files) else {
            return f.says(note, TEXT.get(otherwise).into());
        };
        let mut paths: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for s in &owners {
            let path = s.found.as_deref().unwrap_or_default();
            paths
                .entry(self.wire(s.set, &s.component))
                .or_default()
                .insert(path);
            offered.take(self, s);
        }
        let mut sections: Vec<String> = owners
            .iter()
            .map(|s| place(&s.doc, Some(&s.section)))
            .collect();
        sections.dedup();
        let named = listed(paths.values().flatten());
        let said = [("section", sections[0].as_str()), ("path", &named)];
        let action = match (sections.as_slice(), paths.keys().next()) {
            ([section], Some(owner)) if paths.len() == 1 && owner == section => {
                TEXT.fill("stated-owner-itself-do", &said)
            }
            ([_], Some(owner)) if paths.len() == 1 => {
                TEXT.fill("stated-owner-do", &[said[0], said[1], ("component", owner)])
            }
            _ => TEXT.fill("stated-owners-do", &[("sections", &listed(&sections))]),
        };
        let components: Vec<Value> = paths
            .iter()
            .map(|(component, paths)| json!({"component": component, "paths": paths}))
            .collect();
        f.says(note, action)
            .synced_by(json!({"components": components}))
    }

    fn of_code(&self, out: &mut Vec<(usize, FollowUp)>) -> Offered {
        let mut offered = Offered::default();
        let new = self.new_folders();
        for (folder, files) in &new {
            let linked = files.iter().all(|f| !self.holders_of_file(f).is_empty());
            let severity = if linked {
                Severity::Info
            } else {
                Severity::Warning
            };
            let note = TEXT.fill(
                "unmapped-code-note",
                &[("files", &listed(names_in(folder, files)))],
            );
            let f = FollowUp::new("unmapped-code", severity, folder).about(files.iter().cloned());
            let mut f = self.offer(f, note, files, "unmapped-code-do", &mut offered);
            // A file more in the folder is the same question.
            f.parts = BTreeSet::from([folder.clone()]);
            out.push((0, f));
        }
        let mut loose: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (path, how) in &self.change.files {
            if *how == How::Deleted
                || is_test(path)
                || self.owner(path).is_some()
                || new.keys().any(|f| path.starts_with(&format!("{f}/")))
                || !self.holders_of_file(path).is_empty()
            {
                continue;
            }
            loose.entry(folder(path)).or_default().push(path.clone());
        }
        for (folder, files) in loose {
            let target = if folder.is_empty() { "." } else { folder };
            let note = TEXT.fill(
                "unlinked-change-note",
                &[("files", &listed(names_in(folder, &files)))],
            );
            let f = FollowUp::new("unlinked-change", Severity::Warning, target)
                .about(files.iter().cloned());
            let mut f = self.offer(f, note, &files, "unlinked-change-do", &mut offered);
            f.parts = files.into_iter().collect();
            out.push((0, f));
        }
        offered
    }

    // ---- the change's text ----

    // Whether a section says what a mapped component is, so its mapping covers it.
    fn describes_component(&self, doc: &str, section: &str) -> bool {
        self.components()
            .iter()
            .any(|c| !c.paths.is_empty() && c.stated.iter().any(|(d, s)| d == doc && s == section))
    }

    // The sentences of a section that nothing carries: no link, no ledger row, and no
    // mapped component the section describes.
    pub fn bare_sentences(&self, doc: &str, section: &str, sentences: &[String]) -> Vec<String> {
        let Some(part) = self.docs.get(doc).and_then(|d| d.part(section)) else {
            return Vec::new();
        };
        if sentences.is_empty()
            || self.is_quiet(doc, section)
            || self.describes_component(doc, section)
        {
            return Vec::new();
        }
        let stating: Vec<String> = sentences
            .iter()
            .filter(|s| !only_points(s))
            .cloned()
            .collect();
        self.uncovered(doc, part, &stating)
    }

    fn of_text(&self, offered: &Offered, out: &mut Vec<(usize, FollowUp)>) {
        let mut bare: BTreeMap<&str, Vec<(String, Vec<String>)>> = BTreeMap::new();
        for ((doc, section), added) in &self.change.sections {
            // The mapping somebody already offers would cover it.
            if offered.sections.contains(&(doc.clone(), section.clone())) {
                continue;
            }
            let rest = self.bare_sentences(doc, section, added);
            if !rest.is_empty() {
                bare.entry(doc).or_default().push((section.clone(), rest));
            }
        }
        for (doc, sections) in bare {
            let names = listed(sections.iter().map(|(s, _)| s));
            let mut f = FollowUp::new("unimplemented", Severity::Warning, doc)
                .says(
                    TEXT.fill("unimplemented-note", &[("sections", &names)]),
                    TEXT.get("unimplemented-do").into(),
                )
                .excerpt(&sections[0].1[0]);
            // The whole document's name would put every edit of it in this scope.
            f.about = sections.iter().map(|(s, _)| place(doc, Some(s))).collect();
            f.parts = sections
                .iter()
                .map(|(s, rest)| format!("{s} {}", hash_hex(&rest.join("\n"))))
                .collect();
            out.push((self.home(doc), f));
        }
    }

    // ---- the design ----

    fn of_design(&self, offered: &Offered, out: &mut Vec<(usize, FollowUp)>) {
        self.of_stated_paths(offered, out);
        for c in self.components() {
            if c.lost {
                self.of_lost_component(c, out);
            } else if !c.paths.is_empty() && self.files_of(c).is_empty() {
                let mut f = FollowUp::new("stated-path-missing", Severity::Warning, &c.id)
                    .says(
                        TEXT.fill("mapping-empty-note", &[("paths", &listed(&c.paths))]),
                        TEXT.get("mapping-empty-do").into(),
                    )
                    .about([c.key.clone()])
                    .about(c.stated.iter().map(|(d, s)| place(d, Some(s))));
                // What the change deleted there is why it is empty.
                f = f.about(
                    self.change
                        .files
                        .keys()
                        .filter(|path| c.paths.iter().any(|p| crate::project::glob_match(p, path)))
                        .cloned()
                        .collect::<Vec<_>>(),
                );
                f.parts = c.paths.iter().cloned().collect();
                out.push((c.set, f));
            }
        }
        self.of_unallocated(out);
        self.of_rules(out);
    }

    fn of_lost_component(&self, c: &Component, out: &mut Vec<(usize, FollowUp)>) {
        let mut f = lost_mapping(&self.sets[c.set].store, &c.key, &c.paths);
        if self.files_of(c).is_empty() {
            f.action = TEXT.get("lost-component-empty-do").into();
            f = f.synced_by(json!({"unlink": [self.wire(c.set, &c.key)]}));
        }
        out.push((c.set, f));
    }

    fn of_stated_paths(&self, offered: &Offered, out: &mut Vec<(usize, FollowUp)>) {
        // A document names several paths for one component: one follow-up asks for all.
        let mut open: BTreeMap<(usize, String), Vec<&Stated>> = BTreeMap::new();
        let mut missing: BTreeMap<(usize, String), Vec<&Stated>> = BTreeMap::new();
        for s in self.stated_paths() {
            match &s.found {
                Some(path) if self.confirmed(path) || offered.has(s) => {}
                Some(_) => open
                    .entry((s.set, s.component.clone()))
                    .or_default()
                    .push(s),
                None => missing
                    .entry((s.set, place(&s.doc, Some(&s.section))))
                    .or_default()
                    .push(s),
            }
        }
        for ((set, component), stated) in open {
            let paths: BTreeSet<&str> = stated.iter().filter_map(|s| s.found.as_deref()).collect();
            let sections: BTreeSet<String> = stated
                .iter()
                .map(|s| place(&s.doc, Some(&s.section)))
                .collect();
            let mut f = FollowUp::new("unmapped-component", Severity::Info, &component)
                .says(
                    TEXT.fill(
                        "unmapped-component-note",
                        &[("sections", &listed(&sections)), ("paths", &listed(&paths))],
                    ),
                    TEXT.fill(
                        "unmapped-component-do",
                        &[
                            ("component", &self.wire(set, &component)),
                            (
                                "paths",
                                &paths.iter().copied().collect::<Vec<_>>().join(", "),
                            ),
                        ],
                    ),
                )
                .synced_by(json!({"components": [
                    {"component": self.wire(set, &component), "paths": paths},
                ]}))
                .excerpt(&stated[0].sentence)
                .about(sections)
                .about(paths.iter().copied());
            f.parts = paths.into_iter().map(str::to_string).collect();
            out.push((set, f));
        }
        for ((set, section), stated) in missing {
            let spans: BTreeSet<&str> = stated.iter().map(|s| s.span.as_str()).collect();
            let near = self.nearest_path(&stated[0].span);
            let mut f = FollowUp::new("stated-path-missing", Severity::Warning, &section)
                .says(
                    TEXT.fill("stated-path-missing-note", &[("paths", &listed(&spans))]),
                    match &near {
                        Some(path) => TEXT.fill("stated-path-missing-near-do", &[("path", path)]),
                        None => TEXT.get("stated-path-missing-do").into(),
                    },
                )
                .excerpt(&stated[0].sentence);
            f.parts = spans.into_iter().map(str::to_string).collect();
            out.push((set, f));
        }
    }

    // The changed sections whose requirements no mapped component carries, in a project
    // that maps components.
    fn of_unallocated(&self, out: &mut Vec<(usize, FollowUp)>) {
        if self.components().iter().all(|c| c.lost) {
            return;
        }
        for (doc, section) in self.change.sections.keys() {
            let stated = self.requirements_at(doc, section);
            if stated.is_empty() || self.is_quiet(doc, section) {
                continue;
            }
            let reached = stated.iter().any(|(set, req)| {
                self.sets[*set]
                    .store
                    .graph
                    .requirements
                    .get(req)
                    .is_some_and(|r| {
                        r.entities
                            .iter()
                            .any(|e| self.mapped_above(*set, e).is_some())
                    })
            });
            let linked = self.holders_at(doc, section).iter().any(|h| match h {
                Holder::Link(set, id) => self.sets[*set].links[id].implements(),
                Holder::Row(..) => true,
            });
            if reached || linked {
                continue;
            }
            let set = stated[0].0;
            let names: BTreeSet<&str> = stated
                .iter()
                .filter(|(s, _)| *s == set)
                .filter_map(|(_, req)| self.sets[set].store.graph.requirements.get(req))
                .flat_map(|r| &r.entities)
                .filter_map(|e| self.sets[set].store.graph.entities.get(e))
                .map(|e| e.name.as_str())
                .collect();
            let at = place(doc, Some(section));
            let mut f = FollowUp::new("unallocated-intent", Severity::Info, &at).says(
                TEXT.fill("unallocated-note", &[("entities", &listed(&names))]),
                TEXT.get("unallocated-do").into(),
            );
            f.parts = stated.iter().map(|(_, req)| req.clone()).collect();
            out.push((set, f));
        }
    }

    fn of_rules(&self, out: &mut Vec<(usize, FollowUp)>) {
        let find = |key: &str| self.components().iter().find(|c| c.key == key);
        for rule in self.denied() {
            let (Some(from), Some(to)) = (find(&rule.from), find(&rule.to)) else {
                continue;
            };
            let mut seen: BTreeSet<String> = BTreeSet::new();
            for (file, line, text) in self.violations(from, to) {
                if !seen.insert(file.clone()) {
                    continue;
                }
                let target = format!("{file}:{}", crate::ids::slug(&to.name));
                let mut f = FollowUp::new("dependency-rule", Severity::Warning, &target)
                    .says(
                        TEXT.fill(
                            "dependency-rule-note",
                            &[
                                ("line", &line.to_string()),
                                ("to", &to.name),
                                ("stated", &self.wire(from.set, &rule.stated)),
                                ("rule", &crate::llm::truncate(&rule.rule, 160)),
                            ],
                        ),
                        TEXT.get("dependency-rule-do").into(),
                    )
                    .excerpt(&text)
                    .about([file.clone()])
                    .about(rule.about.iter().cloned());
                f.target = file;
                f.parts = BTreeSet::from([rule.rule.clone(), text]);
                out.push((from.set, f));
            }
        }
    }

    // ---- lists ----

    // Whether a follow-up concerns a document, a section, a file, a folder, or a node.
    pub fn concerns(f: &FollowUp, scope: &str) -> bool {
        let scope = scope.trim_end_matches('/');
        f.about.iter().any(|what| {
            what == scope
                || what.strip_prefix(scope).is_some_and(|rest| {
                    rest.starts_with('/') || (rest.starts_with('#') && !scope.contains('#'))
                })
                // What stands for a whole document concerns each of its sections.
                || what
                    .strip_suffix('#')
                    .is_some_and(|doc| scope.split('#').next() == Some(doc))
        })
    }

    // One follow-up as a reply shows it. With several sets its ids carry their set.
    pub fn show(&self, item: &Item) -> Value {
        let store = &self.sets[item.set].store;
        let mut v = followups::spelled_out(store, &item.f).brief();
        if item.before {
            v["before"] = json!(true);
        }
        if self.several() {
            v["id"] = json!(self.wire_id(item));
            v["setId"] = json!(self.sets[item.set].id);
        }
        v
    }

    pub fn wire_id(&self, item: &Item) -> String {
        match item.f.id.strip_prefix("f:").and_then(|r| r.split_once(':')) {
            Some((kind, target)) => format!("f:{kind}:{}", self.wire(item.set, target)),
            None => self.wire(item.set, &item.f.id),
        }
    }

    // The counts of a list, its first items, and how many it leaves out.
    pub fn digest(&self, items: &[&Item]) -> Value {
        let top = crate::limits::FOLLOW_UPS_IN_REPLY;
        let mut v = json!({
            "counts": counts(items),
            "top": items.iter().take(top).map(|i| self.show(i)).collect::<Vec<_>>(),
        });
        if items.len() > top {
            v["more"] = json!(items.len() - top);
        }
        v
    }
}

// The links and mappings of a set that stand on a node its graph no longer has, as an
// edit's reply names them: under the ids `World::open` gives them, and without a look at
// the files. Mirrors docs/compiler/follow-ups.md#edit-replies.
pub fn orphans(store: &crate::store::Store) -> Vec<FollowUp> {
    let mut out = Vec::new();
    for (id, link) in &items::load_links(&store.out).0 {
        let Some(req) = link.requirement.as_deref().filter(|_| link.implements()) else {
            continue;
        };
        if store.graph.requirements.contains_key(store.resolve_id(req)) {
            continue;
        }
        out.push(lost_link(store, id, link).about([req.to_string()]));
    }
    for (key, mapping) in &items::load_mappings(&store.out).0 {
        if key.starts_with("ent:") && !store.graph.entities.contains_key(store.resolve_id(key)) {
            out.push(lost_mapping(store, key, &mapping.paths));
        }
    }
    out
}

// The files a link names, else its tests.
fn files_named(link: &Link) -> String {
    listed(if link.files.is_empty() {
        link.paths()
    } else {
        link.files.keys().map(String::as_str).collect()
    })
}

fn lost_link(store: &crate::store::Store, id: &str, link: &Link) -> FollowUp {
    FollowUp::new("intent-gone", Severity::Error, id)
        .says(
            TEXT.fill(
                "intent-gone-note",
                &[
                    ("place", &named_anchor(store, link)),
                    ("files", &files_named(link)),
                ],
            ),
            TEXT.get("intent-gone-do").into(),
        )
        .part(link.anchor().label())
}

fn lost_mapping(store: &crate::store::Store, key: &str, paths: &[String]) -> FollowUp {
    let named = match store.epitaph(key) {
        Some(t) if !t.name.is_empty() => {
            TEXT.fill("gone-requirement", &[("id", key), ("name", &t.name)])
        }
        _ => key.to_string(),
    };
    let mut f = FollowUp::new("dangling-reference", Severity::Error, key).says(
        TEXT.fill(
            "lost-component-note",
            &[("component", &named), ("paths", &listed(paths))],
        ),
        TEXT.get("lost-component-do").into(),
    );
    f.parts = paths.iter().cloned().collect();
    f
}

// An anchor that is gone, with what the graph remembers of it.
fn named_anchor(store: &crate::store::Store, link: &Link) -> String {
    match link.anchor() {
        Anchor::Requirement(id) => match store.epitaph(&id) {
            Some(t) if !t.name.is_empty() => TEXT.fill(
                "gone-requirement",
                &[("id", &id), ("name", &crate::llm::truncate(&t.name, 120))],
            ),
            _ => id,
        },
        anchor => anchor.label(),
    }
}

// The mappings the follow-ups about new code already offer, so nothing else repeats them.
#[derive(Default)]
struct Offered {
    // By set, component, and path.
    mappings: BTreeSet<(usize, String, String)>,
    // The sections such a mapping would cover.
    sections: BTreeSet<(String, String)>,
}

impl Offered {
    fn key(s: &Stated) -> (usize, String, String) {
        (
            s.set,
            s.component.clone(),
            s.found.clone().unwrap_or_default(),
        )
    }

    fn has(&self, s: &Stated) -> bool {
        self.mappings.contains(&Self::key(s))
    }

    fn take(&mut self, world: &World, s: &Stated) {
        self.mappings.insert(Self::key(s));
        let title = world.docs[&s.doc]
            .part(&s.section)
            .map_or("", |p| p.title.as_str());
        let named = world.entity_named(s.set, title).as_deref() == Some(s.component.as_str());
        if named || s.component == place(&s.doc, Some(&s.section)) {
            self.sections.insert((s.doc.clone(), s.section.clone()));
        }
    }
}

// Whether a sentence only sends the reader somewhere else, e.g. "See [receipts](r.md)."
// It states nothing to implement.
fn only_points(sentence: &str) -> bool {
    let mut rest = String::new();
    let mut links = 0;
    let mut text = sentence;
    while let Some((before, after)) = text.split_once('[') {
        let Some((_, target)) = after.split_once("](") else {
            break;
        };
        let Some((_, after)) = target.split_once(')') else {
            break;
        };
        rest.push_str(before);
        rest.push(' ');
        links += 1;
        text = after;
    }
    rest.push_str(text);
    let words: Vec<String> = rest
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let sends = words.first().is_some_and(|w| w == "see") && words.len() <= 12;
    sends || (links > 0 && words.len() <= 2)
}

// One target can be open under one kind for two reasons, e.g. a component whose mapping
// matches nothing and whose stated path is missing. The first says it for both.
fn joined(found: Vec<(usize, FollowUp)>) -> Vec<(usize, FollowUp)> {
    let mut places: HashMap<(usize, String), usize> = HashMap::new();
    let mut out: Vec<(usize, FollowUp)> = Vec::with_capacity(found.len());
    for (set, f) in found {
        match places.entry((set, f.id.clone())) {
            Entry::Occupied(held) => {
                let held = &mut out[*held.get()].1;
                held.about.extend(f.about);
                held.parts.extend(f.parts);
            }
            Entry::Vacant(free) => {
                free.insert(out.len());
                out.push((set, f));
            }
        }
    }
    out
}

// How many items each severity has. The ones that were open before the change are none
// of its doing, so they count apart.
pub fn counts(items: &[&Item]) -> Value {
    let mut v = json!({});
    for s in Severity::ALL {
        let own = items.iter().filter(|i| i.f.severity == s && !i.before);
        v[s.name()] = json!(own.count());
    }
    let before = items.iter().filter(|i| i.before).count();
    if before > 0 {
        v["before"] = json!(before);
    }
    v
}

// Files by their names inside a folder, so a note stays short.
fn names_in(folder: &str, files: &[String]) -> Vec<String> {
    files
        .iter()
        .map(|f| {
            f.strip_prefix(folder)
                .map(|rest| rest.trim_start_matches('/'))
                .unwrap_or(f)
                .to_string()
        })
        .collect()
}

pub fn test_label(path: &str, name: &str) -> String {
    if name.is_empty() {
        path.to_string()
    } else {
        format!("{path}::{name}")
    }
}
