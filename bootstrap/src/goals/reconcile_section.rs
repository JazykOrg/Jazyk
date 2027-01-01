use super::*;

// Sections of a reconcile goal with no coverage mark, recorded or staged.
pub fn unmarked_sections(
    store: &Store,
    staged: &[Op],
    doc: &str,
    sections: &[String],
) -> Vec<String> {
    if staged
        .iter()
        .any(|op| matches!(op, Op::ClassifyInput { doc: d, .. } if d == doc))
    {
        return vec![];
    }
    sections
        .iter()
        .filter(|sec| {
            let recorded = store
                .docs
                .get(doc)
                .map(|d| d.coverage.contains_key(*sec))
                .unwrap_or(false);
            let staged = staged.iter().any(|o| {
                matches!(o, Op::SetCoverage { doc: d, section, .. } if d == doc && section == *sec)
            });
            !recorded && !staged
        })
        .cloned()
        .collect()
}

// A `covered` claim is honest only when a requirement is sourced from that
// section, staged or recorded.
pub fn dishonest_covered(store: &Store, staged: &[Op]) -> Option<Violation> {
    for op in staged {
        let Op::SetCoverage {
            doc,
            section,
            state,
            ..
        } = op
        else {
            continue;
        };
        if state != "covered" {
            continue;
        }
        if crate::input::is_blob(store, doc, section) {
            if let Some(v) = ReconcileSection.gates(store, staged).into_iter().next() {
                return Some(v);
            }
            continue;
        }
        // A test-case or examples section is covered by the criterion sourced
        // from it (docs/compiler/goals/reconcile-section.md#gate).
        let crit_at = |s: &Option<SourceRef>| {
            s.as_ref()
                .is_some_and(|s| s.doc == *doc && s.section == *section)
        };
        let has_req = store
            .graph
            .requirements
            .values()
            .any(|r| r.anchored_at(doc, section))
            || store.graph.criteria.values().any(|c| crit_at(&c.source))
            || staged.iter().any(|o| match o {
                Op::CreateRequirement { requirement, .. } => requirement.anchored_at(doc, section),
                Op::AddRequirementSource { source, .. } => {
                    source.doc == *doc && source.section == *section
                }
                Op::CreateCriterion { criterion, .. } => crit_at(&criterion.source),
                _ => false,
            });
        if !has_req {
            return Some(Violation::new(
                "uncovered-claim",
                format!(
                    "{}#{} is claimed covered but no requirement is sourced from it; extract from its sentences (state the obligation, keep the quote verbatim), or mark the section non-normative with a note",
                    doc, section
                ),
            ));
        }
    }
    None
}

// ---- reconcile-section ----

pub struct ReconcileSection;

#[derive(Default)]
struct SectionWork {
    dirty: Option<Value>,
    stale: BTreeSet<String>,
    unprocessed: bool,
    causes: Vec<Cause>,
}

// How many requirements are sourced in each section (`doc#section`), one pass over
// the requirements.
fn requirements_per_section(store: &Store) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for r in store.graph.requirements.values() {
        for s in &r.sources {
            *out.entry(format!("{}#{}", s.doc, s.section)).or_insert(0) += 1;
        }
    }
    out
}

// The attributes whose quote is gone from a section that stands, by entity and name.
fn unquoted_attributes(store: &Store) -> Vec<(&str, &str, &SourceRef)> {
    let attributes = store.graph.entities.iter().flat_map(|(id, e)| {
        let named = e.attributes.iter();
        named.map(move |a| (id.as_str(), a.name.as_str(), &a.provenance))
    });
    let quoted = attributes.filter_map(|(id, name, provenance)| match provenance {
        Provenance::Quote(s) => Some((id, name, s)),
        _ => None,
    });
    quoted
        .filter(|(_, _, s)| {
            store.has_section(&s.doc, &s.section)
                && !store.quote_locates(&s.doc, &s.section, &s.quote)
        })
        .collect()
}

// The hint lines every section goal of one document shares: its subjects and the
// known entities its text names. Computed once per document, not per section (a
// store with two hundred dirty sections once lowercased its documents and searched
// two thousand names two hundred times).
struct DocHintLines {
    subjects: Option<String>,
    known: String,
}

// Every entity's name and aliases lowercased, the ones three characters or longer,
// by id: what "named in the document" searches the text for, prepared once per
// derivation rather than once per document per entity.
struct EntityNames(BTreeMap<String, (String, Vec<String>)>);

impl EntityNames {
    fn build(store: &Store) -> EntityNames {
        EntityNames(
            store
                .graph
                .entities
                .iter()
                .map(|(id, e)| {
                    let lc: Vec<String> = std::iter::once(&e.name)
                        .chain(e.aliases.iter())
                        .filter(|n| n.len() >= 3)
                        .map(|n| n.to_lowercase())
                        .collect();
                    (id.clone(), (e.name.clone(), lc))
                })
                .collect(),
        )
    }

    fn named_in(&self, id: &str, text: &str) -> bool {
        self.0
            .get(id)
            .is_some_and(|(_, lc)| lc.iter().any(|n| text.contains(n.as_str())))
    }
}

