// Follow-ups: what an edit broke or left open, named so an agent or a person can act on
// it. They serve whoever implements a feature. The goal board schedules the compiler's
// own sessions. Every read derives them again, and no list of them is stored.
// Mirrors docs/compiler/follow-ups.md.
use crate::layout;
use crate::limits::{FOLLOW_UPS_IN_REPLY, FOLLOW_UPS_PER_PAGE};
use crate::llm::truncate;
use crate::model::*;
use crate::store::{DeadReference, Store, Tombstone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(crate) const TEXT: crate::payload::Fragments =
    crate::payload::Fragments(include_str!(concat!(
        env!("OUT_DIR"),
        "/payloads/goals/prompts/serving/follow-ups.md.mustache"
    )));

// How much of a name, a reason, or a sentence one line quotes.
const QUOTED_CHARS: usize = 120;
// How many dead ids one note spells out.
const NAMED_IDS: usize = 3;
// The ids a reply lists as resolved.
const RESOLVED_IDS: usize = 20;
const SWEPT_LINES: usize = 20;
// The generations a refused revert offers instead.
const REVERTABLE_IDS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub const ALL: [Severity; 3] = [Severity::Error, Severity::Warning, Severity::Info];

    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }

    pub fn parse(name: &str) -> Option<Severity> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

// One follow-up. Mirrors docs/compiler/follow-ups.md#what-a-follow-up-is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FollowUp {
    pub id: String,
    pub kind: String,
    pub severity: Severity,
    pub target: String,
    pub note: String,
    #[serde(rename = "do", skip_serializing_if = "String::is_empty")]
    pub action: String,
    // The arguments of the one sensible call that does it, under the name of its tool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
    // What a person answered, for whoever acts on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    // What it is about, beyond its id: the dead ids, the quote, the files. Two states
    // compare by it, and a dismissal lapses when it changes.
    #[serde(skip)]
    pub parts: BTreeSet<String>,
    // The documents, `document#section` references, source paths, and graph nodes it
    // concerns, which is what a scope selects by.
    #[serde(skip)]
    pub about: BTreeSet<String>,
    // The quote that did not locate, for the hint a listed item adds to `do`.
    #[serde(skip)]
    pub missing: Option<(SourceRef, &'static str)>,
    // What somebody can confirm to close it, whether or not a call offers it.
    #[serde(skip)]
    pub confirms: Option<String>,
}

impl FollowUp {
    pub fn new(kind: &str, severity: Severity, target: &str) -> FollowUp {
        FollowUp {
            id: format!("f:{kind}:{target}"),
            kind: kind.to_string(),
            severity,
            target: target.to_string(),
            note: String::new(),
            action: String::new(),
            call: None,
            excerpt: None,
            answer: None,
            parts: BTreeSet::new(),
            about: BTreeSet::from([target.to_string()]),
            missing: None,
            confirms: None,
        }
    }

    pub fn says(mut self, note: String, action: String) -> FollowUp {
        self.note = note;
        self.action = action;
        self
    }

    // The `sync` call that does it.
    pub fn synced_by(mut self, args: Value) -> FollowUp {
        self.call = Some(json!({"sync": args}));
        self
    }

    // What closes it when the code already does what the text says. A call offers that only
    // where it is the likely step.
    pub fn confirmed_by(mut self, what: &str, likely: bool) -> FollowUp {
        self.confirms = Some(what.to_string());
        match likely {
            true => self.synced_by(json!({"confirm": [what]})),
            false => self,
        }
    }

    pub fn excerpt(mut self, text: &str) -> FollowUp {
        let text = text.trim();
        if !text.is_empty() {
            self.excerpt = Some(truncate(text, QUOTED_CHARS));
        }
        self
    }

    pub fn part(mut self, part: impl Into<String>) -> FollowUp {
        self.parts.insert(part.into());
        self
    }

    pub fn about<S: Into<String>>(mut self, what: impl IntoIterator<Item = S>) -> FollowUp {
        self.about.extend(what.into_iter().map(Into::into));
        self
    }

