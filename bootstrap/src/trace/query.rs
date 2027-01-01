// The `trace` call: what implements a document, what a file is for, or what the change
// touches. Mirrors docs/compiler/trace.md#trace-tool.
use super::candidates::Commit;
use super::components::Component;
use super::files::is_test;
use super::items::{place, Anchor};
use super::links::{overlap, Holder, Intent};
use super::lists::strings;
use super::report::{counts, listed, Item};
use super::resolve::{choices, did_you_mean, relative};
use super::topic::Topic;
use super::world::{At, Part, Refusal, World};
use super::TEXT;
use crate::limits::{TRACE_FILES, TRACE_MATCHES, TRACE_REQUIREMENTS, TRACE_SECTIONS};
use crate::llm::truncate;
use crate::model::split_section_ref;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

// How many of a file's links, a component's sections, and a section's relations one
// reply names, and how many components it describes.
const INTENT: usize = 10;
const RELATED: usize = 5;
const CARDS: usize = 5;
// How much of a quote or a statement one line holds.
const QUOTED: usize = 200;

// What a call asked for, each thing once and in its order.
#[derive(Default)]
struct Asked {
    sections: Vec<(String, String)>,
    files: Vec<String>,
    // By set and mapping id.
    components: Vec<(usize, String)>,
    // What the reply's follow-ups are about.
    scopes: Vec<String>,
    // What names nothing, and how to repair that.
    unknown: Vec<(String, Option<String>)>,
    // The call names sections, so the reply has room for more of each.
    close: bool,
    // The sections it names, not the ones that came with a whole document or folder.
    named: BTreeSet<(String, String)>,
    // The call names nothing, so it is about the change.
    of_change: bool,
    // What a query looks for, and what the sections it found say about it.
    topic: Option<Topic>,
    says: BTreeMap<(String, String), Vec<String>>,
    // The links the reply already spelled out.
    shown: BTreeSet<String>,
    // Whether the reply names a candidate.
    suggested: bool,
}

// What stands on text that is gone.
#[derive(Default)]
struct Removed {
    // By set and id.
    requirements: Vec<(usize, String)>,
    links: Vec<String>,
}

impl Asked {
    fn section(&mut self, doc: &str, section: &str) {
        let at = (doc.to_string(), section.to_string());
        if !self.sections.contains(&at) {
            self.sections.push(at);
        }
    }

    // A section the call is about, by its name or by something that stands on it.
    fn named(&mut self, doc: &str, section: &str) {
        self.section(doc, section);
        self.named.insert((doc.to_string(), section.to_string()));
    }

    fn file(&mut self, path: &str) {
        if !self.files.iter().any(|f| f == path) {
            self.files.push(path.to_string());
        }
    }

    fn component(&mut self, c: &Component) {
        let at = (c.set, c.key.clone());
        if !self.components.contains(&at) {
            self.components.push(at);
        }
    }
}

