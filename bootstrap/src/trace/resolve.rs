// What a call names: a document, a section, a sentence, a requirement, a file, or a
// component, in whichever of its spellings. A name that fits nothing, or several things,
// comes back with what would repair it. Mirrors docs/compiler/trace.md#intent-anchors.
use super::components::key_of;
use super::files::nearest;
use super::items::{fold, place, Anchor};
use super::world::{Doc, Part, World};
use super::TEXT;
use crate::ids;
use crate::md;
use crate::model::SuggestedEdit;
use crate::store::ProseEdit;
use crate::vfs::VPathExt;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Component as Segment, Path};

// How many places a repair names when a call could have meant each of them.
const CHOICES: usize = 5;

// Why one item was not recorded, and what would repair it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reject {
    pub error: String,
    pub repair: Option<String>,
}

impl Reject {
    pub fn new(error: String) -> Reject {
        Reject {
            error,
            repair: None,
        }
    }

    pub fn repair(mut self, repair: String) -> Reject {
        self.repair = Some(repair);
        self
    }

    pub fn to_value(&self, item: &str) -> Value {
        let mut v = json!({"item": item, "error": self.error});
        if let Some(repair) = &self.repair {
            v["repair"] = json!(repair);
        }
        v
    }
}

// One piece of intent a call named.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    // The set its link lives in.
    pub set: usize,
    pub anchor: Anchor,
    // The suggestion the text comes from, while no document says it.
    pub suggestion: Option<Suggested>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggested {
    pub id: String,
    // The hash a section will have once the suggestion lands. A quote needs none.
    pub intent_hash: Option<String>,
}

impl Found {
    fn at(set: usize, anchor: Anchor) -> Found {
        Found {
            set,
            anchor,
            suggestion: None,
        }
    }
}

pub(super) fn choices<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> String {
    let names: Vec<S> = names.into_iter().collect();
    let shown: Vec<&str> = names.iter().take(CHOICES).map(AsRef::as_ref).collect();
    TEXT.fill("name-one", &[("choices", &shown.join(", "))])
}

pub(super) fn did_you_mean(name: &str) -> String {
    TEXT.fill("did-you-mean", &[("name", name)])
}