    // A located fact is about its document and its section.
    fn about_source(self, source: &SourceRef) -> FollowUp {
        self.about([
            source.doc.clone(),
            format!("{}#{}", source.doc, source.section),
        ])
    }

    // The hash a dismissal holds on to.
    // Mirrors docs/compiler/follow-ups.md#dismissing.
    pub fn hash(&self) -> String {
        let parts: Vec<&str> = self.parts.iter().map(String::as_str).collect();
        hash_hex(&format!("{}\n{}", self.id, parts.join("\n")))
    }

    // One line of a list: the id of a derived follow-up already says its kind and target.
    pub fn brief(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if self.id.starts_with("f:") {
            if let Some(fields) = v.as_object_mut() {
                fields.remove("kind");
                fields.remove("target");
            }
        }
        v
    }
}

// The most severe first, then by kind and target.
pub fn sort(list: &mut [FollowUp]) {
    list.sort_by(|a, b| (a.severity, &a.kind, &a.id).cmp(&(b.severity, &b.kind, &b.id)));
}

pub fn count(list: &[FollowUp], severity: Severity) -> usize {
    list.iter().filter(|f| f.severity == severity).count()
}

pub fn counts(list: &[FollowUp]) -> Value {
    let mut v = json!({});
    for s in Severity::ALL {
        v[s.name()] = json!(count(list, s));
    }
    v
}

// ---- graph integrity ----

// What the graph itself holds broken or unexplained: one linear pass over its nodes.
// Mirrors docs/compiler/follow-ups.md#graph-integrity.
pub fn integrity(store: &Store) -> Vec<FollowUp> {
    let mut out = dangling(store);
    unquoted(store, &mut out);
    unattached(store, &mut out);
    drifted(store, &mut out);
    unexplained(store, &mut out);
    sort(&mut out);
    out
}

// What a node says of itself, and where the documents state it.
fn described(store: &Store, id: &str) -> (String, Vec<SourceRef>) {
    let g = &store.graph;
    if let Some(r) = g.requirements.get(id) {
        (r.statement.clone(), r.sources.clone())
    } else if let Some(c) = g.criteria.get(id) {
        (c.statement.clone(), c.source.iter().cloned().collect())
    } else if let Some(v) = g.views.get(id) {
        (v.title.clone(), Vec::new())
    } else if let Some(e) = g.entities.get(id) {
        (e.name.clone(), e.mentions.clone())
    } else {
        (String::new(), Vec::new())
    }
}

// One dead id in words: what it was and why it went, when a tombstone remembers.
fn named_dead(store: &Store, id: &str) -> String {
    match store.epitaph(id) {
        Some(Tombstone { name, reason, .. }) if !reason.is_empty() => TEXT.fill(
            "dead-deleted",
            &[
                ("id", id),
                ("name", &truncate(name, QUOTED_CHARS)),
                ("reason", &truncate(reason, QUOTED_CHARS)),
            ],
        ),
        Some(Tombstone { name, .. }) => TEXT.fill(
            "dead-deleted-quietly",
            &[("id", id), ("name", &truncate(name, QUOTED_CHARS))],
        ),
        None if store.graph.redirects.contains_key(id) => TEXT.fill("dead-gone", &[("id", id)]),
        None => TEXT.fill("dead-unknown", &[("id", id)]),
    }
}

fn dangling(store: &Store) -> Vec<FollowUp> {
    store
        .dead_references()
        .into_iter()
        .map(|(holder, dead)| dangling_one(store, &holder, &dead))
        .collect()
}