pub fn trace(at: &At, args: &Value) -> Result<Value, Refusal> {
    let world = World::load(at)?;
    let all = world.report();
    let paths = strings(&args["paths"]);
    let query = args["query"].as_str().unwrap_or_default().trim();
    let suggest = args["suggest"].as_bool() == Some(true);
    let mut asked = Asked {
        of_change: paths.is_empty() && query.is_empty(),
        ..Default::default()
    };
    if asked.of_change {
        for (doc, section) in world.change.sections_in_order() {
            asked.section(doc, section);
        }
        for path in world.change.files.keys() {
            asked.file(path);
        }
    }
    for path in &paths {
        world.ask(path, &mut asked);
    }
    if !query.is_empty() {
        world.find(query, &mut asked);
    }
    if !asked.unknown.is_empty() && asked.unknown.len() == paths.len() && query.is_empty() {
        let (name, repair) = &asked.unknown[0];
        return Err(Refusal::new(
            "unknown-path",
            match repair {
                None => TEXT.fill("traces-nothing", &[("name", name)]),
                Some(repair) => {
                    TEXT.fill("traces-nothing-near", &[("name", name), ("repair", repair)])
                }
            },
        ));
    }
    let (s, f) = args["cursor"]
        .as_str()
        .and_then(|c| c.split_once('/'))
        .map(|(s, f)| (s.parse().unwrap_or(0), f.parse().unwrap_or(0)))
        .unwrap_or((0, 0));
    let page = if asked.topic.is_some() {
        TRACE_MATCHES
    } else {
        TRACE_SECTIONS
    };
    let s_end = (s + page).min(asked.sections.len());
    let f_end = (f + TRACE_FILES).min(asked.files.len());
    let sections = asked.sections.get(s..s_end).unwrap_or_default().to_vec();
    let files = asked.files.get(f..f_end).unwrap_or_default().to_vec();

    let mut v = json!({"change": world.change_line()});
    // The notes about the change are for somebody who works on it.
    if !asked.of_change {
        v["change"].as_object_mut().map(|line| line.remove("note"));
    }
    if let Some(topic) = &asked.topic {
        if asked.sections.is_empty() && asked.components.is_empty() {
            v["note"] = json!(TEXT.fill("matches-nothing", &[("query", query)]));
        } else if !topic.absent.is_empty() {
            let words = topic.absent.join(", ");
            v["note"] = json!(TEXT.fill("says-nothing-of", &[("words", &words)]));
        }
        for (doc, section) in &sections {
            asked.scopes.push(place(doc, Some(section)));
        }
    }
    if !sections.is_empty() {
        v["documents"] = world.documents(&sections, suggest, &mut asked);
    }
    if s == 0 {
        let removed = world.removed_text(&asked);
        if !removed.is_empty() {
            v["removed"] = json!(removed);
        }
    }
    if !files.is_empty() {
        let list: Vec<Value> = files
            .iter()
            .map(|path| world.file(path, suggest, &mut asked))
            .collect();
        // The change asks for its missing links in its follow-ups.
        if !(asked.of_change || suggest) && v["note"].is_null() {
            let silent = |f: &&Value| {
                let says = ["intent", "component", "test"].iter();
                says.into_iter().all(|key| f[*key].is_null())
            };
            let paths = list
                .iter()
                .filter(silent)
                .filter_map(|f| f["path"].as_str());
            let paths: Vec<String> = paths.map(str::to_string).collect();
            if !paths.is_empty() {
                v["note"] = json!(TEXT.fill("no-text-linked", &[("files", &listed(&paths))]));
            }
        }
        v["files"] = json!(list);
    }
    // A change touches the sections and files of many components, and says little about
    // any of them.
    if suggest && !asked.suggested && v["note"].is_null() {
        v["note"] = json!(TEXT.get("no-candidates"));
    }
    if !asked.components.is_empty() && !asked.of_change {
        if asked.components.len() > CARDS {
            v["moreComponents"] = json!(asked.components.len() - CARDS);
        }
        let cards: Vec<Value> = asked
            .components
            .iter()
            .filter_map(|(set, key)| {
                world
                    .components()
                    .iter()
                    .find(|c| c.set == *set && c.key == *key)
            })
            .take(CARDS)
            .map(|c| world.card(c, &all))
            .collect();
        v["components"] = json!(cards);
    }
    if !asked.unknown.is_empty() {
        v["unknown"] = asked
            .unknown
            .iter()
            .map(|(name, repair)| {
                let mut u = json!({"path": name});
                if let Some(repair) = repair {
                    u["repair"] = json!(repair);
                }
                u
            })
            .collect();
    }
    let about: Vec<&Item> = all
        .iter()
        .filter(|i| {
            // What a topic finds is not what the caller works on.
            let ours = i.change || !(asked.of_change || asked.topic.is_some());
            ours && (asked.of_change || asked.scopes.iter().any(|s| World::concerns(&i.f, s)))
        })
        .collect();
    v["followUps"] = match asked.topic.is_some() {
        // Somebody who looks a topic up does not work on what it finds yet.
        true => json!({"counts": counts(&about)}),
        false => world.digest(&about),
    };
    if asked.of_change {
        super::lists::note_answers(&all, &mut v);
    }
    if s_end < asked.sections.len() || f_end < asked.files.len() {
        v["cursor"] = json!(format!("{s_end}/{f_end}"));
        v["more"] = json!({
            "sections": asked.sections.len() - s_end,
            "files": asked.files.len() - f_end,
        });
    }
    Ok(v)
}