fn doc_hint_lines(
    store: &Store,
    doc: &str,
    linked: &[(String, String, String)],
    names: &EntityNames,
) -> DocHintLines {
    // The document's own text decides what it names: an entity linked from
    // another document counts as this one's subject only when this document
    // names it (or is titled with its name), and the known entities are the
    // ones whose name or alias occurs in the text, listed by id. A settings
    // document once read "primarySubject: Scene; 0 entities mentioned" because
    // a scene's setting linked to it and mentions were counted, not names.
    // Mirrors docs/compiler/goals/reconcile-section.md#what-the-model-sees.
    let text = store
        .docs
        .get(doc)
        .map(|d| {
            d.sections
                .values()
                .map(|s| s.raw.to_lowercase())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let root_title = store.docs.get(doc).and_then(|d| {
        d.sections
            .values()
            .find(|s| s.kind == "root")
            .map(|s| s.title.to_lowercase())
    });
    let subjects: Vec<&(String, String, String)> = linked
        .iter()
        .filter(|(id, name, _)| {
            root_title.as_deref() == Some(name.to_lowercase().as_str()) || names.named_in(id, &text)
        })
        .collect();
    let subjects = match subjects.len() {
        0 if !linked.is_empty() => Some(format!(
            "linked from {} other document(s) (via {}); none of their entities is named here, so no primarySubject",
            linked.len(),
            linked
                .iter()
                .map(|(id, _, _)| id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        0 => None,
        1 => Some(format!(
            "primarySubject: {} ({})",
            subjects[0].0, subjects[0].1
        )),
        _ => Some(format!(
            "candidateSubjects: {}",
            subjects
                .iter()
                .map(|(id, name, _)| format!("{} ({})", id, name))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    };
    let mut known: Vec<String> = names
        .0
        .iter()
        .filter(|(_, (_, lc))| lc.iter().any(|n| text.contains(n.as_str())))
        .map(|(id, (name, _))| format!("{} ({})", name, id))
        .collect();
    let known_count = known.len();
    known.truncate(8);
    if known_count > 8 {
        known.push(format!("and {} more", known_count - 8));
    }
    let known = if store.graph.entities.is_empty() {
        "the graph holds no entity yet: create what the section states, no search can find anything"
            .to_string()
    } else if known_count == 0 {
        format!(
            "no known entity is named in the document; the graph has {} in all; search before creating",
            store.graph.entities.len()
        )
    } else {
        format!(
            "{} known entities named in the document: {}; the graph has {} in all; search before creating",
            known_count,
            known.join(", "),
            store.graph.entities.len()
        )
    };
    DocHintLines { subjects, known }
}

// Whether a stale anchor still owes work: its quote fails to locate or it is flagged
// for re-evaluation. A deleted anchor owes nothing.
fn anchor_stale(store: &Store, id: &str, doc: &str, owner: &str) -> bool {
    let in_section = |src: &SourceRef| {
        src.doc == doc
            && (owning_section(store, doc, &src.section) == owner
                || store.surviving_section(doc, &src.section) == format!("{doc}#{owner}"))
    };
    if let Some(r) = store.graph.requirements.get(id) {
        return r.sources.iter().any(|src| {
            in_section(src)
                && (store.source_needs_reevaluation(id, src)
                    || !store.quote_locates(&src.doc, &src.section, &src.quote))
        });
    }
    if let Some(e) = store.graph.entities.get(id) {
        let dead = |src: &&SourceRef| {
            in_section(src) && !store.quote_locates(&src.doc, &src.section, &src.quote)
        };
        let dead: Vec<&SourceRef> = e.mentions.iter().filter(dead).collect();
        if dead.is_empty() {
            return false;
        }
        // A mention that a requirement brought goes along with it.
        let along: Vec<String> = store.requirements_referencing(id);
        let along = along.iter().filter_map(|r| store.graph.requirements.get(r));
        let along: Vec<&SourceRef> = along.flat_map(|r| &r.sources).collect();
        return dead.iter().any(|src| !along.contains(src));
    }
    false
}

// Entities another document introduced for this one: a mention or a requirement
// quote elsewhere whose link resolves to the document.
pub fn linked_subjects(store: &Store, doc: &str) -> Vec<(String, String, String)> {
    linked_subjects_all(store).remove(doc).unwrap_or_default()
}

// The linked subjects of every document in one pass: each mention's and each
// quote's links are parsed once and credited to every document they resolve to, in
// the order the per-document scan would list them, twelve per document. A per-section
// hint once parsed every link in the store again for every dirty section.
pub fn linked_subjects_all(store: &Store) -> BTreeMap<String, Vec<(String, String, String)>> {
    let mut out: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    // The sentence carrying the link must name the entity it introduces; a scene's
    // setting line linking to the settings page introduces no Scene.
    // Mirrors docs/compiler/goals/reconcile-section.md#incoming-links.
    let names = |e: &Entity, quote: &str| {
        let q = quote.to_lowercase();
        std::iter::once(&e.name)
            .chain(e.aliases.iter())
            .any(|n| n.len() >= 3 && q.contains(&n.to_lowercase()))
    };
    let listed = |out: &BTreeMap<String, Vec<(String, String, String)>>, doc: &str, id: &str| {
        out.get(doc)
            .is_some_and(|v| v.iter().any(|(x, _, _)| x == id))
    };
    for (id, e) in &store.graph.entities {
        for m in &e.mentions {
            if !names(e, &m.quote) {
                continue;
            }
            for l in crate::md::doc_links(&m.quote, &m.doc) {
                // One mention per entity per document: the first that links there.
                if l == m.doc || listed(&out, &l, id) {
                    continue;
                }
                out.entry(l).or_default().push((
                    id.clone(),
                    e.name.clone(),
                    format!("{}#{}", m.doc, m.section),
                ));
            }
        }
    }
    for r in store.graph.requirements.values() {
        for src in &r.sources {
            for l in crate::md::doc_links(&src.quote, &src.doc) {
                if l == src.doc {
                    continue;
                }
                for e in &r.entities {
                    let id = store.resolve_id(e).to_string();
                    if listed(&out, &l, &id) {
                        continue;
                    }
                    if let Some(ent) = store.graph.entities.get(&id) {
                        if names(ent, &src.quote) {
                            out.entry(l.clone()).or_default().push((
                                id,
                                ent.name.clone(),
                                format!("{}#{}", src.doc, src.section),
                            ));
                        }
                    }
                }
            }
        }
    }
    for v in out.values_mut() {
        v.truncate(12);
    }
    out
}

// The linked subjects of one document by the plain scan: the reference the one-pass
// index is checked against.
#[cfg(test)]
pub(crate) fn linked_subjects_scan(store: &Store, doc: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    // The sentence carrying the link must name the entity it introduces; a scene's
    // setting line linking to the settings page introduces no Scene.
    // Mirrors docs/compiler/goals/reconcile-section.md#incoming-links.
    let names = |e: &Entity, quote: &str| {
        let q = quote.to_lowercase();
        std::iter::once(&e.name)
            .chain(e.aliases.iter())
            .any(|n| n.len() >= 3 && q.contains(&n.to_lowercase()))
    };
    for (id, e) in &store.graph.entities {
        for m in &e.mentions {
            if m.doc == doc || !names(e, &m.quote) {
                continue;
            }
            if crate::md::doc_links(&m.quote, &m.doc)
                .iter()
                .any(|l| l == doc)
            {
                out.push((
                    id.clone(),
                    e.name.clone(),
                    format!("{}#{}", m.doc, m.section),
                ));
                break;
            }
        }
    }
    for (r, s) in store
        .graph
        .requirements
        .values()
        .flat_map(|r| r.sources.iter().map(move |s| (r, s)))
    {
        if s.doc == doc
            || !crate::md::doc_links(&s.quote, &s.doc)
                .iter()
                .any(|l| l == doc)
        {
            continue;
        }
        for e in &r.entities {
            let id = store.resolve_id(e).to_string();
            if out.iter().any(|(x, _, _)| *x == id) {
                continue;
            }
            if let Some(ent) = store.graph.entities.get(&id) {
                if names(ent, &s.quote) {
                    out.push((id, ent.name.clone(), format!("{}#{}", s.doc, s.section)));
                }
            }
        }
    }
    out.truncate(12);
    out
}

// The sentences a record says the edit added or changed. A record of an older version
// lists lines only, and the sentences of the body that stand on them count.
// Mirrors docs/compiler/goals/reconcile-section.md#gate.
fn added_sentences(rec: &Value, body: &str) -> Vec<String> {
    if let Some(sentences) = rec.get("addedSentences") {
        return str_list(sentences);
    }
    let lines = str_list(&rec["addedLines"]);
    let added: BTreeSet<usize> = (body.lines().enumerate())
        .filter(|(_, line)| lines.iter().any(|added| added == line.trim()))
        .map(|(n, _)| n)
        .collect();
    if added.is_empty() {
        return Vec::new();
    }
    let stated = crate::md::stated(body).into_iter();
    let on_them = stated.filter(|s| s.lines.clone().any(|n| added.contains(&n)));
    on_them.map(|s| store::collapsed(&s.text)).collect()
}

// Folds one `section-dirty` record's detail into the goal's: the lists join without
// repeats, an added line or sentence the body no longer holds drops out, and each count is
// its list's length plus the lines the record cap left out.
// Mirrors docs/compiler/goals/reconcile-section.md#created-when.
fn fold_dirty_detail(acc: Option<Value>, rec: &Value, body: &str) -> Value {
    // Lines a record counted but did not list (past the cap).
    let overflow = |d: &Value, count: &str, list: &str| {
        d[count]
            .as_u64()
            .unwrap_or(0)
            .saturating_sub(str_list(&d[list]).len() as u64)
    };
    let mut out = match &acc {
        None => rec.clone(),
        Some(a) => {
            let mut out = a.clone();
            if out.get("previous").is_none() {
                if let Some(p) = rec.get("previous") {
                    out["previous"] = p.clone();
                }
            }
            out
        }
    };
    let in_body: BTreeSet<&str> = body.lines().map(str::trim).collect();
    for (count, list) in [("added", "addedLines"), ("removed", "removedLines")] {
        if rec.get(list).is_none() && acc.as_ref().is_none_or(|a| a.get(list).is_none()) {
            continue;
        }
        let mut lines = acc.as_ref().map(|a| str_list(&a[list])).unwrap_or_default();
        for l in str_list(&rec[list]) {
            if !lines.contains(&l) {
                lines.push(l);
            }
        }
        if list == "addedLines" {
            lines.retain(|l| in_body.contains(l.as_str()));
        }
        let extra = overflow(rec, count, list)
            + acc.as_ref().map(|a| overflow(a, count, list)).unwrap_or(0);
        out[count] = json!(lines.len() as u64 + extra);
        out[list] = json!(lines);
    }
    let held = acc.as_ref().map(|a| added_sentences(a, body));
    let mut sentences = held.unwrap_or_default();
    for sentence in added_sentences(rec, body) {
        if !sentences.contains(&sentence) {
            sentences.push(sentence);
        }
    }
    if !sentences.is_empty() {
        let stated: BTreeSet<String> = (crate::md::stated(body).iter())
            .map(|s| store::collapsed(&s.text))
            .collect();
        sentences.retain(|s| stated.contains(s) || store::text_contains(body, s));
    }
    if out.get("addedLines").is_some() {
        out["addedSentences"] = json!(sentences);
    }
    for (list, _, _) in MOVES {
        let mut moved = acc.as_ref().map(|a| moved(a, list)).unwrap_or_default();
        for entry in self::moved(rec, list) {
            if !moved.contains(&entry) {
                moved.push(entry);
            }
        }
        if !moved.is_empty() {
            out[list] = json!(moved);
        }
    }
    out
}

// The requirements whose sentence an edit moved to the section or out of it: the list of a
// record, its field for the other section, and how a hint begins.
const MOVES: [(&str, &str, &str); 2] = [
    ("movedHere", "from", "moved here from"),
    ("movedAway", "to", "moved away to"),
];

fn moved(detail: &Value, list: &str) -> Vec<Value> {
    detail[list].as_array().cloned().unwrap_or_default()
}

fn stems(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| store::content_stem(&word.to_lowercase()))
        .collect()
}

// Whether a text says these words one after the other.
fn says(text: &str, words: &str) -> bool {
    let words = stems(words);
    !words.is_empty() && stems(text).windows(words.len()).any(|run| run == words)
}

// The requirements of the section above a new one that name at least two of its other
// sections and not the new one, each with those headings.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
fn lists_above<'a>(
    store: &'a Store,
    above: &BTreeMap<String, Vec<&'a str>>,
    doc: &str,
    section: &str,
) -> Vec<(&'a str, Vec<&'a str>)> {
    let sections = &store.docs[doc].sections;
    let new = &sections[section];
    let listing = (new.parent.as_ref()).and_then(|p| above.get(&format!("{doc}#{p}")));
    let Some(listing) = listing.filter(|_| !new.title.is_empty()) else {
        return Vec::new();
    };
    let mut others: Vec<_> = (sections.iter())
        .filter(|(at, s)| *at != section && s.parent == new.parent && !s.title.is_empty())
        .map(|(_, s)| (s.order, s.title.as_str()))
        .collect();
    others.sort();
    let mut lists = Vec::new();
    for id in listing {
        let statement = &store.graph.requirements[*id].statement;
        let named = others.iter().map(|(_, title)| *title);
        let named: Vec<&str> = named.filter(|title| says(statement, title)).collect();
        if named.len() > 1 && !says(statement, &new.title) {
            lists.push((*id, named));
        }
    }
    lists
}

// The names that changed sections lost and that no section of the set says any more, with
// what still goes by them: an entity, or an attribute of one. The first section that lost a
// name has it. Mirrors docs/compiler/goals/reconcile-section.md#hints.
fn unsaid_names<'a>(
    store: &'a Store,
    lost: &[(&'a str, Vec<String>)],
) -> BTreeMap<&'a str, Vec<(&'a str, String)>> {
    let mut out: BTreeMap<&str, Vec<(&str, String)>> = BTreeMap::new();
    if lost.iter().all(|(_, lines)| lines.is_empty()) {
        return out;
    }
    let mut owners: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (id, e) in &store.graph.entities {
        owners.entry(&e.name).or_default().push(id.clone());
        for a in &e.attributes {
            let owner = format!("an attribute of {id}");
            owners.entry(&a.name).or_default().push(owner);
        }
    }
    let mut by_first: BTreeMap<String, Vec<(&str, Vec<String>)>> = BTreeMap::new();
    for name in owners.keys() {
        let words = stems(name);
        if let Some(first) = words.first().cloned() {
            by_first.entry(first).or_default().push((name, words));
        }
    }
    let said = |text: &str| -> Vec<&str> {
        let text = stems(text);
        let starts = (0..text.len()).flat_map(|at| {
            let names = by_first.get(&text[at]).into_iter().flatten();
            let rest = &text[at..];
            names.filter(move |(_, words)| rest.starts_with(words))
        });
        starts.map(|(name, _)| *name).collect()
    };
    let mut gone: BTreeMap<&str, &str> = BTreeMap::new();
    for (section, lines) in lost {
        for name in lines.iter().flat_map(|line| said(line)) {
            gone.entry(name).or_insert(section);
        }
    }
    let sections = store.docs.values().flat_map(|rec| rec.sections.values());
    for text in sections.flat_map(|s| [&s.title, &s.raw]) {
        if gone.is_empty() {
            break;
        }
        for name in said(text) {
            gone.remove(name);
        }
    }
    for (name, section) in gone {
        let owners = owners[name].join(" and ");
        out.entry(section).or_default().push((name, owners));
    }
    out
}

// The words a moved requirement or one of its criteria took from the heading its sentence
// left, each with the ID whose statement says them: the heading, or the name of an entity
// that holds it and more. The sentence does not say them, nor one that moved along with it,
// and no heading of its new place does.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
fn borrowed_words(
    store: &Store,
    id: &str,
    along: &[&str],
    from: &str,
    to: &str,
) -> Vec<(String, String)> {
    let heading = from.rsplit(['/', '#']).next().unwrap_or_default();
    let heading = heading.replace('-', " ");
    let content = |heading: &str| stems(heading).iter().any(|w| store::is_content_token(w));
    let place = split_section_ref(to).filter(|_| content(&heading));
    let (Some(r), Some((doc, section))) = (store.graph.requirements.get(id), place) else {
        return Vec::new();
    };
    let named = r
        .entities
        .iter()
        .filter_map(|e| store.graph.entities.get(e));
    let mut phrases: Vec<String> = named
        .flat_map(|e| std::iter::once(&e.name).chain(&e.aliases))
        .filter(|name| says(name, &heading) && stems(name) != stems(&heading))
        .cloned()
        .collect();
    phrases.sort_by_key(|name| std::cmp::Reverse(stems(name).len()));
    phrases.push(heading);
    phrases.retain(|words| !section.split('/').any(|heading| says(heading, words)));
    let took = |statement: &str, quotes: &[&SourceRef]| {
        let unsaid = |words: &&String| !quotes.iter().any(|s| says(&s.quote, words));
        let mut said = phrases.iter().filter(|words| says(statement, words));
        said.find(unsaid).cloned()
    };
    let along = along.iter().flat_map(|id| store.graph.quotes_of(id));
    let along = along.filter(|s| s.doc == doc && s.section == section);
    let quotes: Vec<&SourceRef> = r.sources.iter().chain(along).collect();
    let mut words = Vec::from_iter(took(&r.statement, &quotes).map(|w| (w, id.to_string())));
    for id in store.criteria_of(id) {
        let criterion = &store.graph.criteria[&id];
        let source = criterion.source.as_ref();
        // The words of a case that stands elsewhere can come from there.
        if source.is_some_and(|s| s.doc != doc || s.section != section) {
            continue;
        }
        let quotes: Vec<&SourceRef> = quotes.iter().copied().chain(source).collect();
        words.extend(took(&criterion.statement, &quotes).map(|w| (w, id)));
    }
    words
}

// A text cut to a width. One that is longer starts a few words before it differs from the
// other, because its beginning alone would read the same.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
fn from_difference(text: &str, other: &str, width: usize) -> String {
    const BEFORE: usize = 3;
    if text.chars().count() <= width {
        return text.into();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let same = (words.iter().zip(other.split_whitespace()))
        .take_while(|(a, b)| *a == b)
        .count();
    match same.saturating_sub(BEFORE) {
        0 => truncate(text, width),
        cut => format!("…{}", truncate(&words[cut..].join(" "), width)),
    }
}

// How the line of a stale anchor shows the sentence that stands now.
fn nearest_now(sentence: &str, quote: &str) -> String {
    format!("nearest now \"{}\"", from_difference(sentence, quote, 240))
}

// The line of a stale anchor with that sentence in full, when it is one of some sentences.
// Mirrors docs/frontends/mcp.md#a-small-batch.
pub fn in_full(store: &Store, line: String, sentences: &[String]) -> String {
    let folded = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let id = line.split(' ').nth(1).unwrap_or_default();
    for source in store.graph.quotes_of(id) {
        for sentence in sentences {
            let shown = folded(nearest_now(sentence, &source.quote));
            if line.contains(&shown) {
                let whole = folded(format!("nearest now \"{sentence}\""));
                return line.replacen(&shown, &whole, 1);
            }
        }
    }
    line
}

// The sentences an edit added to a section or changed in it that nothing accounts for:
// no quote staged for the section overlaps the sentence, no quote recorded for it holds
// the sentence whole, and the coverage note does not name it. One that only points
// somewhere else states nothing to account for.
// Mirrors docs/compiler/goals/reconcile-section.md#gate.
fn unaccounted_sentences(
    store: &Store,
    staged: &[Op],
    doc: &str,
    section: &str,
    note: &str,
) -> Vec<String> {
    let mut added = section_added_sentences(store, doc, section);
    added.retain(|sentence| !crate::trace::only_points(sentence));
    unaccounted(store, staged, doc, section, note, added)
}

fn unaccounted(
    store: &Store,
    staged: &[Op],
    doc: &str,
    section: &str,
    note: &str,
    mut sentences: Vec<String>,
) -> Vec<String> {
    if sentences.is_empty() {
        return sentences;
    }
    let mut quotes = Vec::new();
    for op in staged {
        if let Ok(v) = serde_json::to_value(op) {
            staged_quotes(&v, doc, section, &mut quotes);
        }
    }
    let recorded = recorded_quotes(store, doc, section);
    let noted = words_shown(note);
    sentences.retain(|sentence| {
        let said = sentence.trim_end_matches(['.', ':', ';', '!', '?']);
        !quotes.iter().any(|q| crate::trace::overlap(q, sentence))
            && !recorded.iter().any(|q| store::text_contains(q, sentence))
            && !store::text_contains(note, said)
            && !names_sentence(&noted, sentence)
    });
    sentences
}

// The words a reader sees of a piece of Markdown, lowercased. A link shows its text.
fn words_shown(text: &str) -> Vec<String> {
    let shown = crate::md::heading_text(&store::collapsed(text)).to_lowercase();
    let words = shown.split(|c: char| !c.is_alphanumeric());
    words.filter(|w| !w.is_empty()).map(String::from).collect()
}

// Whether a note names a sentence: a few of its words in a row, or all of a shorter one.
fn names_sentence(note: &[String], sentence: &str) -> bool {
    const ENOUGH: usize = 4;
    let sentence = words_shown(sentence);
    let n = ENOUGH.min(sentence.len());
    n > 0
        && sentence
            .windows(n)
            .any(|some| note.windows(n).any(|held| held == some))
}

// ---- a part of a section ----
// Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.

// Whether nobody has read a section, not even before an edit took its mark away.
fn is_unread(store: &Store, doc: &str, section: &str) -> bool {
    let was_marked = || {
        let detail = section_dirty_detail(store, doc, section);
        detail.is_some_and(|detail| detail.get("wasMarked").is_some())
    };
    let doc = store.docs.get(doc);
    doc.is_some_and(|rec| !rec.coverage.contains_key(section)) && !was_marked()
}

// The unread sentences of a section that nobody has read: the ones of a change that state
// something, and the others.
fn own_and_other(
    store: &Store,
    target: &str,
    wrote: &[String],
) -> Option<(Vec<String>, Vec<String>)> {
    let (doc, section) = split_section_ref(target)?;
    if !is_unread(store, &doc, &section) {
        return None;
    }
    let unread = unread_sentences(store, &doc, &section);
    let (mut own, other): (Vec<_>, Vec<_>) = unread.into_iter().partition(|s| wrote.contains(s));
    own.retain(|s| !crate::trace::only_points(s) && !s.ends_with(':'));
    Some((own, other))
}

// Which of the sentences a change wrote to ask for. `None` where the section is read whole:
// somebody has read it before, or few other sentences come along.
pub fn part_to_read(store: &Store, target: &str, wrote: &[String]) -> Option<Vec<String>> {
    let (own, other) = own_and_other(store, target, wrote)?;
    let along = match own.is_empty() {
        // The change asks for nothing, so the others are no work of it.
        true => 0,
        false => READ_ALONG_SENTENCES,
    };
    (other.len() > along).then_some(own)
}

// Which of some sentences are unread still, in a section that waits for a compile of its own.
pub fn part_left(store: &Store, target: &str, asked: &[String]) -> Option<Vec<String>> {
    let (own, other) = own_and_other(store, target, asked)?;
    (!other.is_empty()).then_some(own)
}

// Ask for some sentences of a section, and for what the edit left behind.
pub fn narrow(goal: &mut Goal, only: &[String]) {
    goal.change["only"] = json!(only);
    let ends = [
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/goals-reconcile_section/part.md"
        )),
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/goals-reconcile_section/part-end.md"
        )),
    ];
    let [first, last] = ends.map(|text| text.trim_end().to_string());
    if let Some(hint) = goal.hints.first_mut() {
        *hint = first;
    }
    if let Some(hint) = goal.hints.last_mut() {
        *hint = last;
    }
}

// The sentences a goal asks for when it does not ask for the section.
pub fn part_of(change: &Value) -> Option<Vec<String>> {
    change["only"].is_array().then(|| str_list(&change["only"]))
}

// Whether the edit left a goal something beside new sentences that somebody has to look at.
pub fn has_left(goal: &Goal) -> bool {
    let moves = MOVES.iter().map(|(list, ..)| &goal.change["dirty"][*list]);
    let mut lists = moves.chain([&goal.change["staleAnchors"]]);
    lists.any(|list| list.as_array().is_some_and(|list| !list.is_empty()))
}

// What a section states under its heading, and the lines of its fenced blocks.
fn stated(rec: &Section) -> impl Iterator<Item = crate::md::Stated> {
    let stated = crate::md::stated(crate::trace::own_text(rec)).into_iter();
    stated.filter(|s| s.text.chars().any(char::is_alphanumeric))
}

// The sentences of a section that no quote accounts for.
pub fn unread_sentences(store: &Store, doc: &str, section: &str) -> Vec<String> {
    let rec = store.docs.get(doc).and_then(|d| d.sections.get(section));
    let prose = rec.into_iter().flat_map(stated).filter(|s| !s.code);
    let prose = prose.map(|s| s.text).collect();
    unaccounted(store, &[], doc, section, "", prose)
}

// The same with the lines of its fenced blocks, also for what a batch staged and what its
// note says.
pub fn unread_text(
    store: &Store,
    staged: &[Op],
    doc: &str,
    section: &str,
    note: &str,
) -> Vec<String> {
    let rec = store.docs.get(doc).and_then(|d| d.sections.get(section));
    let text = rec.into_iter().flat_map(stated).map(|s| s.text).collect();
    unaccounted(store, staged, doc, section, note, text)
}

// Whether a section says something the graph can lack. It does not when somebody read it
// before the edit, or sentences moved into it, and a recorded quote holds the rest whole.
// Mirrors docs/compiler/goals/reconcile-section.md#nothing-new.
pub fn has_news(store: &Store, target: &str) -> bool {
    let Some((doc, section)) = split_section_ref(target) else {
        return true;
    };
    let detail = section_dirty_detail(store, &doc, &section);
    detail.is_none_or(|detail| says_news(store, &doc, &section, &detail))
}

fn says_news(store: &Store, doc: &str, section: &str, detail: &Value) -> bool {
    let read = detail.get("wasMarked").is_some();
    if !read && moved(detail, "movedHere").is_empty() {
        return true;
    }
    let news = section_news(store, doc, section, Some(detail));
    news.is_none_or(|news| !news.sentences.is_empty())
}

// What a section says that the graph can lack.
// Mirrors docs/compiler/goals/reconcile-section.md#a-few-new-sentences.
pub struct News {
    pub sentences: Vec<String>,
    // Whether the section says nothing else.
    pub whole: bool,
}

// `None` where a sentence cannot be told from the rest.
pub fn news(store: &Store, goal: &Goal) -> Option<News> {
    if let Some(sentences) = part_of(&goal.change) {
        let whole = false;
        return Some(News { sentences, whole });
    }
    let (doc, section) = split_section_ref(&goal.target)?;
    let detail = section_dirty_detail(store, &doc, &section);
    section_news(store, &doc, &section, detail.as_ref())
}

// The sentences of a section nobody read, else the ones the edit added, without the ones a
// recorded quote holds whole.
fn section_news(store: &Store, doc: &str, section: &str, detail: Option<&Value>) -> Option<News> {
    let rec = store.docs.get(doc)?.sections.get(section)?;
    if matches!(rec.kind.as_str(), "blob" | "diagram") {
        return None;
    }
    let read = detail.filter(|detail| detail.get("wasMarked").is_some());
    if let Some(detail) = detail {
        // A capped list does not name every added line.
        let listed = str_list(&detail["addedLines"]).len() as u64;
        if detail["added"].as_u64().unwrap_or(0) > listed {
            return None;
        }
    }
    let stated = || stated(rec).map(|s| s.text);
    let mut sentences: Vec<String> = match read {
        Some(detail) => str_list(&detail["addedSentences"]),
        None => stated().collect(),
    };
    sentences.retain(|s| s.chars().any(char::is_alphanumeric));
    if !sentences.is_empty() {
        let quotes = recorded_quotes(store, doc, section);
        sentences.retain(|s| !quotes.iter().any(|q| store::text_contains(q, s)));
    }
    let whole = stated().all(|s| sentences.contains(&s));
    Some(News { sentences, whole })
}

// The requirements and criteria of a section whose quote holds a part of a sentence.
// Mirrors docs/frontends/mcp.md#a-small-batch.
pub fn quoted_in_part(store: &Store, target: &str, sentence: &str) -> Vec<String> {
    let Some((doc, section)) = split_section_ref(target) else {
        return Vec::new();
    };
    let graph = &store.graph;
    let requirements = graph.requirements.iter();
    let requirements = requirements.flat_map(|(id, r)| r.sources.iter().map(move |s| (id, s)));
    let criteria = graph.criteria.iter();
    let criteria = criteria.filter_map(|(id, c)| Some((id, c.source.as_ref()?)));
    let mut ids: Vec<String> = requirements
        .chain(criteria)
        .filter(|(_, source)| {
            source.doc == doc
                && crate::trace::overlap(&source.quote, sentence)
                && !store::text_contains(&source.quote, sentence)
                && owning_section(store, &doc, &source.section) == section
                && store.quote_locates(&source.doc, &source.section, &source.quote)
        })
        .map(|(id, _)| id.clone())
        .collect();
    ids.dedup();
    ids
}

// How many sentences the section goals of a batch can bring to the graph. `None` when one of
// them holds more than sentences. Mirrors docs/frontends/mcp.md#a-small-batch.
pub fn new_sentences(store: &Store, batch: &[Goal]) -> Option<usize> {
    let reads = batch.iter().filter(|goal| goal.kind == "reconcile-section");
    reads
        .map(|goal| news(store, goal).map(|news| news.sentences.len()))
        .sum()
}

// The hints that name what an edit left behind. The counts before them, the handle to load,
// and the closing line say how a session goes about its goal.
pub fn left_behind(goal: &Goal) -> Vec<&String> {
    let counted = ["dirty", "unprocessed"].iter();
    let counted = counted.filter(|key| !goal.change[**key].is_null()).count();
    let load = format!("load {}", goal.target);
    let hints = goal.hints.iter().skip(1 + counted.min(1));
    let mut hints: Vec<&String> = hints.filter(|hint| **hint != load).collect();
    hints.pop();
    hints
}

// The requirements of a section goal that a placement asks to read again.
// Mirrors docs/compiler/goals/place-anchors.md#gate.
pub fn read_again(store: &Store, goal: &Goal) -> Vec<String> {
    let Some((doc, section)) = split_section_ref(&goal.target) else {
        return Vec::new();
    };
    let mut stale = str_list(&goal.change["staleAnchors"]);
    stale.retain(|id| {
        let sources = store.graph.requirements.get(id).map(|r| &r.sources);
        sources.into_iter().flatten().any(|source| {
            source.doc == doc
                && store.source_needs_reevaluation(id, source)
                && owning_section(store, &doc, &source.section) == section
        })
    });
    stale
}

// The quotes the graph holds for a section that still locate in it.
fn recorded_quotes<'a>(store: &'a Store, doc: &str, section: &str) -> Vec<&'a str> {
    let graph = &store.graph;
    let requirements = graph.requirements.values().flat_map(|r| &r.sources);
    let criteria = graph.criteria.values().filter_map(|c| c.source.as_ref());
    let mentions = graph.entities.values().flat_map(|e| &e.mentions);
    requirements
        .chain(criteria)
        .chain(mentions)
        .filter(|s| {
            s.doc == doc
                && owning_section(store, doc, &s.section) == section
                && store.quote_locates(&s.doc, &s.section, &s.quote)
        })
        .map(|s| s.quote.as_str())
        .collect()
}

