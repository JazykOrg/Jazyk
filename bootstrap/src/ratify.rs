// The ratification queue by document: what waits, one document's sentences as a draft,
// and one answer for all of them in one changeset. A proposal that cannot land keeps its
// place with the reason; the others land.
// Mirrors docs/compiler/goals/ratify.md#by-document.
use crate::answer::{self, Reply};
use crate::model::{DiagnosticAnswer, SuggestedEdit};
use crate::project::Project;
use crate::store::{Commit, Op, ProseEdit, Store, WriteEdit};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

// The words after which an open proposal is somebody else's to finish.
const HANDLING: &str = "an answer session is working on the reply it has";

// One open proposal.
#[derive(Clone, Debug)]
pub struct Proposal {
    pub id: String,
    pub subjects: Vec<String>,
    // The sentence and the place it goes to. None when nothing the fact rests on has a
    // place in the documents: such a proposal is answered on its own.
    pub edit: Option<SuggestedEdit>,
    // A reply an answer session acts on now.
    pub handling: bool,
    // The prompt's options: the one that lands the sentence with its label, and the one
    // that withdraws the fact.
    accept: Option<(usize, String)>,
    retract: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    Accept,
    Retract,
}

impl Decision {
    pub fn parse(text: &str) -> Option<Decision> {
        match text {
            "accept" => Some(Decision::Accept),
            "retract" => Some(Decision::Retract),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Decision::Accept => "accept",
            Decision::Retract => "retract",
        }
    }
}