impl World {
    // ---- what a call names ----

    fn ask(&self, name: &str, asked: &mut Asked) {
        let bare = name.trim().trim_matches('`');
        if let Some(id) = ["lnk:", "req:", "ent:", "f:"]
            .iter()
            .find(|k| bare.starts_with(**k))
        {
            if !self.ask_id(id, bare, asked) {
                asked.unknown.push((name.into(), None));
            }
            return;
        }
        if bare.contains('#') {
            match self.find_intent(bare, None) {
                Ok(found) => {
                    if let Anchor::Text { doc, section, .. } = &found.anchor {
                        asked.close = section.is_some();
                        asked.scopes.push(found.anchor.label());
                        for part in self.docs[doc].under(section.as_deref()) {
                            asked.named(doc, &part.section);
                        }
                    }
                }
                Err(_) if self.ask_removed(bare, asked) => {}
                Err(why) => asked.unknown.push((name.into(), why.repair)),
            }
            return;
        }
        // A folder may come as a pattern for everything in it.
        let plain = bare
            .trim_end_matches("/**")
            .trim_end_matches("/*")
            .trim_end_matches('/');
        let path = relative(&self.root, plain).unwrap_or_default();
        if let Some(d) = self.docs.get(&path) {
            asked.scopes.push(path.clone());
            for part in d.parts.iter().filter(|p| !self.is_bare(&path, p)) {
                asked.section(&path, &part.section);
            }
            return;
        }
        if self.files.contains(&path) || self.change.files.contains_key(&path) {
            asked.scopes.push(path.clone());
            asked.file(&path);
            return;
        }
        let folder = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let before = (asked.sections.len(), asked.files.len());
        for (doc, d) in self.docs.iter().filter(|(p, _)| p.starts_with(&folder)) {
            for part in d.parts.iter().filter(|p| !self.is_bare(doc, p)) {
                asked.section(doc, &part.section);
            }
        }
        for file in self.files.iter().filter(|p| p.starts_with(&folder)) {
            asked.file(file);
        }
        if before != (asked.sections.len(), asked.files.len()) {
            asked.scopes.push(path);
            return;
        }
        if self.ask_removed(&path, asked) {
            return;
        }
        if let Ok(doc) = self.find_doc(plain) {
            return self.ask(&doc, asked);
        }
        // A file nobody's set selects still has the links that name it.
        if self.exists(&path) || !self.holders_of_file(&path).is_empty() {
            asked.scopes.push(path.clone());
            asked.file(&path);
            return;
        }
        let ends = self.ending_in(&path);
        if let [one] = ends.as_slice() {
            return self.ask(one, asked);
        }
        let repair = match ends.is_empty() {
            false => Some(choices(ends)),
            true => self.nearest_path(&path).map(|near| did_you_mean(&near)),
        };
        asked.unknown.push((name.into(), repair));
    }

    // Whether a name is a section or a document that is gone and that something still
    // stands on.
    fn ask_removed(&self, name: &str, asked: &mut Asked) -> bool {
        let held = self
            .removed()
            .into_keys()
            .any(|at| at == name || at.starts_with(&format!("{name}#")));
        if held {
            asked.scopes.push(name.to_string());
        }
        held
    }

