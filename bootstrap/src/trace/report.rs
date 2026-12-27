// What the change and the project left open between the documents and the code, beside
// what the graph itself holds broken. Mirrors docs/compiler/follow-ups.md#catalog.
use super::change::{is_under, How};
use super::components::{literal, topmost, Component, Stated};
use super::files::{folder, folders, is_code, is_test, nearest};
use super::items::{self, place, Anchor, Link};
use super::links::{Bound, Holder, Intent, State, Status};
use super::moves::Taken;
use super::world::{Edited, World};
use super::{QUESTION, TEXT};
use crate::followups::{self, Dismissals, FollowUp, Severity};
use crate::model::{hash_hex, split_section_ref};
use crate::project::glob_match;
use serde_json::{json, Value};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

// How many names one note spells out, and how many when each of them has to be read.
const NAMED: usize = 3;
pub(super) const READ: usize = 10;
// The places one line names per edited file.
const PLACES: usize = 3;
// The most files a call offers for the ones that are gone.
const SUCCESSORS: usize = 5;
// The most files a call offers for text nothing implements yet.
const GUESSED: usize = 5;
// The most files a call offers for text that left its link behind.
const LEFT: usize = 10;
// How many passages of a section a ready call quotes. More say that the section is meant.
const PASSAGES: usize = 2;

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
    listed_to(NAMED, names)
}