// A path as the project's root sees it. None when it leaves the project.
pub(super) fn relative(root: &Path, path: &str) -> Option<String> {
    let path = path.trim().replace('\\', "/");
    let path = Path::new(&path);
    let inside = if path.is_absolute() {
        match path.strip_prefix(root) {
            Ok(p) => p.to_path_buf(),
            // The caller may name the root through a link, e.g. `/tmp` on a Mac.
            Err(_) => {
                let real = root.canonicalize().ok()?;
                path.strip_prefix(&real).ok()?.to_path_buf()
            }
        }
    } else {
        path.to_path_buf()
    };
    let mut out: Vec<String> = Vec::new();
    for segment in inside.components() {
        match segment {
            Segment::CurDir => {}
            Segment::ParentDir => {
                out.pop()?;
            }
            Segment::Normal(name) => out.push(name.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    Some(out.join("/"))
}

impl World {
    // ---- documents ----

    // The document a path names: its own, or the one whose path ends in it.
    pub fn find_doc(&self, name: &str) -> Result<String, Reject> {
        let path = relative(&self.root, name).unwrap_or_default();
        if self.docs.contains_key(&path) {
            return Ok(path);
        }
        let tail = format!("/{path}");
        let ends: Vec<&String> = self.docs.keys().filter(|d| d.ends_with(&tail)).collect();
        match ends.as_slice() {
            [one] if !path.is_empty() => Ok((*one).clone()),
            [_, _, ..] if !path.is_empty() => Err(Reject::new(
                TEXT.fill("several-documents", &[("name", name)]),
            )
            .repair(choices(&ends))),
            _ => {
                let error = Reject::new(TEXT.fill("no-such-document", &[("name", name)]));
                // The file is there and no set selects it.
                if !path.is_empty()
                    && md::supported_format(Path::new(&path))
                    && self.root.join(&path).vis_file()
                {
                    return Err(error.repair(TEXT.get("unselected-document").into()));
                }
                Err(match nearest(&path, self.docs.keys().map(String::as_str)) {
                    Some(near) => error.repair(did_you_mean(&near)),
                    None => error,
                })
            }
        }
    }

    // The section of a document that a fragment names: its reference, the end of one, or
    // its heading.
    pub fn find_section(&self, doc: &str, fragment: &str) -> Result<String, Reject> {
        let d = &self.docs[doc];
        let fragment = fragment.trim();
        match named_sections(d, fragment).as_slice() {
            [one] => Ok(one.section.clone()),
            [] => {
                let error = Reject::new(
                    TEXT.fill("no-such-section", &[("name", fragment), ("document", doc)]),
                );
                Err(error.repair(choices(near_sections(d, &slugged(fragment)))))
            }
            several => Err(Reject::new(
                TEXT.fill("several-sections", &[("name", &place(doc, Some(fragment)))]),
            )
            .repair(choices(
                several.iter().map(|p| place(doc, Some(&p.section))),
            ))),
        }
    }

    // ---- intent ----

    // The piece of intent a call names.
    pub fn find_intent(&self, intent: &str, quote: Option<&str>) -> Result<Found, Reject> {
        let intent = intent.trim().trim_matches('`');
        match intent.split(':').next() {
            Some("lnk") => {
                return self
                    .find_link(intent)
                    .map(|(set, link)| Found::at(set, link.anchor()))
                    .ok_or_else(|| self.no_link(intent));
            }
            Some("req") => return self.find_requirement(intent),
            Some("diag") => return self.find_suggestion(intent),
            Some("ent") => {
                return Err(
                    Reject::new(TEXT.fill("entity-as-intent", &[("name", intent)]))
                        .repair(TEXT.get("entity-as-intent-repair").into()),
                );
            }
            _ => {}
        }
        let (name, fragment) = match intent.split_once('#') {
            Some((doc, fragment)) => (doc, Some(fragment.trim())),
            None => (intent, None),
        };
        let doc = self.find_doc(name)?;
        let set = self.home(&doc);
        let quote = quote.map(unquoted).filter(|q| !q.is_empty());
        let fragment = fragment.filter(|f| !f.is_empty());
        // Text nobody accepted yet is not in the document.
        let suggested = |why: Reject| {
            self.suggested_intent(&doc, fragment, quote.as_deref())
                .ok_or(why)
        };
        let section = match fragment.map(|f| self.find_section(&doc, f)) {
            Some(Ok(section)) => Some(section),
            Some(Err(why)) => return suggested(why),
            None => None,
        };
        let Some(quote) = &quote else {
            return Ok(Found::at(
                set,
                Anchor::Text {
                    doc,
                    section,
                    quote: None,
                },
            ));
        };
        match self.section_of_quote(&doc, section.as_deref(), quote) {
            Ok(section) => Ok(Found::at(
                set,
                Anchor::Text {
                    doc: doc.clone(),
                    section: Some(section),
                    quote: Some(quote.clone()),
                },
            )),
            Err(why) => suggested(why),
        }
    }

    // The same text in a document as an open suggestion would leave it.
    fn suggested_intent(
        &self,
        doc: &str,
        fragment: Option<&str>,
        quote: Option<&str>,
    ) -> Option<Found> {
        let set = self.home(doc);
        let diagnostics = &self.sets[set].store.graph.diagnostics;
        diagnostics.iter().find_map(|(id, d)| {
            let edit = super::authority::suggested_edit(d).filter(|e| e.doc == doc)?;
            if d.lifecycle != "open" || d.answer.is_some() {
                return None;
            }
            let after = self.with_edit(edit)?;
            let section = match fragment {
                Some(f) => match named_sections(&after, f).as_slice() {
                    [one] => Some(one.section.clone()),
                    _ => return None,
                },
                None => None,
            };
            let held = match quote {
                Some(q) => Some(
                    holding(&after, section.as_deref(), q)
                        .first()?
                        .section
                        .clone(),
                ),
                None => section.clone(),
            };
            Some(Found {
                set,
                suggestion: Some(Suggested {
                    id: id.clone(),
                    intent_hash: quote.is_none().then(|| after.hash_at(held.as_deref())),
                }),
                anchor: Anchor::Text {
                    doc: doc.to_string(),
                    section: held,
                    quote: quote.map(str::to_string),
                },
            })
        })
    }

    // The text a suggestion would add: its section when it opens one, else the first
    // passage the section does not hold yet.
    // Mirrors docs/compiler/authority.md#working-against-a-suggestion.
    fn find_suggestion(&self, name: &str) -> Result<Found, Reject> {
        let (named, id) = self.local(name);
        let held = self.sets.iter().enumerate().find_map(|(set, view)| {
            let d = view.store.graph.diagnostics.get(&id)?;
            let edit = super::authority::suggested_edit(d)?;
            (named.is_none_or(|n| n == set)).then_some((set, d, edit))
        });
        let Some((set, d, edit)) = held else {
            return Err(
                Reject::new(TEXT.fill("no-such-suggestion", &[("name", name)]))
                    .repair(TEXT.get("no-such-suggestion-repair").into()),
            );
        };
        let own = place(&edit.doc, Some(&edit.section));
        let at = d.subjects.first().unwrap_or(&own);
        if d.lifecycle != "open" || d.answer.is_some() {
            return Err(
                Reject::new(TEXT.fill("suggestion-answered", &[("id", name)]))
                    .repair(TEXT.fill("suggestion-answered-repair", &[("place", at)])),
            );
        }
        let after = self.with_edit(edit).ok_or_else(|| {
            Reject::new(TEXT.fill("suggestion-unfit", &[("id", name)]))
                .repair(TEXT.get("suggestion-unfit-repair").into())
        })?;
        let section = at.split_once('#').map_or(edit.section.as_str(), |(_, s)| s);
        let nothing = || Reject::new(TEXT.fill("suggestion-adds-nothing", &[("id", name)]));
        let part = after.part(section).ok_or_else(nothing)?;
        let quote = match self.docs[&edit.doc].part(section) {
            Some(now) => Some(
                runs(part, |s| !now.sentences.contains(s))
                    .into_iter()
                    .find(|run| part.flat.contains(run.as_str()))
                    .ok_or_else(nothing)?,
            ),
            None => None,
        };
        Ok(Found {
            set,
            suggestion: Some(Suggested {
                id,
                intent_hash: quote.is_none().then(|| after.hash_at(Some(section))),
            }),
            anchor: Anchor::Text {
                doc: edit.doc.clone(),
                section: Some(section.to_string()),
                quote,
            },
        })
    }

    // A document with one suggested edit in it. None when the edit no longer fits.
    pub fn with_edit(&self, edit: &SuggestedEdit) -> Option<Doc> {
        let text = crate::vfs::read_to_string(self.root.join(&edit.doc)).ok()?;
        let raw = self.docs.get(&edit.doc)?.part(&edit.section);
        let landed = ProseEdit::locate(
            &edit.doc,
            &edit.section,
            raw.map(|p| p.raw.as_str()),
            &text,
            &edit.old_text,
            &edit.new_text,
        )
        .ok()?;
        Doc::from_bytes(&edit.doc, landed.full.as_bytes())
    }

    fn find_requirement(&self, id: &str) -> Result<Found, Reject> {
        let (set, id) = self.local(id);
        let set = set.filter(|i| {
            let store = &self.sets[*i].store;
            store.graph.requirements.contains_key(store.resolve_id(&id))
        });
        match set {
            Some(set) => {
                let id = self.sets[set].store.resolve_id(&id).to_string();
                Ok(Found::at(set, Anchor::Requirement(id)))
            }
            None => Err(
                Reject::new(TEXT.fill("no-such-requirement", &[("name", &id)]))
                    .repair(TEXT.get("no-such-requirement-repair").into()),
            ),
        }
    }

    // The section that holds a quote: the named one or one under it, else the one place
    // of the document that does.
    fn section_of_quote(
        &self,
        doc: &str,
        section: Option<&str>,
        quote: &str,
    ) -> Result<String, Reject> {
        let d = &self.docs[doc];
        let mut found = holding(d, section, quote);
        if let Some(own) = found.iter().find(|p| Some(p.section.as_str()) == section) {
            return Ok(own.section.clone());
        }
        if found.is_empty() {
            found = holding(d, None, quote);
        }
        match found.as_slice() {
            [one] => Ok(one.section.clone()),
            [] => {
                let at = place(doc, section);
                let error = Reject::new(TEXT.fill("quote-missing", &[("place", &at)]));
                Err(match self.nearest_sentence(doc, section, quote) {
                    Some(sentence) => error.repair(TEXT.fill(
                        "quote-missing-near",
                        &[("sentence", &crate::llm::truncate(&sentence, 240))],
                    )),
                    None => error.repair(TEXT.get("quote-missing-repair").into()),
                })
            }
            several => Err(
                Reject::new(TEXT.fill("several-quotes", &[("document", doc)])).repair(choices(
                    several.iter().map(|p| place(doc, Some(&p.section))),
                )),
            ),
        }
    }

    pub fn no_link(&self, id: &str) -> Reject {
        let error = Reject::new(TEXT.fill("no-such-link", &[("name", id)]));
        // An id is words and a hash: the words may still name one link.
        let words = id.rsplit_once('-').map_or(id, |(words, _)| words);
        let near: Vec<&String> = self
            .links()
            .map(|(_, id, _)| id)
            .filter(|i| i.rsplit_once('-').map_or(i.as_str(), |(w, _)| w) == words)
            .collect();
        match near.as_slice() {
            [] => error,
            [one] => error.repair(did_you_mean(one)),
            several => error.repair(choices(several)),
        }
    }

    // ---- files ----

    // The file of the project a path names.
    pub fn find_file(&self, name: &str) -> Result<String, Reject> {
        let Some(path) = relative(&self.root, name).filter(|p| !p.is_empty()) else {
            return Err(Reject::new(TEXT.fill("outside-project", &[("name", name)])));
        };
        if self.docs.contains_key(&path) {
            return Err(
                Reject::new(TEXT.fill("document-as-file", &[("name", &path)]))
                    .repair(TEXT.get("document-as-file-repair").into()),
            );
        }
        if path == ".jazyk" || path.starts_with(".jazyk/") {
            return Err(Reject::new(TEXT.fill("own-file", &[("name", &path)])));
        }
        let at = self.root.join(&path);
        if at.vis_file() {
            return Ok(path);
        }
        if at.vis_dir() {
            return Err(
                Reject::new(TEXT.fill("folder-as-file", &[("name", &path)])).repair(TEXT.fill(
                    "folder-as-file-repair",
                    &[("name", path.trim_end_matches('/'))],
                )),
            );
        }
        // The end of a path names the one file that has it.
        let mut ends = self.ending_in(&path);
        ends.retain(|end| !end.ends_with('/'));
        let error = Reject::new(TEXT.fill("no-such-file", &[("name", &path)]));
        match ends.as_slice() {
            [one] => return Ok((*one).clone()),
            [] => {}
            several => return Err(error.repair(choices(several))),
        }
        Err(match self.nearest_file(&path) {
            Some(near) => error.repair(did_you_mean(&near)),
            None => error,
        })
    }

    // ---- components ----

    // The component a call names, as the set and the id its mapping is stored under: an
    // entity by id or name, or the design section that describes it.
    pub fn find_component(&self, name: &str) -> Result<(usize, String), Reject> {
        let name = name.trim().trim_matches('`');
        let (set, key) = self.component_key(name)?;
        // One mapping per component: an entity may have one under its section already, and a
        // section one under its entity.
        let entity = self.component_of(set, &key, None, &[]).entity;
        let own = || self.components().iter().filter(|c| c.set == set);
        let held = own()
            .find(|c| c.key == key)
            .or_else(|| own().find(|c| c.entity.is_some() && c.entity == entity));
        Ok((set, held.map_or(key, |c| c.key.clone())))
    }

    fn component_key(&self, name: &str) -> Result<(usize, String), Reject> {
        if name.starts_with("ent:") {
            let (set, id) = self.local(name);
            let live = set.and_then(|i| {
                let store = &self.sets[i].store;
                let id = store.resolve_id(&id);
                store
                    .graph
                    .entities
                    .contains_key(id)
                    .then(|| (i, id.to_string()))
            });
            return live.ok_or_else(|| {
                let words = id.trim_start_matches("ent:").replace('-', " ");
                self.no_component(name, &words)
            });
        }
        let is_place = name.contains('#')
            || md::supported_format(Path::new(name)) && self.find_doc(name).is_ok();
        if is_place {
            let Found {
                set,
                anchor: Anchor::Text { doc, section, .. },
                ..
            } = self.find_intent(name, None)?
            else {
                return Err(self.no_component(name, name));
            };
            // A whole document describes the component of its first heading.
            let part = match &section {
                Some(s) => self.docs[&doc].part(s),
                None => self.docs[&doc].parts.iter().find(|p| !p.title.is_empty()),
            };
            let Some(part) = part else {
                return Err(self.no_component(name, name));
            };
            return Ok((set, place(&doc, Some(&part.section))));
        }
        // A plain name.
        let entities: Vec<(usize, String)> = (0..self.sets.len())
            .filter_map(|i| Some((i, self.entity_named(i, name)?)))
            .collect();
        match entities.as_slice() {
            [one] => return Ok(one.clone()),
            [] => {}
            several => {
                return Err(
                    Reject::new(TEXT.fill("several-components", &[("name", name)]))
                        .repair(choices(several.iter().map(|(set, id)| self.wire(*set, id)))),
                )
            }
        }
        let sections: Vec<(usize, String)> = self
            .docs
            .iter()
            .flat_map(|(path, d)| {
                d.parts
                    .iter()
                    .filter(|p| !p.title.is_empty() && key_of(&p.title) == key_of(name))
                    .map(move |p| (path, p))
            })
            .map(|(path, p)| (self.home(path), place(path, Some(&p.section))))
            .collect();
        match sections.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(self.no_component(name, name)),
            several => Err(
                Reject::new(TEXT.fill("several-components", &[("name", name)]))
                    .repair(choices(several.iter().map(|(_, at)| at))),
            ),
        }
    }

    fn no_component(&self, name: &str, words: &str) -> Reject {
        let error = Reject::new(TEXT.fill("no-such-component", &[("name", name)]));
        let near: Vec<String> = self
            .sets
            .iter()
            .enumerate()
            .flat_map(|(i, view)| {
                view.store
                    .search(words)
                    .into_iter()
                    .map(move |(id, name, _)| format!("{} ({name})", self.wire(i, &id)))
            })
            .collect();
        // A design section can be the component, so one with a word of the name fits.
        let telling = |text: &str| super::links::telling(&key_of(text));
        let want = telling(words);
        let sections = self.docs.iter().flat_map(|(path, d)| {
            d.parts
                .iter()
                .filter(|p| !want.is_disjoint(&telling(&p.title)))
                .map(move |p| place(path, Some(&p.section)))
        });
        let near: Vec<String> = near.into_iter().chain(sections).take(CHOICES).collect();
        error.repair(if near.is_empty() {
            TEXT.get("no-such-component-repair").into()
        } else {
            TEXT.fill("no-such-component-near", &[("choices", &near.join(", "))])
        })
    }

    // A component's paths as patterns: a folder stands for everything in it.
    pub fn find_pattern(&self, name: &str) -> Result<String, Reject> {
        let outside = || Reject::new(TEXT.fill("outside-project", &[("name", name)]));
        let trimmed = name.trim().replace('\\', "/");
        // Wildcards pass through: only the plain part of a pattern is a path.
        let pattern = relative(&self.root, &trimmed).ok_or_else(outside)?;
        if pattern.is_empty() {
            // The project root itself.
            return Ok("**".into());
        }
        if pattern == ".jazyk" || pattern.starts_with(".jazyk/") {
            return Err(Reject::new(TEXT.fill("own-file", &[("name", &pattern)])));
        }
        if let Err(why) = globset::GlobBuilder::new(&pattern)
            .literal_separator(true)
            .build()
        {
            return Err(Reject::new(
                TEXT.fill("bad-pattern", &[("name", name), ("why", &why.to_string())]),
            ));
        }
        let wild = pattern.contains(['*', '?', '[', '{']);
        let folder = format!("{pattern}/");
        if !wild
            && (trimmed.ends_with('/')
                || self.root.join(&pattern).vis_dir()
                || self
                    .files
                    .range(folder.clone()..)
                    .next()
                    .is_some_and(|f| f.starts_with(&folder)))
        {
            return Ok(format!("{pattern}/**"));
        }
        Ok(pattern)
    }
}

// The sentences of a section that are asked for, each run of them in one piece where the
// section holds it so.
pub(super) fn runs(part: &Part, asked: impl Fn(&String) -> bool) -> Vec<String> {
    let mut runs: Vec<String> = Vec::new();
    let mut open = false;
    for sentence in &part.sentences {
        if !asked(sentence) {
            open = false;
            continue;
        }
        let longer = runs.last().map(|run| format!("{run} {sentence}"));
        match longer.filter(|run| open && part.flat.contains(run.as_str())) {
            Some(run) => *runs.last_mut().expect("a run is open") = run,
            None => runs.push(sentence.clone()),
        }
        open = true;
    }
    runs
}

pub(super) fn slugged(fragment: &str) -> String {
    fragment
        .trim_matches('/')
        .split('/')
        .map(md::slug)
        .collect::<Vec<_>>()
        .join("/")
}

// The letters and digits of a heading or an anchor. GitHub drops a heading's punctuation
// from its anchor, a reference has a dash there.
pub(super) fn letters(name: &str) -> String {
    let kept = name.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

// The sections a fragment can mean: the one with that reference, else every one whose
// reference ends in it, else every one whose heading or whose anchor it is.
pub(super) fn named_sections<'a>(d: &'a Doc, fragment: &str) -> Vec<&'a Part> {
    if let Some(part) = d.part(fragment) {
        return vec![part];
    }
    let bare = fragment.trim_matches('/');
    let ends = |tail: &str| -> Vec<&'a Part> {
        let tail = format!("/{tail}");
        d.parts
            .iter()
            .filter(|p| p.section.ends_with(&tail))
            .collect()
    };
    let mut found = ends(bare);
    if found.is_empty() {
        found = ends(&slugged(fragment));
    }
    let name = letters(bare);
    if found.is_empty() && !name.is_empty() {
        let titled = |p: &&Part| letters(&md::heading_text(&p.title)) == name;
        found = d.parts.iter().filter(titled).collect();
    }
    found
}