    // The sections that are gone while the graph or a link still names them. A document
    // that is gone goes by its path.
    fn removed(&self) -> BTreeMap<String, Removed> {
        let mut out: BTreeMap<String, Removed> = BTreeMap::new();
        let at = |doc: &str, section: Option<&str>| {
            let known = self.docs.contains_key(doc);
            place(doc, section.filter(|_| known))
        };
        for ((doc, section), stated) in self.outdated() {
            if !self.docs.get(doc).is_some_and(|d| d.has(section)) {
                let held = out.entry(at(doc, Some(section))).or_default();
                held.requirements.extend(stated.iter().cloned());
            }
        }
        for (set, id, link) in self.links().filter(|(_, _, l)| l.implements()) {
            let Some(doc) = link.doc.as_deref() else {
                continue;
            };
            if self.state(set, id, link).intent == Intent::Gone {
                let held = out.entry(at(doc, link.section.as_deref())).or_default();
                held.links.push(id.clone());
            }
        }
        out
    }

    // The removed text of a reply: what the change took away, else what the call named.
    fn removed_text(&self, asked: &Asked) -> Vec<Value> {
        let of_change = |at: &str| {
            let below = format!("{at}#");
            let mut dropped = self.change.dropped.iter();
            dropped.any(|d| d == at || (!at.contains('#') && d.starts_with(&below)))
        };
        let named = |at: &str| {
            asked
                .scopes
                .iter()
                .any(|s| s == at || at.starts_with(&format!("{s}#")))
        };
        self.removed()
            .into_iter()
            .filter(|(at, _)| {
                if asked.of_change {
                    of_change(at)
                } else {
                    named(at)
                }
            })
            .take(TRACE_SECTIONS)
            .map(|(at, held)| {
                let key = if at.contains('#') {
                    "section"
                } else {
                    "document"
                };
                let mut v = json!({key: at});
                let went = split_section_ref(&at).and_then(|(d, s)| self.went_to(&d, &s));
                if let Some((doc, section)) = went {
                    v["now"] = json!(place(&doc, Some(&section)));
                }
                if !held.requirements.is_empty() {
                    v["requirements"] = self.stated_list(&held.requirements, TRACE_SECTIONS);
                }
                if !held.links.is_empty() {
                    v["links"] = json!(held.links);
                }
                v
            })
            .collect()
    }

    // Requirements as a section lists them.
    pub(super) fn stated_list(&self, ids: &[(usize, String)], room: usize) -> Value {
        ids.iter()
            .take(room)
            .filter_map(|(set, id)| {
                let r = self.sets[*set].store.graph.requirements.get(id)?;
                Some(json!({
                    "id": self.wire(*set, id),
                    "statement": truncate(&r.statement, QUOTED),
                }))
            })
            .collect()
    }

    fn ask_id(&self, kind: &str, id: &str, asked: &mut Asked) -> bool {
        match kind {
            "f:" => {
                let tail = id.trim_start_matches("f:");
                let Some((_, target)) = tail.split_once(':') else {
                    return false;
                };
                let known = asked.unknown.len();
                self.ask(target, asked);
                known == asked.unknown.len()
            }
            "lnk:" => {
                let Some((set, link)) = self.find_link(id) else {
                    return false;
                };
                asked.close = true;
                asked.scopes.push(id.to_string());
                if let Some((doc, section)) = &self.state(set, id, link).at {
                    match section {
                        Some(section) => asked.named(doc, section),
                        None => self.docs[doc]
                            .parts
                            .iter()
                            .for_each(|p| asked.section(doc, &p.section)),
                    }
                }
                for path in link.paths() {
                    asked.file(path);
                }
                true
            }
            "req:" => {
                let (Some(set), local) = self.local(id) else {
                    return false;
                };
                let id = self.sets[set].store.resolve_id(&local).to_string();
                asked.close = true;
                asked.scopes.push(id.clone());
                let places = self.places_of(set, &id);
                for at in &places {
                    if let Some((doc, section)) = at.split_once('#') {
                        if self.docs.get(doc).is_some_and(|d| d.has(section)) {
                            asked.named(doc, section);
                        }
                    }
                }
                self.sets[set].store.graph.requirements.contains_key(&id)
            }
            _ => {
                let Ok((set, key)) = self.find_component(id) else {
                    return false;
                };
                if let Some(c) = self
                    .components()
                    .iter()
                    .find(|c| c.set == set && c.key == key)
                {
                    asked.component(c);
                    asked.scopes.push(c.id.clone());
                    asked.scopes.push(c.key.clone());
                    for (doc, section) in &c.stated {
                        asked.named(doc, section);
                    }
                    for file in self.files_of(c) {
                        asked.file(file);
                    }
                    return true;
                }
                asked.scopes.push(key.clone());
                for at in self.intent_of_entity(set, &key).keys() {
                    if let Some((doc, section)) = at.split_once('#') {
                        asked.named(doc, section);
                    }
                }
                true
            }
        }
    }