// The open proposals, oldest first.
pub fn proposals(store: &Store) -> Vec<Proposal> {
    let mut found: Vec<((u64, u64), Proposal)> = store
        .graph
        .diagnostics
        .iter()
        .filter(|(_, d)| d.rule == answer::RATIFICATION && d.lifecycle == "open")
        .filter_map(|(id, d)| {
            let status = d.answer.as_ref().map(|a| a.status.as_str());
            // A failed reply may be given again; any other one is final.
            if status.is_some_and(|s| s != "failed" && s != "handling") {
                return None;
            }
            let options = d.prompt.as_ref().map_or(&[][..], |p| &p.options);
            let accept = options.iter().enumerate().find(|(_, o)| o.edit.is_some());
            let number = |text: &str| -> u64 {
                let digits = text.trim_start_matches(|c: char| !c.is_ascii_digit());
                digits.parse().unwrap_or(0)
            };
            let made = number(d.created.as_deref().unwrap_or_default());
            let minted = number(id.rsplit('-').next().unwrap_or_default());
            Some((
                (made, minted),
                Proposal {
                    id: id.clone(),
                    subjects: d.subjects.clone(),
                    edit: accept.and_then(|(_, o)| o.edit.clone()),
                    handling: status == Some("handling"),
                    accept: accept.map(|(i, o)| (i, o.label.clone())),
                    retract: options
                        .iter()
                        .position(|o| o.answer.as_deref() == Some("retract")),
                },
            ))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    found.into_iter().map(|(_, p)| p).collect()
}

// The queue: every document with its proposals, the longest list first, then the ones
// without a place.
pub fn queue(store: &Store) -> Vec<(Option<String>, Vec<Proposal>)> {
    let mut by_doc: BTreeMap<Option<String>, Vec<Proposal>> = BTreeMap::new();
    for p in proposals(store) {
        let doc = p.edit.as_ref().map(|e| e.doc.clone());
        by_doc.entry(doc).or_default().push(p);
    }
    let mut out: Vec<_> = by_doc.into_iter().collect();
    out.sort_by_key(|(doc, list)| (doc.is_none(), std::cmp::Reverse(list.len())));
    out
}

// How many facts of each kind a list of proposals covers, in reading order.
pub fn facts(list: &[Proposal]) -> Vec<(&'static str, usize)> {
    let of = |prefix: &str| {
        let subjects = list.iter().flat_map(|p| &p.subjects);
        subjects.filter(|s| s.starts_with(prefix)).count()
    };
    [
        ("criteria", of("crit:")),
        ("requirements", of("req:")),
        ("entities", of("ent:")),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .collect()
}

// The queue for a frontend: one entry per document with its counts.
pub fn queue_value(store: &Store) -> Value {
    let mut documents = Vec::new();
    let mut unplaced = Vec::new();
    for (doc, list) in queue(store) {
        let Some(doc) = doc else {
            unplaced = list.iter().map(|p| json!(p.id)).collect();
            continue;
        };
        let mut entry = json!({"document": doc, "proposals": list.len()});
        for (kind, n) in facts(&list) {
            entry[kind] = json!(n);
        }
        documents.push(entry);
    }
    let mut v = json!({"documents": documents});
    if !unplaced.is_empty() {
        v["unplaced"] = json!(unplaced);
    }
    v
}

// One document's proposals as the draft a person reads.
pub fn draft_value(store: &Store, document: &str) -> Value {
    let list: Vec<Value> = of_document(store, document)
        .iter()
        .filter_map(|p| {
            let e = p.edit.as_ref()?;
            let mut v = json!({
                "id": p.id,
                "subjects": p.subjects,
                "section": format!("{}#{}", e.doc, e.section),
                "sentence": e.new_text,
            });
            if !e.old_text.trim().is_empty() {
                v["replaces"] = json!(e.old_text);
            }
            if p.handling {
                v["handling"] = json!(true);
            }
            Some(v)
        })
        .collect();
    json!({"document": document, "proposals": list})
}

// One document's proposals in the order of its sections, so they read as one draft and
// land in the order they were made.
fn of_document(store: &Store, document: &str) -> Vec<Proposal> {
    let mut list = proposals(store);
    list.retain(|p| p.edit.as_ref().is_some_and(|e| e.doc == document));
    let sections = store.docs.get(document).map(|d| &d.sections);
    list.sort_by_key(|p| {
        let section = p.edit.as_ref().map(|e| e.section.as_str());
        let at = section.and_then(|s| sections?.get(s));
        at.map_or(usize::MAX, |s| s.lines[0])
    });
    list
}

// Answer every open proposal of one document. Refused when it has none.
pub fn answer_document(
    project: &Project,
    out: &Path,
    document: &str,
    decision: Decision,
    write: Option<WriteEdit>,
) -> Result<Value, String> {
    let listed = of_document(&Store::load(out), document);
    if listed.is_empty() {
        return Err(format!("{document} has no open ratification proposals"));
    }
    let (busy, waiting): (Vec<_>, Vec<_>) = listed.into_iter().partition(|p| p.handling);
    let mut why: BTreeMap<String, String> = busy
        .iter()
        .map(|p| (p.id.clone(), HANDLING.to_string()))
        .collect();
    let at_once = match decision {
        Decision::Accept => accept(project, out, document, &waiting, &mut why, write),
        Decision::Retract => retract(out, &waiting),
    };
    // One proposal the store refuses must not hold the rest: each is answered alone.
    if at_once.is_err() {
        for p in &waiting {
            if why.contains_key(&p.id) {
                continue;
            }
            let choice = match decision {
                Decision::Accept => p.accept.as_ref().map(|(i, _)| *i),
                Decision::Retract => p.retract,
            };
            let reply = choice
                .map(Reply::Choice)
                .ok_or_else(|| format!("it has no option to {}", decision.name()))
                .and_then(|r| answer::answer(project, out, &p.id, r, write));
            if let Err(e) = reply {
                why.insert(p.id.clone(), e);
            }
        }
    }
    // What is still open says what stayed: retracting one fact can take another's
    // proposal with it.
    let left: Vec<String> = proposals(&Store::load(out))
        .into_iter()
        .map(|p| p.id)
        .collect();
    let (open, answered): (Vec<_>, Vec<_>) = busy
        .iter()
        .chain(&waiting)
        .map(|p| p.id.clone())
        .partition(|id| left.contains(id));
    let mut v = json!({
        "document": document,
        "decision": decision.name(),
        "answered": answered,
    });
    if !open.is_empty() {
        let reason = |id: &String| {
            why.get(id)
                .cloned()
                .unwrap_or_else(|| "it stayed open".into())
        };
        v["open"] = open
            .iter()
            .map(|id| json!({"id": id, "reason": reason(id)}))
            .collect();
    }
    Ok(v)
}

fn applied(choice: Option<usize>, text: &str) -> DiagnosticAnswer {
    DiagnosticAnswer {
        choice,
        text: text.to_string(),
        status: "applied".to_string(),
        error: None,
    }
}

// Land every sentence in one changeset, each on the text the one before left. A proposal
// that does not locate, or went stale, is named in `why` and left out.
fn accept(
    project: &Project,
    out: &Path,
    document: &str,
    waiting: &[Proposal],
    why: &mut BTreeMap<String, String>,
    write: Option<WriteEdit>,
) -> Result<(), String> {
    let mut s = Store::load(out);
    let (parsed, _) = crate::reconcile::parse_all(project);
    // Mirrors docs/compiler/graph.md#the-documents-a-commit-takes-in.
    let facts = waiting.iter().flat_map(|p| &p.subjects);
    let mut about = crate::store::documents_behind(facts.map(String::as_str), &s);
    about.insert(document.to_string());
    s.sync_part(&parsed, Some(&about), true);
    let path = project.root.join(document);
    let mut text =
        crate::vfs::read_to_string(&path).map_err(|e| format!("read {}: {}", path.display(), e))?;
    let mut sections = parsed
        .get(document)
        .map(|(_, sections)| sections.clone())
        .unwrap_or_default();
    let mut edits: Vec<ProseEdit> = Vec::new();
    let mut ops: Vec<Op> = Vec::new();
    for p in waiting {
        let (Some(e), Some((choice, label))) = (&p.edit, &p.accept) else {
            continue;
        };
        let raw = sections.get(&e.section).map(|sec| sec.raw.as_str());
        let landed = ProseEdit::locate(document, &e.section, raw, &text, &e.old_text, &e.new_text)
            .and_then(|prose| {
                let given = applied(Some(*choice), label);
                answer::accept_ops(&s, &p.id, &p.subjects, &prose, given).map(|ops| (prose, ops))
            });
        match landed {
            Ok((prose, more)) => {
                text = prose.full.clone();
                sections = crate::md::parse_document(Path::new(document), &text);
                edits.push(prose);
                ops.extend(more);
            }
            Err(e) => {
                why.insert(p.id.clone(), e);
            }
        }
    }
    if edits.is_empty() {
        return Ok(());
    }
    let commit = Commit {
        intake: Some(crate::store::Intake::part(about)),
        ..Commit::store("ratify")
    };
    s.dual_write_all(&project.root, &edits, ops, &commit, write)
        .map(|_| ())
}

fn retract(out: &Path, waiting: &[Proposal]) -> Result<(), String> {
    let mut s = Store::load(out);
    let ops: Vec<Op> = waiting
        .iter()
        .filter(|p| p.retract.is_some())
        .flat_map(|p| answer::withdraw_ops(&s, &p.id, &p.subjects, applied(p.retract, "retract")))
        .collect();
    if ops.is_empty() {
        return Ok(());
    }
    let commit = Commit {
        all_or_nothing: true,
        ..Commit::store("ratify").without_docs()
    };
    let report = s.apply(ops, &commit);
    if report.skipped.is_empty() {
        Ok(())
    } else {
        Err(report.skipped.join("; "))
    }
}

#[cfg(test)]
mod tests;
