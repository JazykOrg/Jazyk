// Documents a person owns: the text an agent suggests for them, and the text it wrote
// into them itself. Mirrors docs/compiler/authority.md.
use super::change::is_under;
use super::items::{self, fold, place, Anchor, Link};
use super::links::Holder;
use super::report::listed;
use super::resolve::Reject;
use super::rewrites::{rewrites, Rewrite};
use super::world::{At, Doc, Refusal, World};
use super::TEXT;
use crate::followups::{FollowUp, Severity};
use crate::llm::truncate;
use crate::md;
use crate::model::{Diagnostic, DiagnosticPrompt, PromptOption, SuggestedEdit};
use crate::store::{Commit, Op, Store};
use serde_json::{json, Value};
use std::path::Path;

// The rule of a suggestion. Mirrors docs/compiler/model/diagnostic.md#suggestions.
pub const RULE: &str = "doc-suggestion";
// The answer that declines one.
const REJECT: &str = "reject";

// The edit a suggestion would land.
pub fn suggested_edit(d: &Diagnostic) -> Option<&SuggestedEdit> {
    if d.rule != RULE {
        return None;
    }
    d.prompt.as_ref()?.options.first()?.edit.as_ref()
}

// Why somebody suggested it, as the message says it.
fn reason_in(message: &str) -> Option<&str> {
    let lead = TEXT.fill("suggestion-reason", &[("reason", "")]);
    let (_, reason) = message.rsplit_once(lead.trim_end())?;
    Some(reason.trim()).filter(|r| !r.is_empty())
}

// Why a question is asked, beside the question itself.
pub fn why(d: &Diagnostic) -> Option<&str> {
    match d.rule == RULE {
        true => reason_in(&d.message),
        false => d.reasoning.as_deref().map(str::trim),
    }
    .filter(|why| !why.is_empty())
}

pub enum Suggestion {
    Open,
    Landed,
    Declined,
}

// What became of a suggestion.
// Mirrors docs/compiler/authority.md#working-against-a-suggestion.
pub fn outcome(store: &Store, id: &str) -> Suggestion {
    match store.graph.diagnostics.get(store.resolve_id(id)) {
        Some(d) if d.lifecycle == "open" && d.answer.is_none() => Suggestion::Open,
        Some(d) if d.answer.as_ref().is_some_and(|a| a.choice == Some(0)) => Suggestion::Landed,
        _ => Suggestion::Declined,
    }
}

// Text for a section of a document: the edit that lands it.
struct Proposal {
    set: usize,
    edit: SuggestedEdit,
    // The section it is about, which may not exist yet.
    at: String,
}

// A suggestion one call filed: its set, its id there, and where its text goes.
pub struct Filed {
    pub set: usize,
    pub id: String,
    pub goes: String,
}

// The keys of a suggestion, the ones other tools use for the same things included.
const KEYS: [&str; 11] = [
    "section", "intent", "document", "doc", "text", "new_text", "newText", "old_text", "oldText",
    "quote", "reason",
];

// What an edit does to its section: the text that comes or goes, and the text it stands
// after or replaces.
struct Shown {
    does: &'static str,
    text: String,
    beside: String,
}

fn shown(at: &str, edit: &SuggestedEdit) -> Shown {
    let (old, new) = (fold(&edit.old_text), fold(&edit.new_text));
    let opens = at != place(&edit.doc, Some(&edit.section));
    let last = md::sentences(&edit.old_text).pop().unwrap_or_default();
    let (does, text, beside) = match new.strip_prefix(&old) {
        Some(added) if opens => ("open", added.trim(), String::new()),
        Some(added) if last.is_empty() => ("add", added.trim(), String::new()),
        Some(added) => ("after", added.trim(), fold(&last)),
        None if new.is_empty() => ("remove", old.as_str(), old.clone()),
        None => ("change", new.as_str(), old.clone()),
    };
    Shown {
        does,
        text: truncate(text, 400),
        beside: truncate(&beside, 120),
    }
}