    // A heading with nothing under it that anything could say something about.
    fn is_bare(&self, doc: &str, part: &Part) -> bool {
        part.text.is_empty()
            && self.requirements_at(doc, &part.section).is_empty()
            && !self.links().any(|(_, _, l)| {
                l.doc.as_deref() == Some(doc) && l.section.as_ref() == Some(&part.section)
            })
    }

    // The sections and the components a topic is about.
    fn find(&self, query: &str, asked: &mut Asked) {
        let (topic, hits) = self.look_up(query);
        for hit in hits {
            let at = (hit.doc, hit.section);
            if !asked.sections.contains(&at) {
                asked.sections.push(at.clone());
                asked.says.insert(at, hit.says);
            }
        }
        let whole = super::items::fold(query).to_lowercase();
        for c in self.components() {
            let name = c.name.to_lowercase();
            if name.contains(&whole) || whole.contains(&name) {
                asked.component(c);
            }
        }
        asked.topic = Some(topic);
    }

    // ---- the documents ----

    fn documents(&self, sections: &[(String, String)], suggest: bool, asked: &mut Asked) -> Value {
        let mut order: Vec<&String> = Vec::new();
        let mut by_doc: BTreeMap<&String, Vec<Value>> = BTreeMap::new();
        let mut history: BTreeMap<&String, Vec<Commit>> = BTreeMap::new();
        let close = asked.close || sections.len() <= 3;
        for (doc, section) in sections {
            let Some(part) = self.docs.get(doc).and_then(|d| d.part(section)) else {
                continue;
            };
            if !order.contains(&doc) {
                order.push(doc);
            }
            let found = asked.says.get(&(doc.clone(), section.clone()));
            let (mut v, bare) = match (&asked.topic, found) {
                (Some(topic), Some(says)) => {
                    let v = self.answer(topic, doc, part, says);
                    let bare = v["files"].is_null();
                    (v, bare)
                }
                _ => {
                    let v = self.section(doc, part, close, asked);
                    let bare = v["unlinkedSentences"].is_number();
                    (v, bare)
                }
            };
            if suggest && bare {
                let past = history.entry(doc).or_insert_with(|| self.history_of(doc));
                let files = self.candidate_files(doc, part, past);
                if !files.is_empty() {
                    v["candidates"] = json!(files);
                    asked.suggested = true;
                }
            }
            by_doc.entry(doc).or_default().push(v);
        }
        order
            .into_iter()
            .map(|doc| {
                let mut v = json!({"path": doc});
                if let Some(owner) = self.owner_note(doc) {
                    v["authority"] = json!(owner);
                }
                v["sections"] = json!(by_doc.remove(doc).unwrap_or_default());
                v
            })
            .collect()
    }