pub(super) fn listed_to<S: AsRef<str>>(most: usize, names: impl IntoIterator<Item = S>) -> String {
    let names: Vec<S> = names.into_iter().collect();
    let mut out = names
        .iter()
        .take(most)
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > most {
        out = TEXT.fill(
            "and-more",
            &[
                ("named", &out),
                ("count", &(names.len() - most).to_string()),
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
                let untold = self.is_untold(&f);
                let change = untold || self.change.touches(&f.about);
                let own = untold || self.change.touches_itself(&f.about);
                Item {
                    before: change && (!own || self.was_open(&f)),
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
        if f.kind == "broken-link" {
            return self.was_broken(f);
        }
        if self.read_before(f) {
            return true;
        }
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
        let mut out = self.open();
        for (set, f) in &self.accepted {
            if !out.iter().any(|(s, o)| s == set && o.id == f.id) {
                out.push((*set, f.clone()));
            }
        }
        out.into_iter()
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
            let mut findings = followups::findings(&view.store, &broken);
            self.drop_cleared(view, &mut findings);
            findings.iter_mut().for_each(|f| self.miss_its_text(f));
            out.extend(broken.into_iter().chain(findings).map(|f| (i, f)));
        }
        let settled = if self.sets.iter().all(|view| view.bound.is_empty()) {
            BTreeMap::new()
        } else {
            self.linked_requirements()
        };
        self.of_links(&mut out);
        self.name_older(&mut out);
        self.of_rows(&settled, &mut out);
        self.of_edits(&settled, &mut out);
        let offered = self.of_code(&mut out);
        self.of_text(&offered, &mut out);
        self.of_prose(&mut out);
        self.of_design(&offered, &mut out);
        self.of_authority(&mut out);
        joined(out)
    }

    // An open question whose section is gone says so.
    // Mirrors docs/compiler/trace.md#questions-in-sync.
    fn miss_its_text(&self, f: &mut FollowUp) {
        if f.kind != QUESTION || f.answer.is_some() {
            return;
        }
        let Some((doc, section)) = split_section_ref(&f.target) else {
            return;
        };
        let doc = self.path_now(&doc);
        let stands = self.docs.get(doc).is_some_and(|d| d.has(&section));
        if stands || self.went_to(doc, &section).is_some() {
            return;
        }
        let at = place(doc, Some(&section));
        f.note = TEXT.fill(
            "question-gone-note",
            &[("question", &f.note), ("place", &at)],
        );
        f.action = TEXT.fill("question-gone-do", &[("id", &f.id)]);
    }

    // Nobody can tell which edit broke a graph the repository does not hold, or when a
    // test failed, so what is broken there always counts.
    fn is_untold(&self, f: &FollowUp) -> bool {
        match f.kind.as_str() {
            "dangling-reference" => self.change.nodes.is_none(),
            "failing-test" => self.change.records.is_none(),
            // A document that moved took no section away.
            "broken-link" => self.change.diff.moved.contains_key(&f.target),
            _ => false,
        }
    }

    // ---- links ----

    // The text a link stands for, as follow-ups name it: its sections and its requirement.
    fn text_of(&self, set: usize, link: &Link, state: &State) -> Vec<String> {
        // `document#` stands for the whole document.
        let whole =
            |doc: &str, section: Option<&str>| place(doc, Some(section.unwrap_or_default()));
        let mut text = Vec::new();
        match link.anchor() {
            Anchor::Requirement(id) => {
                text.extend(self.places_of(set, &id));
                text.push(self.sets[set].store.resolve_id(&id).to_string());
                text.push(id);
            }
            Anchor::Text { doc, section, .. } => text.push(whole(&doc, section.as_deref())),
        }
        if let Some((doc, section)) = &state.at {
            text.push(whole(doc, section.as_deref()));
        }
        text
    }

    // What a link's follow-ups are about: its text and its files.
    fn about_link(&self, set: usize, link: &Link, state: &State) -> Vec<String> {
        let mut about = self.text_of(set, link, state);
        about.extend(link.paths().into_iter().map(str::to_string));
        about.extend(state.moved.values().cloned());
        about
    }

    // Whether the change edited the text of a link and its code since somebody last looked
    // at both.
    pub fn edited_both(&self, set: usize, link: &Link, state: &State) -> bool {
        self.edited_code(state) && self.change.touches(&self.text_of(set, link, state))
    }

    fn edited_code(&self, state: &State) -> bool {
        let edited = |path: &String| self.change.files.contains_key(path);
        state.changed.iter().any(edited)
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
            let stands = self.locate(&s.doc, &s.section, &s.quote);
            let (doc, section) = stands.unwrap_or_else(|| self.standing(s));
            let at = place(&doc, Some(&section));
            if !out.contains(&at) {
                out.push(at);
            }
        }
        out
    }

    // The first sentence the change wrote where a link stands, else the first one it moved
    // there.
    fn added_at(&self, state: &State) -> Option<String> {
        let (doc, section) = state.at.as_ref()?;
        let here = self.docs.get(doc)?;
        let mut written = here
            .under(section.as_deref())
            .filter_map(|p| self.change.sections.get(&(doc.clone(), p.section.clone())))
            .flatten();
        let mut parts = here.under(section.as_deref());
        let moved = || parts.find_map(|p| Some(self.came(doc, p).first()?.0));
        written.next().or_else(moved).cloned()
    }

    // The same, else the first one that stands there.
    pub fn excerpt_at(&self, state: &State) -> String {
        let first = || {
            let (doc, section) = state.at.as_ref()?;
            let mut parts = self.docs.get(doc)?.under(section.as_deref());
            parts.find_map(|p| p.sentences.first()).cloned()
        };
        self.added_at(state).or_else(first).unwrap_or_default()
    }

    // A confirmation covers older edits of the linked files too. Whoever is asked for one
    // reads them first, and does not learn it from the reply.
    // Mirrors docs/compiler/trace.md#confirming.
    fn name_older(&self, out: &mut [(usize, FollowUp)]) {
        let mut asked: BTreeMap<(usize, String), &mut FollowUp> = (out.iter_mut())
            .filter(|(_, f)| f.kind == "intent-changed" && self.change.touches(&f.about))
            .map(|(set, f)| ((*set, f.target.clone()), f))
            .collect();
        let links = asked.keys().map(|(set, id)| self.drifted(*set, id));
        let older = self.older_edits(links.collect());
        if older.is_empty() {
            return;
        }
        let each = self.each_to_read(&older);
        for (d, read) in older.iter().zip(each) {
            let Some(f) = asked.get_mut(&(d.set, d.id.clone())) else {
                continue;
            };
            f.action = TEXT.fill(
                "older-edits-do",
                &[
                    ("do", &f.action),
                    ("files", &read.files),
                    ("said", &read.said),
                    ("commits", &read.commits),
                    ("paths", &read.paths),
                ],
            );
        }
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
                    // Text and code went together: only the link is left. Code the change
                    // edited may have lost what the text said.
                    let paths = link.paths();
                    let all_gone = paths.iter().all(|p| state.gone.iter().any(|g| g == p));
                    if all_gone || self.edited_code(&state) || !state.gone.is_empty() {
                        let (note, action) = match all_gone {
                            true => ("both-gone-note", "both-gone-do"),
                            false => ("intent-gone-changed-note", "intent-gone-changed-do"),
                        };
                        if all_gone {
                            f.severity = Severity::Info;
                        }
                        let was = named_anchor(store, link);
                        f = f
                            .says(
                                TEXT.fill(note, &[("place", &was), ("files", &files)]),
                                TEXT.get(action).into(),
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
                let f = new("code-gone", Severity::Error);
                out.push((set, self.code_gone(set, id, link, &state, f, &at)));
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
            // Code that is gone is the first question, and its note says that the text
            // changed too.
            if state.intent == Intent::Changed && link.implements() && state.gone.is_empty() {
                let f = self.intent_changed(set, id, link, &state, new, &at);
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
                && link.files.keys().any(|path| is_code(path))
                && state.gone.is_empty()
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

    // Files that are gone, with what stands in for them when the project shows it.
    fn code_gone(
        &self,
        set: usize,
        id: &str,
        link: &Link,
        state: &State,
        f: FollowUp,
        at: &str,
    ) -> FollowUp {
        let mut now: Vec<String> = Vec::new();
        for path in &state.gone {
            for file in self.successors(path) {
                if !now.contains(&file) && !link.paths().contains(&file.as_str()) {
                    now.push(file);
                }
            }
        }
        let note = match state.intent {
            Intent::Changed => "code-gone-changed-note",
            _ => "code-gone-note",
        };
        let left = link
            .paths()
            .iter()
            .any(|p| state.gone.iter().all(|g| g != p));
        let action = match (now.is_empty(), left) {
            (false, _) => {
                let files = listed_to(SUCCESSORS, &now);
                TEXT.fill("code-gone-near-do", &[("files", &files)])
            }
            (true, true) => TEXT.get("code-gone-partly-do").into(),
            (true, false) => TEXT.get("code-gone-do").into(),
        };
        let mut f = f.says(
            TEXT.fill(note, &[("place", at), ("files", &listed(&state.gone))]),
            action,
        );
        f.parts = state.gone.iter().cloned().collect();
        if now.is_empty() {
            return match left {
                true => f.synced_by(json!({"unlink": [{"intent": id, "files": state.gone}]})),
                false => f,
            };
        }
        // A quote that no longer stands there cannot be linked again as it is, and a call
        // for many files would only be a guess.
        let lost = link.quote.is_some() && state.intent == Intent::Changed;
        if lost || now.len() > SUCCESSORS {
            return f;
        }
        let mut item = json!({"intent": self.wire(set, &link.anchor().label())});
        if let Some(quote) = &link.quote {
            item["quote"] = json!(quote);
        }
        item["files"] = json!(now);
        f.synced_by(json!({"links": [item]}))
    }

    fn intent_changed(
        &self,
        set: usize,
        id: &str,
        link: &Link,
        state: &State,
        new: impl Fn(&str, Severity) -> FollowUp,
        at: &str,
    ) -> FollowUp {
        // Both sides moved: whoever changed them has to say that they still agree. An
        // older edit of the code does not answer what the change did to the text, and
        // nobody can tell which of two older edits came last.
        let recent = self.change.touches(&self.text_of(set, link, state));
        let both = if recent {
            self.edited_code(state)
        } else {
            !state.changed.is_empty()
        };
        let gave = self.gave_away(set, link, state).filter(|_| !both);
        let severity = if both && recent || gave.is_some() {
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
        let moved = self.place_before(link).filter(|was| was != at);
        let moved = moved.map(|was| TEXT.fill("moved-place", &[("place", at), ("was", &was)]));
        let at = moved.as_deref().unwrap_or(at);
        let files = files_named(link);
        let changed = [("place", at), ("files", &files)];
        // A sentence that is gone, and the one that reads in its place.
        let lost = match (&link.quote, &link.requirement) {
            (Some(quote), _) => {
                let at = state.at.as_ref();
                let near = at.and_then(|(d, s)| self.nearest_sentence(d, s.as_deref(), quote));
                Some((quote.clone(), near))
            }
            (None, Some(req)) if !self.is_stated(set, req) => {
                let near = self.reads_now(set, req).map(|(_, _, sentence)| sentence);
                let said = self.quotes_of(set, req).into_iter().next();
                Some((said.unwrap_or_default(), near))
            }
            _ => None,
        };
        // Without a sentence in its place there is nothing to confirm. Where the code did not
        // change, the likely step is to change it, unless the text says nothing new.
        let f = match &lost {
            Some((_, None)) => f,
            _ => f.confirmed_by(id, both || gave.is_some()),
        };
        if let Some(to) = gave {
            let to = listed(&to);
            let about = [("place", at), ("to", &to), ("files", &files)];
            return f.says(
                TEXT.fill("gave-away-note", &about),
                TEXT.get("gave-away-do").into(),
            );
        }
        if let Some((quote, near)) = &lost {
            return f
                .says(
                    TEXT.fill("quote-changed-note", &[("place", at)]),
                    match near {
                        Some(sentence) => TEXT.fill(
                            "quote-changed-near-do",
                            &[
                                ("sentence", &crate::llm::truncate(sentence, 240)),
                                ("files", &files),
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
            .excerpt(&self.added_at(state).unwrap_or_default())
    }

    // The place a link names, when the documents no longer have it.
    fn place_before(&self, link: &Link) -> Option<String> {
        let (doc, section) = (link.doc.as_ref()?, link.section.as_ref()?);
        let now = self.path_now(doc);
        let stands = self.docs.get(now).is_some_and(|d| d.has(section));
        (!stands).then(|| place(doc, Some(section)))
    }

    pub fn nearest_file(&self, path: &str) -> Option<String> {
        nearest(path, self.files.iter().map(String::as_str))
    }

    // What stands in for a file or a folder that is gone: the files of the folder a file
    // was split into, the file a folder was joined into, else the one with the nearest
    // name. The change that took it away also brought what replaces it.
    fn successors(&self, path: &str) -> Vec<String> {
        let below = format!("{path}/");
        let went = self
            .change
            .files
            .iter()
            .any(|(f, how)| *how == How::Deleted && (f == path || f.starts_with(&below)));
        let fits: Vec<&String> = self
            .files
            .iter()
            .filter(|f| is_test(f) == is_test(path))
            .filter(|f| !went || self.change.files.get(*f) == Some(&How::Added))
            .collect();
        let (split, joined) = match path.rsplit_once('.').filter(|(_, ext)| !ext.contains('/')) {
            Some((stem, _)) => (format!("{stem}/"), format!("{}.", folder(path))),
            None => (below, format!("{path}.")),
        };
        let within: Vec<String> = fits
            .iter()
            .filter(|f| f.starts_with(&split))
            .map(|f| f.to_string())
            .collect();
        if !within.is_empty() {
            return within;
        }
        let whole = fits.iter().find(|f| {
            f.strip_prefix(&joined)
                .is_some_and(|ext| !ext.contains(['/', '.']))
        });
        match whole {
            Some(file) => vec![file.to_string()],
            None => nearest(path, fits.iter().map(|f| f.as_str()))
                .into_iter()
                .collect(),
        }
    }

    // The path that stands in for one of a mapping that matches nothing any more. Git may
    // have seen its files move. Of a file that was split into a folder it saw one part.
    fn stand_in(&self, pattern: &str) -> Option<String> {
        let mut now: Vec<String> = self
            .change
            .diff
            .moved
            .iter()
            .filter(|(from, to)| glob_match(pattern, from) && self.files.contains(*to))
            .map(|(_, to)| to.clone())
            .collect();
        let parts = self.successors(literal(pattern).trim_matches('/'));
        if now.iter().all(|f| parts.contains(f)) {
            now = parts;
        }
        let path = match now.as_slice() {
            [] => return None,
            [one] => one.clone(),
            [first, ..] => {
                let shared = folders(first)
                    .find(|top| now.iter().all(|f| f.starts_with(&format!("{top}/"))))?;
                format!("{shared}/")
            }
        };
        (!self.confirmed(&path)).then_some(path)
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

    // Whether the code of a row moved with its text: in the change when that touched the
    // text, else since the ledger recorded both.
    fn is_followed(&self, set: usize, row: &Bound, req: &str) -> bool {
        if self.change.touches(&self.places_of(set, req)) {
            row.files.iter().any(|f| self.change.files.contains_key(f))
        } else {
            row.edited
        }
    }

    // Whether a link at the text of a row's requirement names its code too, so the link's
    // own follow-up says what is open.
    fn is_repeated(&self, set: usize, row: &Bound, req: &str) -> bool {
        let now = self.reads_now(set, req);
        let r = self.sets[set].store.graph.requirements.get(req);
        let mut places: Vec<(String, String)> = r
            .into_iter()
            .flat_map(|r| &r.sources)
            .map(|s| {
                self.locate(&s.doc, &s.section, &s.quote)
                    .unwrap_or_else(|| self.standing(s))
            })
            .collect();
        places.extend(
            now.iter()
                .map(|(doc, section, _)| (doc.clone(), section.clone())),
        );
        let quotes = self.quotes_of(set, req);
        let says = |holder: &Holder| {
            let Holder::Link(set, id) = holder else {
                return false;
            };
            let link = &self.sets[*set].links[id];
            let text = match (&link.requirement, &link.quote) {
                (Some(_), _) => false,
                (None, None) => true,
                (None, Some(q)) => match &now {
                    Some((_, _, sentence)) => super::links::overlap(q, sentence),
                    // It can stand on a later wording than the graph.
                    None => quotes.iter().any(|s| super::links::resembles(q, s)),
                },
            };
            text && link
                .paths()
                .iter()
                .any(|p| row.files.iter().any(|f| f == p) || row.tests.iter().any(|t| t.path == *p))
        };
        places
            .iter()
            .any(|(doc, section)| self.holders_at(doc, section).iter().any(says))
    }

    // Whether nothing is left to say about a row: a link repeats it, or its text is gone
    // and its code followed. The next compile drops the second.
    pub fn is_spent(&self, set: usize, row: &Bound, req: &str) -> bool {
        match row.status {
            Status::IntentGone => {
                !self.sets[set].store.graph.requirements.contains_key(req)
                    || self.is_followed(set, row, req)
                    || row.files.iter().all(|f| !self.exists(f))
                    || self.is_repeated(set, row, req)
            }
            Status::IntentChanged | Status::CodeGone => self.is_repeated(set, row, req),
            _ => false,
        }
    }

    fn rows_where(&self, fits: impl Fn(usize, &Bound, &str) -> bool) -> Vec<(usize, usize)> {
        if self.sets.iter().all(|view| view.bound.is_empty()) {
            return Vec::new();
        }
        let settled = self.linked_requirements();
        self.lone_rows(&settled)
            .filter(|(set, _, row, req)| fits(*set, row, req))
            .map(|(set, n, _, _)| (set, n))
            .collect()
    }

    // The rows whose text and code the change both edited, and the ones whose files only
    // moved.
    pub fn rows_worked_on(&self) -> Vec<(usize, usize)> {
        self.rows_where(|set, row, req| match row.status {
            Status::IntentChanged => {
                self.change.touches(&self.places_of(set, req))
                    && self.is_followed(set, row, req)
                    && !self.is_repeated(set, row, req)
            }
            Status::Current | Status::CodeChanged => row.moved,
            _ => false,
        })
    }

    // The rows one `intent-changed` speaks for.
    pub fn rows_changed_at(&self, target: &str) -> Vec<(usize, usize)> {
        self.rows_where(|set, row, req| {
            row.status == Status::IntentChanged
                && self.place_of_row(set, req).1 == target
                && !self.is_spent(set, row, req)
        })
    }

    // Where a follow-up about a row goes: its set and its section. That is where its
    // sentence reads now, else where the graph remembers it. Without a sentence it is the
    // requirement.
    fn place_of_row(&self, set: usize, req: &str) -> (usize, String) {
        if let Some((doc, section, _)) = self.reads_now(set, req) {
            return (self.home(&doc), place(&doc, Some(&section)));
        }
        match self.places_of(set, req).into_iter().next() {
            Some(at) => (self.home(at.split('#').next().unwrap_or_default()), at),
            None => (set, req.to_string()),
        }
    }

    // What `bind` and `generate` recorded, until a link says it again. A section can hold
    // many bound requirements and a file can serve many, so one follow-up speaks for all.
    // Mirrors docs/compiler/trace.md#existing-bindings.
    fn of_rows(
        &self,
        settled: &BTreeMap<(usize, String), String>,
        out: &mut Vec<(usize, FollowUp)>,
    ) {
        let mut open: BTreeMap<(Open, usize, String), Rows> = BTreeMap::new();
        for (set, _, row, req) in self.lone_rows(settled) {
            let failed: Vec<String> = row
                .tests
                .iter()
                .filter(|t| t.verdict == "fail")
                .map(|t| test_label(&t.path, &t.name))
                .collect();
            if matches!(row.status, Status::Current | Status::CodeChanged) && failed.is_empty() {
                continue;
            }
            let spent = self.is_spent(set, row, &req);
            let (home, at) = self.place_of_row(set, &req);
            let r = self.sets[set].store.graph.requirements.get(&req);
            let mut said = r.map(|r| r.statement.clone()).unwrap_or_default();
            let mut note = |why: Open, home: usize, at: &str, said: &str, files: &[String]| {
                let held = open.entry((why, home, at.to_string())).or_default();
                held.count += 1;
                held.files.extend(files.iter().cloned());
                held.places.extend(self.places_of(set, &req));
                held.reqs.insert(req.clone());
                held.parts.insert(format!("{req} {}", hash_hex(said)));
                if held.excerpt.is_empty() {
                    held.excerpt = said.to_string();
                }
            };
            match row.status {
                _ if spent => {}
                Status::CodeGone => {
                    let tests = row.tests.iter().map(|t| &t.path);
                    let gone: BTreeSet<&String> = row
                        .files
                        .iter()
                        .chain(tests)
                        .filter(|p| !self.exists(p))
                        .collect();
                    for path in gone {
                        note(Open::CodeGone, 0, path, &said, &[]);
                    }
                }
                Status::IntentChanged => {
                    // The graph still holds the old sentence.
                    if let Some((_, _, now)) = self.reads_now(set, &req) {
                        said = now;
                    }
                    let why = match self.is_followed(set, row, &req) {
                        true => Open::BothChanged,
                        false => Open::TextChanged,
                    };
                    note(why, home, &at, &said, &row.files);
                }
                Status::IntentGone => note(Open::TextGone, home, &at, &said, &row.files),
                _ => {}
            }
            if !failed.is_empty() && row.status != Status::IntentGone {
                note(Open::Failed, home, &at, &said, &failed);
            }
        }
        // A section says once that its text changed, whatever became of the code.
        let (followed, mut open): (BTreeMap<_, _>, BTreeMap<_, _>) = open
            .into_iter()
            .partition(|((why, _, _), _)| *why == Open::BothChanged);
        for ((_, home, at), rows) in followed {
            match open.get_mut(&(Open::TextChanged, home, at.clone())) {
                Some(waiting) => {
                    waiting.places.extend(rows.places);
                    waiting.reqs.extend(rows.reqs);
                    waiting.parts.extend(rows.parts);
                }
                None => {
                    open.insert((Open::BothChanged, home, at), rows);
                }
            }
        }
        for ((why, home, at), rows) in open {
            out.push((home, self.of_bound(why, home, &at, rows)));
        }
    }

    fn of_bound(&self, why: Open, home: usize, at: &str, rows: Rows) -> FollowUp {
        let files = listed(&rows.files);
        let count = rows.count.to_string();
        let changed = [("count", count.as_str()), ("files", &files)];
        let new = |kind: &str, severity: Severity| {
            FollowUp::new(kind, severity, at)
                .about(rows.places.iter().cloned())
                .about(rows.reqs.iter().cloned())
        };
        // Nobody can tell which of two edits before the change came last.
        let both = match self.change.touches(&rows.places) {
            true => Severity::Info,
            false => Severity::Warning,
        };
        let mut f = match why {
            Open::TextChanged => new("intent-changed", Severity::Warning)
                .says(
                    TEXT.fill("bound-changed-note", &changed),
                    TEXT.get("bound-changed-do").into(),
                )
                .about(rows.files.iter().cloned()),
            Open::BothChanged => new("intent-changed", both)
                .says(
                    TEXT.fill("bound-changed-both-note", &changed),
                    TEXT.get("intent-changed-both-do").into(),
                )
                .about(rows.files.iter().cloned()),
            Open::TextGone => new("intent-gone", Severity::Error)
                .says(
                    TEXT.fill("bound-gone-note", &[("files", &files)]),
                    TEXT.get("bound-gone-do").into(),
                )
                .about(rows.files.iter().cloned()),
            Open::Failed => new("failing-test", Severity::Error)
                .says(
                    TEXT.fill("failing-test-note", &[("tests", &files), ("place", at)]),
                    TEXT.get("bound-failing-do").into(),
                )
                .about(rows.files.iter().map(|test| {
                    let path = test
                        .split_once("::")
                        .map_or(test.as_str(), |(path, _)| path);
                    path.to_string()
                })),
            Open::CodeGone => {
                let near = self.successors(at);
                let f = new("code-gone", Severity::Error).says(
                    TEXT.fill("bound-code-gone-note", &[("places", &listed(&rows.places))]),
                    if near.is_empty() {
                        TEXT.get("bound-code-gone-do").into()
                    } else {
                        let files = listed_to(SUCCESSORS, &near);
                        TEXT.fill("bound-code-gone-near-do", &[("files", &files)])
                    },
                );
                // A call for many sections or many files would only be a guess.
                let sure = (1..=SUCCESSORS).contains(&near.len()) && rows.places.len() <= NAMED;
                let links = rows.places.iter();
                let links = links.map(|at| json!({"intent": at, "files": near}));
                match sure {
                    true => f.synced_by(json!({"links": links.collect::<Vec<_>>()})),
                    false => f,
                }
            }
        };
        if matches!(why, Open::TextChanged | Open::BothChanged) {
            let what = match at.contains('#') {
                true => f.id.clone(),
                false => self.wire(home, at),
            };
            f = f.confirmed_by(&what, why == Open::BothChanged);
        }
        f.parts = match why {
            Open::Failed => rows.files,
            _ => rows.parts,
        };
        f.excerpt(&rows.excerpt)
    }

    // ---- edited code ----

    // Whether the change edited a source file. Editing a test says nothing about the code.
    pub fn is_edited(&self, path: &str) -> bool {
        !is_test(path) && matches!(self.change.files.get(path), Some(How::Added | How::Edited))
    }

    // One note per edited file: what else it implements, and the tests of that. Nobody has
    // to answer it. Mirrors docs/compiler/trace.md#status.
    fn of_edits(
        &self,
        settled: &BTreeMap<(usize, String), String>,
        out: &mut Vec<(usize, FollowUp)>,
    ) {
        #[derive(Default)]
        struct Found {
            // Each place with the number of files that implement it.
            places: BTreeMap<String, usize>,
            tests: BTreeSet<String>,
            ids: BTreeSet<String>,
        }
        let mut edited: BTreeMap<String, Found> = BTreeMap::new();
        let mut note = |path: &str, at: &str, files: usize, tests: &[String], id: &str| {
            let held = edited.entry(path.to_string()).or_default();
            let least = held.places.entry(at.to_string()).or_insert(files);
            *least = files.min(*least);
            held.tests.extend(tests.iter().cloned());
            held.ids.insert(id.to_string());
        };
        for (set, id, link) in self.links() {
            let state = self.state(set, id, link);
            if !link.implements() || state.status() != Status::CodeChanged {
                continue;
            }
            let at = state.place().unwrap_or_else(|| link.anchor().label());
            let tests: Vec<String> = link
                .tests
                .iter()
                .map(|t| state.now(&t.path).to_string())
                .collect();
            for path in state.changed.iter().filter(|p| self.is_edited(p)) {
                note(path, &at, link.files.len(), &tests, id);
            }
        }
        for (set, _, row, _) in self.lone_rows(settled) {
            if row.status != Status::CodeChanged {
                continue;
            }
            let places = self.places_of(set, &row.requirement);
            let at = places
                .first()
                .cloned()
                .unwrap_or_else(|| self.wire(set, &row.requirement));
            let tests: Vec<String> = row.tests.iter().map(|t| t.path.clone()).collect();
            for path in row.files.iter().filter(|p| self.is_edited(p)) {
                note(path, &at, row.files.len(), &tests, &row.requirement);
            }
        }
        let mut known = self.edited.borrow_mut();
        known.clear();
        for (path, held) in edited {
            // What few files implement is what one of them is most likely about.
            let mut places: Vec<(String, usize)> = held.places.into_iter().collect();
            places.sort_by(|(a, m), (b, n)| (m, a).cmp(&(n, b)));
            let places: Vec<String> = places.into_iter().map(|(at, _)| at).collect();
            let listed = listed_to(READ, &places);
            out.push((
                0,
                FollowUp::new("code-changed", Severity::Info, &path)
                    .says(
                        TEXT.fill("code-changed-note", &[("places", &listed)]),
                        read_again(&held.tests),
                    )
                    .part(self.hash_of(&path).unwrap_or_default())
                    .about(places.iter().cloned())
                    .about(held.ids),
            ));
            let tests = held.tests;
            known.insert(path, Edited { places, tests });
        }
    }

    // Several edited files as one entry of a reply: none of them asks for anything.
    fn show_edited(&self, items: &[&Item]) -> Value {
        let known = self.edited.borrow();
        let mut tests: BTreeSet<String> = BTreeSet::new();
        let mut files = Vec::new();
        for path in items.iter().map(|i| &i.f.target) {
            let Some(held) = known.get(path) else {
                continue;
            };
            tests.extend(held.tests.iter().cloned());
            let places = listed_to(PLACES, &held.places);
            let about = [("path", path.as_str()), ("places", &places)];
            files.push(TEXT.fill("code-changed-one-of-many", &about));
        }
        let mut f = FollowUp::new("code-changed", Severity::Info, "").says(
            TEXT.fill("code-changed-many-note", &[("files", &listed(&files))]),
            read_again(&tests),
        );
        f.id = "f:code-changed".into();
        f.brief()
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
        paths.values_mut().for_each(topmost);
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
    pub(super) fn describes_component(&self, doc: &str, section: &str) -> bool {
        self.components().iter().any(|c| c.covers(doc, section))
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

    // The changed sections of each document that say something nothing carries, and what.
    fn bare_text(&self, offered: &Offered) -> BTreeMap<&str, Bare<'_>> {
        let mut bare: BTreeMap<&str, Bare> = BTreeMap::new();
        for ((doc, section), added) in &self.change.sections {
            // The mapping somebody already offers would cover it.
            if offered.sections.contains(&(doc.clone(), section.clone()))
                || self.only_introduces(doc, section)
            {
                continue;
            }
            let rest = self.bare_sentences(doc, section, added);
            if !rest.is_empty() {
                bare.entry(doc).or_default().push((section, rest));
            }
        }
        bare
    }

    // The same as follow-ups that name only what they are about.
    pub(super) fn unimplemented(&self) -> Vec<(usize, FollowUp)> {
        let offered = Offered::default();
        let bare = self.bare_text(&offered);
        let mut out = Vec::new();
        self.of_taken(&offered, &bare, &mut out);
        out.extend(bare.into_iter().map(|(doc, sections)| {
            let f = FollowUp::new("unimplemented", Severity::Warning, doc);
            (self.home(doc), about_text(f, doc, &sections))
        }));
        out
    }

    // The changed sections that say nothing new, and hold text of a linked one that no
    // link covers here. Mirrors docs/compiler/trace.md#sync.
    fn of_taken(
        &self,
        offered: &Offered,
        bare: &BTreeMap<&str, Bare>,
        out: &mut Vec<(usize, FollowUp)>,
    ) {
        for at in self.change.sections.keys() {
            let (doc, section) = (at.0.as_str(), at.1.as_str());
            let new = bare.get(doc);
            let new = new.is_some_and(|all| all.iter().any(|(s, _)| *s == section));
            if new || offered.sections.contains(at) || self.only_introduces(doc, section) {
                continue;
            }
            let Some(part) = self.docs[doc].part(section) else {
                continue;
            };
            let taken = self.took_over(doc, part);
            let rest = self.bare_sentences(doc, section, &taken.sentences);
            if !rest.is_empty() {
                out.push((self.home(doc), self.left_behind(doc, section, taken, rest)));
            }
        }
    }

    fn left_behind(&self, doc: &str, section: &str, taken: Taken, rest: Vec<String>) -> FollowUp {
        let at = place(doc, Some(section));
        let files = self.files_of_links(&taken.links);
        let action = match files.len() {
            0 => "unimplemented-do",
            1..=LEFT => "took-over-do",
            _ => "took-over-many-do",
        };
        let from = listed(&taken.from);
        let mut f = FollowUp::new("unimplemented", Severity::Info, &at)
            .says(
                TEXT.fill("took-over-note", &[("place", &at), ("from", &from)]),
                TEXT.get(action).into(),
            )
            .excerpt(&rest[0]);
        if (1..=LEFT).contains(&files.len()) {
            let links = match self.passages(doc, section, &rest) {
                Some(quotes) => (quotes.iter())
                    .map(|quote| json!({"intent": at, "quote": quote, "files": files}))
                    .collect(),
                None => vec![json!({"intent": at, "files": files})],
            };
            f = f.synced_by(json!({ "links": links }));
        }
        about_text(f, doc, &vec![(section, rest)])
    }

    fn of_text(&self, offered: &Offered, out: &mut Vec<(usize, FollowUp)>) {
        let bare = self.bare_text(offered);
        self.of_taken(offered, &bare, out);
        for (doc, mut sections) in bare {
            // As the document has them, each before the ones under it.
            let parts = &self.docs[doc].parts;
            sections.sort_by_key(|(s, _)| parts.iter().position(|p| p.section == *s));
            let above = |s: &str| sections.iter().any(|(top, _)| is_under(s, top));
            let tops: Vec<&str> = sections
                .iter()
                .map(|(s, _)| *s)
                .filter(|s| !above(s))
                .collect();
            let names = tops.iter().map(|top| {
                match sections.iter().filter(|(s, _)| is_under(s, top)).count() {
                    0 => top.to_string(),
                    n => TEXT.fill(
                        "section-and-below",
                        &[("section", top), ("count", &n.to_string())],
                    ),
                }
            });
            let guess = self.guessed_for(doc, &tops);
            let near = !guess.is_empty() && tops.len() <= NAMED;
            let mut f = FollowUp::new("unimplemented", Severity::Warning, doc)
                .says(
                    TEXT.fill("unimplemented-note", &[("sections", &listed(names))]),
                    TEXT.get(if near {
                        "unimplemented-near-do"
                    } else {
                        "unimplemented-do"
                    })
                    .into(),
                )
                .excerpt(&sections[0].1[0]);
            if near {
                let (tests, files): (Vec<&String>, Vec<&String>) =
                    guess.iter().partition(|path| is_test(path));
                let mut links: Vec<Value> = Vec::new();
                for top in &tops {
                    let mut at = json!({"intent": place(doc, Some(top)), "files": files});
                    if !tests.is_empty() {
                        at["tests"] = json!(tests);
                    }
                    let below = sections.iter().any(|(s, _)| is_under(s, top));
                    let rest = sections
                        .iter()
                        .find(|(s, _)| s == top)
                        .map(|(_, rest)| rest);
                    let quotes = rest
                        .filter(|_| !below)
                        .and_then(|rest| self.passages(doc, top, rest));
                    match quotes {
                        Some(quotes) => links.extend(quotes.into_iter().map(|quote| {
                            let mut link = at.clone();
                            link["quote"] = json!(quote);
                            link
                        })),
                        None => links.push(at),
                    }
                }
                f = f.synced_by(json!({"links": links}));
            }
            out.push((self.home(doc), about_text(f, doc, &sections)));
        }
    }

    // What some sentences of a section read as when they are quoted: each run of them in
    // one piece. None when they are all the section says, or lie in many places.
    fn passages(&self, doc: &str, section: &str, some: &[String]) -> Option<Vec<String>> {
        let part = self.docs.get(doc)?.part(section)?;
        let all = (part.sentences.iter()).all(|s| some.contains(s) || only_points(s));
        let runs = super::resolve::runs(part, |s| some.contains(s));
        let quotable = runs.iter().all(|run| part.flat.contains(run.as_str()));
        (!all && quotable && (1..=PASSAGES).contains(&runs.len())).then_some(runs)
    }

    // Whether a section is the title of a new document, whose text introduces the sections
    // under it.
    pub(super) fn only_introduces(&self, doc: &str, section: &str) -> bool {
        let first = self.docs[doc].parts.iter().find(|p| !p.title.is_empty());
        first.is_some_and(|p| p.section == section)
            && self.change.how(doc, section) == Some(How::Added)
            && self
                .change
                .sections
                .iter()
                .any(|((d, s), added)| d == doc && is_under(s, section) && !added.is_empty())
    }

    // The files the change edited that some sections of a document can be about: not the
    // ones linked to another text it edited, because that says what they carry, unless they
    // name the section too. None when there are many, because nobody would check them.
    fn guessed_for(&self, doc: &str, sections: &[&str]) -> Vec<String> {
        if self.change.files.len() > 4 * GUESSED {
            return Vec::new();
        }
        let here = |at: &String| {
            at.split_once('#').is_some_and(|(d, s)| {
                d == doc && sections.iter().any(|top| s == *top || is_under(s, top))
            })
        };
        let told = |holder: &Holder| {
            let text = match holder {
                Holder::Link(set, id) => {
                    let link = &self.sets[*set].links[id];
                    self.text_of(*set, link, &self.state(*set, id, link))
                }
                Holder::Row(set, n) => self.places_of(*set, &self.sets[*set].bound[*n].requirement),
            };
            self.change.touches(&text) && !text.iter().any(here)
        };
        let titles: Vec<String> = (self.docs[doc].parts.iter())
            .filter(|p| sections.contains(&p.section.as_str()))
            .map(|p| p.title.clone())
            .collect();
        let files: Vec<String> = self
            .change
            .files
            .iter()
            .filter(|(path, how)| {
                **how != How::Deleted
                    && (!self.holders_of_file(path).iter().any(told)
                        || self.holds_title(path, &titles))
            })
            .map(|(path, _)| path.clone())
            .collect();
        if files.len() > GUESSED || files.iter().all(|f| is_test(f)) {
            return Vec::new();
        }
        files
    }

    // ---- the design ----

    fn of_design(&self, offered: &Offered, out: &mut Vec<(usize, FollowUp)>) {
        self.of_stated_paths(offered, out);
        for c in self.components() {
            if c.lost {
                self.of_lost_component(c, out);
            } else if !c.paths.is_empty() && self.files_of(c).is_empty() {
                let now: BTreeSet<String> =
                    c.paths.iter().filter_map(|p| self.stand_in(p)).collect();
                let mut f = FollowUp::new("stated-path-missing", Severity::Warning, &c.id)
                    .says(
                        TEXT.fill("mapping-empty-note", &[("paths", &listed(&c.paths))]),
                        if now.is_empty() {
                            TEXT.get("mapping-empty-do").into()
                        } else {
                            TEXT.fill("mapping-empty-near-do", &[("paths", &listed(&now))])
                        },
                    )
                    .about([c.key.clone()])
                    .about(c.stated.iter().map(|(d, s)| place(d, Some(s))));
                // What the change deleted there is why it is empty.
                f = f.about(
                    self.change
                        .files
                        .keys()
                        .filter(|path| c.paths.iter().any(|p| glob_match(p, path)))
                        .cloned()
                        .collect::<Vec<_>>(),
                );
                f.parts = c.paths.iter().cloned().collect();
                if !now.is_empty() {
                    let item = json!({"component": self.wire(c.set, &c.id), "paths": now});
                    f = f.synced_by(json!({"components": [item]}));
                }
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
            let mut paths: BTreeSet<&str> =
                stated.iter().filter_map(|s| s.found.as_deref()).collect();
            topmost(&mut paths);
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
        // A follow-up of the section itself says already which code its text is about.
        let asked = out.iter().filter(|(_, f)| f.kind == "unimplemented");
        let asked: BTreeSet<String> = asked.map(|(_, f)| f.target.clone()).collect();
        for (doc, section) in self.change.sections.keys() {
            let stated = self.requirements_at(doc, section);
            let at = place(doc, Some(section));
            if stated.is_empty() || self.is_quiet(doc, section) || asked.contains(&at) {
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
            let id = self.wire_id(item);
            // A question's action names its own id.
            if let Some(action) = v["do"].as_str().filter(|_| item.f.id.starts_with("diag:")) {
                v["do"] = json!(action.replace(&item.f.id, &id));
            }
            v["id"] = json!(id);
            v["setId"] = json!(self.sets[item.set].id);
        }
        v
    }

    // The follow-ups of one list. What to do with a question stands at the first one only.
    // Mirrors docs/compiler/follow-ups.md#what-a-follow-up-is.
    pub fn show_all<'i>(&self, items: impl IntoIterator<Item = &'i Item>) -> Vec<Value> {
        let mut told = false;
        let mut shown = Vec::new();
        for item in items {
            let mut v = self.show(item);
            let asks = item.f.kind == super::QUESTION && item.f.answer.is_none();
            if asks && std::mem::replace(&mut told, true) {
                v.as_object_mut().map(|fields| fields.remove("do"));
            }
            shown.push(v);
        }
        shown
    }

    // Where the text of a link or a ledger row stands, by the target of its follow-up.
    pub fn place_named(&self, target: &str) -> String {
        let Some((set, link)) = self.find_link(target) else {
            return target.to_string();
        };
        let at = self.state(set, target, link).place();
        at.unwrap_or_else(|| link.anchor().label())
    }

    pub fn wire_id(&self, item: &Item) -> String {
        match item.f.id.strip_prefix("f:").and_then(|r| r.split_once(':')) {
            Some((kind, target)) => format!("f:{kind}:{}", self.wire(item.set, target)),
            None => self.wire(item.set, &item.f.id),
        }
    }

    // The counts of a list, its first items, and how many it leaves out. The notes about
    // edited files share the last entry. Mirrors docs/compiler/trace.md#sync.
    pub fn digest(&self, items: &[&Item]) -> Value {
        let (edited, asking): (Vec<&Item>, Vec<&Item>) =
            items.iter().partition(|i| i.f.kind == "code-changed");
        let several = edited.len() > 1;
        let most = crate::limits::FOLLOW_UPS_IN_REPLY - usize::from(several);
        let listed: &[&Item] = if several { &asking } else { items };
        let mut top = self.show_all(listed.iter().take(most).copied());
        let more = listed.len() - top.len();
        if several {
            top.push(self.show_edited(&edited));
        }
        let mut v = json!({"counts": counts(items), "top": top});
        if more > 0 {
            v["more"] = json!(more);
        }
        v
    }
}

// What an edited file that also implements other text asks for: a look, and no record.
fn read_again(tests: &BTreeSet<String>) -> String {
    match tests.is_empty() {
        true => TEXT.get("code-changed-do").to_string(),
        false => TEXT.fill(
            "code-changed-tests-do",
            &[("tests", &listed_to(READ, tests))],
        ),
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

// Why rows of the ledger are open.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Open {
    TextChanged,
    BothChanged,
    TextGone,
    CodeGone,
    Failed,
}

// The rows one follow-up speaks for.
#[derive(Default)]
struct Rows {
    count: usize,
    // The files or the failed tests its note names.
    files: BTreeSet<String>,
    places: BTreeSet<String>,
    reqs: BTreeSet<String>,
    parts: BTreeSet<String>,
    excerpt: String,
}

// The sections of a document that say something nothing carries, each with its sentences.
type Bare<'a> = Vec<(&'a str, Vec<String>)>;

// A follow-up about some sentences of a document. The whole document's name would put every
// edit of it in this scope.
fn about_text(mut f: FollowUp, doc: &str, sections: &Bare) -> FollowUp {
    let sections = sections.iter();
    f.about = (sections.clone())
        .map(|(section, _)| place(doc, Some(section)))
        .collect();
    f.parts = sections
        .map(|(section, rest)| format!("{section} {}", hash_hex(&rest.join("\n"))))
        .collect();
    f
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
        let part = world.docs[&s.doc].part(&s.section);
        let entity = part.and_then(|p| world.entity_of(s.set, &s.doc, p));
        if entity.as_ref() == Some(&s.component) || s.component == place(&s.doc, Some(&s.section)) {
            self.sections.insert((s.doc.clone(), s.section.clone()));
        }
    }
}

// Whether a sentence only sends the reader somewhere else, e.g. "See [receipts](r.md)."
// It states nothing to implement.
pub fn only_points(sentence: &str) -> bool {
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

// How many items each severity has.
pub fn by_severity<'a>(items: impl Iterator<Item = &'a Item> + Clone) -> Value {
    let mut v = json!({});
    for s in Severity::ALL {
        v[s.name()] = json!(items.clone().filter(|i| i.f.severity == s).count());
    }
    v
}

// The counts of a list. The items that were open before the change are none of its doing,
// so they count apart.
pub fn counts(items: &[&Item]) -> Value {
    let mut v = by_severity(items.iter().copied().filter(|i| !i.before));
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