// Where the text of a suggestion goes, for whoever filed it.
fn goes(at: &str, edit: &SuggestedEdit) -> String {
    let Shown { does, beside, .. } = shown(at, edit);
    let about = [("place", at), ("beside", beside.as_str())];
    let known = usize::from(!matches!(does, "add" | "open")) + 1;
    TEXT.fill(&format!("suggestion-{does}-goes"), &about[..known])
}

// A new version of a document a person owns, as one suggestion per section it changes.
// The reply names what was filed; the document stays as it is.
// Mirrors docs/compiler/authority.md#suggestions.
pub fn suggest_text(at: &At, path: &str, text: &str, reason: &str) -> Result<Value, Refusal> {
    let world = World::load(at)?;
    let missing = || {
        Refusal::new(
            "no-such-document",
            TEXT.fill("no-such-document", &[("name", path)]),
        )
    };
    let was = world.docs.get(path).ok_or_else(missing)?;
    let now = Doc::from_bytes(path, text.as_bytes()).ok_or_else(missing)?;
    file_all(&world, path, rewrites(path, was, &now), reason)
}

// One edit for a document a person owns, with the graph's side of it.
pub fn suggest_edit(at: &At, edit: SuggestedEdit, reason: &str) -> Result<Value, Refusal> {
    let path = edit.doc.clone();
    let at_section = edit.section.clone();
    let change = Rewrite {
        at: at_section,
        edit,
    };
    file_all(&World::load(at)?, &path, vec![change], reason)
}

fn file_all(
    world: &World,
    path: &str,
    changes: Vec<Rewrite>,
    reason: &str,
) -> Result<Value, Refusal> {
    let set = world.home(path);
    let mut filed = Vec::new();
    for change in changes {
        let section = place(path, Some(&change.at));
        let id = file(world.sets[set].out(), &section, change.edit, reason.trim())
            .map_err(|m| Refusal::new("not-recorded", m))?;
        filed.push(json!({"id": world.wire(set, &id), "section": section}));
    }
    let note = if filed.is_empty() {
        "suggested-nothing"
    } else {
        "suggested-instead"
    };
    Ok(json!({
        "path": path,
        "written": false,
        "suggestions": filed,
        "note": TEXT.get(note),
    }))
}

impl World {
    // File a suggestion for one section. A second one for the same section replaces the
    // first while nobody answered it. A dry run only holds it in memory, so the rest of
    // the call reads as if it were filed. Mirrors docs/compiler/authority.md#suggestions.
    pub fn suggest(&mut self, item: &Value, dry: bool) -> Result<Filed, Reject> {
        let Proposal { set, edit, at } = self.proposal(item)?;
        let reason = item["reason"].as_str().unwrap_or_default().trim();
        let goes = goes(&at, &edit);
        if !dry {
            let id = file(self.sets[set].out(), &at, edit, reason).map_err(Reject::new)?;
            return Ok(Filed { set, id, goes });
        }
        let store = &mut self.sets[set].store;
        let id = open_at(store, &at).unwrap_or_else(|| {
            store.mint_diag_id(RULE, std::slice::from_ref(&at), &Default::default())
        });
        let diagnostic = suggestion(&at, edit, reason);
        store.graph.diagnostics.insert(id.clone(), diagnostic);
        self.forget_links();
        Ok(Filed { set, id, goes })
    }

    // The suggestions that wait for a person and that no code is linked to: the set, the
    // id, and the edit of each.
    pub fn unlinked_suggestions(&self) -> Vec<(usize, &String, &SuggestedEdit)> {
        let mut out = Vec::new();
        for (set, view) in self.sets.iter().enumerate() {
            for (id, d) in &view.store.graph.diagnostics {
                if d.lifecycle != "open" || d.answer.is_some() || d.triage.is_some() {
                    continue;
                }
                let mut links = view.links.values();
                if let Some(edit) = suggested_edit(d) {
                    if !links.any(|l| l.implements() && l.suggestion.as_ref() == Some(id)) {
                        out.push((set, id, edit));
                    }
                }
            }
        }
        out
    }