fn dangling_one(store: &Store, holder: &str, dead: &[DeadReference]) -> FollowUp {
    let rests = dead.iter().all(|d| d.field == "from");
    let mut named: String = dead
        .iter()
        .take(NAMED_IDS)
        .map(|d| named_dead(store, &d.id))
        .collect::<Vec<_>>()
        .join(", ");
    if dead.len() > NAMED_IDS {
        let more = (dead.len() - NAMED_IDS).to_string();
        named = TEXT.fill("dead-more", &[("named", &named), ("count", &more)]);
    }
    let known = dead
        .iter()
        .all(|d| store.epitaph(&d.id).is_some() || store.graph.redirects.contains_key(&d.id));
    let edges = dead.iter().all(|d| d.field == "edges");
    let action = match holder.split(':').next() {
        _ if rests => "dangling-from-do",
        Some("req") if edges => "dangling-edges-do",
        Some("req") if known => "dangling-requirement-do",
        Some("req") => "dangling-requirement-new-do",
        Some("crit") => "dangling-criterion-do",
        _ => "dangling-view-do",
    };
    let note = if rests {
        "dangling-from-note"
    } else {
        "dangling-note"
    };
    let (text, sources) = described(store, holder);
    let severity = if rests {
        Severity::Warning
    } else {
        Severity::Error
    };
    let mut f = FollowUp::new("dangling-reference", severity, holder)
        .says(
            TEXT.fill(note, &[("named", &named)]),
            TEXT.get(action).to_string(),
        )
        .excerpt(&text)
        .about(dead.iter().map(|d| d.id.clone()));
    f.parts = dead.iter().map(|d| d.id.clone()).collect();
    for s in &sources {
        f = f.about_source(s);
    }
    f
}

// The facts a conversational edit recorded as derived because their quote did not locate.
fn unquoted(store: &Store, out: &mut Vec<FollowUp>) {
    let g = &store.graph;
    let mut push =
        |id: &str, p: Option<&Provenance>, attribute: Option<&str>, tool: &'static str| {
            let Some(source) = p.and_then(Provenance::unquoted_source) else {
                return;
            };
            let place = format!("{}#{}", source.doc, source.section);
            let note = match attribute {
                Some(a) => TEXT.fill(
                    "unquoted-attribute-note",
                    &[("attribute", a), ("place", &place)],
                ),
                None => TEXT.fill("unquoted-note", &[("place", &place)]),
            };
            let part = format!("{}\n{}\n{}", attribute.unwrap_or("-"), place, source.quote);
            // One follow-up per node: a second quote on it is one more part.
            if let Some(f) = out
                .iter_mut()
                .find(|f: &&mut FollowUp| f.kind == "unquoted-fact" && f.target == id)
            {
                f.parts.insert(part);
                return;
            }
            let mut f = FollowUp::new("unquoted-fact", Severity::Warning, id)
                .says(note, TEXT.fill("unquoted-do", &[("tool", tool)]))
                .excerpt(&source.quote)
                .part(part)
                .about_source(&source);
            f.missing = Some((source, tool));
            out.push(f);
        };
    for (id, r) in &g.requirements {
        if r.sources.is_empty() {
            push(id, r.provenance.as_ref(), None, "update_requirement");
        }
    }
    for (id, c) in &g.criteria {
        if c.source.is_none() {
            push(id, c.provenance.as_ref(), None, "update_criterion");
        }
    }
    for (id, v) in g.views.iter().filter(|(_, v)| !v.default) {
        push(id, v.provenance.as_ref(), None, "upsert_view");
    }
    for (id, e) in &g.entities {
        if e.mentions.is_empty() {
            push(id, e.provenance.as_ref(), None, "upsert_entity");
        }
        for a in &e.attributes {
            push(id, Some(&a.provenance), Some(&a.name), "update_entity");
        }
    }
}

fn unattached(store: &Store, out: &mut Vec<FollowUp>) {
    for (id, r) in &store.graph.requirements {
        if !r.entities.is_empty() {
            continue;
        }
        let mut f = FollowUp::new("unattached-requirement", Severity::Warning, id)
            .says(
                TEXT.get("unattached-note").into(),
                TEXT.get("unattached-do").into(),
            )
            .excerpt(&r.statement)
            .part(r.statement.clone());
        for s in &r.sources {
            f = f.about_source(s);
        }
        out.push(f);
    }
}