// Every quote in a staged op that names the section, or names no section at all.
fn staged_quotes(v: &Value, doc: &str, section: &str, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            if let Some(q) = o.get("quote").and_then(Value::as_str) {
                let doc_ok = o
                    .get("doc")
                    .and_then(Value::as_str)
                    .is_none_or(|d| d == doc);
                let sec_ok = o
                    .get("section")
                    .and_then(Value::as_str)
                    .is_none_or(|s| s == section);
                if doc_ok && sec_ok {
                    out.push(q.to_string());
                }
            }
            for v in o.values() {
                staged_quotes(v, doc, section, out);
            }
        }
        Value::Array(a) => {
            for v in a {
                staged_quotes(v, doc, section, out);
            }
        }
        _ => {}
    }
}

// The diff a section's records carry, folded: (added lines still in the body, removed
// lines). None when no record carries line lists (a record written before they did).
pub fn section_diff(store: &Store, doc: &str, section: &str) -> Option<(Vec<String>, Vec<String>)> {
    dirty_detail_lines(&section_dirty_detail(store, doc, section)?)
}

pub(crate) fn dirty_detail_lines(d: &Value) -> Option<(Vec<String>, Vec<String>)> {
    if d.get("addedLines").is_none() && d.get("removedLines").is_none() {
        return None;
    }
    Some((str_list(&d["addedLines"]), str_list(&d["removedLines"])))
}

