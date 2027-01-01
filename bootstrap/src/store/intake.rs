// The text a write takes in with its facts.
// Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
use super::*;
use crate::align::Full;
use crate::reconcile::ParsedDocs;

type Sections = BTreeMap<String, Section>;

#[derive(Clone, Debug, Default)]
pub struct Intake {
    // The sections the write is about, as `<doc>#<section>`, and the documents it is about as a
    // whole. None takes in everything.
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
    // Each section of them that had, with the hash the store had of it. None is a new one. A
    // batch that an earlier version opened names none.
    #[serde(default)]
    pub sections: BTreeMap<String, Option<String>>,
}

// What a write took in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TookIn {
    // The sections, with the ones that went, as `<doc>#<section>`.
    pub sections: BTreeSet<String>,
    // The documents that have no other change left.
    pub docs: BTreeSet<String>,
}

impl TookIn {
    // The documents of which something came in.
    pub(crate) fn documents(&self) -> BTreeSet<String> {
        let places = self.sections.iter().filter_map(|at| split_section_ref(at));
        places.map(|(doc, _)| doc).collect()
    }
}

// The documents as if the part of a write were all that changed.
pub(super) struct Part {
    pub docs: ParsedDocs,
    // The sections of the part, and the unchanged ones that a placement of it names.
    pub reached: BTreeSet<Full>,
    pub took_in: TookIn,
}

// Two records with one print hold the same text.
fn print(rec: &DocRecord) -> String {
    let lines = [rec.content_hash.clone()];
    let lines: Vec<String> = lines.into_iter().chain(hashes(&rec.sections)).collect();
    hash_hex(&lines.join("\n"))
}

fn hashes(sections: &Sections) -> impl Iterator<Item = String> + '_ {
    sections.iter().map(|(at, s)| format!("{at} {}", s.hash))
}

fn text_in(rec: &DocRecord) -> (String, Sections) {
    (rec.content_hash.clone(), rec.sections.clone())
}

fn place(doc: &str, section: &str) -> String {
    format!("{doc}#{section}")
}

// A section that holds a part of the text of its parent.
fn is_block(s: &Section) -> bool {
    matches!(s.kind.as_str(), "code-block" | "diagram")
}

// One document as the store has it and as a text says it.
struct Sides<'a> {
    old: Option<(&'a str, &'a Sections)>,
    new: Option<(&'a str, &'a Sections)>,
    // The sections that say something else in the new text, or stand on one side only.
    changed: BTreeSet<&'a str>,
}