    fn section(&self, doc: &str, part: &Part, close: bool, asked: &mut Asked) -> Value {
        let at = place(doc, Some(&part.section));
        let key = (doc.to_string(), part.section.clone());
        let mut v = json!({"section": at, "title": part.title});
        if let Some(how) = self.change.how(doc, &part.section) {
            v["changed"] = json!(how.name());
            let (edits, more) = self.edits(doc, part);
            if !edits.is_empty() {
                v["edits"] = json!(edits);
            }
            if more > 0 {
                v["moreEdits"] = json!(more);
            }
        }
        let room = if close {
            TRACE_SECTIONS
        } else {
            TRACE_REQUIREMENTS
        };
        let stated = self.requirements_at(doc, &part.section);
        let listed = self.worth_listing(stated, &key, asked);
        if !listed.is_empty() {
            v["requirements"] = self.stated_list(&listed, room);
        }
        let more = stated.len() - listed.len().min(room);
        if more > 0 {
            v["moreRequirements"] = json!(more);
        }
        if let Some(gone) = self.outdated().get(&key) {
            v["outdated"] = self.stated_list(gone, room);
            if gone.len() > room {
                v["moreOutdated"] = json!(gone.len() - room);
            }
        }
        let links: Vec<Value> = self
            .holders_at(doc, &part.section)
            .iter()
            .map(|h| self.holder(h, &at, &mut asked.shown))
            .collect();
        if !links.is_empty() {
            v["links"] = json!(links);
        }
        let rest = self.bare_sentences(doc, &part.section, &part.sentences);
        if !rest.is_empty() {
            v["unlinkedSentences"] = json!(rest.len());
        }
        let carried: Vec<&Component> = self
            .components()
            .iter()
            .filter(|c| {
                c.stated.iter().any(|(d, s)| d == doc && *s == part.section)
                    || stated.iter().any(|(set, id)| {
                        self.sets[*set]
                            .store
                            .graph
                            .requirements
                            .get(id)
                            .is_some_and(|r| {
                                r.entities.iter().any(|e| {
                                    self.mapped_above(*set, e)
                                        .is_some_and(|m| m.set == c.set && m.key == c.key)
                                })
                            })
                    })
            })
            .collect();
        if !carried.is_empty() {
            let named = |c: &&Component| json!(self.wire(c.set, &c.id));
            v["components"] = carried.iter().map(named).collect();
            // A section that is a component of its own says so by listing itself.
            let covers = |c: &&&Component| c.id != at && c.covers(doc, &part.section);
            let covering: Vec<Value> = carried.iter().filter(covers).map(named).collect();
            if !covering.is_empty() {
                v["coveredBy"] = json!(covering);
            }
            for c in &carried {
                asked.component(c);
            }
        }
        let (refines, refined_by) = self.relations(&at, close);
        for (key, list) in [("refines", refines), ("refinedBy", refined_by)] {
            if !list.is_empty() {
                v[key] = json!(list.iter().take(RELATED).collect::<Vec<_>>());
            }
        }
        v
    }

    // The requirements of a section a reply lists. In the change they are the ones that
    // quote a sentence it brought there. Those of a whole document would only repeat its
    // text.
    fn worth_listing(
        &self,
        stated: &[(usize, String)],
        at: &(String, String),
        asked: &Asked,
    ) -> Vec<(usize, String)> {
        if asked.named.contains(at) {
            return stated.to_vec();
        }
        if !asked.of_change {
            return Vec::new();
        }
        let part = self.docs.get(&at.0).and_then(|d| d.part(&at.1));
        let came = part.map(|p| self.came(&at.0, p)).unwrap_or_default();
        let quotes_one = |(set, id): &&(usize, String)| {
            let quotes = self.quotes_of(*set, id);
            came.iter()
                .any(|(s, _)| quotes.iter().any(|q| overlap(q, s)))
        };
        stated.iter().filter(quotes_one).cloned().collect()
    }

