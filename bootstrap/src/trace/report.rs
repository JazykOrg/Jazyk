// What the change and the project left open between the documents and the code, beside
// what the graph itself holds broken. Mirrors docs/compiler/follow-ups.md#catalog.
use super::change::How;
use super::components::{Component, Stated};
use super::files::{folder, folders, is_test, nearest};
use super::items::{place, Anchor, Link};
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

// One follow-up in its project: the set whose folder keeps its dismissal, and whether the
// change touched what it is about.
#[derive(Clone, Debug)]
pub struct Item {
    pub set: usize,
    pub change: bool,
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
    // Every follow-up nobody accepted: the change's before the rest, the most severe
    // first. Mirrors docs/compiler/follow-ups.md#reading-follow-ups.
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
            .map(|(set, f)| Item {
                change: self.is_of_change(&f),
                set,
                f,
            })
            .collect();
        items.sort_by(|a, b| {
            (!a.change, a.f.severity, &a.f.kind, &a.f.id, a.set).cmp(&(
                !b.change,
                b.f.severity,
                &b.f.kind,
                &b.f.id,
                b.set,
            ))
        });
        items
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
        self.of_links(&mut out);
        self.of_rows(&mut out);
        self.of_code(&mut out);
        self.of_text(&mut out);
        self.of_design(&mut out);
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
            let files = listed(if link.files.is_empty() {
                link.paths()
            } else {
                link.files.keys().map(String::as_str).collect()
            });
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
                    let was = self.named_anchor(set, link);
                    out.push((
                        set,
                        new("intent-gone", Severity::Error)
                            .says(
                                TEXT.fill(
                                    "intent-gone-note",
                                    &[("place", &was), ("files", &files)],
                                ),
                                TEXT.get("intent-gone-do").into(),
                            )
                            .excerpt(quote)
                            .part(link.anchor().label()),
                    ));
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
                out.push((set, f));
            }
            if state.intent == Intent::Changed && link.implements() {
                out.push((set, self.intent_changed(link, &state, new, &files, &at)));
            }
            let failed: Vec<String> = link
                .tests
                .iter()
                .filter(|t| t.result.as_deref() == Some("fail"))
                .map(|t| test_label(&t.path, t.name.as_deref().unwrap_or_default()))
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

    // An anchor that is gone, with what the graph remembers of it.
    fn named_anchor(&self, set: usize, link: &Link) -> String {
        match link.anchor() {
            Anchor::Requirement(id) => match self.sets[set].store.epitaph(&id) {
                Some(t) if !t.name.is_empty() => TEXT.fill(
                    "gone-requirement",
                    &[("id", &id), ("name", &crate::llm::truncate(&t.name, 120))],
                ),
                _ => id,
            },
            anchor => anchor.label(),
        }
    }

    fn intent_changed(
        &self,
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
            .excerpt(&self.excerpt_at(state))
    }

    pub fn nearest_file(&self, path: &str) -> Option<String> {
        nearest(path, self.files.iter().map(String::as_str))
    }

    // ---- ledger rows ----

    // The requirements a link covers, each with one link that does.
    // Mirrors docs/compiler/trace.md#existing-bindings.
    pub fn linked_requirements(&self) -> BTreeMap<(usize, String), String> {
        let mut out = BTreeMap::new();
        for (set, id, link) in self.links() {
            if !link.implements() {
                continue;
            }
            let state = self.state(set, id, link);
            if !matches!(state.status(), Status::Current | Status::CodeChanged) {
                continue;
            }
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

    // What `bind` and `generate` recorded, until a link says it again.
    fn of_rows(&self, out: &mut Vec<(usize, FollowUp)>) {
        if self.sets.iter().all(|view| view.bound.is_empty()) {
            return;
        }
        let linked = self.linked_requirements();
        for (set, view) in self.sets.iter().enumerate() {
            for row in &view.bound {
                let req = view.store.resolve_id(&row.requirement).to_string();
                if !linked.contains_key(&(set, req.clone())) {
                    self.of_row(set, row, &req, out);
                }
            }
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

    fn of_code(&self, out: &mut Vec<(usize, FollowUp)>) {
        let new = self.new_folders();
        // What a document says a folder is for is the first thing to offer.
        let stated: Vec<Stated> = if self.change.files.is_empty() {
            Vec::new()
        } else {
            self.stated_paths()
        };
        let said_of = |folder: &str| {
            stated
                .iter()
                .filter_map(|s| {
                    let path = s.found.as_deref()?.strip_suffix('/')?;
                    (path == folder || folder.starts_with(&format!("{path}/"))).then_some((path, s))
                })
                .max_by_key(|(path, _)| path.len())
        };
        let offer = |folder: &str, otherwise: &str| {
            let Some((path, s)) = said_of(folder) else {
                return TEXT.get(otherwise).into();
            };
            let (section, path) = (place(&s.doc, Some(&s.section)), format!("{path}/"));
            let said = [("section", section.as_str()), ("path", &path)];
            if s.component == section {
                return TEXT.fill("stated-owner-itself-do", &said);
            }
            let owner = self.wire(s.set, &s.component);
            TEXT.fill(
                "stated-owner-do",
                &[said[0], said[1], ("component", &owner)],
            )
        };
        for (folder, files) in &new {
            let linked = files.iter().all(|f| !self.holders_of_file(f).is_empty());
            let severity = if linked {
                Severity::Info
            } else {
                Severity::Warning
            };
            let mut f = FollowUp::new("unmapped-code", severity, folder)
                .says(
                    TEXT.fill(
                        "unmapped-code-note",
                        &[("files", &listed(names_in(folder, files)))],
                    ),
                    offer(folder, "unmapped-code-do"),
                )
                .about(files.iter().cloned());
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
            let mut f = FollowUp::new("unlinked-change", Severity::Warning, target)
                .says(
                    TEXT.fill(
                        "unlinked-change-note",
                        &[("files", &listed(names_in(folder, &files)))],
                    ),
                    offer(folder, "unlinked-change-do"),
                )
                .about(files.iter().cloned());
            f.parts = files.into_iter().collect();
            out.push((0, f));
        }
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
        self.uncovered(doc, part, sentences)
    }

    fn of_text(&self, out: &mut Vec<(usize, FollowUp)>) {
        let mut bare: BTreeMap<&str, Vec<(String, Vec<String>)>> = BTreeMap::new();
        for ((doc, section), added) in &self.change.sections {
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

    fn of_design(&self, out: &mut Vec<(usize, FollowUp)>) {
        self.of_stated_paths(out);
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
        let named = match self.sets[c.set].store.epitaph(&c.key) {
            Some(t) if !t.name.is_empty() => {
                TEXT.fill("gone-requirement", &[("id", &c.key), ("name", &t.name)])
            }
            _ => c.key.clone(),
        };
        let mut f = FollowUp::new("dangling-reference", Severity::Error, &c.key).says(
            TEXT.fill(
                "lost-component-note",
                &[("component", &named), ("paths", &listed(&c.paths))],
            ),
            TEXT.get("lost-component-do").into(),
        );
        f.parts = c.paths.iter().cloned().collect();
        out.push((c.set, f));
    }

    fn of_stated_paths(&self, out: &mut Vec<(usize, FollowUp)>) {
        // A document names several paths for one component: one follow-up asks for all.
        let mut open: BTreeMap<(usize, String), Vec<Stated>> = BTreeMap::new();
        let mut missing: BTreeMap<(usize, String), Vec<Stated>> = BTreeMap::new();
        for s in self.stated_paths() {
            match &s.found {
                Some(path) if self.confirmed(path) => {}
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
                .excerpt(&stated[0].sentence)
                .about(sections);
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

    // How far the graph is behind the documents, and what waits for whom.
    // Mirrors docs/compiler/follow-ups.md#background.
    pub fn background(&self) -> Value {
        let (mut unextracted, mut judgment, mut restructuring, mut human) = (0, 0, 0, 0);
        for view in &self.sets {
            let store = &view.store;
            unextracted += store
                .docs
                .values()
                .flat_map(|rec| {
                    rec.sections.iter().filter(|(section, s)| {
                        crate::goals::section_has_body(s) && !rec.coverage.contains_key(*section)
                    })
                })
                .count();
            // Nobody compiled the set yet, so its graph holds nothing to judge.
            if store.graph.entities.is_empty() && store.graph.requirements.is_empty() {
                continue;
            }
            let control = crate::control::Control::load(&view.project, view.out());
            let board = crate::board::Board::derive_without_ledger(store, &view.project, &control);
            for goal in &board.goals {
                match crate::goals::tier(&goal.kind) {
                    _ if crate::goals::blocked_on_human(&goal.kind) => human += 1,
                    Some(2 | 3) => judgment += 1,
                    Some(_) if goal.kind == "derive-criteria" => judgment += 1,
                    Some(_) => {}
                    None => restructuring += 1,
                }
            }
        }
        json!({
            "unextracted": unextracted,
            "judgment": judgment,
            "restructuring": restructuring,
            "human": human,
        })
    }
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

pub fn counts(items: &[&Item]) -> Value {
    let mut v = json!({});
    for s in Severity::ALL {
        v[s.name()] = json!(items.iter().filter(|i| i.f.severity == s).count());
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