    fn proposal(&self, item: &Value) -> Result<Proposal, Reject> {
        let shape = |error: String| Reject::new(error).repair(TEXT.get("suggestion-shape").into());
        // What nobody reads would be lost without a word.
        let mut keys = item
            .as_object()
            .into_iter()
            .flat_map(|fields| fields.keys());
        if let Some(other) = keys.find(|k| !KEYS.contains(&k.as_str())) {
            return Err(shape(TEXT.fill("no-such-key", &[("name", other)])));
        }
        // The spellings of the other tools are understood too.
        let any = |names: &[&str]| names.iter().find_map(|n| item[*n].as_str());
        let old = any(&["old_text", "oldText", "quote"]).unwrap_or("").trim();
        let text = match any(&["text", "new_text", "newText"]).map(str::trim) {
            Some(text) if !text.is_empty() || !old.is_empty() => text,
            _ => return Err(shape(TEXT.get("suggestion-needs-text").into())),
        };
        let any = |names: &[&str]| any(names).unwrap_or("");
        let mut name = any(&["section", "intent"]).to_string();
        let document = any(&["document", "doc"]);
        if !document.is_empty() && !name.starts_with(document) {
            name = format!("{document}#{}", name.trim_start_matches('#'));
        }
        let name = name.as_str();
        let (doc, fragment) = name.split_once('#').unwrap_or((name, ""));
        let doc = self.find_doc(doc)?;
        let set = self.home(&doc);
        let d = &self.docs[&doc];
        let section = if fragment.trim().is_empty() {
            d.parts.first().map(|p| p.section.clone())
        } else {
            self.find_section(&doc, fragment).ok()
        };
        if !old.is_empty() {
            let flat = fold(old);
            let part = section
                .as_deref()
                .and_then(|s| d.part(s))
                .filter(|p| p.flat.contains(&flat))
                .or_else(|| d.parts.iter().find(|p| p.flat.contains(&flat)))
                .ok_or_else(|| {
                    let near = self.nearest_sentence(&doc, section.as_deref(), old);
                    let near = near.map(|s| {
                        TEXT.fill("suggestion-old-near", &[("sentence", &truncate(&s, 240))])
                    });
                    Reject::new(TEXT.fill("suggestion-old-missing", &[("place", name)]))
                        .repair(near.unwrap_or_else(|| TEXT.get("quote-missing-repair").into()))
                })?;
            return Ok(Proposal {
                set,
                at: place(&doc, Some(&part.section)),
                edit: SuggestedEdit {
                    doc: doc.clone(),
                    section: part.section.clone(),
                    old_text: old.into(),
                    new_text: text.into(),
                    facts: Vec::new(),
                },
            });
        }
        // New text wraps where its document does, as every edit of prose.
        let raw: Vec<&str> = d.parts.iter().map(|p| p.raw.as_str()).collect();
        let text = &crate::store::paragraph(&raw.join("\n"), text);
        let (part, text, at) = match section.as_deref().and_then(|s| d.part(s)) {
            Some(part) => (part, text.clone(), part.section.clone()),
            // A section nobody wrote yet goes under the nearest heading that exists.
            None => {
                let wanted = format!("/{}", fragment.trim().trim_matches('/'));
                let part = d
                    .parts
                    .iter()
                    .filter(|p| is_under(&wanted, &p.section))
                    .max_by_key(|p| p.section.len())
                    .or_else(|| d.parts.iter().find(|p| !p.title.is_empty()))
                    .or(d.parts.first())
                    .ok_or_else(|| Reject::new(TEXT.fill("no-such-document", &[("name", name)])))?;
                (part, headed(text, part.section.as_str(), &wanted), wanted)
            }
        };
        let old = tail_of(&part.raw).ok_or_else(|| {
            Reject::new(TEXT.fill(
                "quote-missing",
                &[("place", &place(&doc, Some(&part.section)))],
            ))
        })?;
        let edit = SuggestedEdit {
            doc: doc.clone(),
            section: part.section.clone(),
            new_text: format!("{old}\n\n{text}"),
            old_text: old,
            facts: Vec::new(),
        };
        // A new section is where its heading lands, however the call named it.
        let at = self
            .with_edit(&edit)
            .and_then(|after| after.parts.into_iter().find(|p| !d.has(&p.section)))
            .map_or(at, |p| p.section);
        Ok(Proposal {
            set,
            at: place(&doc, Some(&at)),
            edit,
        })
    }