impl<'a> Sides<'a> {
    fn of(old: Option<&'a DocRecord>, new: Option<(&'a str, &'a Sections)>) -> Sides<'a> {
        let old = old.map(|rec| (rec.content_hash.as_str(), &rec.sections));
        let find = |side: Option<(&str, &'a Sections)>, at: &str| side.and_then(|(_, s)| s.get(at));
        let same = |at: &str| {
            let both = find(old, at).zip(find(new, at));
            both.is_some_and(|(was, is)| crate::align::says_the_same(was, is))
        };
        // A record from before code blocks were sections of their own lacks them.
        let known = |at: &str| {
            let block = find(new, at).filter(|s| s.kind == "code-block");
            let holder = block.and_then(|s| s.parent.as_deref());
            find(old, at).is_none() && holder.is_some_and(same)
        };
        let all = old.iter().chain(new.iter()).flat_map(|(_, s)| s.keys());
        let changed = all.map(String::as_str);
        let changed = changed.filter(|at| !same(at) && !known(at)).collect();
        Sides { old, new, changed }
    }

    // The document once the sections that `come` are as the new text has them. None when it is
    // gone, or not there yet.
    fn with(&self, come: impl Fn(&str) -> bool) -> Option<(String, Sections)> {
        let (new, left): (Vec<&str>, Vec<&str>) = self.changed.iter().partition(|at| come(at));
        if left.is_empty() || new.is_empty() {
            let side = if left.is_empty() { self.new } else { self.old };
            return side.map(|(hash, sections)| (hash.to_string(), sections.clone()));
        }
        let (was, now) = (self.old.map(|(_, s)| s), self.new.map(|(_, s)| s));
        let mut sections = Sections::new();
        for (at, s) in was.into_iter().flatten() {
            if left.contains(&at.as_str()) {
                sections.insert(at.clone(), s.clone());
            }
        }
        for (at, s) in now.into_iter().flatten() {
            if !left.contains(&at.as_str()) {
                sections.insert(at.clone(), s.clone());
            }
        }
        number(&mut sections, was, now);
        let mut rec = DocRecord {
            sections,
            ..Default::default()
        };
        fill_section_lines(&mut rec);
        // No file says this, so the document stays behind the one on disk.
        let hashes: Vec<String> = hashes(&rec.sections).collect();
        Some((hash_hex(&hashes.join("\n")), rec.sections))
    }
}

// Number the siblings of a mixed document as the new text has them. One that only the old text
// has stays behind the one it followed there.
fn number(sections: &mut Sections, was: Option<&Sections>, now: Option<&Sections>) {
    type Siblings = BTreeMap<Option<String>, Vec<(usize, String)>>;
    fn siblings(sections: &Sections) -> Siblings {
        let mut out = Siblings::new();
        for (at, s) in sections.iter().filter(|(_, s)| s.kind != "preamble") {
            let list = out.entry(s.parent.clone()).or_default();
            list.push((s.order, at.clone()));
        }
        out.values_mut().for_each(|list| list.sort());
        out
    }
    let (was, now) = (was.map(siblings), now.map(siblings));
    let of = |side: &Option<Siblings>, parent: &Option<String>| {
        let list = side.as_ref().and_then(|side| side.get(parent));
        let list = list.into_iter().flatten().map(|(_, at)| at.clone());
        list.collect::<Vec<String>>()
    };
    for parent in siblings(sections).into_keys() {
        let mut line = of(&now, &parent);
        let mut next = 0;
        for at in of(&was, &parent) {
            match line.iter().position(|known| *known == at) {
                Some(known) => next = known + 1,
                None => {
                    line.insert(next, at);
                    next += 1;
                }
            }
        }
        line.retain(|at| sections.contains_key(at));
        for (order, at) in line.iter().enumerate() {
            if let Some(s) = sections.get_mut(at) {
                s.order = order;
            }
        }
    }
    for s in sections.values_mut() {
        s.lines = [0, 0];
    }
}

// The sections that cannot stand without one, or it without them.
fn stand_together(sides: &Sides, at: &str) -> Vec<String> {
    let (old, new) = (sides.old.map(|(_, s)| s), sides.new.map(|(_, s)| s));
    let mut out: Vec<String> = Vec::new();
    for side in [old, new].into_iter().flatten() {
        let block = side.get(at).filter(|s| is_block(s));
        out.extend(block.and_then(|s| s.parent.clone()));
        let held = side.iter().filter(|(_, s)| is_block(s));
        let held = held.filter(|(_, s)| s.parent.as_deref() == Some(at));
        out.extend(held.map(|(at, _)| at.clone()));
    }
    let has = |side: Option<&Sections>, at: &str| side.is_some_and(|s| s.contains_key(at));
    let above = new.and_then(|s| s.get(at)?.parent.clone());
    out.extend(above.filter(|above| !has(old, above)));
    if !has(new, at) {
        let under = old.into_iter().flatten();
        let under = under.filter(|(_, s)| s.parent.as_deref() == Some(at));
        out.extend(under.map(|(at, _)| at.clone()));
    }
    out
}

// The sections that some ops quote, cite, or mark, and the ones that state the facts they
// change. A document that an op edits counts as a whole. A finding only names its sections, and
// a fact that gets a second source or a criterion is not changed by it.
pub(crate) fn text_of(ops: &[Op], store: &Store) -> BTreeSet<String> {
    fn named(v: &serde_json::Value, store: &Store, places: &mut BTreeSet<String>) {
        if let Some(doc) = v.get("doc").and_then(|doc| doc.as_str()) {
            let section = v.get("section").and_then(|at| at.as_str());
            let section = section.filter(|at| at.starts_with('/'));
            places.insert(section.map_or_else(|| doc.to_string(), |at| place(doc, at)));
        }
        // A derived fact cites the sections it follows from, or the one that lacks its quote.
        let cited = v.as_str().and_then(split_section_ref);
        let derived = v.get("derived").map(|_| Provenance::deserialize(v));
        let lacks = derived.and_then(|p| p.ok()?.unquoted_source());
        let cited = cited.into_iter().chain(lacks.map(|s| (s.doc, s.section)));
        let cited = cited.filter(|(doc, _)| store.docs.contains_key(doc));
        places.extend(cited.map(|(doc, at)| place(&doc, &at)));
        let fields = v.as_object().into_iter().flat_map(|fields| fields.values());
        let entries = v.as_array().into_iter().flatten();
        fields.chain(entries).for_each(|v| named(v, store, places));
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
    let mut places = BTreeSet::new();
    for op in ops.iter().filter(|op| !finding(op)) {
        if let Op::EditDocProse { doc, .. } = op {
            places.insert(doc.clone());
        }
        let adds = matches!(op, Op::AddRequirementSource { .. });
        let op = serde_json::to_value(op).unwrap_or_default();
        named(&op, store, &mut places);
        if !adds {
            let changed = ["id", "keep", "absorb"].map(|key| op[key].as_str());
            places.extend(text_behind(changed.into_iter().flatten(), store));
        }
    }
    places
}

// The sections that state some requirements and criteria.
pub(crate) fn text_behind<'a>(
    ids: impl Iterator<Item = &'a str>,
    store: &Store,
) -> BTreeSet<String> {
    let facts = ids.filter(|id| !id.starts_with("ent:"));
    let quotes = facts.flat_map(|id| store.graph.quotes_of(id));
    quotes.map(|s| place(&s.doc, &s.section)).collect()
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

    fn sides<'a>(&'a self, parsed: &'a ParsedDocs, doc: &str) -> Sides<'a> {
        let new = parsed.get(doc).map(|(hash, s)| (hash.as_str(), s));
        Sides::of(self.docs.get(doc), new)
    }

    // What taking in some documents as a whole brings.
    pub(super) fn takes_in(&self, parsed: &ParsedDocs, docs: &BTreeSet<String>) -> TookIn {
        let sections = docs.iter().flat_map(|doc| {
            let changed = self.sides(parsed, doc).changed.into_iter();
            changed.map(|at| place(doc, at)).collect::<Vec<_>>()
        });
        TookIn {
            sections: sections.collect(),
            docs: docs.clone(),
        }
    }

    // The documents with the part of the changes that a write is about. None when none of them
    // is. Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
    pub(super) fn part_of(&self, parsed: &ParsedDocs, about: &BTreeSet<String>) -> Option<Part> {
        let (sections, whole): (Vec<_>, Vec<_>) =
            (about.iter()).partition(|at| split_section_ref(at).is_some());
        let whole: BTreeSet<&String> = whole.into_iter().collect();
        let full = |doc: &str, at: &str| Full::new(doc, at);
        let sections = sections.into_iter().filter_map(|at| split_section_ref(at));
        let mut named: BTreeSet<Full> = sections.map(|(doc, at)| full(&doc, &at)).collect();
        let mut docs: BTreeSet<&String> = named.iter().map(|at| &at.doc).collect();
        docs.extend(&whole);
        let behind = self.changed_docs(parsed);
        if !behind.iter().any(|doc| docs.contains(doc)) {
            return None;
        }
        let sides = behind.iter().map(|doc| (doc, self.sides(parsed, doc)));
        let sides: BTreeMap<&String, Sides> = sides.collect();
        let changed = sides.iter().flat_map(|(doc, sides)| {
            let changed = sides.changed.iter();
            changed.map(move |at| full(doc, at))
        });
        let changed: BTreeSet<Full> = changed.collect();
        let all = changed.iter().filter(|at| whole.contains(&at.doc));
        named.extend(all.cloned().collect::<Vec<_>>());
        // What is unchanged everywhere exchanged nothing. The documents only catch up then.
        let reached = if named.is_disjoint(&changed) {
            named
        } else {
            let plan = crate::align::align(&self.docs, parsed, &self.graph, &self.align);
            let pending = crate::align::refresh_pending(
                &self.status.alignment,
                &self.docs,
                parsed,
                &self.graph,
                &plan.ops,
            );
            plan.reach(&pending, named, &changed, |at| {
                let together = sides.get(&at.doc).map(|s| stand_together(s, &at.section));
                let together = together.into_iter().flatten();
                together.map(|section| full(&at.doc, &section)).collect()
            })
        };
        let near: BTreeSet<&String> = reached.iter().map(|at| &at.doc).chain(whole).collect();
        let mut took_in = TookIn::default();
        for (doc, sides) in sides.iter().filter(|(doc, _)| near.contains(*doc)) {
            let (came, left): (Vec<&str>, Vec<&str>) =
                (sides.changed.iter()).partition(|at| reached.contains(&full(doc, at)));
            took_in
                .sections
                .extend(came.iter().map(|at| place(doc, at)));
            if left.is_empty() {
                took_in.docs.insert(doc.to_string());
            }
        }
        if took_in == TookIn::default() {
            return None;
        }
        let mut docs = parsed.clone();
        for (doc, sides) in &sides {
            let whole = took_in.docs.contains(*doc);
            match sides.with(|at| whole || took_in.sections.contains(&place(doc, at))) {
                // Without a changed section either side would do, and nobody asked for it.
                _ if sides.changed.is_empty() && !whole => {
                    let stored = self.docs.get(*doc);
                    stored.and_then(|rec| docs.insert(doc.to_string(), text_in(rec)))
                }
                Some(text) => docs.insert(doc.to_string(), text),
                None => docs.remove(*doc),
            };
        }
        Some(Part {
            docs,
            reached,
            took_in,
        })
    }

    // What an opening in memory leaves for its commit.
    pub(crate) fn opened(&self, parsed: &ParsedDocs) -> Opened {
        let changed = self.changed_docs(parsed);
        let sections = changed.iter().flat_map(|doc| {
            let sides = self.sides(parsed, doc);
            let held = |at: &str| Some(sides.old?.1.get(at)?.hash.clone());
            let changed = sides.changed.iter();
            changed
                .map(|at| (place(doc, at), held(at)))
                .collect::<Vec<_>>()
        });
        let sections = sections.collect();
        let found = |doc: String| (doc.clone(), self.docs.get(&doc).map(print));
        Opened {
            generation: self.status.generation,
            behind: changed.into_iter().map(found).collect(),
            sections,
        }
    }

    // The documents as a batch read them. A section that another commit took in since stays as
    // the store has it, whichever text that is.
    pub(super) fn as_read(
        &self,
        read: &BTreeMap<String, DocRecord>,
        opened: &Opened,
    ) -> ParsedDocs {
        let stored = self.docs.iter();
        let mut docs: ParsedDocs = stored
            .map(|(doc, rec)| (doc.clone(), text_in(rec)))
            .collect();
        for (doc, found) in &opened.behind {
            let stored = self.docs.get(doc);
            let untouched = stored.map(print) == *found;
            let read = read.get(doc);
            let sides = Sides::of(stored, read.map(|r| (r.content_hash.as_str(), &r.sections)));
            let waits = |at: &str| {
                let now = stored.and_then(|rec| Some(rec.sections.get(at)?.hash.clone()));
                untouched || opened.sections.get(&place(doc, at)) == Some(&now)
            };
            match sides.with(waits) {
                Some(text) => docs.insert(doc.clone(), text),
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
            if let Some(now) = now.filter(|_| self.reads_as(base, &was.subject, opened)) {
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

    // Whether the subject of a record, a section or a document, says here what it says there. A
    // section of a document that waits since the opening counts as read there.
    fn reads_as(&self, other: &Store, subject: &str, opened: &Opened) -> bool {
        let hash = |store: &Store, doc: &str, at: &str| {
            let rec = store.docs.get(doc)?;
            Some(rec.sections.get(at)?.hash.clone())
        };
        if let Some((doc, at)) = split_section_ref(subject) {
            return hash(self, &doc, &at) == hash(other, &doc, &at);
        }
        let docs = [self, other].map(|store| store.docs.get(subject));
        if docs[0].map(|rec| &rec.content_hash) == docs[1].map(|rec| &rec.content_hash) {
            return true;
        }
        let sections = docs
            .into_iter()
            .flatten()
            .flat_map(|rec| rec.sections.keys());
        let mut sections = sections.collect::<BTreeSet<_>>().into_iter();
        sections.all(|at| {
            let now = hash(self, subject, at);
            now == hash(other, subject, at)
                || opened.sections.get(&place(subject, at)) == Some(&now)
        })
    }
}