// The sentences an edit added to a section or changed in it, still in its body, as its
// records carry them. One without a letter or digit states nothing.
pub fn section_added_sentences(store: &Store, doc: &str, section: &str) -> Vec<String> {
    let detail = section_dirty_detail(store, doc, section);
    let mut sentences = detail.map_or(Vec::new(), |d| str_list(&d["addedSentences"]));
    sentences.retain(|s| s.chars().any(char::is_alphanumeric));
    sentences
}

// A block's dirt follows its owner's coverage. The record subject is its
// location in the current section tree. The detail preserves the diff payload.
pub(crate) fn dirty_record_owner<'a>(
    store: &'a Store,
    rec: &ChangeRecord,
) -> Option<(String, String, &'a Section)> {
    let (doc, section) = split_section_ref(&rec.subject)?;
    let record = store.docs.get(&doc)?;
    record.sections.get(&section)?;
    let owner = owning_section(store, &doc, &section);
    let body = record.sections.get(&owner)?;
    if record
        .coverage
        .get(&owner)
        .is_some_and(|c| claimed_after(&c.claimed_by, rec.generation))
    {
        return None;
    }
    Some((doc, owner, body))
}

pub(crate) fn section_dirty_detail(store: &Store, doc: &str, section: &str) -> Option<Value> {
    let body = store.docs.get(doc)?.sections.get(section)?;
    let prefix = format!("{doc}#");
    // A direct read of a block renders its own text and diff. Reading the
    // reconcile owner includes every dirty record that contributes to its goal.
    let block = body.kind == "code-block";
    let mut acc: Option<Value> = None;
    for rec in records_of(store, &[store::CHANGE_SECTION_DIRTY]) {
        let Some(subject) = rec.subject.strip_prefix(&prefix) else {
            continue;
        };
        if block && subject != section {
            continue;
        }
        if let Some((_, owner, _)) = dirty_record_owner(store, rec) {
            if block || owner == section {
                acc = Some(fold_dirty_detail(acc, &rec.detail, &body.raw));
            }
        }
    }
    acc
}