// The sections at or under one that contain a quote.
fn holding<'a>(d: &'a Doc, section: Option<&'a str>, quote: &str) -> Vec<&'a Part> {
    d.under(section)
        .filter(|p| p.flat.contains(quote))
        .collect()
}

// A quote without the marks a call may wrap it in.
fn unquoted(quote: &str) -> String {
    let q = fold(quote);
    let pairs = [('"', '"'), ('\u{201c}', '\u{201d}'), ('`', '`')];
    for (open, close) in pairs {
        if q.chars().count() > 2 && q.starts_with(open) && q.ends_with(close) {
            let inner = &q[open.len_utf8()..q.len() - close.len_utf8()];
            if !inner.contains(open) && !inner.contains(close) {
                return inner.trim().to_string();
            }
        }
    }
    q
}

// The sections whose reference shares a word with what a call named, else the document's
// first ones.
fn near_sections(d: &Doc, name: &str) -> Vec<String> {
    let words = |t: &str| -> BTreeSet<String> {
        t.split(['/', '-'])
            .filter(|w| w.len() > 2)
            .map(ids::slug)
            .collect()
    };
    let want = words(name);
    let mut scored: Vec<(usize, &Part)> = d
        .parts
        .iter()
        .filter(|p| !p.title.is_empty())
        .map(|p| (words(&p.section).intersection(&want).count(), p))
        .collect();
    if scored.iter().any(|(n, _)| *n > 0) {
        scored.retain(|(n, _)| *n > 0);
        scored.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    }
    scored.into_iter().map(|(_, p)| p.section.clone()).collect()
}