// The facts a conversational edit deleted while a document still states them. A section that
// states nothing on purpose, e.g. a glossary, keeps no fact.
fn drifted(store: &Store, out: &mut Vec<FollowUp>) {
    let states = |s: &&SourceRef| {
        let doc = store.docs.get(&s.doc);
        let mark = doc.and_then(|doc| doc.coverage.get(&s.section));
        mark.is_none_or(|mark| mark.state != "non-normative")
    };
    for (id, t) in &store.tombstones {
        if store.holds_node(id) {
            continue;
        }
        let mut standing = store.standing_sources(t);
        standing.retain(states);
        let Some(first) = standing.first() else {
            continue;
        };
        let place = format!("{}#{}", first.doc, first.section);
        let tool = match t.kind.as_str() {
            "entity" => "upsert_entity",
            "criterion" => "upsert_criterion",
            _ => "upsert_requirement",
        };
        let note = if t.reason.is_empty() {
            TEXT.fill("drift-quiet-note", &[("place", &place)])
        } else {
            let reason = truncate(&t.reason, QUOTED_CHARS);
            TEXT.fill("drift-note", &[("reason", &reason), ("place", &place)])
        };
        let mut f = FollowUp::new("doc-graph-drift", Severity::Warning, id)
            .says(note, TEXT.fill("drift-do", &[("tool", tool)]))
            .excerpt(&first.quote);
        for s in standing {
            f = f
                .part(format!("{}#{}\n{}", s.doc, s.section, s.quote))
                .about_source(s);
        }
        out.push(f);
    }
}

fn unexplained(store: &Store, out: &mut Vec<FollowUp>) {
    for (doc, rec) in &store.docs {
        for (section, mark) in &rec.coverage {
            if mark.state != "non-normative"
                || mark.note.as_deref().is_some_and(|n| !n.trim().is_empty())
            {
                continue;
            }
            let Some(sec) = rec.sections.get(section) else {
                continue;
            };
            out.push(
                FollowUp::new(
                    "unexplained-non-normative",
                    Severity::Info,
                    &format!("{doc}#{section}"),
                )
                .says(
                    TEXT.get("unexplained-note").into(),
                    TEXT.get("unexplained-do").into(),
                )
                .excerpt(&sec.title)
                .part(sec.hash.clone())
                .about([doc.clone()]),
            );
        }
    }
}

// The section of the document that holds a quote filed under another one, else the
// sentence of the document that shares the most words with it.
fn place_quote(store: &Store, source: &SourceRef) -> Option<(bool, String)> {
    let rec = store.docs.get(&source.doc)?;
    let elsewhere = store.section_holding(&source.doc, &source.section, &source.quote);
    if let Some(section) = elsewhere {
        return Some((true, format!("{}#{}", source.doc, section)));
    }
    let words = |text: &str| -> BTreeSet<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(str::to_lowercase)
            .collect()
    };
    let want = words(&source.quote);
    if want.is_empty() {
        return None;
    }
    let own = rec.sections.get(&source.section).into_iter();
    let others = rec
        .sections
        .iter()
        .filter(|(section, _)| *section != &source.section)
        .map(|(_, s)| s);
    let mut best: Option<(usize, String)> = None;
    for section in own.chain(others) {
        for sentence in crate::md::sentences(&section.raw) {
            let have = words(&sentence);
            let shared = want.intersection(&have).count();
            // At least half the words of either side, so a stray match is no hint.
            if shared * 4 < want.len() + have.len() {
                continue;
            }
            if best.as_ref().is_none_or(|(n, _)| shared > *n) {
                best = Some((shared, sentence));
            }
        }
    }
    best.map(|(_, sentence)| (false, sentence))
}