impl GoalKind for ReconcileSection {
    fn kind(&self) -> &'static str {
        "reconcile-section"
    }
    fn class(&self) -> Class {
        Class::Compile
    }
    fn unit(&self) -> &'static str {
        "section"
    }
    fn derive_goals(&self, store: &Store, _gen: &GenSettings) -> Vec<Goal> {
        let mut work: BTreeMap<String, SectionWork> = BTreeMap::new();
        for rec in records_of(store, &[store::CHANGE_SECTION_DIRTY]) {
            let Some((doc, sec, body)) = dirty_record_owner(store, rec) else {
                continue;
            };
            // A bare heading has nothing to extract and nothing to mark.
            // Mirrors docs/compiler/goals/reconcile-section.md#created-when.
            if !section_has_body(body) {
                continue;
            }
            let w = work.entry(format!("{}#{}", doc, sec)).or_default();
            w.dirty = Some(fold_dirty_detail(w.dirty.take(), &rec.detail, &body.raw));
            w.causes.push(rec.cause());
        }
        for rec in records_of(store, &[store::CHANGE_ANCHOR_STALE]) {
            let Some((doc, sec)) = split_section_ref(&rec.subject) else {
                continue;
            };
            if !store
                .docs
                .get(&doc)
                .is_some_and(|r| r.sections.contains_key(&sec))
            {
                continue;
            }
            let sec = owning_section(store, &doc, &sec);
            let anchors: Vec<String> = str_list(&rec.detail["anchors"])
                .into_iter()
                .filter(|a| anchor_stale(store, a, &doc, &sec))
                .collect();
            if anchors.is_empty() {
                continue;
            }
            let w = work.entry(format!("{}#{}", doc, sec)).or_default();
            w.stale.extend(anchors);
            w.causes.push(rec.cause());
        }
        // Anchors whose quote stopped locating, or flagged by a placement, ride on
        // their section whether or not a record names them.
        for doc in store.docs.keys() {
            let (stale, _) = store.stale_extras(doc);
            for id in stale {
                let quotes = store.graph.quotes_of(&id).iter();
                for src in quotes.filter(|source| source.doc == *doc) {
                    if store.quote_locates(&src.doc, &src.section, &src.quote)
                        && !store.source_needs_reevaluation(&id, src)
                    {
                        continue;
                    }
                    if !store.has_section(&src.doc, &src.section) {
                        continue;
                    }
                    let sec = owning_section(store, &src.doc, &src.section);
                    let w = work.entry(format!("{}#{}", src.doc, sec)).or_default();
                    if w.stale.insert(id.clone()) && w.causes.is_empty() {
                        w.causes.push(Cause {
                            generation: store.status.generation,
                            mutation: 0,
                            via: "quote".into(),
                        });
                    }
                }
            }
        }
        for (doc, record) in &store.docs {
            for (r, sec) in &record.sections {
                if section_has_body(sec) && !record.coverage.contains_key(r) {
                    let w = work.entry(format!("{}#{}", doc, r)).or_default();
                    w.unprocessed = true;
                    if w.causes.is_empty() {
                        w.causes.push(Cause {
                            generation: store.status.generation,
                            mutation: 0,
                            via: "section".into(),
                        });
                    }
                }
            }
        }
        let mut out = Vec::new();
        if work.is_empty() {
            return Vec::new();
        }
        let per_section = requirements_per_section(store);
        let unquoted = unquoted_attributes(store);
        let linked = linked_subjects_all(store);
        let names = EntityNames::build(store);
        let mut doc_lines: BTreeMap<String, DocHintLines> = BTreeMap::new();
        let lost: Vec<(&str, Vec<String>)> = (work.iter())
            .filter_map(|(full, w)| Some((full, w.dirty.as_ref()?)))
            .map(|(full, d)| (full.as_str(), str_list(&d["removedLines"])))
            .collect();
        let unsaid = unsaid_names(store, &lost);
        let input_links = std::cell::OnceCell::new();
        let stated_at = std::cell::OnceCell::new();
        let index = || {
            let mut stated_at: BTreeMap<String, Vec<&str>> = BTreeMap::new();
            for (id, r) in &store.graph.requirements {
                for s in &r.sources {
                    let at = stated_at.entry(format!("{}#{}", s.doc, s.section));
                    let at = at.or_default();
                    if at.last() != Some(&id.as_str()) {
                        at.push(id);
                    }
                }
            }
            stated_at
        };
        for (full, w) in &work {
            let Some((doc, sec_ref)) = split_section_ref(full) else {
                continue;
            };
            let sec = &store.docs[&doc].sections[&sec_ref];
            let stale: Vec<String> = w.stale.iter().cloned().collect();
            let here = |s: &&SourceRef| {
                s.doc == doc && owning_section(store, &s.doc, &s.section) == sec_ref
            };
            let mut change = json!({});
            // The moved requirements by the other section: while they quote this one, or
            // while they quote elsewhere only.
            let mut moves: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut borrowed: BTreeMap<String, Vec<String>> = BTreeMap::new();
            if let Some(d) = &w.dirty {
                let mut d = d.clone();
                for (list, other, says) in MOVES {
                    let mut moved = moved(&d, list);
                    moved.retain(|m| {
                        let id = m["anchor"].as_str().unwrap_or_default();
                        let quotes = store.graph.quotes_of(id);
                        !quotes.is_empty()
                            && quotes.iter().any(|s| here(&s)) == (list == "movedHere")
                    });
                    for m in &moved {
                        let of = |key: &str| m[key].as_str().unwrap_or_default().to_string();
                        let mut anchor = of("anchor");
                        if list == "movedHere" {
                            let along: Vec<&str> = (moved.iter())
                                .filter(|along| along[other] == m[other])
                                .filter_map(|along| along["anchor"].as_str())
                                .collect();
                            let from = of(other);
                            for (words, id) in borrowed_words(store, &anchor, &along, &from, full) {
                                borrowed.entry(words).or_default().push(id);
                            }
                            let criteria = store.criteria_of(&anchor);
                            if !criteria.is_empty() {
                                anchor.push_str(&format!(" (criteria: {})", criteria.join(", ")));
                            }
                        }
                        let hint = format!("{says} {}", of(other));
                        moves.entry(hint).or_default().push(anchor);
                    }
                    if let Some(d) = d.as_object_mut().filter(|_| moved.is_empty()) {
                        d.remove(list);
                    } else {
                        d[list] = json!(moved);
                    }
                }
                change["dirty"] = d;
            }
            if !stale.is_empty() {
                change["staleAnchors"] = json!(stale);
            }
            if w.unprocessed {
                change["unprocessed"] = json!(true);
            }
            let cause = w
                .causes
                .iter()
                .min_by_key(|c| (c.generation, c.mutation))
                .cloned();
            let sourced = per_section.get(full).copied().unwrap_or(0);
            let mut hints = Vec::new();
            match (&w.dirty, w.unprocessed) {
                (Some(d), _) => {
                    let summary = ["added", "removed", "changed"]
                        .iter()
                        .filter_map(|k| d[k].as_u64().map(|n| format!("{} {}", n, k)))
                        .collect::<Vec<_>>();
                    hints.push(if summary.is_empty() {
                        format!(
                            "section dirty (edit g{})",
                            cause.as_ref().map(|c| c.generation).unwrap_or(0)
                        )
                    } else {
                        format!(
                            "{} (edit g{})",
                            summary.join(", "),
                            cause.as_ref().map(|c| c.generation).unwrap_or(0)
                        )
                    });
                }
                (None, true) => hints.push("unprocessed section".into()),
                _ => {}
            }
            hints.push(format!(
                "{} requirement(s) already sourced here; an unchanged statement is a no-op",
                sourced
            ));
            for (hint, ids) in &moves {
                hints.push(format!("{hint}: {}", ids.join(", ")));
            }
            for (words, ids) in &borrowed {
                let hint = format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/goals-reconcile_section/borrowed-words.md"
                    )),
                    words,
                    ids.join(", ")
                );
                hints.push(hint.trim_end().into());
            }
            let is_new = w.unprocessed && w.dirty.as_ref().is_none_or(|d| d["wasMarked"].is_null());
            let lists = match is_new {
                true => lists_above(store, stated_at.get_or_init(index), &doc, &sec_ref),
                false => Vec::new(),
            };
            for (id, named) in lists {
                let hint = format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/goals-reconcile_section/list-above.md"
                    )),
                    id,
                    named.join(", ")
                );
                hints.push(hint.trim_end().into());
            }
            let sentences = std::cell::OnceCell::new();
            let dead = |s: &&SourceRef| !store.quote_locates(&s.doc, &s.section, &s.quote);
            // What stands nearest to a quote that is gone. A flagged quote still locates.
            let was = |s: Option<&SourceRef>| {
                let quote = s.map_or("", |s| s.quote.as_str());
                let sentences = || sentences.get_or_init(|| crate::md::sentences(&sec.raw));
                let near = s
                    .filter(dead)
                    .and_then(|s| crate::trace::version_of(&s.quote, sentences()));
                match near {
                    None => format!("\"{}\"", truncate(quote, 60)),
                    Some(near) => format!(
                        "\"{}\", {}",
                        from_difference(quote, near, 60),
                        nearest_now(near, quote)
                    ),
                }
            };
            for a in &stale {
                let owes =
                    |s: &&SourceRef| here(s) && (store.source_needs_reevaluation(a, s) || dead(s));
                let was = was(store.graph.quotes_of(a).iter().find(owes));
                let statement = |text: &str| format!("\"{}\" was quoted {was}", truncate(text, 80));
                let what = if let Some(r) = store.graph.requirements.get(a) {
                    let mut what = statement(&r.statement);
                    let along = store.criteria_along(a, owes);
                    if !along.is_empty() {
                        what.push_str(&format!("; the same sentence: {}", along.join(", ")));
                    }
                    what
                } else if let Some(c) = store.graph.criteria.get(a) {
                    format!(
                        "{} (evidence for {})",
                        statement(&c.statement),
                        c.requirement
                    )
                } else if let Some(e) = store.graph.entities.get(a) {
                    let what = format!(
                        include_str!(concat!(
                            env!("OUT_DIR"),
                            "/payloads/goals/prompts/inline/goals-reconcile_section/stale-mention.md"
                        )),
                        e.name, was
                    );
                    what.trim_end().to_string()
                } else {
                    String::new()
                };
                hints.push(format!("stale {} {}", a, what));
            }
            for (id, name, s) in unquoted.iter().filter(|(_, _, s)| here(s)) {
                let was = was(Some(s));
                hints.push(format!("attribute {name} of {id} was quoted {was}"));
            }
            for (name, owners) in unsaid.get(full.as_str()).into_iter().flatten() {
                let hint = format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/goals-reconcile_section/unsaid-name.md"
                    )),
                    name, owners
                );
                hints.push(hint.trim_end().into());
            }
            // The document-level lines, once per document.
            // Mirrors docs/compiler/goals/reconcile-section.md#what-the-model-sees.
            let lines = doc_lines.entry(doc.clone()).or_insert_with(|| {
                doc_hint_lines(
                    store,
                    &doc,
                    linked.get(&doc).map(Vec::as_slice).unwrap_or(&[]),
                    &names,
                )
            });
            if let Some(l) = &lines.subjects {
                hints.push(l.clone());
            }
            hints.push(lines.known.clone());
            hints.push(format!("load {}", full));
            if sec.kind == "blob" {
                hints.push("Whole-file input: envelope metadata is not prose. Never quote it. Reconcile its role against incoming document context; a covered note names linked requirement IDs.".into());
                let linking = input_links
                    .get_or_init(|| crate::input::requirement_links(store))
                    .get(&doc);
                hints.push(format!(
                    "linked requirements: {}",
                    linking
                        .into_iter()
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if sec.kind == "code" {
                hints.push(format!(
                    "code block: {} lines; coverage needs a requirement per behavioral step",
                    sec.raw.lines().count()
                ));
            }
            let detail = w.dirty.as_ref();
            let news = detail.is_none_or(|d| says_news(store, &doc, &sec_ref, d));
            let last = match news {
                true => "skill extraction; upsert_requirement, then set_coverage exactly once",
                false => include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/goals-reconcile_section/nothing-new.md"
                )),
            };
            hints.push(last.trim_end().into());
            out.push(build_goal(self, full, true, change, cause, hints));
        }
        out
    }
    fn ready(&self, goal: &Goal, board: &Board) -> Ready {
        if board.waits_for_placing(goal) {
            return Ready::Blocked("place-anchors goals decide the anchors first (tier 0)".into());
        }
        let doc = split_section_ref(&goal.target)
            .map(|(d, _)| d)
            .unwrap_or_default();
        if board.alignment_pending.contains(&doc) {
            return Ready::Blocked(format!(
                "alignment pending: g:place-anchors:{} decides the anchors first",
                doc
            ));
        }
        if let Some(referring) = board.waits_for_referring(goal) {
            return Ready::Blocked(format!(
                "referring document {referring} reconciles before its whole-file input"
            ));
        }
        if let Some(level) = board.waits_for_level(goal) {
            return Ready::Blocked(format!(
                "a first extraction: level {level} documents reconcile first"
            ));
        }
        Ready::Ready
    }
    fn pack(&self, store: &Store, batch: &[Goal]) -> String {
        let mut lines = Vec::new();
        let mut docs: BTreeSet<String> = BTreeSet::new();
        for g in batch {
            lines.push(format!(
                "- {} full (section body with the diff marked)",
                g.target
            ));
            for a in str_list(&g.change["staleAnchors"]) {
                lines.push(match store.graph.criteria.get(&a) {
                    Some(c) => format!("- {} full (its {} is stale)", c.requirement, a),
                    None => format!("- {} full (stale anchor)", a),
                });
            }
            if let Some((doc, _)) = split_section_ref(&g.target) {
                docs.insert(doc);
            }
        }
        for doc in docs {
            for (id, name, at) in linked_subjects(store, &doc) {
                lines.push(format!(
                    "- linked from {} introduced {} ({}) stub",
                    at, id, name
                ));
            }
            let mut mentioned: Vec<String> = store
                .graph
                .entities
                .iter()
                .filter(|(_, e)| e.mentions.iter().any(|m| m.doc == doc))
                .map(|(id, _)| id.clone())
                .collect();
            mentioned.truncate(40);
            for id in mentioned {
                lines.push(format!("- {} stub", id));
            }
        }
        lines.join("\n")
    }
    fn toolset(&self) -> &'static [&'static str] {
        &[
            "upsert_entity",
            "update_entity",
            "retract_entity_mention",
            "delete_entity",
            "upsert_requirement",
            "add_requirement_source",
            "remove_requirement_source",
            "merge_requirements",
            "update_requirement",
            "delete_requirement",
            "upsert_criterion",
            "update_criterion",
            "delete_criterion",
            "classify_input",
            "set_coverage",
        ]
    }
    fn gates(&self, store: &Store, staged: &[Op]) -> Vec<Violation> {
        let mut out = Vec::new();
        const REJECTED_NOTES: [&str; 3] = [
            "it states a fact, not a requirement",
            "it describes content or appearance, not behavior",
            "it is not a requirement on the system",
        ];
        // The requirements that link each whole-file input, once the batch is written.
        let input_links = std::cell::OnceCell::new();
        for op in staged {
            match op {
                Op::SetCoverage {
                    doc,
                    section,
                    state,
                    note,
                } => {
                    if crate::input::is_blob(store, doc, section) {
                        let linked = input_links
                            .get_or_init(|| crate::input::staged_requirement_links(store, staged))
                            .get(doc)
                            .cloned()
                            .unwrap_or_default();
                        let note = note.as_deref().unwrap_or("");
                        if note.trim().is_empty() {
                            out.push(Violation::new(
                                "note-required",
                                format!(
                                    "{doc}#{section}: explain the whole-file compilation decision"
                                ),
                            ));
                        }
                        if state == "covered"
                            && (linked.is_empty()
                                || !linked.iter().all(|id| {
                                    note.split(|c: char| {
                                        c.is_whitespace()
                                            || matches!(c, ',' | ';' | '`' | '(' | ')')
                                    })
                                    .any(|word| word.trim_end_matches('.') == id)
                                }))
                        {
                            let message = if linked.is_empty() {
                                format!("{doc}#{section}: no requirement quote selects this input. Repair an existing requirement in its referring section to quote the linked item, then mark coverage; naming an ID in the note alone is insufficient")
                            } else {
                                format!("{doc}#{section}: name each requirement whose quoted reference selects this input: {linked:?}")
                            };
                            out.push(Violation::new("uncovered-claim", message));
                        }
                        if state == "non-normative" && !linked.is_empty() {
                            out.push(Violation::new("referenced-input", format!("{doc}#{section}: requirements {linked:?} reference this input; reconcile it as covered")));
                        }
                        continue;
                    }
                    if state == "covered" {
                        // A criterion sourced from the section covers it too
                        // (docs/compiler/goals/reconcile-section.md#gate).
                        let crit_at = |s: &Option<crate::model::SourceRef>| {
                            s.as_ref()
                                .is_some_and(|s| s.doc == *doc && s.section == *section)
                        };
                        let sourced = store
                            .graph
                            .requirements
                            .values()
                            .any(|r| r.anchored_at(doc, section))
                            || store.graph.criteria.values().any(|c| crit_at(&c.source))
                            || staged.iter().any(|o| match o {
                                Op::CreateRequirement { requirement, .. } => {
                                    requirement.anchored_at(doc, section)
                                }
                                Op::UpdateRequirement {
                                    source: Some(s), ..
                                } => s.doc == *doc && s.section == *section,
                                Op::AddRequirementSource { source, .. } => {
                                    source.doc == *doc && source.section == *section
                                }
                                Op::CreateCriterion { criterion, .. } => crit_at(&criterion.source),
                                _ => false,
                            });
                        if !sourced {
                            out.push(Violation::new(
                                "uncovered-claim",
                                format!(
                                    "{}#{} is claimed covered but no requirement is sourced from it",
                                    doc, section
                                ),
                            ));
                        }
                        let note = note.as_deref().unwrap_or("");
                        let missing = unaccounted_sentences(store, staged, doc, section, note);
                        if !missing.is_empty() {
                            let missing: Vec<String> = (missing.iter())
                                .map(|s| format!("\"{}\"", truncate(s, 300)))
                                .collect();
                            out.push(Violation::new(
                                "added-line-unaccounted",
                                format!(
                                    include_str!(concat!(
                                        env!("OUT_DIR"),
                                        "/payloads/goals/prompts/inline/goals-reconcile_section/added-sentences.md"
                                    )),
                                    format_args!("{doc}#{section}"),
                                    missing.join(", ")
                                ),
                            ));
                        }
                    } else if state == "non-normative" {
                        let n = note.as_deref().unwrap_or("").trim().to_lowercase();
                        if n.is_empty() {
                            out.push(Violation::new(
                                "note-required",
                                format!("{}#{} is non-normative without a note", doc, section),
                            ));
                        } else if REJECTED_NOTES.iter().any(|r| n.contains(r)) {
                            out.push(Violation::new(
                                "rejected-reason",
                                format!(
                                    "{}#{}: \"{}\" is one of the rejected non-normative reasons",
                                    doc, section, n
                                ),
                            ));
                        }
                    }
                }
                Op::CreateRequirement { id, requirement } => {
                    for s in &requirement.sources {
                        if !store.quote_locates(&s.doc, &s.section, &s.quote) {
                            out.push(Violation::new(
                                "quote-not-found",
                                format!(
                                    "{}: the quote does not locate in {}#{}",
                                    id, s.doc, s.section
                                ),
                            ));
                        }
                    }
                }
                Op::UpdateRequirement {
                    id,
                    source: Some(s),
                    ..
                } if !store.quote_locates(&s.doc, &s.section, &s.quote) => {
                    out.push(Violation::new(
                        "quote-not-found",
                        format!(
                            "{}: the quote does not locate in {}#{}",
                            id, s.doc, s.section
                        ),
                    ));
                }
                _ => {}
            }
        }
        out
    }
    // The goal's stale anchors are addressed, its sections carry a coverage mark, and
    // every covered claim is honest. Mirrors docs/compiler/goals/reconcile-section.md#gate.
    fn goal_gate(&self, cx: &GateContext) -> Option<Violation> {
        let untouched = untouched_stale(
            cx.store,
            cx.staged,
            &cx.goal.stale_anchors,
            &[(cx.goal.doc.as_deref().unwrap_or(""), &cx.goal.sections)],
        );
        if !untouched.is_empty() {
            return Some(Violation::new(
                "stale-anchor",
                format!(
                    "{}: stale anchors left untouched: {}; re-record, revise, or delete each",
                    cx.goal.goal,
                    untouched.join(", ")
                ),
            ));
        }
        // A part of a section leaves the rest of it to its next reader.
        let whole = part_of(&cx.goal.change).is_none();
        if let Some(doc) = cx.goal.doc.as_ref().filter(|_| whole) {
            let unmarked = unmarked_sections(cx.store, cx.staged, doc, &cx.goal.sections);
            if !unmarked.is_empty() {
                return Some(Violation::new(
                    "unmarked-section",
                    format!(
                        "{}: section(s) without a coverage mark: {}; set_coverage covered (a requirement must be sourced from it) or non-normative with a note",
                        cx.goal.goal,
                        unmarked.join(", ")
                    ),
                ));
            }
        }
        dishonest_covered(cx.store, cx.staged)
    }
    fn prompt(&self) -> &'static str {
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/goals/reconcile-section.md.mustache"
        ))
    }
}
