// Documents a person owns: the text an agent suggests for them, and the text it wrote
// into them itself. Mirrors docs/compiler/authority.md.
use super::change::is_under;
use super::items::{fold, place, Anchor, Link};
use super::report::listed;
use super::resolve::Reject;
use super::rewrites::{rewrites, Rewrite};
use super::world::{At, Doc, Refusal, World};
use super::TEXT;
use crate::followups::{FollowUp, Severity};
use crate::llm::truncate;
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
    // The answer is the set and the id it has there.
    pub fn suggest(&mut self, item: &Value, dry: bool) -> Result<(usize, String), Reject> {
        let Proposal { set, edit, at } = self.proposal(item)?;
        let reason = item["reason"].as_str().unwrap_or_default().trim();
        if !dry {
            let id = file(self.sets[set].out(), &at, edit, reason).map_err(Reject::new)?;
            return Ok((set, id));
        }
        let store = &mut self.sets[set].store;
        let id = open_at(store, &at).unwrap_or_else(|| {
            store.mint_diag_id(RULE, std::slice::from_ref(&at), &Default::default())
        });
        let diagnostic = suggestion(&at, edit, reason);
        store.graph.diagnostics.insert(id.clone(), diagnostic);
        self.forget_links();
        Ok((set, id))
    }

    fn proposal(&self, item: &Value) -> Result<Proposal, Reject> {
        let text = item["text"].as_str().unwrap_or_default().trim();
        if text.is_empty() {
            return Err(Reject::new(TEXT.get("suggestion-needs-text").into()));
        }
        let name = item["section"]
            .as_str()
            .or_else(|| item["intent"].as_str())
            .unwrap_or_default();
        let (doc, fragment) = name.split_once('#').unwrap_or((name, ""));
        let doc = self.find_doc(doc)?;
        let set = self.home(&doc);
        let d = &self.docs[&doc];
        let old = item["old_text"].as_str().map(str::trim).unwrap_or_default();
        let section = if fragment.trim().is_empty() {
            d.parts.first().map(|p| p.section.clone())
        } else {
            self.find_section(&doc, fragment).ok()
        };
        if !old.is_empty() {
            let part = section
                .as_deref()
                .and_then(|s| d.part(s))
                .filter(|p| p.raw.contains(old))
                .or_else(|| d.parts.iter().find(|p| p.raw.contains(old)))
                .ok_or_else(|| {
                    Reject::new(TEXT.fill("quote-missing", &[("place", name)]))
                        .repair(TEXT.get("quote-missing-repair").into())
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
        let (part, text, at) = match section.as_deref().and_then(|s| d.part(s)) {
            Some(part) => (part, text.to_string(), part.section.clone()),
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
                out.push((
                    set,
                    FollowUp::new("pending-suggestion", Severity::Info, id)
                        .says(
                            TEXT.fill("pending-suggestion-note", &[("place", &at)]),
                            TEXT.fill("pending-suggestion-do", &[("id", &self.wire(set, id))]),
                        )
                        .excerpt(&d.message)
                        .part(d.message.clone())
                        .about([at, place(&edit.doc, Some(&edit.section))]),
                ));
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
            .sections
            .keys()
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
    // What the person reads: the text that comes, or the text that goes.
    let (old, new) = (fold(&edit.old_text), fold(&edit.new_text));
    let (does, shown) = match new.strip_prefix(&old) {
        Some(added) => ("add", added.trim()),
        None if new.is_empty() => ("remove", old.as_str()),
        None => ("change", new.as_str()),
    };
    let says = |part: &str| TEXT.get(&format!("suggestion-{does}-{part}"));
    let shown = truncate(shown, 400);
    let mut message = TEXT.fill(
        &format!("suggestion-{does}-message"),
        &[("place", at), ("text", &shown)],
    );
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
            ..Commit::store("chat-graph-edit")
        }
        .open(),
    );
    if report.skipped.is_empty() {
        Ok(store)
    } else {
        Err(report.skipped.join("; "))
    }
}