// An item as a list shows it, with the repair spelled out as far as the graph knows it.
// Kept to the listed ones: it reads the whole document.
pub fn spelled_out(store: &Store, f: &FollowUp) -> FollowUp {
    let mut f = f.clone();
    if let Some((source, tool)) = &f.missing {
        f.action = match place_quote(store, source) {
            Some((true, section)) => TEXT.fill(
                "unquoted-elsewhere-do",
                &[("tool", tool), ("section", &section)],
            ),
            Some((false, sentence)) => TEXT.fill(
                "unquoted-nearest-do",
                &[
                    ("tool", tool),
                    ("sentence", &truncate(&sentence, 2 * QUOTED_CHARS)),
                ],
            ),
            None => f.action,
        };
    }
    f
}

// ---- edit replies ----

// What the graph alone holds open and nobody accepted: its integrity, and the links and
// mappings that stand on a node it no longer has.
pub fn standing(store: &Store) -> Vec<FollowUp> {
    let dismissed = Dismissals::load(&store.out);
    let mut list = integrity(store);
    list.extend(crate::trace::orphans(store));
    list.retain(|f| !dismissed.covers(f));
    sort(&mut list);
    list
}

// What an edit reply says about its consequences: the follow-ups that stood before the
// commit, compared with the ones that stand after it.
// Mirrors docs/compiler/follow-ups.md#edit-replies.
fn reply(store: &Store, before: &[FollowUp], goals: &BTreeMap<&'static str, usize>) -> Value {
    let after = standing(store);
    let was: BTreeMap<&str, &FollowUp> = before.iter().map(|f| (f.id.as_str(), f)).collect();
    let is: BTreeSet<&str> = after.iter().map(|f| f.id.as_str()).collect();
    let opened: Vec<&FollowUp> = after
        .iter()
        .filter(|f| {
            was.get(f.id.as_str())
                .is_none_or(|old| !f.parts.is_subset(&old.parts))
        })
        .collect();
    let resolved: Vec<&str> = was.keys().copied().filter(|id| !is.contains(id)).collect();
    let mut v = json!({
        "opened": opened
            .iter()
            .take(FOLLOW_UPS_IN_REPLY)
            .map(|f| spelled_out(store, f).brief())
            .collect::<Vec<_>>(),
        "counts": {
            "opened": opened.len(),
            "resolved": resolved.len(),
            "openInGraph": counts(&after),
        },
    });
    if !resolved.is_empty() {
        v["resolved"] = json!(resolved.iter().take(RESOLVED_IDS).collect::<Vec<_>>());
    }
    let kinds: Vec<String> = goals
        .iter()
        .map(|(kind, n)| format!("{n} {kind}"))
        .collect();
    match goals.values().sum() {
        0 => {}
        1 => {
            let kind = goals.keys().next().copied().unwrap_or_default();
            v["background"] = json!(TEXT.fill("background-one", &[("kinds", kind)]));
        }
        count => {
            let said = [
                ("count", &*count.to_string()),
                ("kinds", &*kinds.join(", ")),
            ];
            v["background"] = json!(TEXT.fill("background-more", &said));
        }
    }
    v
}

// What an open commit left behind it, on its reply: the follow-ups it opened and
// resolved, the nodes that came back under their old id, and what the sweep removed.
// Mirrors docs/compiler/follow-ups.md#edit-replies.
pub fn consequences(
    v: &mut Value,
    store: &Store,
    before: &[FollowUp],
    report: &crate::store::CommitReport,
) {
    let goals = crate::goals::opened_by(&report.changes);
    v["followUps"] = reply(store, before, &goals);
    if !report.revived.is_empty() {
        v["revived"] = json!(report.revived);
    }
    name_swept(v, report);
}

// What the sweep of a commit deleted or dissolved. The locations and mentions it pruned on
// the way are in the journal. Mirrors docs/compiler/follow-ups.md#edit-replies.
pub fn name_swept(v: &mut Value, report: &crate::store::CommitReport) {
    let went = |line: &&String| line.starts_with("deleted ") || line.starts_with("dissolved ");
    let gone: Vec<&String> = report.swept.iter().filter(went).collect();
    if !gone.is_empty() {
        v["swept"] = json!(gone.iter().take(SWEPT_LINES).collect::<Vec<_>>());
    }
    if gone.len() > SWEPT_LINES {
        v["moreSwept"] = json!(gone.len() - SWEPT_LINES);
    }
}