    // ---- what waits for a person ----

    // The code of a suggestion's section that the change edited, when nothing is linked to
    // the suggestion yet: it may do what the suggestion says.
    fn code_beside(&self, id: &str, set: usize, at: &str, edit: &SuggestedEdit) -> Vec<String> {
        let mut loose = self.unlinked_suggestions().into_iter();
        if at != place(&edit.doc, Some(&edit.section))
            || !loose.any(|(s, other, _)| s == set && other == id)
        {
            return Vec::new();
        }
        let mut files: Vec<String> = Vec::new();
        for holder in self.holders_at(&edit.doc, &edit.section) {
            let Holder::Link(set, id) = holder else {
                continue;
            };
            for path in self.sets[set].links[&id].paths() {
                if self.is_edited(path) && self.exists(path) && !files.iter().any(|f| f == path) {
                    files.push(path.to_string());
                }
            }
        }
        files
    }

    pub(super) fn of_authority(&self, out: &mut Vec<(usize, FollowUp)>) {
        for (set, view) in self.sets.iter().enumerate() {
            for (id, d) in &view.store.graph.diagnostics {
                if d.lifecycle != "open" || d.answer.is_some() || d.triage.is_some() {
                    continue;
                }
                let Some(edit) = suggested_edit(d) else {
                    continue;
                };
                let at = d
                    .subjects
                    .first()
                    .cloned()
                    .unwrap_or_else(|| place(&edit.doc, Some(&edit.section)));
                let known = self.wire(set, id);
                let files = self.code_beside(id, set, &at, edit);
                let action = match files.is_empty() {
                    true => "pending-suggestion-do",
                    false => "pending-suggestion-link-do",
                };
                let mut f = FollowUp::new("pending-suggestion", Severity::Info, id)
                    .says(
                        TEXT.fill("pending-suggestion-note", &[("place", &at)]),
                        TEXT.fill(action, &[("id", &known)]),
                    )
                    .excerpt(&shown(&at, edit).text)
                    .part(d.message.clone())
                    .about([at, place(&edit.doc, Some(&edit.section))]);
                if !files.is_empty() {
                    f = f.synced_by(json!({"links": [{"intent": known, "files": files}]}));
                }
                out.push((set, f));
            }
        }
        for (set, id, link) in self.links() {
            let Some(authored) = &link.authored else {
                continue;
            };
            let state = self.state(set, id, link);
            let Some((doc, section)) = &state.at else {
                continue;
            };
            // A person who edited the text has seen it.
            let same = self
                .docs
                .get(doc)
                .is_some_and(|d| d.hash_at(section.as_deref()) == *authored);
            if !same || !self.is_human(doc) {
                continue;
            }
            let at = place(doc, section.as_deref());
            out.push((
                set,
                FollowUp::new("review-intent", Severity::Info, &at)
                    .says(
                        TEXT.get("review-intent-note").into(),
                        TEXT.get("review-intent-do").into(),
                    )
                    .excerpt(&self.excerpt_at(&state))
                    .part(authored.clone()),
            ));
        }
    }