    // A link or a ledger row as a section lists it: whole the first time, by its id after.
    fn holder(&self, holder: &Holder, here: &str, shown: &mut BTreeSet<String>) -> Value {
        match holder {
            Holder::Link(set, id) => {
                let link = &self.sets[*set].links[id];
                let state = self.state(*set, id, link);
                let mut v = json!({"id": id, "status": state.status().name()});
                if !shown.insert(id.clone()) {
                    return v;
                }
                if let Some(at) = state.place().filter(|at| at != here) {
                    v["section"] = json!(at);
                }
                if let Some(r) = &link.requirement {
                    v["requirement"] = json!(self.wire(*set, r));
                }
                if let Some(q) = &link.quote {
                    v["quote"] = json!(truncate(q, QUOTED));
                }
                let now = |path: &String| state.moved.get(path).unwrap_or(path).clone();
                if !link.files.is_empty() {
                    v["files"] = json!(link.files.keys().map(now).collect::<Vec<_>>());
                }
                if !link.tests.is_empty() {
                    v["tests"] = link
                        .tests
                        .iter()
                        .map(|t| {
                            let mut one = json!({"path": now(&t.path)});
                            if let Some(name) = &t.name {
                                one["name"] = json!(name);
                            }
                            if let (Some(result), source) = self.result_of(&state, t) {
                                one["result"] = json!(result);
                                if source.as_deref() == Some("jazyk") {
                                    one["source"] = json!("jazyk");
                                }
                            }
                            one
                        })
                        .collect();
                }
                if let Some(note) = &link.note {
                    v["note"] = json!(truncate(note, QUOTED));
                }
                v
            }
            Holder::Row(set, n) => {
                let row = &self.sets[*set].bound[*n];
                let mut v = json!({
                    "requirement": self.wire(*set, &row.requirement),
                    "status": row.status.name(),
                    "files": row.files,
                });
                if !row.tests.is_empty() {
                    v["tests"] = row
                        .tests
                        .iter()
                        .map(|t| {
                            let mut one = json!({
                                "path": t.path, "name": t.name, "result": t.verdict,
                                "source": "jazyk",
                            });
                            if let Some(day) = &t.ran {
                                one["ran"] = json!(day);
                            }
                            one
                        })
                        .collect();
                }
                v
            }
        }
    }

    // What a section elaborates and what elaborates it: what `sync` recorded, and for a
    // section asked by name the links its prose holds.
    // Mirrors docs/compiler/trace.md#design-and-product-documents.
    fn relations(&self, at: &str, prose: bool) -> (Vec<String>, Vec<String>) {
        let (mut refines, mut refined_by) = (Vec::new(), Vec::new());
        let mut note = |from: &str, to: &str| {
            if from == at && !refines.iter().any(|x| x == to) {
                refines.push(to.to_string());
            }
            if to == at && !refined_by.iter().any(|x| x == from) {
                refined_by.push(from.to_string());
            }
        };
        for (set, id, link) in self.links().filter(|(_, _, l)| !l.refines.is_empty()) {
            let from = self
                .state(set, id, link)
                .place()
                .unwrap_or_else(|| link.anchor().label());
            for to in &link.refines {
                note(&from, to);
            }
        }
        if prose {
            for (from, to) in self.prose_links() {
                note(from, to);
            }
        }
        (refines, refined_by)
    }

    // ---- the code ----