// ---- undo ----

// Put back the nodes one conversational graph edit changed. The error is a refusal's
// reply. Mirrors docs/compiler/follow-ups.md#undo.
pub fn revert(project: &crate::project::Project, generation: u64) -> Result<Value, Value> {
    let refuse = |rule: &str, message: String| json!({"error": {"rule": rule, "message": message}});
    let mut store = Store::load(&project.out);
    let plan = store.plan_revert(generation).map_err(|known| {
        let generation = generation.to_string();
        let message = if known.is_empty() {
            TEXT.fill("nothing-to-revert", &[("generation", &generation)])
        } else {
            let known: Vec<String> = known
                .iter()
                .take(REVERTABLE_IDS)
                .map(u64::to_string)
                .collect();
            TEXT.fill(
                "nothing-to-revert-known",
                &[("generation", &generation), ("known", &known.join(", "))],
            )
        };
        refuse("nothing-to-revert", message)
    })?;
    let mut v = json!({"reverted": generation});
    if !plan.kept.is_empty() {
        v["kept"] = json!(plan.kept);
        v["keptNote"] = json!(TEXT.get("revert-kept"));
    }
    if !plan.docs.is_empty() {
        v["documents"] = json!(plan.docs);
        v["documentsNote"] = json!(TEXT.get("revert-documents"));
    }
    if plan.ops.is_empty() {
        v["applied"] = json!(0);
        return Ok(v);
    }
    let (parsed, _) = crate::reconcile::parse_all(project);
    let about = Some(crate::store::documents_of(&plan.ops, &store));
    let mut found = store.clone();
    found.sync_part(&parsed, about.as_ref(), false);
    let before = standing(&found);
    let report = store.apply_with_docs(
        plan.ops,
        &crate::store::Commit {
            all_or_nothing: true,
            intake: Some(crate::store::Intake {
                about,
                opened: None,
            }),
            ..crate::store::Commit::store("chat-graph-edit")
        }
        .open(),
        &parsed,
    );
    if !report.skipped.is_empty() {
        return Err(refuse("commit-skipped", report.skipped.join("; ")));
    }
    v["committed"] = json!(true);
    v["applied"] = json!(report.applied);
    v["generation"] = json!(report.generation);
    consequences(&mut v, &store, &before, &report);
    Ok(v)
}

// ---- findings ----

// The bookkeeping of the build stays out of the list: `answer`, `ratify`, and the
// build's own settling handle it. Mirrors docs/compiler/follow-ups.md#findings-and-goals.
pub fn bookkeeping(rule: &str) -> bool {
    // A suggestion is a follow-up of its own kind.
    matches!(rule, "goal-failed" | crate::trace::SUGGESTION)
        || crate::tools::harness_owned_rule(rule)
}

