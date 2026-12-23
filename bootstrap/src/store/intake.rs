// The documents a write takes in with its facts.
// Mirrors docs/compiler/graph.md#the-documents-a-commit-takes-in.
use super::*;
use crate::reconcile::ParsedDocs;

#[derive(Clone, Debug, Default)]
pub struct Intake {
    // The documents the write is about. None takes in all of them.
    pub about: Option<BTreeSet<String>>,
    // What a batch found that opened without a write. Its base holds the texts it read.
    pub opened: Option<Opened>,
}

impl Intake {
    pub(crate) fn part(about: BTreeSet<String>) -> Intake {
        Intake {
            about: Some(about),
            opened: None,
        }
    }
}

// The store a batch found when it opened in memory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub generation: u64,
    // Each document whose text had moved on, with a print of its record. None is a new one.
    pub behind: BTreeMap<String, Option<String>>,
}

// Two records with one print hold the same text.
fn print(rec: &DocRecord) -> String {
    let sections = rec
        .sections
        .iter()
        .map(|(at, s)| format!("{at} {}", s.hash));
    let lines: Vec<String> = [rec.content_hash.clone()]
        .into_iter()
        .chain(sections)
        .collect();
    hash_hex(&lines.join("\n"))
}

// The documents that some ops quote, cite, mark, or edit, and the ones that state the facts
// they change. A finding only names its sections, and a fact that gets a second source or a
// criterion is not changed by it.
pub(crate) fn documents_of(ops: &[Op], store: &Store) -> BTreeSet<String> {
    fn named(v: &serde_json::Value, store: &Store, docs: &mut BTreeSet<String>) {
        if let Some(doc) = v.get("doc").and_then(|doc| doc.as_str()) {
            docs.insert(doc.to_string());
        }
        // A derived fact cites the sections it follows from, or the one that lacks its quote.
        let cited = v.as_str().and_then(split_section_ref).map(|(doc, _)| doc);
        let derived = v.get("derived").map(|_| Provenance::deserialize(v));
        let lacks = derived.and_then(|p| Some(p.ok()?.unquoted_source()?.doc));
        let cited = cited.into_iter().chain(lacks);
        docs.extend(cited.filter(|doc| store.docs.contains_key(doc)));
        let fields = v.as_object().into_iter().flat_map(|fields| fields.values());
        let entries = v.as_array().into_iter().flatten();
        fields.chain(entries).for_each(|v| named(v, store, docs));
    }
    let finding = |op: &&Op| {
        matches!(
            op,
            Op::ReportDiagnostic { .. }
                | Op::ResolveDiagnostic { .. }
                | Op::TriageDiagnostic { .. }
                | Op::UpdateDiagnosticPrompt { .. }
                | Op::AnswerDiagnostic { .. }
        )
    };
    let mut docs = BTreeSet::new();
    for op in ops.iter().filter(|op| !finding(op)) {
        let adds = matches!(op, Op::AddRequirementSource { .. });
        let op = serde_json::to_value(op).unwrap_or_default();
        named(&op, store, &mut docs);
        if !adds {
            let changed = ["id", "keep", "absorb"].map(|key| op[key].as_str());
            docs.extend(documents_behind(changed.into_iter().flatten(), store));
        }
    }
    docs
}

// The documents that state some requirements and criteria.
pub(crate) fn documents_behind<'a>(
    ids: impl Iterator<Item = &'a str>,
    store: &Store,
) -> BTreeSet<String> {
    let facts = ids.filter(|id| !id.starts_with("ent:"));
    let quotes = facts.flat_map(|id| store.graph.quotes_of(id));
    quotes.map(|quote| quote.doc.clone()).collect()
}

impl Store {
    // The documents that say something else than their records, the new ones, and the ones
    // that are gone.
    pub(super) fn changed_docs(&self, parsed: &ParsedDocs) -> BTreeSet<String> {
        let stands = |doc: &String, rec: &DocRecord| {
            let now = parsed.get(doc);
            now.is_some_and(|(hash, sections)| crate::align::stands(rec, hash, sections))
        };
        let known = self.docs.iter().filter(|(doc, rec)| !stands(doc, rec));
        let new = parsed.keys().filter(|doc| !self.docs.contains_key(*doc));
        known.map(|(doc, _)| doc).chain(new).cloned().collect()
    }

    // What an opening in memory leaves for its commit.
    pub(crate) fn opened(&self, parsed: &ParsedDocs) -> Opened {
        let changed = self.changed_docs(parsed).into_iter();
        let found = |doc: String| (doc.clone(), self.docs.get(&doc).map(print));
        Opened {
            generation: self.status.generation,
            behind: changed.map(found).collect(),
        }
    }

    // The documents as a batch read them. One that another commit took in since stays as
    // the store has it, whichever text that is.
    pub(super) fn as_read(
        &self,
        read: &BTreeMap<String, DocRecord>,
        opened: &Opened,
    ) -> ParsedDocs {
        let text = |rec: &DocRecord| (rec.content_hash.clone(), rec.sections.clone());
        let stored = self.docs.iter();
        let mut docs: ParsedDocs = stored.map(|(doc, rec)| (doc.clone(), text(rec))).collect();
        for (doc, found) in &opened.behind {
            if self.docs.get(doc).map(print) != *found {
                continue;
            }
            match read.get(doc) {
                Some(rec) => docs.insert(doc.clone(), text(rec)),
                None => docs.remove(doc),
            };
        }
        docs
    }

    // Name the change records that the opening minted in memory as this store numbers them.
    // One about newer text than the batch read is no record of its goals.
    pub(super) fn renumber(&self, progress: &mut CommitProgress, base: &Store, opened: &Opened) {
        let minted = base.status.changes.iter();
        let minted = minted.filter(|was| was.generation > opened.generation);
        let mut numbers: BTreeMap<&str, &ChangeRecord> = BTreeMap::new();
        let mut causes: Vec<(Cause, Cause)> = Vec::new();
        for was in minted {
            let mut records = self.status.changes.iter();
            let now = records.find(|c| c.matches_finding(&was.kind, &was.subject, &was.detail));
            if let Some(now) = now.filter(|_| self.reads_as(base, &was.subject)) {
                numbers.insert(&was.id, now);
                causes.push((was.cause(), now.cause()));
            }
        }
        let known: BTreeSet<&str> = (base.status.changes.iter())
            .filter(|was| was.generation <= opened.generation)
            .map(|was| was.id.as_str())
            .collect();
        progress.clear_records = std::mem::take(&mut progress.clear_records)
            .into_iter()
            .filter_map(|id| match numbers.get(id.as_str()) {
                Some(now) => Some(now.id.clone()),
                None => known.contains(id.as_str()).then_some(id),
            })
            .collect();
        for failed in &mut progress.failed {
            let cause = failed.goal.cause.as_ref();
            let now = causes.iter().find(|(was, _)| Some(was) == cause);
            if let Some((_, now)) = now {
                failed.goal.cause = Some(now.clone());
            }
        }
    }

    // Whether the subject of a record, a section or a document, says here what it says there.
    fn reads_as(&self, other: &Store, subject: &str) -> bool {
        let said = |store: &Store| match split_section_ref(subject) {
            Some((doc, section)) => {
                let rec = store.docs.get(&doc)?;
                Some(rec.sections.get(&section)?.hash.clone())
            }
            None => Some(store.docs.get(subject)?.content_hash.clone()),
        };
        said(self) == said(other)
    }
}