    fn file(&self, path: &str, suggest: bool, asked: &mut Asked) -> Value {
        let mut v = json!({"path": path});
        if let Some(how) = self.change.files.get(path) {
            v["changed"] = json!(how.name());
        }
        if is_test(path) {
            v["test"] = json!(true);
        }
        let holders = self.holders_of_file(path);
        if !holders.is_empty() {
            v["intent"] = holders
                .iter()
                .take(INTENT)
                .map(|h| match h {
                    Holder::Link(set, id) => {
                        let link = &self.sets[*set].links[id];
                        let state = self.state(*set, id, link);
                        let mut one = json!({
                            "link": id,
                            "section": state.place().unwrap_or_else(|| link.anchor().label()),
                            "status": state.status().name(),
                        });
                        if let Some(q) = &link.quote {
                            if !asked.shown.contains(id) {
                                one["quote"] = json!(truncate(q, QUOTED));
                            }
                        }
                        one
                    }
                    Holder::Row(set, n) => {
                        let row = &self.sets[*set].bound[*n];
                        let mut one = json!({
                            "requirement": self.wire(*set, &row.requirement),
                            "status": row.status.name(),
                        });
                        if let Some(at) = self.places_of(*set, &row.requirement).first() {
                            one["section"] = json!(at);
                        }
                        one
                    }
                })
                .collect();
            if holders.len() > INTENT {
                v["moreIntent"] = json!(holders.len() - INTENT);
            }
        }
        if let Some(c) = self.owner(path) {
            v["component"] = json!(self.wire(c.set, &c.id));
            asked.component(c);
        } else if holders.is_empty() && !is_test(path) {
            let named = self.named_in(path);
            if !named.is_empty() {
                v["namedIn"] = json!(named.iter().take(RELATED).collect::<Vec<_>>());
            }
        }
        if suggest && holders.is_empty() && !is_test(path) {
            let sections = self.candidate_sections(path);
            if !sections.is_empty() {
                v["candidates"] = json!(sections);
                asked.suggested = true;
            }
        }
        v
    }

    fn card(&self, c: &Component, all: &[Item]) -> Value {
        let (uses, used_by) = self.neighbours(c);
        let wired = |ids: BTreeSet<String>| -> Vec<String> {
            ids.iter().map(|id| self.wire(c.set, id)).collect()
        };
        let mut v = json!({
            "component": self.wire(c.set, &c.id),
            "name": c.name,
            "paths": c.paths,
        });
        if !c.stated.is_empty() {
            v["stated"] = c
                .stated
                .iter()
                .map(|(doc, section)| json!(place(doc, Some(section))))
                .collect();
        }
        // The sections whose requirements it carries, the fullest first.
        let mut intent: Vec<(String, usize)> = self
            .intent_of(c)
            .into_iter()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(at, ids)| (at, ids.len()))
            .collect();
        // Then the ones linked to its files.
        for (set, id, link) in self.links().filter(|(_, _, l)| l.implements()) {
            let state = self.state(set, id, link);
            let own = link.paths().iter().any(|p| {
                self.owner(state.now(p))
                    .is_some_and(|o| o.set == c.set && o.key == c.key)
            });
            if let Some(at) = state.place().filter(|_| own) {
                if !intent.iter().any(|(held, _)| *held == at) {
                    intent.push((at, 0));
                }
            }
        }
        intent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        if !intent.is_empty() {
            v["intent"] = intent
                .iter()
                .take(INTENT)
                .map(|(at, _)| json!(at))
                .collect();
            if intent.len() > INTENT {
                v["moreIntent"] = json!(intent.len() - INTENT);
            }
        }
        for (key, ids) in [("uses", wired(uses)), ("usedBy", wired(used_by))] {
            if !ids.is_empty() {
                v[key] = json!(ids);
            }
        }
        let open = self.findings_on(c, all);
        if open > 0 {
            v["openFollowUps"] = json!(open);
        }
        v
    }

    // How many follow-ups name a component, its files, or the sections that state it.
    pub fn findings_on(&self, c: &Component, all: &[Item]) -> usize {
        let mut own: BTreeSet<String> = c
            .stated
            .iter()
            .map(|(doc, section)| place(doc, Some(section)))
            .collect();
        own.insert(c.key.clone());
        if let Some(entity) = &c.entity {
            own.extend(self.subtree(c.set, entity));
        }
        all.iter()
            .filter(|i| {
                i.f.about.iter().any(|what| {
                    own.contains(what)
                        || self
                            .owner(what)
                            .is_some_and(|o| o.set == c.set && o.key == c.key)
                })
            })
            .count()
    }

    // Who owns a document, when it is a person: the agent suggests there.
    // Mirrors docs/compiler/authority.md.
    fn owner_note(&self, doc: &str) -> Option<&'static str> {
        self.is_human(doc).then_some("human")
    }
}