    // The changed sections of documents a person owns whose author nobody named yet.
    // Mirrors docs/compiler/authority.md#edits-by-hand.
    pub fn unattributed(&self) -> Vec<(String, String)> {
        self.change
            .own_sections()
            .filter(|(doc, _)| self.is_human(doc))
            .filter_map(|(doc, section)| {
                let part = self.docs.get(doc)?.part(section)?;
                let at = place(doc, Some(section));
                let asked = self
                    .baseline
                    .as_ref()
                    .is_some_and(|b| b.asked.get(&at) == Some(&part.hash));
                let named = self.links().any(|(set, id, link)| {
                    link.authored.is_some()
                        && self.state(set, id, link).place().as_deref() == Some(at.as_str())
                });
                (!asked && !named && !self.landed(doc, part.flat.as_str()))
                    .then(|| (at, part.hash.clone()))
            })
            .collect()
    }

    // Whether a section holds a suggestion a person accepted.
    fn landed(&self, doc: &str, flat: &str) -> bool {
        self.sets.iter().any(|view| {
            view.store.graph.diagnostics.values().any(|d| {
                d.answer.as_ref().is_some_and(|a| a.choice == Some(0))
                    && suggested_edit(d)
                        .is_some_and(|e| e.doc == doc && flat.contains(&fold(&e.new_text)))
            })
        })
    }

    pub fn author_question(&self, sections: &[(String, String)]) -> Value {
        json!({
            "sections": sections.iter().map(|(at, _)| at).collect::<Vec<_>>(),
            "question": TEXT.fill(
                "authored-by",
                &[
                    ("sections", &listed(sections.iter().map(|(at, _)| at))),
                    ("first", sections.first().map_or("", |(at, _)| at)),
                ],
            ),
        })
    }

    // The mark of text an agent wrote into a document a person owns.
    pub fn authored_mark(&self, anchor: &Anchor) -> Option<String> {
        let Anchor::Text { doc, section, .. } = anchor else {
            return None;
        };
        Some(self.docs.get(doc)?.hash_at(section.as_deref()))
    }
}

// A link that only remembers who wrote its section has done its job once somebody read it.
pub fn is_settled(world: &World, set: usize, id: &str, link: &Link) -> bool {
    if link.authored.is_none() || link.implements() || !link.refines.is_empty() {
        return false;
    }
    let state = world.state(set, id, link);
    let now = state
        .at
        .as_ref()
        .and_then(|(doc, section)| Some(world.docs.get(doc)?.hash_at(section.as_deref())));
    now != link.authored
}

// A new section's text under a heading of its own.
fn headed(text: &str, above: &str, wanted: &str) -> String {
    if text.starts_with('#') {
        return text.into();
    }
    let depth = above.split('/').filter(|s| !s.is_empty()).count() + 1;
    let slug = wanted.rsplit('/').next().unwrap_or_default();
    let mut title = slug.replace('-', " ");
    if let Some(first) = title.get(..1) {
        title = first.to_uppercase() + &title[1..];
    }
    format!("{} {title}\n\n{text}", "#".repeat(depth.clamp(1, 6)))
}

// The last lines of a section that stand once in it: what an addition follows.
fn tail_of(raw: &str) -> Option<String> {
    let body = raw.trim_end();
    let lines: Vec<&str> = body.lines().collect();
    (0..lines.len()).rev().find_map(|from| {
        let tail = lines[from..].join("\n");
        (!tail.trim().is_empty() && body.matches(&tail).count() == 1).then_some(tail)
    })
}