// The open diagnostics a judgment or a check filed, as follow-ups under their own ids.
// One that repeats an integrity follow-up of the same node stays out.
pub fn findings(store: &Store, integrity: &[FollowUp]) -> Vec<FollowUp> {
    let broken: BTreeSet<&str> = integrity
        .iter()
        .filter(|f| matches!(f.kind.as_str(), "dangling-reference" | "unquoted-fact"))
        .map(|f| f.target.as_str())
        .collect();
    store
        .graph
        .diagnostics
        .iter()
        .filter(|(_, d)| d.lifecycle == "open" && d.triage.is_none() && !bookkeeping(&d.rule))
        .filter(|(_, d)| {
            d.rule != "unjustified-fact" || !d.subjects.iter().any(|s| broken.contains(s.as_str()))
        })
        .map(|(id, d)| {
            let mut f = FollowUp::new(
                &d.rule,
                Severity::parse(&d.severity).unwrap_or(Severity::Info),
                d.subjects.first().map(String::as_str).unwrap_or(id),
            )
            .about(d.subjects.iter().cloned());
            if d.rule == crate::trace::QUESTION {
                f = f.about([id.clone()]);
            }
            f.id = id.clone();
            f.note = d.message.clone();
            f.action = match &d.prompt {
                Some(_) if d.rule == crate::trace::QUESTION => {
                    TEXT.fill("question-do", &[("id", id)])
                }
                Some(p) => TEXT.fill("choice-do", &[("question", &p.question)]),
                None if d.rule == "contradiction" => TEXT.get("contradiction-do").into(),
                None => String::new(),
            };
            // A session that works on the reply right now needs no second hand.
            if let Some(reply) = d.answer.as_ref().filter(|a| a.status != "handling") {
                f.severity = f.severity.min(Severity::Warning);
                f.action = TEXT.get("answered-do").into();
                f.answer = Some(reply.text.clone());
            }
            for s in &d.subjects {
                for source in described(store, s).1 {
                    f = f.about_source(&source);
                }
                if let Some((doc, _)) = split_section_ref(s) {
                    f = f.about([doc]);
                }
            }
            f
        })
        .collect()
}

// ---- dismissals ----

// One follow-up accepted as it is, with a hash of what it was about: when that changes,
// the follow-up returns. Mirrors docs/compiler/follow-ups.md#dismissing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dismissal {
    pub reason: String,
    pub hash: String,
}

#[derive(Clone, Debug, Default)]
pub struct Dismissals(pub BTreeMap<String, Dismissal>);

fn dismissed_dir(out: &Path) -> PathBuf {
    layout::decisions_dir(out, "dismissed")
}

impl Dismissals {
    pub fn load(out: &Path) -> Dismissals {
        Dismissals(crate::store::read_side(&dismissed_dir(out)).0)
    }

    pub fn covers(&self, f: &FollowUp) -> bool {
        self.0.get(&f.id).is_some_and(|d| d.hash == f.hash())
    }
}

// Accept one follow-up of this set as it is. The caller holds the store lock.
pub fn dismiss(out: &Path, f: &FollowUp, reason: &str) -> Result<(), String> {
    crate::store::write_side(
        &dismissed_dir(out),
        &f.id,
        &Dismissal {
            reason: reason.trim().to_string(),
            hash: f.hash(),
        },
    )
}

// Take a decision back. False when there was none.
pub fn withdraw(out: &Path, id: &str) -> Result<bool, String> {
    crate::store::remove_side(&dismissed_dir(out), id)
}

// Drop the decisions whose follow-up is gone or is about something else now.
pub fn prune_dismissals(out: &Path, open: &[FollowUp]) -> Result<Vec<String>, String> {
    let live: BTreeMap<&str, String> = open.iter().map(|f| (f.id.as_str(), f.hash())).collect();
    let mut gone = Vec::new();
    for (id, d) in Dismissals::load(out).0 {
        if live.get(id.as_str()) != Some(&d.hash) {
            withdraw(out, &id)?;
            gone.push(id);
        }
    }
    Ok(gone)
}

// One page of a list, and the cursor of the next one: the last id shown, so a follow-up
// that closed meanwhile shifts nothing.
pub fn page<'a, T>(
    list: &'a [T],
    id: impl Fn(&T) -> String,
    cursor: Option<&str>,
    limit: Option<usize>,
) -> (&'a [T], Option<String>) {
    let size = limit
        .unwrap_or(FOLLOW_UPS_PER_PAGE)
        .clamp(1, FOLLOW_UPS_PER_PAGE);
    let start = cursor
        .and_then(|c| list.iter().position(|f| id(f) == c))
        .map_or(0, |i| i + 1);
    let end = (start + size).min(list.len());
    let next = (end < list.len()).then(|| id(&list[end - 1]));
    (&list[start..end], next)
}

#[cfg(test)]
mod tests;