// A suggestion as the question it is.
fn suggestion(at: &str, edit: SuggestedEdit, reason: &str) -> Diagnostic {
    // What the person reads: the text that comes and where, or the text that goes.
    let Shown { does, text, beside } = shown(at, &edit);
    let about = [
        ("place", at),
        ("text", text.as_str()),
        ("beside", beside.as_str()),
    ];
    let known = usize::from(matches!(does, "after" | "change")) + 2;
    let mut message = TEXT.fill(&format!("suggestion-{does}-message"), &about[..known]);
    // Where an addition goes changes nothing about what is asked.
    let does = if does == "after" { "add" } else { does };
    let says = |part: &str| TEXT.get(&format!("suggestion-{does}-{part}"));
    if !reason.is_empty() {
        message.push(' ');
        message.push_str(&TEXT.fill("suggestion-reason", &[("reason", reason)]));
    }
    Diagnostic {
        rule: RULE.into(),
        severity: "info".into(),
        subjects: vec![at.to_string()],
        message,
        reasoning: None,
        lifecycle: "open".into(),
        triage: None,
        prompt: Some(DiagnosticPrompt {
            question: TEXT.fill(&format!("suggestion-{does}-question"), &[("place", at)]),
            options: vec![
                PromptOption {
                    label: says("accept").into(),
                    edit: Some(edit),
                    answer: None,
                },
                PromptOption {
                    label: TEXT.get("suggestion-reject").into(),
                    edit: None,
                    answer: Some(REJECT.into()),
                },
            ],
            freeform: false,
        }),
        answer: None,
        goal: None,
        created: None,
        updated: None,
    }
}

// A suggestion's text landed. When code is linked to it, that text has a link of its own,
// so a link of the section around it stays as current as it was.
// Mirrors docs/compiler/authority.md#working-against-a-suggestion.
pub fn landed(out: &Path, id: &str, path: &str, was: &str, now: &str) -> Result<(), String> {
    let read = |text: &str| Doc::from_bytes(path, text.as_bytes());
    let (Some(was), Some(now)) = (read(was), read(now)) else {
        return Ok(());
    };
    crate::store::with_store_lock(out, |_| {
        let links = items::load_links(out).0;
        let stands = |l: &Link| l.implements() && l.suggestion.as_deref() == Some(id);
        if !links.values().any(stands) {
            return Ok(());
        }
        let here = |l: &&Link| l.doc.as_deref() == Some(path);
        for (id, link) in links.iter().filter(|(_, l)| here(l)) {
            let section = link.section.as_deref();
            let linked = items::linked_below(links.values().filter(here), section);
            let current = link.quote.is_none()
                && link.intent_hash.is_some()
                && link.agrees_with(&was, &linked)
                && section.is_none_or(|s| now.has(s));
            if current {
                let mut link = link.clone();
                let own = || now.hash_without(section, &linked);
                link.own_hash = (!linked.is_empty()).then(own);
                link.intent_hash = Some(now.hash_at(section));
                crate::store::write_side(&items::links_dir(out), id, &link)?;
            }
        }
        Ok(())
    })
}

// The open suggestion for a section.
fn open_at(store: &Store, at: &str) -> Option<String> {
    store
        .graph
        .diagnostics
        .iter()
        .find(|(_, d)| {
            d.rule == RULE
                && d.lifecycle == "open"
                && d.subjects.first().map(String::as_str) == Some(at)
        })
        .map(|(id, _)| id.clone())
}

fn file(out: &Path, at: &str, edit: SuggestedEdit, reason: &str) -> Result<String, String> {
    let store = record(out, String::new(), suggestion(at, edit, reason))?;
    open_at(&store, at).ok_or_else(|| "the suggestion was not recorded".into())
}

// Commit what waits for a person as a graph edit of its own. The answer is the store
// after it.
pub(super) fn record(out: &Path, id: String, diagnostic: Diagnostic) -> Result<Store, String> {
    let mut store = Store::load(out);
    let report = store.apply(
        vec![Op::ReportDiagnostic { id, diagnostic }],
        &Commit {
            all_or_nothing: true,
            ..Commit::store("chat-graph-edit").without_docs()
        }
        .open(),
    );
    if report.skipped.is_empty() {
        Ok(store)
    } else {
        Err(report.skipped.join("; "))
    }
}
