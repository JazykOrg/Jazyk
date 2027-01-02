// The changeset commit: `Store::apply` and the dirtiness it collects.
// Mirrors docs/compiler/graph.md#changesets.
use super::*;

// Drop repeated ids, keeping each first occurrence in place. A rewire or resolve can
// make two ids equal anywhere in the list, so adjacent-only `Vec::dedup` is not enough.
fn dedup_keep_order(v: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    v.retain(|x| seen.insert(x.clone()));
}

// The kind of a node id by prefix.
pub(super) fn id_kind(id: &str) -> &'static str {
    if id.starts_with("req:") {
        "requirement"
    } else if id.starts_with("crit:") {
        "criterion"
    } else if id.starts_with("ent:") {
        "entity"
    } else if id.starts_with("view:") {
        "view"
    } else if id.starts_with("diag:") {
        "diagnostic"
    } else {
        "node"
    }
}

pub(super) fn provenance_is_pending(p: &Provenance) -> bool {
    !matches!(p, Provenance::Quote(_))
}

// What tells two findings of one rule about the same subjects apart, for the rules that
// can file several. An invented choice opens with its sentence and closes with the
// unattached measure, which varies per record. A question is its text.
// Mirrors docs/consumers/gen.md#invented-choices and docs/compiler/trace.md#questions-in-sync.
fn said_key(d: &Diagnostic) -> &str {
    match d.rule.as_str() {
        "invented-choice" => d
            .message
            .split(" Unattached remainder on the entity:")
            .next()
            .unwrap_or(&d.message)
            .trim_end(),
        crate::trace::QUESTION => &d.message,
        _ => "",
    }
}

// What one commit dirtied, accumulated while its ops apply: the first mutation that
// touched a subject is its cause.
#[derive(Default)]
struct Dirt {
    entities: BTreeMap<String, (usize, &'static str)>,
    created: BTreeMap<String, usize>,
    revised: BTreeMap<String, (usize, &'static str)>,
    // Requirements a create or update named: edges-missing is re-evaluated on them.
    named_reqs: BTreeMap<String, usize>,
    deleted: BTreeMap<String, usize>,
    provenance_pending: BTreeMap<String, (usize, &'static str)>,
    prompts: BTreeMap<String, (usize, &'static str)>,
    // (section reference, anchor id, mutation) for anchors placed under re-evaluation.
    stale_anchors: Vec<(String, String, usize)>,
}

impl Dirt {
    fn entity(&mut self, id: &str, m: usize, via: &'static str) {
        self.entities.entry(id.to_string()).or_insert((m, via));
    }
    fn entities<'a>(&mut self, ids: impl IntoIterator<Item = &'a String>, m: usize) {
        for id in ids {
            self.entity(id, m, "entities");
        }
    }
    fn created(&mut self, id: &str, m: usize) {
        self.created.entry(id.to_string()).or_insert(m);
        self.named_reqs.entry(id.to_string()).or_insert(m);
    }
    fn revised(&mut self, id: &str, m: usize, via: &'static str) {
        let revision = self.revised.entry(id.to_string()).or_insert((m, via));
        if revision.1 == "merge" && via != "merge" {
            *revision = (m, via);
        }
    }
    fn named(&mut self, id: &str, m: usize) {
        self.named_reqs.entry(id.to_string()).or_insert(m);
    }
    fn deleted(&mut self, id: &str, m: usize) {
        self.deleted.entry(id.to_string()).or_insert(m);
    }
    fn pending(&mut self, id: &str, m: usize, p: &Provenance) {
        if provenance_is_pending(p) {
            self.provenance_pending
                .entry(id.to_string())
                .or_insert((m, p.kind()));
        }
    }
    fn prompt(&mut self, id: &str, m: usize, via: &'static str) {
        self.prompts.entry(id.to_string()).or_insert((m, via));
    }
}

// Whether two facts that no document states have the same origin: derived from the same
// nodes, or both decided by a person. With an equal statement they are one requirement.
// Mirrors docs/compiler/model/requirement.md#identity.
pub(crate) fn same_origin(a: &Option<Provenance>, b: &Option<Provenance>) -> bool {
    match (a, b) {
        (Some(Provenance::Derived { from: a, .. }), Some(Provenance::Derived { from: b, .. })) => {
            a.iter().collect::<BTreeSet<_>>() == b.iter().collect::<BTreeSet<_>>()
        }
        (Some(Provenance::Decree { .. }), Some(Provenance::Decree { .. })) => true,
        _ => false,
    }
}

// Whether a section says something else than the text a batch read.
// Mirrors docs/compiler/graph.md#a-document-that-changes-while-a-batch-is-open.
fn says_otherwise(
    read: Option<&BTreeMap<String, DocRecord>>,
    now: Option<&DocRecord>,
    doc: &str,
    section: &str,
) -> bool {
    let text = |rec: Option<&DocRecord>| Some(rec?.sections.get(section)?.hash.clone());
    read.is_some_and(|read| {
        let read = text(read.get(doc));
        read.is_some() && read != text(now)
    })
}

// Why each node an applied op deleted went, by id.
fn reasons_of(applied: &[Op]) -> BTreeMap<String, String> {
    applied
        .iter()
        .filter_map(|op| match op {
            Op::DeleteEntity { id, reason }
            | Op::DissolveEntity { id, reason, .. }
            | Op::DeleteRequirement { id, reason }
            | Op::RemoveRequirementSource { id, reason, .. }
            | Op::DeleteCriterion { id, reason }
            | Op::DeleteView { id, reason }
            | Op::RetractDecree { id, reason } => Some((id.clone(), reason.clone())),
            _ => None,
        })
        .collect()
}

impl Store {
    // Apply a staged changeset atomically: reconcile creates by natural key against nodes
    // committed concurrently, apply ops in order under the commit-time gates, propagate
    // deletions, recompute derived data, write the change records, journal, bump the
    // generation, write shards. Mirrors docs/compiler/graph.md#changesets.
    pub fn apply(&mut self, ops: Vec<Op>, commit: &Commit) -> CommitReport {
        self.apply_inner(ops, commit, None)
    }

    // Chat can validate quotes against current documents without persisting a sync
    // before the graph edit passes. The same lock, rollback, and commit cover both.
    pub(crate) fn apply_with_docs(
        &mut self,
        ops: Vec<Op>,
        commit: &Commit,
        parsed: &crate::reconcile::ParsedDocs,
    ) -> CommitReport {
        let mut commit = commit.clone();
        commit.all_or_nothing = true;
        self.apply_inner(ops, &commit, Some(parsed))
    }

    fn apply_inner(
        &mut self,
        ops: Vec<Op>,
        commit: &Commit,
        parsed: Option<&crate::reconcile::ParsedDocs>,
    ) -> CommitReport {
        let lock_wait = crate::sys::CheckpointTrace::phase("store_lock_wait");
        let _flock = FileLock::acquire(&self.out);
        drop(lock_wait);
        let _lock_held = crate::sys::CheckpointTrace::phase("store_lock_held");
        // A staged changeset always replays on the current store under the mutex.
        // Snapshot-only status writers retain their separate store-moved protection.
        if commit.base.is_some() && read_generation(&self.out) != self.status.generation {
            *self = Store::load(&self.out);
        }
        // The documents as the batch read them.
        // Mirrors docs/compiler/graph.md#a-document-that-changes-while-a-batch-is-open.
        let base = commit.base.as_deref();
        let read = base.map(|base| &base.docs);
        let intake = commit.intake.as_ref();
        let opened = intake.and_then(|intake| intake.opened.as_ref());
        let mut current_commit = commit.clone();
        if let Some(base) = &current_commit.base {
            let since = opened.map_or(base.status.generation, |opened| opened.generation);
            if since != self.status.generation {
                current_commit.rebased_from = Some(since);
            }
        }
        let commit = &current_commit;
        if let Some(why) = self.refuse("commit") {
            return CommitReport {
                skipped: vec![why],
                generation: self.status.generation,
                ..Default::default()
            };
        }
        let recovery_before = self.clone();
        self.scope_legacy_reevaluation();
        // What the ops start from: the text of the write, taken in.
        // Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
        let as_read = opened
            .zip(read)
            .map(|(opened, read)| self.as_read(read, opened));
        let about = intake.and_then(|intake| intake.about.as_ref());
        let doc_sync = (as_read.as_ref().or(parsed))
            .map(|parsed| self.sync_docs_for_commit(parsed, about))
            .unwrap_or_default();
        if let Some(session) = &commit.validation {
            let validation = (|| -> Result<(), String> {
                let mut session = session.as_ref().clone();
                let mut landing = self.clone();
                if let Some(read) = read {
                    landing.docs = read.clone();
                }
                session.snapshot = Arc::new(landing);
                session.opened = (commit.base.as_ref())
                    .filter(|base| base.status.generation != self.status.generation)
                    .cloned();
                session.done = None;
                session
                    .dispatch(
                        "done",
                        &serde_json::json!({"summary":"commit-time validation", "checkpoint":session.checkpoint}),
                    )
                    .map_err(|e| format!("{}: {}", e.rule, e.message))?;
                Ok(())
            })();
            if let Err(error) = validation {
                *self = recovery_before;
                return CommitReport {
                    skipped: vec![error],
                    generation: self.status.generation,
                    ..Default::default()
                };
            }
        }
        let synced = (!doc_sync.entries.is_empty()).then(|| self.clone());
        let before = synced.as_ref().unwrap_or(&recovery_before);
        let before_fields = super::rebase::facts(before);
        if let Some((base, opened)) = base.zip(opened) {
            if let Some(progress) = &mut current_commit.progress {
                self.renumber(progress, base, opened);
            }
        }
        let stood = self.stood();
        // A dual write can rebase after another answer or triage. Journal only
        // goals still live in the store where the answer actually lands.
        if current_commit.kind == "answer" {
            current_commit.resolved.retain(|resolution| {
                resolution
                    .goal
                    .strip_prefix("g:answer:")
                    .is_some_and(|id| crate::goals::Answer::is_live(self, id))
            });
        }
        let commit = &current_commit;
        // A conversational edit lands what the graph can represent and reports what it
        // broke. Mirrors docs/compiler/graph.md#validation-gates.
        let open = commit.policy.open();
        let pending_before = if open {
            self.status.alignment.clone()
        } else {
            Vec::new()
        };
        let generation = self.status.generation + 1;
        let build = format!("g{}", generation);
        let mut remap: BTreeMap<String, String> = BTreeMap::new();
        let mut skipped: Vec<String> = Vec::new();
        let mut applied: Vec<Op> = Vec::new();
        // Fields added to the journal mutations by applied index: the prior values a
        // decree overwrote, the prior parent of every move, the parent a retract
        // restored. Mirrors docs/compiler/graph.md#journal.
        let mut annotations: Vec<(usize, serde_json::Value)> = Vec::new();
        // The parent moves this commit made (child, from, to, mutation), the input of
        // the reparent flip. Mirrors docs/compiler/reconciler.md#flip-detection.
        let mut moves: Vec<(String, Option<String>, Option<String>, usize)> = Vec::new();
        let mut dirt = Dirt::default();
        // A node came back, or took an id requirements already named: their sources are
        // its mentions again.
        let mut rejoined = false;
        let mut batch = RecordBatch::new(generation);
        // A human edit is the review: a dual write and an accepted ratification
        // proposal land a sentence the person just read, and the mention it adds to
        // each entity it names is the quote they confirmed, so neither writes
        // `entity-changed`. An answer whose option carried a suggested edit is the
        // same edit under another entry. A retract (journaled as `ratify` too) removes
        // facts the person did not read and writes its records as usual.
        // Mirrors docs/compiler/compilation.md#edit-paths.
        let human_confirmed = commit.kind == "dual-write"
            || (commit.kind == "ratify"
                && !ops.iter().any(|o| matches!(o, Op::RetractDecree { .. })))
            || (commit.kind == "answer"
                && ops.iter().any(|o| matches!(o, Op::EditDocProse { .. })));
        let resolve = |remap: &BTreeMap<String, String>, store: &Store, id: &str| -> String {
            let id = remap.get(id).cloned().unwrap_or_else(|| id.to_string());
            store.resolve_id(&id).to_string()
        };

        // A prose edit is never staged alone: it rides with the graph mutation it carries.
        let ops = if !ops.is_empty() && ops.iter().all(|o| matches!(o, Op::EditDocProse { .. })) {
            skipped.push(
                "edit_doc_prose: edit-needs-mutation; stage the graph mutation in the same changeset"
                    .to_string(),
            );
            Vec::new()
        } else {
            ops
        };
        // Processing-mode transitions see the final graph mutations, including
        // quote relocations and retractions staged in the same changeset.
        let (mut ops, classifications): (Vec<_>, Vec<_>) = ops
            .into_iter()
            .partition(|op| !matches!(op, Op::ClassifyInput { .. }));
        ops.extend(classifications);
        // The mentions entities have through a requirement, when an op can end one.
        let borrowed = ops
            .iter()
            .any(|op| {
                matches!(
                    op,
                    Op::ClassifyInput { .. }
                        | Op::UpdateRequirement { .. }
                        | Op::RemoveRequirementSource { .. }
                        | Op::MergeRequirements { .. }
                        | Op::DeleteRequirement { .. }
                        | Op::RestoreNode { .. }
                )
            })
            .then(|| reference_sources(&self.graph));
        // The old text must still stand in the stored section, or the document moved
        // underneath the edit and the whole pair skips: a document edited underneath
        // loses the edit, never its consistency.
        let stale: Vec<String> = ops
            .iter()
            .filter_map(|o| match o {
                Op::EditDocProse {
                    doc,
                    section,
                    old_text,
                    ..
                } if !old_text.trim().is_empty() => {
                    let present = self
                        .docs
                        .get(doc)
                        .and_then(|d| d.sections.get(section))
                        .is_some_and(|s| text_contains(&s.raw, old_text));
                    (!present).then(|| {
                        format!(
                            "edit_doc_prose: edit-stale; the old text no longer stands in {}#{}",
                            doc, section
                        )
                    })
                }
                _ => None,
            })
            .collect();
        let ops = if stale.is_empty() {
            ops
        } else {
            skipped.extend(stale);
            Vec::new()
        };

        // The criteria this changeset writes, new or anew.
        let mut judged: BTreeSet<String> = BTreeSet::new();
        for op in ops {
            // The 1-based index this op takes in the journal if it lands.
            let m = applied.len() + 1;
            match op {
                Op::CreateEntity { id, mut entity } => {
                    entity.created = Some(build.clone());
                    entity.updated = Some(build.clone());
                    if let Some(p) = entity.parent.as_ref() {
                        let p = resolve(&remap, self, p);
                        if !self.graph.entities.contains_key(&p) {
                            skipped.push(format!("create_entity {}: unknown parent {}", id, p));
                            continue;
                        }
                        entity.parent = Some(p);
                    }
                    if let Some(Provenance::Derived { from, .. }) = entity.provenance.as_mut() {
                        *from = from.iter().map(|f| resolve(&remap, self, f)).collect();
                    }
                    if !entity.mentions.is_empty() {
                        entity.provenance = None;
                    }
                    // Commit-time natural-key reconciliation: a create whose key now matches
                    // an existing node becomes an update, with mentions unioned.
                    let found = match self.find_natural(
                        &entity.name,
                        &entity.scope,
                        entity.parent.as_deref(),
                    ) {
                        Ok(found) => found,
                        Err(candidates) => {
                            skipped.push(format!(
                                "create_entity {}: ambiguous name `{}` ({}); pass parent to say which",
                                id,
                                entity.name,
                                candidates.join(", ")
                            ));
                            continue;
                        }
                    };
                    if let Some(existing) = found {
                        remap.insert(id.clone(), existing.clone());
                        let e = self.graph.entities.get_mut(&existing).unwrap();
                        let had_mentions = !entity.mentions.is_empty();
                        for m in entity.mentions {
                            if !e.mentions.contains(&m) {
                                e.mentions.push(m);
                            }
                        }
                        if had_mentions {
                            e.provenance = None;
                        }
                        if e.definition.as_deref().unwrap_or("").is_empty() {
                            e.definition = entity.definition.clone();
                        }
                        for a in entity.aliases {
                            if !e.aliases.contains(&a) {
                                e.aliases.push(a);
                            }
                        }
                        if e.stereotype.is_none() {
                            e.stereotype = entity.stereotype.clone();
                        }
                        for attr in &entity.attributes {
                            match e.attributes.iter_mut().find(|x| x.name == attr.name) {
                                Some(mine) => *mine = attr.clone(),
                                None => e.attributes.push(attr.clone()),
                            }
                        }
                        e.updated = Some(build.clone());
                        dirt.entity(&existing, m, "fields");
                        applied.push(Op::UpdateEntity {
                            id: existing,
                            name: None,
                            definition: entity.definition,
                            add_aliases: Vec::new(),
                            remove_aliases: Vec::new(),
                            clear_parent: false,
                            not_about_add: Vec::new(),
                            add_mention: None,
                            stereotype: entity.stereotype,
                            parent: None,
                            set_attributes: None,
                            add_attributes: entity.attributes,
                            remove_attributes: Vec::new(),
                            provenance: None,
                        });
                    } else {
                        // The store mints ids: a non-canonical or colliding staged id is
                        // re-minted. A create under a tombstone's natural key takes the
                        // dead id back, so what still names it names a live node again.
                        // Mirrors docs/compiler/graph.md#tombstones.
                        let mut final_id = id.clone();
                        if let Some(old) = self.revivable_entity(
                            &entity.name,
                            &entity.scope,
                            entity.parent.as_deref(),
                        ) {
                            self.graph.redirects.remove(&old);
                            final_id = old;
                        } else if !final_id.starts_with("ent:")
                            || self.graph.entities.contains_key(&final_id)
                            || self.graph.redirects.contains_key(&final_id)
                        {
                            final_id = self.mint_entity_id(&entity.name, &BTreeSet::new());
                        }
                        if final_id != id {
                            remap.insert(id, final_id.clone());
                        }
                        rejoined |= !self.requirements_referencing(&final_id).is_empty();
                        dirt.entity(&final_id, m, "fields");
                        if let Some(p) = entity.provenance.as_ref() {
                            dirt.pending(&final_id, m, p);
                        }
                        applied.push(Op::CreateEntity {
                            id: final_id.clone(),
                            entity: entity.clone(),
                        });
                        self.graph.entities.insert(final_id, entity);
                    }
                }
                Op::UpdateEntity {
                    id,
                    name,
                    definition,
                    add_aliases,
                    remove_aliases,
                    add_mention,
                    stereotype,
                    parent,
                    clear_parent,
                    not_about_add,
                    set_attributes,
                    add_attributes,
                    remove_attributes,
                    provenance,
                } => {
                    let rid = resolve(&remap, self, &id);
                    if !self.graph.entities.contains_key(&rid) {
                        skipped.push(format!("update_entity: unknown id {}", rid));
                        continue;
                    }
                    // The parent must exist and the tree stays acyclic.
                    let parent = match parent {
                        Some(p) => {
                            let p = resolve(&remap, self, &p);
                            if !self.graph.entities.contains_key(&p) {
                                skipped
                                    .push(format!("update_entity {}: unknown parent {}", rid, p));
                                continue;
                            }
                            if p == rid || self.is_ancestor(&rid, &p) {
                                let mut chain = vec![p.clone()];
                                chain.extend(self.ancestors(&p));
                                skipped.push(format!(
                                    "update_entity {}: parent cycle through {}",
                                    rid,
                                    chain.join(" > ")
                                ));
                                continue;
                            }
                            Some(p)
                        }
                        None => None,
                    };
                    let mut provenance = provenance;
                    if let Some(Provenance::Derived { from, .. }) = provenance.as_mut() {
                        *from = from.iter().map(|f| resolve(&remap, self, f)).collect();
                    }
                    let e = self.graph.entities.get_mut(&rid).unwrap();
                    // A decree over a quote-anchored entity records the prior values
                    // of the fields it overwrites, so a later retract restores them.
                    // Every parent move records the prior parent, so the reparent
                    // flip replays from the journal alone.
                    let mut prior = serde_json::Map::new();
                    if matches!(&provenance, Some(Provenance::Decree { .. }))
                        && e.provenance.is_none()
                    {
                        if definition.is_some() {
                            prior.insert("definition".into(), serde_json::json!(e.definition));
                        }
                        if stereotype.is_some() {
                            prior.insert("stereotype".into(), serde_json::json!(e.stereotype));
                        }
                    }
                    // `clear_parent` is a move out of the tree: it wins over `parent`,
                    // as the apply below does.
                    let target = if clear_parent { None } else { parent.clone() };
                    let mut moved_between: Option<(Option<String>, Option<String>)> = None;
                    if (clear_parent || parent.is_some()) && e.parent != target {
                        prior.insert("parent".into(), serde_json::json!(e.parent));
                        moves.push((rid.clone(), e.parent.clone(), target.clone(), m));
                        moved_between = Some((e.parent.clone(), target.clone()));
                    }
                    if !prior.is_empty() {
                        annotations.push((
                            applied.len(),
                            serde_json::json!({ "prior": serde_json::Value::Object(prior) }),
                        ));
                    }
                    if let Some(n) = &name {
                        e.name = n.clone();
                    }
                    if let Some(d) = &definition {
                        e.definition = Some(d.clone());
                    }
                    for a in &add_aliases {
                        if !e.aliases.contains(a) {
                            e.aliases.push(a.clone());
                        }
                    }
                    e.aliases.retain(|a| !remove_aliases.contains(a));
                    if let Some(m) = &add_mention {
                        if !e.mentions.contains(m) {
                            e.mentions.push(m.clone());
                        }
                        // A mention that names the entity makes it quoted.
                        e.provenance = None;
                    }
                    if let Some(s) = &stereotype {
                        e.stereotype = Some(s.clone());
                    }
                    if let Some(p) = &parent {
                        e.parent = Some(p.clone());
                    }
                    if clear_parent {
                        e.parent = None;
                    }
                    for rid in &not_about_add {
                        if !e.not_about.contains(rid) {
                            e.not_about.push(rid.clone());
                        }
                    }
                    e.not_about.sort();
                    if let Some(attrs) = &set_attributes {
                        e.attributes = attrs.clone();
                    }
                    for attr in &add_attributes {
                        match e.attributes.iter_mut().find(|x| x.name == attr.name) {
                            Some(mine) => *mine = attr.clone(),
                            None => e.attributes.push(attr.clone()),
                        }
                    }
                    (e.attributes).retain(|a| !remove_attributes.contains(&a.name));
                    if let Some(p) = &provenance {
                        e.provenance = Some(p.clone());
                        dirt.pending(&rid, m, p);
                    }
                    e.updated = Some(build.clone());
                    // A move is the parents' business: `parent` lands on the parent
                    // left and the one joined, and a move alone writes no `fields`
                    // record on the child. Mirrors
                    // docs/compiler/goals/review-entity.md#created-when.
                    if let Some((from, to)) = &moved_between {
                        for p in from.iter().chain(to.iter()) {
                            dirt.entity(p, m, "parent");
                        }
                    }
                    let move_only = (parent.is_some() || clear_parent)
                        && name.is_none()
                        && definition.is_none()
                        && add_aliases.is_empty()
                        && remove_aliases.is_empty()
                        && add_mention.is_none()
                        && stereotype.is_none()
                        && set_attributes.is_none()
                        && add_attributes.is_empty()
                        && remove_attributes.is_empty()
                        && provenance.is_none();
                    if !move_only {
                        dirt.entity(&rid, m, "fields");
                    }
                    applied.push(Op::UpdateEntity {
                        id: rid,
                        name,
                        definition,
                        add_aliases,
                        remove_aliases,
                        clear_parent,
                        not_about_add: Vec::new(),
                        add_mention,
                        stereotype,
                        parent,
                        set_attributes,
                        add_attributes,
                        remove_attributes,
                        provenance,
                    });
                }
                Op::RetractEntityMention { id, source, reason } => {
                    let rid = resolve(&remap, self, &id);
                    if reason.trim().is_empty() {
                        skipped.push("retract_entity_mention: reason is empty".into());
                        continue;
                    }
                    let giving: Vec<String> = (self.graph.requirements.iter())
                        .filter(|(_, r)| r.entities.contains(&rid) && r.sources.contains(&source))
                        .map(|(id, _)| id.clone())
                        .collect();
                    if !giving.is_empty() {
                        skipped.push(format!(
                            include_str!(concat!(
                                env!("OUT_DIR"),
                                "/payloads/goals/prompts/inline/store-apply/a-mention-comes-with-a-requirement.md"
                            )),
                            rid,
                            giving.join(", ")
                        ));
                        continue;
                    }
                    let Some(entity) = self.graph.entities.get_mut(&rid) else {
                        skipped.push(format!("retract_entity_mention: unknown entity {rid}"));
                        continue;
                    };
                    if !entity.mentions.contains(&source) {
                        skipped.push(format!(
                            "retract_entity_mention {rid}: source no longer matches a mention"
                        ));
                        continue;
                    }
                    entity.mentions.retain(|mention| mention != &source);
                    entity.updated = Some(build.clone());
                    dirt.entity(&rid, m, "fields");
                    applied.push(Op::RetractEntityMention {
                        id: rid,
                        source,
                        reason,
                    });
                }
                Op::DeleteEntity { id, reason } => {
                    let rid = resolve(&remap, self, &id);
                    if !self.graph.entities.contains_key(&rid) {
                        skipped.push(format!("delete_entity: unknown id {}", rid));
                        continue;
                    }
                    let refs = self.requirements_referencing(&rid);
                    if !refs.is_empty() && !open {
                        skipped.push(format!(
                            "delete_entity {}: still referenced by {}",
                            rid,
                            refs.join(", ")
                        ));
                        continue;
                    }
                    let children = self.children_of(&rid);
                    if !children.is_empty() && !open {
                        skipped.push(format!(
                            "delete_entity {}: still a parent of {}",
                            rid,
                            children.join(", ")
                        ));
                        continue;
                    }
                    // The children of a deleted entity move to its parent, so the
                    // containment tree never names a dead node. Each move journals as
                    // the update it is, behind the delete.
                    // Mirrors docs/compiler/follow-ups.md#what-an-edit-refuses.
                    let parent = self.graph.entities[&rid]
                        .parent
                        .clone()
                        .map(|p| self.resolve_id(&p).to_string())
                        .filter(|p| *p != rid && self.graph.entities.contains_key(p));
                    self.graph.entities.remove(&rid);
                    self.graph.redirects.insert(rid.clone(), String::new());
                    dirt.deleted(&rid, m);
                    applied.push(Op::DeleteEntity {
                        id: rid.clone(),
                        reason,
                    });
                    for child in &children {
                        let e = self.graph.entities.get_mut(child).unwrap();
                        e.parent = parent.clone();
                        e.updated = Some(build.clone());
                        moves.push((child.clone(), Some(rid.clone()), parent.clone(), m));
                        annotations.push((
                            applied.len(),
                            serde_json::json!({ "prior": { "parent": rid } }),
                        ));
                        applied.push(Op::UpdateEntity {
                            id: child.clone(),
                            name: None,
                            definition: None,
                            add_aliases: Vec::new(),
                            remove_aliases: Vec::new(),
                            clear_parent: parent.is_none(),
                            not_about_add: Vec::new(),
                            add_mention: None,
                            stereotype: None,
                            parent: parent.clone(),
                            set_attributes: None,
                            add_attributes: Vec::new(),
                            remove_attributes: Vec::new(),
                            provenance: None,
                        });
                    }
                    if let (Some(p), false) = (&parent, children.is_empty()) {
                        dirt.entity(p, m, "parent");
                    }
                }
                Op::DissolveEntity { id, reason, .. } => {
                    let rid = resolve(&remap, self, &id);
                    if !self.graph.entities.contains_key(&rid) {
                        skipped.push(format!("dissolve_entity: unknown id {}", rid));
                        continue;
                    }
                    let refs = self.requirements_referencing(&rid);
                    if !refs.is_empty() && !open {
                        skipped.push(format!(
                            "dissolve_entity {}: still referenced by {}",
                            rid,
                            refs.join(", ")
                        ));
                        continue;
                    }
                    if !self.is_grouping(&rid) && !open {
                        skipped.push(format!(
                            "dissolve_entity {}: stated-entity; a document states it, revise the documents instead",
                            rid
                        ));
                        continue;
                    }
                    let (parent, children) = self.dissolve(&rid, &build);
                    // Its requirements name its parent; without one they dangle.
                    if let Some(p) = &parent {
                        for r in &refs {
                            self.repoint_requirement(r, &rid, p, &build);
                            dirt.revised(r, m, "entities");
                        }
                        if !refs.is_empty() {
                            dirt.entity(p, m, "requirements");
                        }
                    }
                    for c in &children {
                        moves.push((c.clone(), Some(rid.clone()), parent.clone(), m));
                    }
                    // The children moved up: the grandparent gained them.
                    if let Some(p) = &parent {
                        if !children.is_empty() {
                            dirt.entity(p, m, "parent");
                        }
                    }
                    dirt.deleted(&rid, m);
                    applied.push(Op::DissolveEntity {
                        id: rid,
                        reason,
                        parent,
                        children,
                    });
                }
                Op::MergeEntities {
                    keep,
                    absorb,
                    reason,
                } => {
                    let keep = resolve(&remap, self, &keep);
                    let absorb = resolve(&remap, self, &absorb);
                    if keep == absorb || !self.graph.entities.contains_key(&keep) {
                        skipped.push(format!("merge_entities: bad pair {} {}", keep, absorb));
                        continue;
                    }
                    if !self.graph.entities.contains_key(&absorb) {
                        skipped.push(format!("merge_entities: unknown id {}", absorb));
                        continue;
                    }
                    // A merge never makes the survivor its own ancestor.
                    if self.is_ancestor(&absorb, &keep) {
                        skipped.push(format!(
                            "merge_entities: {} is contained in {}; merging would make it its own ancestor",
                            keep, absorb
                        ));
                        continue;
                    }
                    let ab = self.graph.entities.remove(&absorb).unwrap();
                    let rewire = |id: &mut String| {
                        if *id == absorb {
                            *id = keep.clone();
                        }
                    };
                    let rewire_provenance = |p: &mut Option<Provenance>| {
                        if let Some(Provenance::Derived { from, .. }) = p.as_mut() {
                            from.iter_mut().for_each(rewire);
                            dedup_keep_order(from);
                        }
                    };
                    for r in self.graph.requirements.values_mut() {
                        r.entities.iter_mut().for_each(rewire);
                        dedup_keep_order(&mut r.entities);
                        for edge in r.edges.iter_mut() {
                            rewire(&mut edge.a);
                            rewire(&mut edge.b);
                        }
                        r.edges.retain(|e| e.a != e.b);
                        if let Some(t) = r.transition.as_mut() {
                            rewire(&mut t.subject);
                        }
                        rewire_provenance(&mut r.provenance);
                    }
                    for e in self.graph.entities.values_mut() {
                        if let Some(p) = e.parent.as_mut() {
                            rewire(p);
                        }
                        if let Some(note) = e.distinct_from.remove(&absorb) {
                            e.distinct_from.entry(keep.clone()).or_insert(note);
                        }
                        rewire_provenance(&mut e.provenance);
                        for a in e.attributes.iter_mut() {
                            let mut p = Some(a.provenance.clone());
                            rewire_provenance(&mut p);
                            a.provenance = p.unwrap();
                        }
                    }
                    for v in self.graph.views.values_mut() {
                        crate::diagrams::rewrite_authored(&mut v.authored, &rewire);
                        v.members.iter_mut().for_each(rewire);
                        dedup_keep_order(&mut v.members);
                        v.collapse.iter_mut().for_each(rewire);
                        dedup_keep_order(&mut v.collapse);
                        for x in v.excluded.iter_mut() {
                            rewire(&mut x.id);
                        }
                        if let Some(q) = v.query.as_mut() {
                            if let Some(p) = q.parent.as_mut() {
                                rewire(p);
                            }
                        }
                        rewire_provenance(&mut v.provenance);
                    }
                    for d in self.graph.diagnostics.values_mut() {
                        d.subjects.iter_mut().for_each(rewire);
                        dedup_keep_order(&mut d.subjects);
                    }
                    let adopt_parent = match (
                        self.graph.entities[&keep].parent.is_none(),
                        ab.parent.as_deref(),
                    ) {
                        (true, Some(p)) if p != keep && !self.is_ancestor(&keep, p) => {
                            Some(p.to_string())
                        }
                        _ => None,
                    };
                    {
                        let k = self.graph.entities.get_mut(&keep).unwrap();
                        if !k.aliases.contains(&ab.name)
                            && normalize(&ab.name) != normalize(&k.name)
                        {
                            k.aliases.push(ab.name.clone());
                        }
                        for a in ab.aliases {
                            if !k.aliases.contains(&a) {
                                k.aliases.push(a);
                            }
                        }
                        for m in ab.mentions {
                            if !k.mentions.contains(&m) {
                                k.mentions.push(m);
                            }
                        }
                        // The survivor's attribute stands on a name clash.
                        for attr in ab.attributes {
                            if !k.attributes.iter().any(|x| x.name == attr.name) {
                                k.attributes.push(attr);
                            }
                        }
                        for r in ab.not_about {
                            if !k.not_about.contains(&r) {
                                k.not_about.push(r);
                            }
                        }
                        k.not_about.sort();
                        for (id, note) in ab.distinct_from {
                            k.distinct_from.entry(id).or_insert(note);
                        }
                        // The pair itself is one entity now.
                        k.distinct_from.remove(&keep);
                        k.distinct_from.remove(&absorb);
                        // The higher bump stands on a clash.
                        for (limit, bump) in ab.limits {
                            let mine = k.limits.entry(limit).or_insert(bump);
                            if bump.value > mine.value {
                                *mine = bump;
                            }
                        }
                        if k.definition.as_deref().unwrap_or("").is_empty() {
                            k.definition = ab.definition;
                        }
                        if k.stereotype.is_none() {
                            k.stereotype = ab.stereotype;
                        }
                        if let Some(p) = adopt_parent {
                            k.parent = Some(p);
                        }
                        if !k.mentions.is_empty() {
                            k.provenance = None;
                        }
                        k.updated = Some(build.clone());
                    }
                    self.redirect(&absorb, &keep);
                    dirt.entity(&keep, m, "merge");
                    applied.push(Op::MergeEntities {
                        keep,
                        absorb,
                        reason,
                    });
                }
                Op::RestoreNode {
                    id,
                    node,
                    redirect,
                    placements,
                } => match self.restore_node(&id, node.as_ref(), redirect.as_deref(), &build) {
                    Ok(change) => {
                        rejoined = true;
                        self.restore_placements(&placements);
                        match (change, id_kind(&id)) {
                            (Restored::Gone, _) => dirt.deleted(&id, m),
                            (_, "entity") => dirt.entity(&id, m, "fields"),
                            (Restored::Created, "requirement" | "criterion") => {
                                dirt.created(&id, m)
                            }
                            (_, "requirement" | "criterion") => dirt.revised(&id, m, "fields"),
                            _ => {}
                        }
                        if let Some(r) = self.graph.requirements.get(&id) {
                            dirt.entities(r.entities.iter(), m);
                            dirt.named(&id, m);
                        }
                        applied.push(Op::RestoreNode {
                            id,
                            node,
                            redirect,
                            placements,
                        });
                    }
                    Err(why) => skipped.push(format!("restore_node {}: {}", id, why)),
                },
                Op::CreateRequirement {
                    id,
                    mut requirement,
                } => {
                    requirement.entities = requirement
                        .entities
                        .iter()
                        .map(|e| resolve(&remap, self, e))
                        .collect();
                    dedup_keep_order(&mut requirement.entities);
                    for edge in requirement.edges.iter_mut() {
                        edge.a = resolve(&remap, self, &edge.a);
                        edge.b = resolve(&remap, self, &edge.b);
                    }
                    if let Some(t) = requirement.transition.as_mut() {
                        t.subject = resolve(&remap, self, &t.subject);
                    }
                    if let Some(Provenance::Derived { from, .. }) = requirement.provenance.as_mut()
                    {
                        *from = from.iter().map(|f| resolve(&remap, self, f)).collect();
                    }
                    if !requirement.sources.is_empty() {
                        requirement.provenance = None;
                    }
                    if requirement.sources.is_empty() && requirement.provenance.is_none() {
                        skipped.push(format!(
                            "create_requirement {}: no provenance (a quote source, a derivation, or a decree)",
                            id
                        ));
                        continue;
                    }
                    if open {
                        requirement.list_ends();
                    } else if let Some(missing) = requirement
                        .entities
                        .iter()
                        .find(|e| !self.graph.entities.contains_key(*e))
                    {
                        skipped.push(format!(
                            "create_requirement {}: unknown entity {}",
                            id, missing
                        ));
                        continue;
                    }
                    if let Some(t) = requirement.transition.as_ref() {
                        if !requirement.entities.contains(&t.subject) {
                            skipped.push(format!(
                                "create_requirement {}: transition subject {} not among entities",
                                id, t.subject
                            ));
                            continue;
                        }
                    }
                    // Natural key: source section plus the punctuation-insensitive
                    // statement for a quoted requirement (a same-sentence reword that
                    // subsumes the existing statement refreshes in place too); the
                    // statement within its `from` set for a derived one; the statement
                    // alone for a decree. A create staged under an existing id whose
                    // statement subsumes the incoming one in the same section is the
                    // stage-time resolution of a stale anchor and folds into that id.
                    // The incoming side normalizes once; a stored requirement only
                    // when its section or provenance kind already matches.
                    let incoming_statement = normalize_statement(&requirement.statement);
                    let same_key = |r: &Requirement, incoming: &Requirement| -> bool {
                        if !r.sources.is_empty() && !incoming.sources.is_empty() {
                            return (normalize_statement(&r.statement) == incoming_statement
                                && self.requirement_scopes(r)
                                    == self.requirement_scopes(incoming))
                                || r.sources.iter().any(|a| {
                                    incoming.sources.iter().any(|b| {
                                        a.doc == b.doc
                                            && a.section == b.section
                                            && normalize_statement(&a.quote)
                                                == normalize_statement(&b.quote)
                                            && statement_rewords(&r.statement, &incoming.statement)
                                    })
                                });
                        }
                        same_origin(&r.provenance, &incoming.provenance)
                            && normalize_statement(&r.statement) == incoming_statement
                    };
                    let same_anchor = |r: &Requirement, incoming: &Requirement| -> bool {
                        r.sources.iter().any(|a| {
                            incoming
                                .sources
                                .iter()
                                .any(|b| a.doc == b.doc && a.section == b.section)
                        })
                    };
                    let fold_target = self
                        .graph
                        .requirements
                        .iter()
                        .find(|(_, r)| same_key(r, &requirement))
                        .map(|(rid, _)| rid.clone())
                        .or_else(|| {
                            self.graph.requirements.get(&id).and_then(|r| {
                                (same_anchor(r, &requirement)
                                    && statement_subsumes(&r.statement, &requirement.statement))
                                .then(|| id.clone())
                            })
                        });
                    if let Some(existing) = fold_target {
                        remap.insert(id, existing.clone());
                        let r = self.graph.requirements.get_mut(&existing).unwrap();
                        for e in &requirement.entities {
                            if !r.entities.contains(e) {
                                r.entities.push(e.clone());
                            }
                        }
                        // Edges are directional: the same pair in the other direction, or
                        // under another type, is another edge.
                        for edge in requirement.edges {
                            if !r.edges.iter().any(|x| {
                                x.a == edge.a && x.b == edge.b && x.rel_type == edge.rel_type
                            }) {
                                r.edges.push(edge);
                            }
                        }
                        if requirement.transition.is_some() {
                            r.transition = requirement.transition.clone();
                        }

                        // The matched statement and quote refresh in place (same
                        // statement modulo punctuation); the id never churns. A refresh
                        // that changes something is journaled as the update it is.
                        let mut refreshed_statement: Option<String> = None;
                        let mut refreshed_source: Option<SourceRef> = None;
                        if r.statement != requirement.statement {
                            // Case and punctuation refresh in place; only a change in
                            // substance reopens the requirement's pairs
                            // (docs/compiler/graph.md#change-records).
                            if normalize_statement(&r.statement)
                                != normalize_statement(&requirement.statement)
                            {
                                dirt.revised(&existing, m, "fields");
                            }
                            r.statement = requirement.statement.clone();
                            refreshed_statement = Some(requirement.statement.clone());
                        }
                        r.sources.retain(|old| {
                            !requirement.sources.iter().any(|incoming| {
                                incoming.doc == old.doc && incoming.section == old.section
                            }) || self
                                .docs
                                .get(&old.doc)
                                .and_then(|d| d.sections.get(&old.section))
                                .is_some_and(|section| text_contains(&section.raw, &old.quote))
                        });
                        for incoming in &requirement.sources {
                            if !r.sources.contains(incoming) {
                                r.sources.push(incoming.clone());
                                r.provenance = None;
                                refreshed_source = Some(incoming.clone());
                            }
                        }
                        r.updated = Some(build.clone());
                        let ents = r.entities.clone();
                        dirt.entities(ents.iter(), m);
                        dirt.named(&existing, m);
                        if refreshed_statement.is_some() || refreshed_source.is_some() {
                            applied.push(Op::UpdateRequirement {
                                id: existing,
                                statement: refreshed_statement,
                                entities: None,
                                edges: None,
                                transition: None,
                                clear_transition: false,

                                source: refreshed_source,
                                provenance: None,
                            });
                        }
                        continue;
                    }
                    requirement.created = Some(build.clone());
                    requirement.updated = Some(build.clone());
                    let mut final_id = id.clone();
                    if let Some(old) = self.revivable_requirement(&requirement.statement) {
                        final_id = old;
                    } else if !final_id.starts_with("req:")
                        || self.graph.requirements.contains_key(&final_id)
                    {
                        final_id = self.mint_req_id(&requirement, &BTreeSet::new());
                    }
                    if final_id != id {
                        remap.insert(id, final_id.clone());
                    }
                    dirt.entities(requirement.entities.iter(), m);
                    dirt.created(&final_id, m);
                    if let Some(p) = requirement.provenance.as_ref() {
                        dirt.pending(&final_id, m, p);
                    }
                    // A committed requirement adds its source as a mention on every entity
                    // it references, so reuse accumulates cross-document presence.
                    for src in &requirement.sources {
                        for e in &requirement.entities {
                            if let Some(ent) = self.graph.entities.get_mut(e) {
                                if !ent.mentions.contains(src) {
                                    ent.mentions.push(src.clone());
                                    ent.updated = Some(build.clone());
                                }
                            }
                        }
                    }
                    applied.push(Op::CreateRequirement {
                        id: final_id.clone(),
                        requirement: requirement.clone(),
                    });
                    self.graph.requirements.insert(final_id, requirement);
                }
                Op::UpdateRequirement {
                    id,
                    statement,
                    entities,
                    edges,
                    transition,
                    clear_transition,
                    source,
                    provenance,
                } => {
                    let rid = resolve(&remap, self, &id);
                    if !self.graph.requirements.contains_key(&rid) {
                        skipped.push(format!("update_requirement: unknown id {}", rid));
                        continue;
                    }
                    let resolved_entities = entities.map(|es| {
                        let mut v: Vec<String> =
                            es.iter().map(|e| resolve(&remap, self, e)).collect();
                        dedup_keep_order(&mut v);
                        v
                    });
                    if let Some(es) = resolved_entities.as_ref().filter(|_| !open) {
                        if let Some(missing) =
                            es.iter().find(|e| !self.graph.entities.contains_key(*e))
                        {
                            skipped.push(format!(
                                "update_requirement {}: unknown entity {}",
                                rid, missing
                            ));
                            continue;
                        }
                    }
                    let edges = edges.map(|ed| {
                        ed.into_iter()
                            .map(|mut e| {
                                e.a = resolve(&remap, self, &e.a);
                                e.b = resolve(&remap, self, &e.b);
                                e
                            })
                            .collect::<Vec<_>>()
                    });
                    // Taking it off wins over one given beside it, like a parent.
                    let transition = transition.filter(|_| !clear_transition).map(|mut t| {
                        t.subject = resolve(&remap, self, &t.subject);
                        t
                    });
                    let mut provenance = provenance;
                    if let Some(Provenance::Derived { from, .. }) = provenance.as_mut() {
                        *from = from.iter().map(|f| resolve(&remap, self, f)).collect();
                    }
                    // The ends of an edge and the subject of a transition join the list
                    // the requirement names. Mirrors docs/compiler/follow-ups.md#what-an-edit-refuses.
                    let mut resolved_entities = resolved_entities;
                    if open {
                        let current = &self.graph.requirements[&rid];
                        let mut after = Requirement {
                            entities: resolved_entities
                                .clone()
                                .unwrap_or_else(|| current.entities.clone()),
                            edges: edges.clone().unwrap_or_default(),
                            transition: transition.clone(),
                            ..Default::default()
                        };
                        after.list_ends();
                        if after.entities
                            != *resolved_entities.as_ref().unwrap_or(&current.entities)
                        {
                            resolved_entities = Some(after.entities);
                        }
                    }
                    if let Some(t) = transition.as_ref().filter(|_| !open) {
                        let listed = resolved_entities
                            .as_ref()
                            .unwrap_or(&self.graph.requirements[&rid].entities)
                            .contains(&t.subject);
                        if !listed || !self.graph.entities.contains_key(&t.subject) {
                            skipped.push(format!(
                                "update_requirement {}: transition subject {} not among entities",
                                rid, t.subject
                            ));
                            continue;
                        }
                    }
                    // A statement change voids the word-match judgments on it
                    // (docs/compiler/model/entity.md#fields).
                    let statement_changes = statement
                        .as_ref()
                        .is_some_and(|e| self.graph.requirements[&rid].statement != *e);
                    if statement_changes {
                        for ent in self.graph.entities.values_mut() {
                            ent.not_about.retain(|x| x != &rid);
                        }
                        // The evidence was written against the old text
                        // (docs/compiler/model/criterion.md#lifecycle).
                        let derived: Vec<String> = self
                            .graph
                            .criteria
                            .iter()
                            .filter(|(_, c)| c.requirement == rid && c.source.is_none())
                            .map(|(cid, _)| cid.clone())
                            .collect();
                        for cid in derived {
                            // One that this changeset wrote was written for the new text.
                            if let Some(c) = self.graph.criteria.get_mut(&cid) {
                                c.stale = !judged.contains(&cid);
                            }
                            dirt.revised(&cid, m, "requirement");
                        }
                    }
                    let r = self.graph.requirements.get_mut(&rid).unwrap();
                    let before: Vec<String> = r.entities.clone();
                    let edges_before = r.edges.clone();
                    let statement_before = r.statement.clone();
                    let quoted_before = (r.sources.clone(), r.provenance.is_none());
                    if let Some(e) = &statement {
                        if normalize_statement(&r.statement) != normalize_statement(e) {
                            dirt.revised(&rid, m, "fields");
                        }
                        r.statement = e.clone();
                    }
                    if let Some(es) = &resolved_entities {
                        r.entities = es.clone();
                    }
                    if let Some(ed) = &edges {
                        r.edges = ed.clone();
                    }
                    if let Some(t) = &transition {
                        r.transition = Some(t.clone());
                    }
                    let cleared = clear_transition && r.transition.take().is_some();

                    if let Some(s) = &source {
                        // Replace the section's anchors at its first slot so other
                        // sections keep their order. The quote supersedes derived
                        // or decree provenance. One given again keeps its spelling.
                        let kept = r.sources.iter().find(|old| *old == s);
                        let mut replacement = Some(kept.unwrap_or(s).clone());
                        r.sources.retain_mut(|old| {
                            if old.doc != s.doc || old.section != s.section {
                                return true;
                            }
                            let Some(source) = replacement.take() else {
                                return false;
                            };
                            *old = source;
                            true
                        });
                        r.sources.extend(replacement);
                        r.provenance = None;
                    } else if let Some(p) = &provenance {
                        // A decree or derivation over the fact: the quote gives way.
                        // A decree over a quoted fact records the prior value and
                        // source in the journal, so a later retract restores them.
                        if matches!(p, Provenance::Decree { .. }) {
                            if let Some(prior_src) = &r.sources.first() {
                                annotations.push((
                                    applied.len(),
                                    serde_json::json!({
                                        "prior": {
                                            "statement": statement_before,
                                            "sources": r.sources,
                                            "source": prior_src,
                                        }
                                    }),
                                ));
                            }
                        }
                        r.sources.clear();
                        r.provenance = Some(p.clone());
                        dirt.pending(&rid, m, p);
                    }
                    r.updated = Some(build.clone());
                    let after = r.entities.clone();
                    // What the update dirtied: the fact itself (statement, transition,
                    // the entity list alone reaches only the entities added or removed;
                    // an edge change alone reaches the two ends of a new composition,
                    // whose part may need its parent set, and nothing else.
                    // Mirrors docs/compiler/goals/review-entity.md#created-when.
                    let quoted = source.is_some()
                        && (&r.sources, r.provenance.is_none())
                            != (&quoted_before.0, quoted_before.1);
                    let fact_changed = r.statement != statement_before
                        || transition.is_some()
                        || cleared
                        || quoted
                        || provenance.is_some();
                    if fact_changed {
                        dirt.entities(before.iter().chain(after.iter()), m);
                    } else {
                        for e in before.iter().filter(|e| !after.contains(e)) {
                            dirt.entity(e, m, "entities");
                        }
                        for e in after.iter().filter(|e| !before.contains(e)) {
                            dirt.entity(e, m, "entities");
                        }
                        for e in r.edges.iter().filter(|e| {
                            e.rel_type.as_deref() == Some("composition")
                                && !edges_before
                                    .iter()
                                    .any(|x| x.a == e.a && x.b == e.b && x.rel_type == e.rel_type)
                        }) {
                            dirt.entity(&e.a, m, "edges");
                            dirt.entity(&e.b, m, "edges");
                        }
                    }
                    dirt.named(&rid, m);
                    applied.push(Op::UpdateRequirement {
                        id: rid,
                        statement,
                        entities: resolved_entities,
                        edges,
                        transition,
                        clear_transition,
                        source,
                        provenance,
                    });
                }
                Op::AddRequirementSource { id, source } => {
                    let id = resolve(&remap, self, &id);
                    if !self.quote_locates(&source.doc, &source.section, &source.quote) {
                        skipped.push(format!(
                            "add_requirement_source {}: quote does not locate",
                            id
                        ));
                        continue;
                    }
                    let Some(r) = self.graph.requirements.get_mut(&id) else {
                        skipped.push(format!("add_requirement_source: unknown id {}", id));
                        continue;
                    };
                    if !r.sources.contains(&source) {
                        r.sources.push(source.clone());
                    }
                    r.provenance = None;
                    r.updated = Some(build.clone());
                    dirt.entities(r.entities.iter(), m);
                    applied.push(Op::AddRequirementSource { id, source });
                }
                Op::RemoveRequirementSource { id, source, reason } => {
                    let id = resolve(&remap, self, &id);
                    if commit.kind == "dual-write"
                        && !self
                            .graph
                            .requirements
                            .get(&id)
                            .is_some_and(|requirement| requirement.sources.contains(&source))
                    {
                        skipped.push(format!(
                            "remove_requirement_source {id}: selected source changed"
                        ));
                        continue;
                    }
                    if let Some(r) = self.graph.requirements.get_mut(&id) {
                        if !r.sources.contains(&source) {
                            continue;
                        }
                        r.sources.retain(|s| s != &source);
                        r.updated = Some(build.clone());
                        dirt.entities(r.entities.iter(), m);
                        if r.sources.is_empty() && r.provenance.is_none() {
                            self.graph.requirements.remove(&id);
                            self.graph.criteria.retain(|_, c| c.requirement != id);
                            dirt.deleted(&id, m);
                        }
                        applied.push(Op::RemoveRequirementSource { id, source, reason });
                    }
                }
                Op::MergeRequirements {
                    keep,
                    absorb,
                    reason,
                } => {
                    let keep = resolve(&remap, self, &keep);
                    let absorb = resolve(&remap, self, &absorb);
                    if keep == absorb {
                        continue;
                    }
                    let (Some(k), Some(a)) = (
                        self.graph.requirements.get(&keep),
                        self.graph.requirements.get(&absorb),
                    ) else {
                        skipped.push(format!(
                            "merge_requirements: unknown pair {} {}",
                            keep, absorb
                        ));
                        continue;
                    };
                    if k.transition.is_some()
                        && a.transition.is_some()
                        && k.transition != a.transition
                    {
                        skipped.push(
                            "merge_requirements: reconcile conflicting transitions first".into(),
                        );
                        continue;
                    }
                    if let Err(error) = crate::gen::Ledger::update(&self.out, |ledger| {
                        if let Some(error) = &ledger.unreadable {
                            return Err(error.clone());
                        }
                        if let Some(row) = ledger.requirements.remove(&absorb) {
                            if let Some(survivor) = ledger.requirements.get_mut(&keep) {
                                for file in row.files {
                                    if !survivor.files.contains(&file) {
                                        survivor.files.push(file);
                                    }
                                }
                                for site in row.sites {
                                    if !survivor.sites.contains(&site) {
                                        survivor.sites.push(site);
                                    }
                                }
                                survivor.tests.extend(row.tests);
                            } else {
                                ledger.requirements.insert(keep.clone(), row);
                            }
                        }
                        for entity in ledger.entities.values_mut() {
                            for id in &mut entity.requirements {
                                if *id == absorb {
                                    *id = keep.clone();
                                }
                            }
                            dedup_keep_order(&mut entity.requirements);
                        }
                        if let Some(diags) = ledger.contradicted.remove(&absorb) {
                            ledger
                                .contradicted
                                .entry(keep.clone())
                                .or_default()
                                .extend(diags);
                        }
                        Ok(())
                    }) {
                        skipped.push(format!("merge_requirements: {}", error));
                        continue;
                    }
                    let a = self.graph.requirements.remove(&absorb).unwrap();
                    dirt.named(&keep, m);
                    dirt.revised(&keep, m, "merge");
                    let k = self.graph.requirements.get_mut(&keep).unwrap();
                    for source in a.sources {
                        if !k.sources.contains(&source) {
                            k.sources.push(source);
                        }
                    }
                    for entity in a.entities {
                        if !k.entities.contains(&entity) {
                            k.entities.push(entity);
                        }
                    }
                    for edge in a.edges {
                        if !k.edges.contains(&edge) {
                            k.edges.push(edge);
                        }
                    }

                    if k.transition.is_none() {
                        k.transition = a.transition;
                    }
                    if !k.sources.is_empty() {
                        k.provenance = None;
                    }
                    dirt.entities(k.entities.iter(), m);
                    let rewire = |s: &mut String| {
                        if *s == absorb {
                            *s = keep.clone();
                        }
                    };
                    for c in self.graph.criteria.values_mut() {
                        if c.requirement == absorb
                            && normalize_statement(&a.statement)
                                != normalize_statement(&k.statement)
                            && c.source.is_none()
                        {
                            c.stale = true;
                        }
                        rewire(&mut c.requirement);
                    }
                    for v in self.graph.views.values_mut() {
                        crate::diagrams::rewrite_authored(&mut v.authored, &rewire);
                        v.members.iter_mut().for_each(rewire);
                        dedup_keep_order(&mut v.members);
                        v.collapse.iter_mut().for_each(rewire);
                        for x in &mut v.excluded {
                            rewire(&mut x.id);
                        }
                    }
                    for d in self.graph.diagnostics.values_mut() {
                        d.subjects.iter_mut().for_each(rewire);
                        dedup_keep_order(&mut d.subjects);
                    }
                    let rewire_provenance = |p: &mut Option<Provenance>| {
                        if let Some(Provenance::Derived { from, .. }) = p {
                            from.iter_mut().for_each(rewire);
                            dedup_keep_order(from);
                        }
                    };
                    for r in self.graph.requirements.values_mut() {
                        rewire_provenance(&mut r.provenance);
                    }
                    for c in self.graph.criteria.values_mut() {
                        rewire_provenance(&mut c.provenance);
                    }
                    for v in self.graph.views.values_mut() {
                        rewire_provenance(&mut v.provenance);
                    }
                    // An attachment overrides a word-only exclusion on either
                    // merged id. Mirrors docs/compiler/model/requirement.md#identity.
                    let attached_entities: BTreeSet<_> = self.graph.requirements[&keep]
                        .entities
                        .iter()
                        .map(|id| Self::resolve_redirect(&self.graph.redirects, id))
                        .collect();
                    for (id, e) in &mut self.graph.entities {
                        let mut had_exclusion = false;
                        e.not_about.retain(|rid| {
                            let merged = rid == &keep || rid == &absorb;
                            had_exclusion |= merged;
                            !merged
                        });
                        if had_exclusion && !attached_entities.contains(id.as_str()) {
                            e.not_about.push(keep.clone());
                            e.not_about.sort();
                        }
                        rewire_provenance(&mut e.provenance);
                        for attr in &mut e.attributes {
                            if let Provenance::Derived { from, .. } = &mut attr.provenance {
                                from.iter_mut().for_each(rewire);
                                dedup_keep_order(from);
                            }
                        }
                    }
                    for entry in &mut self.status.reevaluate_sources {
                        rewire(&mut entry.requirement);
                    }
                    self.redirect(&absorb, &keep);
                    remap.insert(absorb.clone(), keep.clone());
                    applied.push(Op::MergeRequirements {
                        keep,
                        absorb,
                        reason,
                    });
                }
                Op::DeleteRequirement { id, reason } => {
                    let rid = resolve(&remap, self, &id);
                    match self.graph.requirements.remove(&rid) {
                        Some(r) => {
                            dirt.entities(r.entities.iter(), m);
                            dirt.deleted(&rid, m);
                            // The criteria go with their requirement
                            // (docs/compiler/graph.md#the-sweep). The requirement's
                            // delete journals first, at `m`, the index its records
                            // name; each cascaded criterion delete follows at its own.
                            let gone: Vec<String> = self
                                .graph
                                .criteria
                                .iter()
                                .filter(|(_, c)| c.requirement == rid)
                                .map(|(cid, _)| cid.clone())
                                .collect();
                            applied.push(Op::DeleteRequirement {
                                id: rid.clone(),
                                reason,
                            });
                            for cid in gone {
                                self.graph.criteria.remove(&cid);
                                dirt.deleted(&cid, applied.len() + 1);
                                applied.push(Op::DeleteCriterion {
                                    id: cid,
                                    reason: format!("its requirement {} was deleted", rid),
                                });
                            }
                        }
                        None => skipped.push(format!("delete_requirement: unknown id {}", rid)),
                    }
                }
                Op::CreateCriterion { id, mut criterion } => {
                    // Mirrors docs/compiler/model/criterion.md and graph.md#mutations.
                    criterion.requirement = resolve(&remap, self, &criterion.requirement);
                    let Some(req) = self.graph.requirements.get(&criterion.requirement) else {
                        skipped.push(format!(
                            "create_criterion {}: unknown requirement {}",
                            id, criterion.requirement
                        ));
                        continue;
                    };
                    if !CRITERION_KINDS.contains(&criterion.kind.as_str()) {
                        skipped.push(format!(
                            "create_criterion {}: kind `{}` is not one of {}",
                            id,
                            criterion.kind,
                            CRITERION_KINDS.join(", ")
                        ));
                        continue;
                    }
                    if criterion.source.is_some() {
                        criterion.provenance = None;
                    }
                    if criterion.source.is_none() && criterion.provenance.is_none() {
                        skipped.push(format!(
                            "create_criterion {}: no provenance (a quote source, a derivation, or a decree)",
                            id
                        ));
                        continue;
                    }
                    if !open
                        && normalize_statement(&criterion.statement)
                            == normalize_statement(&req.statement)
                    {
                        skipped.push(format!(
                            "create_criterion {}: criterion-restates {} ({})",
                            id, criterion.requirement, req.statement
                        ));
                        continue;
                    }
                    criterion.entities = criterion
                        .entities
                        .iter()
                        .map(|e| resolve(&remap, self, e))
                        .collect();
                    if let Some(Provenance::Derived { from, .. }) = criterion.provenance.as_mut() {
                        *from = from.iter().map(|f| resolve(&remap, self, f)).collect();
                    }
                    let key = normalize_statement(&criterion.statement);
                    let existing = self
                        .graph
                        .criteria
                        .iter()
                        .find(|(_, c)| {
                            c.requirement == criterion.requirement
                                && normalize_statement(&c.statement) == key
                        })
                        .map(|(cid, _)| cid.clone());
                    if let Some(cid) = existing {
                        remap.insert(id, cid.clone());
                        judged.insert(cid.clone());
                        let c = self.graph.criteria.get_mut(&cid).unwrap();
                        let mut changed = false;
                        if c.statement != criterion.statement {
                            c.statement = criterion.statement.clone();
                            changed = true;
                        }
                        if c.kind != criterion.kind {
                            c.kind = criterion.kind.clone();
                            changed = true;
                        }
                        if criterion.measure.is_some() && c.measure != criterion.measure {
                            c.measure = criterion.measure.clone();
                            changed = true;
                        }
                        if let Some(src) = criterion.source.as_ref() {
                            if c.source.as_ref() != Some(src) {
                                c.source = Some(src.clone());
                                c.provenance = None;
                                changed = true;
                            }
                        }
                        if c.stale {
                            c.stale = false;
                            changed = true;
                        }
                        if changed {
                            c.updated = Some(build.clone());
                            dirt.revised(&cid, m, "fields");
                            applied.push(Op::UpdateCriterion {
                                id: cid,
                                statement: Some(criterion.statement),
                                kind: Some(criterion.kind),
                                measure: criterion.measure,
                                given: None,
                                when: None,
                                then: None,
                                entities: None,
                            });
                        }
                        continue;
                    }
                    criterion.created = Some(build.clone());
                    criterion.updated = Some(build.clone());
                    // The store mints the id from the quote's document stem; a staged
                    // id under another stem (a provisional one) is re-minted.
                    let source = self
                        .graph
                        .requirements
                        .get(&criterion.requirement)
                        .and_then(|r| r.sources.first())
                        .or(criterion.source.as_ref());
                    let base = format!("crit:{}-", Self::req_id_stem(source));
                    let mut final_id = id.clone();
                    if !final_id.starts_with(&base) || self.graph.criteria.contains_key(&final_id) {
                        final_id = self.mint_crit_id(&criterion, None, &BTreeSet::new());
                    }
                    if final_id != id {
                        remap.insert(id, final_id.clone());
                    }
                    dirt.created(&final_id, m);
                    // A derived criterion carries a ratification proposal like any
                    // derived fact (docs/compiler/model/criterion.md#lifecycle).
                    if let Some(p) = criterion.provenance.as_ref() {
                        dirt.pending(&final_id, m, p);
                    }
                    applied.push(Op::CreateCriterion {
                        id: final_id.clone(),
                        criterion: criterion.clone(),
                    });
                    judged.insert(final_id.clone());
                    self.graph.criteria.insert(final_id, criterion);
                }
                Op::UpdateCriterion {
                    id,
                    statement,
                    kind,
                    measure,
                    given,
                    when,
                    then,
                    entities,
                } => {
                    let cid = resolve(&remap, self, &id);
                    let Some(c) = self.graph.criteria.get(&cid) else {
                        skipped.push(format!("update_criterion: unknown id {}", cid));
                        continue;
                    };
                    if let Some(k) = &kind {
                        if !CRITERION_KINDS.contains(&k.as_str()) {
                            skipped.push(format!(
                                "update_criterion {}: kind `{}` is not one of {}",
                                cid,
                                k,
                                CRITERION_KINDS.join(", ")
                            ));
                            continue;
                        }
                    }
                    if let Some(st) = statement.as_ref().filter(|_| !open) {
                        let restates =
                            self.graph
                                .requirements
                                .get(&c.requirement)
                                .is_some_and(|r| {
                                    normalize_statement(&r.statement) == normalize_statement(st)
                                });
                        if restates {
                            skipped.push(format!(
                                "update_criterion {}: criterion-restates {}",
                                cid, c.requirement
                            ));
                            continue;
                        }
                    }
                    let resolved_entities: Option<Vec<String>> = entities
                        .as_ref()
                        .map(|es| es.iter().map(|e| resolve(&remap, self, e)).collect());
                    judged.insert(cid.clone());
                    let c = self.graph.criteria.get_mut(&cid).unwrap();
                    let mut changed = false;
                    if let Some(st) = &statement {
                        if c.statement != *st {
                            c.statement = st.clone();
                            changed = true;
                        }
                    }
                    if let Some(k) = &kind {
                        if c.kind != *k {
                            c.kind = k.clone();
                            changed = true;
                        }
                    }
                    if measure.is_some() && c.measure != measure {
                        c.measure = measure.clone();
                        changed = true;
                    }
                    if given.is_some() && c.given != given {
                        c.given = given.clone();
                        changed = true;
                    }
                    if when.is_some() && c.when != when {
                        c.when = when.clone();
                        changed = true;
                    }
                    if then.is_some() && c.then != then {
                        c.then = then.clone();
                        changed = true;
                    }
                    if let Some(es) = resolved_entities {
                        if c.entities != es {
                            c.entities = es;
                            changed = true;
                        }
                    }
                    if c.stale {
                        c.stale = false;
                        changed = true;
                    }
                    if changed {
                        c.updated = Some(build.clone());
                        dirt.revised(&cid, m, "fields");
                        applied.push(Op::UpdateCriterion {
                            id: cid,
                            statement,
                            kind,
                            measure,
                            given,
                            when,
                            then,
                            entities,
                        });
                    }
                }
                Op::DeleteCriterion { id, reason } => {
                    let cid = resolve(&remap, self, &id);
                    match self.graph.criteria.remove(&cid) {
                        Some(_) => {
                            dirt.deleted(&cid, m);
                            applied.push(Op::DeleteCriterion { id: cid, reason });
                        }
                        None => skipped.push(format!("delete_criterion: unknown id {}", cid)),
                    }
                }
                Op::SetViewProvenance { id, provenance } => {
                    if let Some(v) = self.graph.views.get_mut(&id) {
                        v.provenance = Some(provenance.clone());
                        v.updated = Some(build.clone());
                        applied.push(Op::SetViewProvenance { id, provenance });
                    } else {
                        skipped.push(format!("set_view_provenance: unknown view {}", id));
                    }
                }
                Op::SetDiagramDecision { id, decision } => {
                    if let Some(d) = &decision {
                        let live = crate::diagrams::findings(self)
                            .into_iter()
                            .find(|f| f.id == id);
                        if live.is_none_or(|f| {
                            d["candidates"] != f.value()["candidates"]
                                || d["boundary"] != f.boundary
                                || f.family == "source"
                        }) {
                            skipped.push(format!("diagram-area-moved: {}", id));
                            continue;
                        }
                    }
                    if let Some(value) = &decision {
                        self.decisions
                            .diagram_coverage
                            .insert(id.clone(), value.clone());
                    } else {
                        self.decisions.diagram_coverage.remove(&id);
                    }
                    applied.push(Op::SetDiagramDecision { id, decision });
                }
                Op::CreateView { id, mut view } => {
                    if !VIEW_KINDS.contains(&view.kind.as_str()) {
                        skipped.push(format!(
                            "create_view {}: unknown kind `{}`; one of: {}",
                            id,
                            view.kind,
                            VIEW_KINDS.join(", ")
                        ));
                        continue;
                    }
                    if view.title.trim().is_empty() {
                        skipped.push(format!("create_view {}: empty title", id));
                        continue;
                    }
                    let Some(provenance) = view.provenance.take() else {
                        skipped.push(format!("create_view {}: no provenance", id));
                        continue;
                    };
                    let mut provenance = provenance;
                    if let Provenance::Derived { from, .. } = &mut provenance {
                        *from = from.iter().map(|f| resolve(&remap, self, f)).collect();
                    }
                    view.provenance = Some(provenance);
                    crate::diagrams::rewrite_authored(&mut view.authored, &|id| {
                        *id = resolve(&remap, self, id)
                    });
                    if let Some(missing) = crate::diagrams::authored_references(&view)
                        .iter()
                        .find(|id| !open && !crate::diagrams::reference_exists(self, id))
                    {
                        skipped.push(format!(
                            "create_view {}: unknown authored reference {}",
                            id, missing
                        ));
                        continue;
                    }
                    view.members = view
                        .members
                        .iter()
                        .map(|x| resolve(&remap, self, x))
                        .collect();
                    dedup_keep_order(&mut view.members);
                    view.collapse = view
                        .collapse
                        .iter()
                        .map(|x| resolve(&remap, self, x))
                        .collect();
                    dedup_keep_order(&mut view.collapse);
                    for x in view.excluded.iter_mut() {
                        x.id = resolve(&remap, self, &x.id);
                    }
                    if let Some(q) = view.query.as_mut() {
                        if let Some(p) = q.parent.as_mut() {
                            *p = resolve(&remap, self, p);
                        }
                    }
                    if let Some(missing) = view
                        .members
                        .iter()
                        .chain(view.collapse.iter())
                        .chain(view.excluded.iter().map(|x| &x.id))
                        .chain(view.query.iter().filter_map(|q| q.parent.as_ref()))
                        .find(|x| !open && !self.node_exists(x))
                    {
                        skipped.push(format!("create_view {}: unknown member {}", id, missing));
                        continue;
                    }
                    // Natural key: kind plus title.
                    if let Some(existing) = self.find_view(&view.kind, &view.title) {
                        remap.insert(id, existing.clone());
                        let v = self.graph.views.get_mut(&existing).unwrap();
                        if !view.members.is_empty() {
                            v.members = view.members.clone();
                        }
                        for x in &view.excluded {
                            if !v.excluded.iter().any(|y| y.id == x.id) {
                                v.excluded.push(x.clone());
                            }
                        }
                        if view.query.is_some() {
                            v.query = view.query.clone();
                        }
                        if !view.collapse.is_empty() {
                            v.collapse = view.collapse.clone();
                        }
                        v.authored.extend(view.authored.clone());
                        v.provenance = view.provenance.clone();
                        v.default = false;
                        v.updated = Some(build.clone());
                        applied.push(Op::UpdateView {
                            clear_query: false,
                            clear_excluded: false,
                            authored: view.authored.clone(),
                            id: existing,
                            title: None,
                            members: (!view.members.is_empty()).then(|| view.members.clone()),
                            add_members: Vec::new(),
                            remove_members: Vec::new(),
                            query: view.query.clone(),
                            collapse: (!view.collapse.is_empty()).then(|| view.collapse.clone()),
                            exclude: view.excluded.clone(),
                            reasoning: None,
                        });
                        continue;
                    }
                    let mut final_id = id.clone();
                    if !final_id.starts_with("view:") || self.graph.views.contains_key(&final_id) {
                        final_id = self.mint_view_id(&view.kind, &view.title, &BTreeSet::new());
                    }
                    if final_id != id {
                        remap.insert(id, final_id.clone());
                    }
                    view.default = false;
                    view.created = Some(build.clone());
                    view.updated = Some(build.clone());
                    applied.push(Op::CreateView {
                        id: final_id.clone(),
                        view: view.clone(),
                    });
                    self.graph.views.insert(final_id, view);
                }
                Op::UpdateView {
                    clear_query,
                    clear_excluded,
                    mut authored,
                    id,
                    title,
                    members,
                    add_members,
                    remove_members,
                    query,
                    collapse,
                    exclude,
                    reasoning,
                } => {
                    let rid = resolve(&remap, self, &id);
                    if !self.graph.views.contains_key(&rid) {
                        skipped.push(format!("update_view: unknown id {}", rid));
                        continue;
                    }
                    let res = |v: Vec<String>| -> Vec<String> {
                        v.iter().map(|x| resolve(&remap, self, x)).collect()
                    };
                    let members = members.map(res);
                    let add_members = res(add_members);
                    let remove_members = res(remove_members);
                    let collapse = collapse.map(res);
                    let exclude: Vec<Exclusion> = exclude
                        .into_iter()
                        .map(|x| Exclusion {
                            id: resolve(&remap, self, &x.id),
                            note: x.note,
                        })
                        .collect();
                    let query = query.map(|mut q| {
                        if let Some(p) = q.parent.as_mut() {
                            *p = resolve(&remap, self, p);
                        }
                        q
                    });
                    if let Some(missing) = members
                        .iter()
                        .flatten()
                        .chain(add_members.iter())
                        .chain(collapse.iter().flatten())
                        .chain(exclude.iter().map(|x| &x.id))
                        .chain(query.iter().filter_map(|q| q.parent.as_ref()))
                        .find(|x| !open && !self.node_exists(x))
                    {
                        skipped.push(format!("update_view {}: unknown member {}", rid, missing));
                        continue;
                    }
                    crate::diagrams::rewrite_authored(&mut authored, &|id| {
                        *id = resolve(&remap, self, id)
                    });
                    let mut candidate = self.graph.views[&rid].clone();
                    for (key, value) in &authored {
                        if value.is_null() {
                            candidate.authored.remove(key);
                        } else {
                            candidate.authored.insert(key.clone(), value.clone());
                        }
                    }
                    if let Some(missing) = crate::diagrams::authored_references(&candidate)
                        .iter()
                        .find(|id| !open && !crate::diagrams::reference_exists(self, id))
                    {
                        skipped.push(format!(
                            "update_view {}: unknown authored reference {}",
                            rid, missing
                        ));
                        continue;
                    }
                    let v = self.graph.views.get_mut(&rid).unwrap();
                    for (key, value) in &authored {
                        if value.is_null() {
                            v.authored.remove(key);
                        } else {
                            v.authored.insert(key.clone(), value.clone());
                        }
                    }
                    if let Some(t) = &title {
                        v.title = t.clone();
                    }
                    if let Some(ms) = &members {
                        v.members = ms.clone();
                    }
                    for x in &add_members {
                        if !v.members.contains(x) {
                            v.members.push(x.clone());
                        }
                    }
                    v.members.retain(|x| !remove_members.contains(x));
                    if clear_query {
                        v.query = None;
                    } else if let Some(q) = &query {
                        v.query = Some(q.clone());
                    }
                    if let Some(c) = &collapse {
                        v.collapse = c.clone();
                    }
                    if clear_excluded {
                        v.excluded.clear();
                    }
                    for x in &exclude {
                        v.members.retain(|y| y != &x.id);
                        match v.excluded.iter_mut().find(|y| y.id == x.id) {
                            Some(mine) => mine.note = x.note.clone(),
                            None => v.excluded.push(x.clone()),
                        }
                    }
                    if let Some(why) = &reasoning {
                        let mut from = v.members.clone();
                        from.extend(
                            crate::diagrams::authored_references(v)
                                .into_iter()
                                .filter(|id| id.starts_with("ent:") || id.starts_with("req:")),
                        );
                        from.sort();
                        from.dedup();
                        v.provenance = Some(Provenance::Derived {
                            from,
                            reasoning: why.clone(),
                        });
                    }
                    v.default = false;
                    v.updated = Some(build.clone());
                    applied.push(Op::UpdateView {
                        clear_query,
                        clear_excluded,
                        authored: authored.clone(),
                        id: rid,
                        title,
                        members,
                        add_members,
                        remove_members,
                        query,
                        collapse,
                        exclude,
                        reasoning,
                    });
                }
                Op::DeleteView { id, reason } => {
                    let rid = resolve(&remap, self, &id);
                    match self.graph.views.get(&rid) {
                        Some(_) => {
                            self.graph.views.remove(&rid);
                            dirt.deleted(&rid, m);
                            applied.push(Op::DeleteView { id: rid, reason });
                        }
                        None => skipped.push(format!("delete_view: unknown id {}", rid)),
                    }
                }
                Op::RatifyProvenance { id, source } => {
                    let rid = resolve(&remap, self, &id);
                    if !self.quote_locates(&source.doc, &source.section, &source.quote) {
                        skipped.push(format!(
                            "ratify_provenance {}: quote not found in {}#{}",
                            rid, source.doc, source.section
                        ));
                        continue;
                    }
                    if let Some(r) = self.graph.requirements.get_mut(&rid) {
                        if !r.sources.is_empty() {
                            skipped.push(format!("ratify_provenance {}: already quoted", rid));
                            continue;
                        }
                        r.sources = vec![source.clone()];
                        r.provenance = None;
                        r.updated = Some(build.clone());
                        let ents = r.entities.clone();
                        for e in &ents {
                            if let Some(ent) = self.graph.entities.get_mut(e) {
                                if !ent.mentions.contains(&source) {
                                    ent.mentions.push(source.clone());
                                    ent.updated = Some(build.clone());
                                }
                            }
                        }
                        dirt.entities(ents.iter(), m);
                    } else if let Some(e) = self.graph.entities.get_mut(&rid) {
                        if e.provenance.is_none() {
                            skipped.push(format!("ratify_provenance {}: already quoted", rid));
                            continue;
                        }
                        if !e.mentions.contains(&source) {
                            e.mentions.push(source.clone());
                        }
                        e.provenance = None;
                        e.updated = Some(build.clone());
                        dirt.entity(&rid, m, "mentions");
                    } else if let Some(c) = self.graph.criteria.get_mut(&rid) {
                        if c.source.is_some() {
                            skipped.push(format!("ratify_provenance {}: already quoted", rid));
                            continue;
                        }
                        c.source = Some(source.clone());
                        c.provenance = None;
                        c.stale = false;
                        c.updated = Some(build.clone());
                    } else if let Some(view) = self.graph.views.get_mut(&rid) {
                        view.provenance = Some(Provenance::Quote(source.clone()));
                        view.updated = Some(build.clone());
                    } else {
                        skipped.push(format!("ratify_provenance: unknown id {}", rid));
                        continue;
                    }
                    self.status
                        .clear_changes(&[CHANGE_PROVENANCE_PENDING], &rid);
                    applied.push(Op::RatifyProvenance {
                        id: rid.clone(),
                        source,
                    });
                    applied.extend(self.resolve_ratification_diags(&rid, &build, "ratified"));
                }
                Op::RetractDecree { id, reason } => {
                    let rid = resolve(&remap, self, &id);
                    let pending =
                        |p: &Option<Provenance>| p.as_ref().is_some_and(provenance_is_pending);
                    if self.graph.requirements.contains_key(&rid) {
                        {
                            let r = &self.graph.requirements[&rid];
                            if !r.sources.is_empty() || !pending(&r.provenance) {
                                skipped.push(format!("retract_decree {}: not a decree", rid));
                                continue;
                            }
                        }
                        // A fact that was quoted before the decree returns to the
                        // prior value and source the decree's journal entry recorded;
                        // a requirement created by decree or derivation is deleted.
                        // Mirrors docs/compiler/graph.md#mutations.
                        match self.decree_prior(&rid, "update_requirement") {
                            Some(prior) if prior["source"].is_object() => {
                                let Ok(source) =
                                    serde_json::from_value::<SourceRef>(prior["source"].clone())
                                else {
                                    skipped.push(format!(
                                        "retract_decree {}: unreadable prior source",
                                        rid
                                    ));
                                    continue;
                                };
                                let r = self.graph.requirements.get_mut(&rid).unwrap();
                                if let Some(st) = prior["statement"].as_str() {
                                    r.statement = st.to_string();
                                }
                                r.sources = vec![source];
                                r.provenance = None;
                                r.updated = Some(build.clone());
                                let ents = r.entities.clone();
                                dirt.revised(&rid, m, "quote");
                                dirt.entities(ents.iter(), m);
                            }
                            _ => {
                                let r = self.graph.requirements.remove(&rid).unwrap();
                                dirt.entities(r.entities.iter(), m);
                                dirt.deleted(&rid, m);
                            }
                        }
                    } else if self.graph.entities.contains_key(&rid) {
                        if !pending(&self.graph.entities[&rid].provenance) {
                            skipped.push(format!("retract_decree {}: not a decree", rid));
                            continue;
                        }
                        if let Some(prior) = self.decree_prior(&rid, "update_entity") {
                            // The decreed fields return to their prior values; the
                            // mentions still quote the entity. A restored parent is
                            // a move, journaled with the parent it leaves.
                            let e = self.graph.entities.get_mut(&rid).unwrap();
                            if let Some(v) = prior.get("definition") {
                                e.definition = v.as_str().map(String::from);
                            }
                            if let Some(v) = prior.get("stereotype") {
                                e.stereotype = v.as_str().map(String::from);
                            }
                            if let Some(v) = prior.get("parent") {
                                let restored = v.as_str().map(String::from);
                                if restored != e.parent {
                                    annotations.push((
                                        applied.len(),
                                        serde_json::json!({
                                            "parent": restored,
                                            "prior": { "parent": e.parent },
                                        }),
                                    ));
                                    moves.push((
                                        rid.clone(),
                                        e.parent.clone(),
                                        restored.clone(),
                                        m,
                                    ));
                                    e.parent = restored;
                                }
                            }
                            e.provenance = None;
                            e.updated = Some(build.clone());
                            dirt.entity(&rid, m, "fields");
                        } else {
                            // A created entity goes. Quoted requirements that named
                            // it re-point to its parent (refused when it has none),
                            // and a grouping dissolves: its children reparent to
                            // its parent, journaled as the dissolve_entity mutation
                            // so the moves replay. Mirrors
                            // docs/compiler/goals/ratify.md#retract.
                            let parent = self.graph.entities[&rid]
                                .parent
                                .clone()
                                .map(|p| self.resolve_id(&p).to_string())
                                .filter(|p| self.graph.entities.contains_key(p));
                            let refs = self.requirements_referencing(&rid);
                            if !refs.is_empty() {
                                if parent.is_none() && !open {
                                    skipped.push(format!(
                                        "retract_decree {}: no parent to take its requirements; still referenced by {}",
                                        rid,
                                        refs.join(", ")
                                    ));
                                    continue;
                                }
                                if let Some(p) = &parent {
                                    for r in &refs {
                                        self.repoint_requirement(r, &rid, p, &build);
                                        dirt.revised(r, m, "entities");
                                    }
                                    dirt.entity(p, m, "requirements");
                                }
                            }
                            let children = self.children_of(&rid);
                            if children.is_empty() {
                                self.graph.entities.remove(&rid);
                                self.graph.redirects.insert(rid.clone(), String::new());
                                dirt.deleted(&rid, m);
                            } else {
                                let (parent, children) = self.dissolve(&rid, &build);
                                for c in &children {
                                    moves.push((c.clone(), Some(rid.clone()), parent.clone(), m));
                                }
                                if let Some(p) = &parent {
                                    dirt.entity(p, m, "parent");
                                }
                                dirt.deleted(&rid, m);
                                self.status
                                    .clear_changes(&[CHANGE_PROVENANCE_PENDING], &rid);
                                applied.push(Op::DissolveEntity {
                                    id: rid.clone(),
                                    reason: reason.clone(),
                                    parent,
                                    children,
                                });
                                applied
                                    .extend(self.resolve_ratification_diags(&rid, &build, &reason));
                                continue;
                            }
                        }
                    } else if let Some(v) = self.graph.views.get(&rid) {
                        if v.default || !pending(&v.provenance) {
                            skipped.push(format!("retract_decree {}: not a decree", rid));
                            continue;
                        }
                        self.graph.views.remove(&rid);
                        dirt.deleted(&rid, m);
                    } else if self.graph.criteria.contains_key(&rid) {
                        // A derived criterion retracted goes; its requirement stands
                        // (docs/compiler/goals/ratify.md#created-when).
                        if !pending(&self.graph.criteria[&rid].provenance) {
                            skipped.push(format!("retract_decree {}: not a decree", rid));
                            continue;
                        }
                        self.graph.criteria.remove(&rid);
                        dirt.deleted(&rid, m);
                    } else {
                        skipped.push(format!("retract_decree: unknown id {}", rid));
                        continue;
                    }
                    self.status
                        .clear_changes(&[CHANGE_PROVENANCE_PENDING], &rid);
                    applied.push(Op::RetractDecree {
                        id: rid.clone(),
                        reason: reason.clone(),
                    });
                    applied.extend(self.resolve_ratification_diags(&rid, &build, &reason));
                }
                Op::BumpLimit {
                    id,
                    limit,
                    value,
                    provenance,
                } => {
                    let rid = resolve(&remap, self, &id);
                    if crate::limits::limit(&limit).is_none() {
                        skipped.push(format!(
                            "bump_limit {}: unknown limit `{}`; one of: {}",
                            rid,
                            limit,
                            crate::limits::LIMITS
                                .iter()
                                .map(|l| l.name)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                        continue;
                    }
                    if value == 0 {
                        skipped.push(format!("bump_limit {}: value must be positive", rid));
                        continue;
                    }
                    let bump = LimitBump { value };
                    if let Some(e) = self.graph.entities.get_mut(&rid) {
                        if !crate::limits::ENTITY_LIMITS.contains(&limit.as_str()) {
                            skipped.push(format!(
                                "bump_limit {}: `{}` does not apply to an entity",
                                rid, limit
                            ));
                            continue;
                        }
                        e.limits.insert(limit.clone(), bump);
                        e.updated = Some(build.clone());
                    } else if let Some(v) = self.graph.views.get_mut(&rid) {
                        if !crate::limits::VIEW_LIMITS.contains(&limit.as_str()) {
                            skipped.push(format!(
                                "bump_limit {}: `{}` does not apply to a view",
                                rid, limit
                            ));
                            continue;
                        }
                        v.limits.insert(limit.clone(), bump);
                        v.default = false;
                        v.updated = Some(build.clone());
                    } else {
                        skipped.push(format!("bump_limit: unknown id {}", rid));
                        continue;
                    }
                    applied.push(Op::BumpLimit {
                        id: rid,
                        limit,
                        value,
                        provenance,
                    });
                }
                Op::PlaceAnchor {
                    id,
                    from,
                    to,
                    reevaluate,
                } => {
                    let rid = resolve(&remap, self, &id);
                    let locates = self.quote_locates(&to.doc, &to.section, &to.quote);
                    if let Some(r) = self.graph.requirements.get_mut(&rid) {
                        let Some(index) = r.sources.iter().position(|s| s == &from) else {
                            skipped.push(format!("place_anchor {}: source not found", rid));
                            continue;
                        };
                        let old_source = std::mem::replace(&mut r.sources[index], to.clone());
                        r.provenance = None;
                        r.updated = Some(build.clone());
                        let ents = r.entities.clone();
                        dirt.entities(ents.iter(), m);
                        // Mentions derived from this source at commit follow it.
                        for e in self.graph.entities.values_mut() {
                            if let Some(i) = e.mentions.iter().position(|m| *m == old_source) {
                                if e.mentions.contains(&to) {
                                    e.mentions.remove(i);
                                } else {
                                    e.mentions[i] = to.clone();
                                }
                                e.updated = Some(build.clone());
                            }
                        }
                        // Flagged, or placed under a quote that does not locate: the
                        // reconcile session owes this anchor a decision.
                        let pending = &mut self.status.reevaluate_sources;
                        let was_flagged = pending
                            .iter()
                            .any(|entry| entry.requirement == rid && entry.source == old_source);
                        pending
                            .retain(|entry| entry.requirement != rid || entry.source != old_source);
                        if reevaluate || !locates || was_flagged {
                            let entry = SourceReevaluation {
                                requirement: rid.clone(),
                                source: to.clone(),
                            };
                            if !pending.contains(&entry) {
                                pending.push(entry);
                            }
                            dirt.stale_anchors.push((
                                format!("{}#{}", to.doc, to.section),
                                rid.clone(),
                                m,
                            ));
                        }
                        applied.push(Op::PlaceAnchor {
                            id: rid,
                            from,
                            to,
                            reevaluate,
                        });
                    } else if let Some(c) = self.graph.criteria.get_mut(&rid) {
                        if c.source.as_ref() != Some(&from) {
                            skipped.push(format!("place_anchor {rid}: source not found"));
                            continue;
                        }
                        if to.quote.trim().is_empty() || !locates {
                            skipped.push(format!(
                                "place_anchor {rid}: quote not found in {}#{}",
                                to.doc, to.section
                            ));
                            continue;
                        }
                        c.source = Some(to.clone());
                        c.updated = Some(build.clone());
                        applied.push(Op::PlaceAnchor {
                            id: rid,
                            from,
                            to,
                            reevaluate,
                        });
                    } else if let Some(e) = self.graph.entities.get_mut(&rid) {
                        match e.mentions.iter().position(|m| *m == from) {
                            Some(i) => {
                                if e.mentions.contains(&to) {
                                    e.mentions.remove(i);
                                } else {
                                    e.mentions[i] = to.clone();
                                }
                                e.updated = Some(build.clone());
                                dirt.entity(&rid, m, "mentions");
                                applied.push(Op::PlaceAnchor {
                                    id: rid,
                                    from,
                                    to,
                                    reevaluate,
                                });
                            }
                            None => skipped.push(format!(
                                "place_anchor {}: no mention at {}#{}",
                                rid, from.doc, from.section
                            )),
                        }
                    } else {
                        skipped.push(format!("place_anchor: unknown id {}", rid));
                    }
                }
                Op::OrphanAnchor { id, from } => {
                    let rid = resolve(&remap, self, &id);
                    applied.push(Op::OrphanAnchor { id: rid, from });
                }
                Op::ReportDiagnostic { id, mut diagnostic } => {
                    diagnostic.subjects = diagnostic
                        .subjects
                        .iter()
                        .map(|s| resolve(&remap, self, s))
                        .collect();
                    // Sticky: an open diagnostic with the same rule and subjects is updated,
                    // not duplicated. Subject order does not matter: a pair reported from
                    // either endpoint is the same finding. An invented choice and a question
                    // also key on what they say, so two of them over the same subjects stay
                    // distinct. Human triage is never touched.
                    let subject_set =
                        |v: &[String]| -> BTreeSet<String> { v.iter().cloned().collect() };
                    let incoming_subjects = subject_set(&diagnostic.subjects);
                    let existing = self
                        .graph
                        .diagnostics
                        .iter()
                        .find(|(_, d)| {
                            d.rule == diagnostic.rule
                                && d.lifecycle == "open"
                                && subject_set(&d.subjects) == incoming_subjects
                                && said_key(d) == said_key(&diagnostic)
                        })
                        .map(|(id, _)| id.clone());
                    match existing {
                        Some(did) => {
                            let d = self.graph.diagnostics.get_mut(&did).unwrap();
                            d.message = diagnostic.message;
                            d.severity = diagnostic.severity;
                            if diagnostic.reasoning.is_some() {
                                d.reasoning = diagnostic.reasoning;
                            }
                            // A human answer is final: the finding is never re-asked,
                            // so a re-report keeps the answered prompt as the record
                            // of what was asked. Unanswered, a fresh prompt replaces
                            // the question; a promptless re-report keeps the old one.
                            if d.answer.is_none() && diagnostic.prompt.is_some() {
                                d.prompt = diagnostic.prompt;
                                dirt.prompt(&did, m, "report_diagnostic");
                            }
                            d.updated = Some(build.clone());
                            // Journal the update as what it is: the merged diagnostic.
                            let merged = d.clone();
                            applied.push(Op::ReportDiagnostic {
                                id: did,
                                diagnostic: merged,
                            });
                        }
                        None => {
                            diagnostic.created = Some(build.clone());
                            diagnostic.updated = Some(build.clone());
                            let mut final_id = id.clone();
                            if final_id.is_empty() || self.graph.diagnostics.contains_key(&final_id)
                            {
                                final_id = self.mint_diag_id(
                                    &diagnostic.rule,
                                    &diagnostic.subjects,
                                    &BTreeSet::new(),
                                );
                            }
                            if diagnostic.prompt.is_some() && diagnostic.answer.is_none() {
                                dirt.prompt(&final_id, m, "report_diagnostic");
                            }
                            applied.push(Op::ReportDiagnostic {
                                id: final_id.clone(),
                                diagnostic: diagnostic.clone(),
                            });
                            self.graph.diagnostics.insert(final_id, diagnostic);
                        }
                    }
                }
                Op::ResolveDiagnostic { id, reason } => {
                    let rid = resolve(&remap, self, &id);
                    match self.graph.diagnostics.get_mut(&rid) {
                        Some(d) => {
                            d.lifecycle = "resolved".to_string();
                            // Resolving while an answer is being handled is the
                            // handling session finishing its work.
                            if let Some(a) = d.answer.as_mut() {
                                if a.status == "handling" {
                                    a.status = "handled".to_string();
                                }
                            }
                            d.updated = Some(build.clone());
                            applied.push(Op::ResolveDiagnostic { id: rid, reason });
                        }
                        None => skipped.push(format!("resolve_diagnostic: unknown id {}", rid)),
                    }
                }
                Op::TriageDiagnostic { id, triage } => {
                    let rid = resolve(&remap, self, &id);
                    match self.graph.diagnostics.get_mut(&rid) {
                        Some(d) => {
                            d.triage = triage.clone();
                            d.updated = Some(build.clone());
                            applied.push(Op::TriageDiagnostic { id: rid, triage });
                        }
                        None => skipped.push(format!("triage_diagnostic: unknown id {}", rid)),
                    }
                }
                Op::UpdateDiagnosticPrompt { id, prompt } => {
                    let rid = resolve(&remap, self, &id);
                    match self.graph.diagnostics.get_mut(&rid) {
                        Some(d) => {
                            d.prompt = prompt.clone();
                            d.updated = Some(build.clone());
                            if d.prompt.is_some() && d.answer.is_none() {
                                dirt.prompt(&rid, m, "update_diagnostic");
                            }
                            applied.push(Op::UpdateDiagnosticPrompt { id: rid, prompt });
                        }
                        None => skipped.push(format!("update_diagnostic: unknown id {}", rid)),
                    }
                }
                Op::AnswerDiagnostic { id, answer } => {
                    let rid = resolve(&remap, self, &id);
                    match self.graph.diagnostics.get_mut(&rid) {
                        Some(d) => {
                            d.answer = Some(answer.clone());
                            d.updated = Some(build.clone());
                            applied.push(Op::AnswerDiagnostic { id: rid, answer });
                        }
                        None => skipped.push(format!("answer_diagnostic: unknown id {}", rid)),
                    }
                }
                Op::EditDocProse {
                    doc,
                    section,
                    old_text,
                    new_text,
                    text,
                } => {
                    // The graph mutation paired with this edit lands in the same
                    // changeset; absorbing the new hashes here is its reconciliation,
                    // so the edit does not dirty the document it just reconciled.
                    // Mirrors docs/compiler/graph.md#mutations.
                    self.absorb_doc_edit(&doc, &text);
                    applied.push(Op::EditDocProse {
                        doc,
                        section,
                        old_text,
                        new_text,
                        text,
                    });
                }
                Op::ClassifyInput { doc, decision } => {
                    // Entity files omit requirement-derived mentions. The loaded
                    // cache must follow quote retractions and relocations in this
                    // changeset before the provenance gate examines it.
                    if let Some(cached) = &borrowed {
                        let current = reference_sources(&self.graph);
                        for (id, prior) in cached {
                            if let Some(entity) = self.graph.entities.get_mut(id) {
                                entity.mentions.retain(|source| {
                                    !prior.contains(source)
                                        || current.get(id).is_some_and(|live| live.contains(source))
                                });
                            }
                        }
                    }
                    match self.classified_input(&doc, &decision, true) {
                        Ok((hash, sections)) => {
                            if let Some(previous) = self.docs.get(&doc) {
                                for section in previous
                                    .sections
                                    .keys()
                                    .filter(|s| !sections.contains_key(*s))
                                {
                                    batch.push(
                                        applied.len() + 1,
                                        CHANGE_SECTION_REMOVED,
                                        &format!("{doc}#{section}"),
                                        "section",
                                        serde_json::json!({"doc":doc,"section":section}),
                                    );
                                }
                            }
                            for section in sections.keys() {
                                batch.push(
                                    applied.len() + 1,
                                    CHANGE_SECTION_DIRTY,
                                    &format!("{doc}#{section}"),
                                    "section",
                                    serde_json::json!({"doc":doc,"section":section}),
                                );
                            }
                            self.docs.insert(
                                doc.clone(),
                                DocRecord {
                                    content_hash: hash,
                                    sections,
                                    coverage: BTreeMap::new(),
                                },
                            );
                            self.decisions.inputs.insert(doc.clone(), decision.clone());
                            applied.push(Op::ClassifyInput { doc, decision });
                        }
                        Err(e) => skipped.push(format!("classify_input: {e}")),
                    }
                }
                Op::SetCoverage {
                    doc,
                    section,
                    state,
                    note,
                } => match self.docs.get_mut(&doc) {
                    // Nobody read what the section says by now, so it keeps waiting.
                    rec if says_otherwise(read, rec.as_deref(), &doc, &section) => {}
                    Some(rec) if rec.sections.contains_key(&section) => {
                        rec.coverage.insert(
                            section.clone(),
                            Coverage {
                                state: state.clone(),
                                note: note.clone(),
                                claimed_by: Some(build.clone()),
                            },
                        );
                        applied.push(Op::SetCoverage {
                            doc,
                            section,
                            state,
                            note,
                        });
                    }
                    _ => skipped.push(format!("set_coverage: unknown section {}#{}", doc, section)),
                },
            }
        }

        // An all-or-nothing changeset with a skipped op lands nothing: the store
        // returns to what it was and the refusals are the whole report.
        if commit.all_or_nothing && !skipped.is_empty() {
            *self = recovery_before;
            return CommitReport {
                skipped,
                generation: self.status.generation,
                ..Default::default()
            };
        }

        if rejoined {
            self.settle_parents();
            let roots = self.status.roots.clone();
            normalize_mentions(&mut self.graph, &self.docs, &roots, true);
        }
        if let Some(borrowed) = &borrowed {
            self.release_mentions(borrowed);
        }
        self.follow_requirements(&stood, &applied, Some(&build));

        // Deletion propagation: the ops above may have removed diagnostic subjects, view
        // members, and derivation sources.
        let auto_resolved = self.propagate_deletions(&dirt.deleted, &build, &mut batch);
        applied.extend(auto_resolved);
        self.deletion_ripple(&dirt.deleted, &mut batch);

        // Derived data: relationships, state machines, query membership, limit counts.
        crate::derive::recompute(self, &build, &mut batch);
        self.record_reparent_flips(&moves, &mut batch);

        // The typed dirtiness this commit caused. A review's own mutations on its
        // target write no record for it: the review saw the result it staged, and a
        // definition refresh must not reopen the review that made it.
        // Mirrors docs/compiler/graph.md#change-records and
        // docs/compiler/goals/review-entity.md#created-when.
        let reviewed: BTreeSet<&str> = commit
            .resolved
            .iter()
            .filter_map(|r| r.goal.strip_prefix("g:review-entity:"))
            .collect();
        // `human_confirmed` (a dual write or an accepted proposal) skips the whole
        // list: a revised statement still writes `requirement-revised` below.
        if !human_confirmed {
            for (id, (m, via)) in &dirt.entities {
                if self.graph.entities.contains_key(id) && !reviewed.contains(id.as_str()) {
                    batch.push(*m, CHANGE_ENTITY, id, via, serde_json::Value::Null);
                }
            }
        }
        for (id, m) in &dirt.created {
            if self.graph.requirements.contains_key(id) {
                batch.push(
                    *m,
                    CHANGE_REQ_CREATED,
                    id,
                    "section",
                    serde_json::Value::Null,
                );
            } else if self.graph.criteria.contains_key(id) {
                batch.push(
                    *m,
                    CHANGE_CRIT_CREATED,
                    id,
                    "requirement",
                    serde_json::Value::Null,
                );
            }
        }
        for (id, (m, via)) in &dirt.revised {
            if dirt.created.contains_key(id) {
                continue;
            }
            if self.graph.requirements.contains_key(id) {
                batch.push(*m, CHANGE_REQ_REVISED, id, via, serde_json::Value::Null);
            } else if self.graph.criteria.contains_key(id) {
                batch.push(*m, CHANGE_CRIT_REVISED, id, via, serde_json::Value::Null);
            }
        }
        for (id, m) in &dirt.deleted {
            let kind = match id_kind(id) {
                "requirement" => CHANGE_REQ_DELETED,
                "criterion" => CHANGE_CRIT_DELETED,
                "entity" => CHANGE_ENTITY_DELETED,
                _ => continue,
            };
            batch.push(*m, kind, id, "fields", serde_json::Value::Null);
        }
        // Instances: an instance touched (via the instance's own change), or the type
        // of one changed, which reaches the instance through the type's attributes.
        // Mirrors docs/compiler/goals/conform-instance.md#created-when.
        let types = crate::derive::instance_types(self);
        for (id, (m, via)) in &dirt.entities {
            if types.contains_key(id) {
                batch.push(*m, CHANGE_INSTANCE, id, via, serde_json::Value::Null);
            }
            for (inst, ty) in &types {
                if ty == id {
                    batch.push(
                        *m,
                        CHANGE_INSTANCE,
                        inst,
                        "attributes",
                        serde_json::json!({ "type": ty }),
                    );
                }
            }
        }
        for (id, m) in &dirt.named_reqs {
            if let Some(r) = self.graph.requirements.get(id) {
                if r.entities.len() >= 2 && r.edges.is_empty() {
                    batch.push(
                        *m,
                        CHANGE_EDGES_MISSING,
                        id,
                        "edges",
                        serde_json::Value::Null,
                    );
                }
            }
        }
        for (id, (m, kind)) in &dirt.provenance_pending {
            if self.node_exists(id) {
                batch.push(
                    *m,
                    CHANGE_PROVENANCE_PENDING,
                    id,
                    "provenance",
                    serde_json::json!({ "provenance": kind }),
                );
            }
        }
        // The commit that lands a derived or decreed fact files its ratification
        // proposal, mechanically: one `ratification-pending` diagnostic whose prompt
        // the blocked `ratify` goal surfaces. A fact whose proposal is already open
        // (a decree path staged one in this changeset, a prior commit filed one)
        // keeps it. The sentence follows the composition rules: a requirement's
        // `statement` verbatim, an entity's name and `definition` as one sentence.
        // Mirrors docs/consumers/docsgen.md#ratification-proposals.
        let pending: Vec<(String, usize)> = dirt
            .provenance_pending
            .iter()
            .map(|(id, (m, _))| (id.clone(), *m))
            .collect();
        for (id, m) in pending {
            if !self.node_exists(&id) {
                continue;
            }
            let open = self.graph.diagnostics.values().any(|d| {
                d.lifecycle == "open"
                    && d.rule == "ratification-pending"
                    && d.subjects.iter().any(|s| s == &id)
            });
            if open {
                continue;
            }
            let (sentence, prov, entities) = if let Some(r) = self.graph.requirements.get(&id) {
                (
                    r.statement.clone(),
                    r.provenance.clone(),
                    r.entities.clone(),
                )
            } else if let Some(e) = self.graph.entities.get(&id) {
                let sentence = match e.definition.as_deref() {
                    Some(d) => format!("{}: {}", e.name, d),
                    None => e.name.clone(),
                };
                (
                    sentence,
                    e.provenance.clone(),
                    e.parent.clone().into_iter().collect(),
                )
            } else if let Some(c) = self.graph.criteria.get(&id) {
                // The sentence lands under the owning requirement's section
                // (docs/compiler/model/criterion.md#lifecycle).
                (
                    c.statement.clone(),
                    c.provenance.clone(),
                    vec![c.requirement.clone()],
                )
            } else {
                continue;
            };
            let Some(prov) = prov else {
                continue;
            };
            let mut diagnostic =
                self.ratification_proposal(&id, &sentence, &prov, None, &entities, None);
            diagnostic.created = Some(build.clone());
            diagnostic.updated = Some(build.clone());
            let did = self.mint_diag_id(
                "ratification-pending",
                &diagnostic.subjects,
                &BTreeSet::new(),
            );
            dirt.prompt(&did, m, "ratification");
            applied.push(Op::ReportDiagnostic {
                id: did.clone(),
                diagnostic: diagnostic.clone(),
            });
            self.graph.diagnostics.insert(did, diagnostic);
        }
        applied.extend(self.combine_criterion_proposals(&build));
        for (id, (m, via)) in &dirt.prompts {
            batch.push(
                *m,
                CHANGE_PROMPT_UNANSWERED,
                id,
                via,
                serde_json::Value::Null,
            );
        }
        for (section, anchor, m) in &dirt.stale_anchors {
            self.push_stale_anchor(&mut batch, *m, section, anchor);
        }

        // A decided proposal leaves its document's alignment block, and so does one whose
        // source this commit took away; an emptied block goes. A resolved place-anchors
        // goal clears its document's block outright.
        let decided: Vec<(String, String, String)> = applied
            .iter()
            .filter_map(|o| match o {
                Op::PlaceAnchor { id, from, .. } | Op::OrphanAnchor { id, from } => Some((
                    id.clone(),
                    format!("{}#{}", from.doc, from.section),
                    from.quote.clone(),
                )),
                _ => None,
            })
            .collect();
        for b in self.status.alignment.iter_mut() {
            b.proposals.retain(|p| {
                !decided.iter().any(|(id, from, quote)| {
                    *id == p.anchor && *from == p.from && *quote == p.quote
                })
            });
        }
        self.settle_placements();
        let resolved_targets: Vec<(&str, &str)> = commit
            .resolved
            .iter()
            .filter_map(|r| {
                r.goal
                    .strip_prefix("g:")
                    .and_then(|rest| rest.split_once(':'))
            })
            .collect();
        for (kind, target) in &resolved_targets {
            if *kind == "place-anchors" {
                self.status.alignment.retain(|b| b.doc != *target);
            }
        }
        // The reconcile gate checks each owed source against the owning section.
        // Keep the remaining flags even if another section updated the same id.
        self.status.reevaluate_sources = std::mem::take(&mut self.status.reevaluate_sources)
            .into_iter()
            .filter(|entry| {
                let src = &entry.source;
                self.graph
                    .requirements
                    .get(&entry.requirement)
                    .is_some_and(|req| req.sources.contains(src))
                    && !resolved_targets.iter().any(|(kind, target)| {
                        *kind == "reconcile-section"
                            && (*target == src.doc
                                || *target
                                    == format!(
                                        "{}#{}",
                                        src.doc,
                                        crate::goals::owning_section(self, &src.doc, &src.section)
                                    ))
                    })
            })
            .collect();

        self.status.generation = generation;
        if commit.kind == "session" {
            self.status.spent.sessions += 1;
        }
        self.status.spent.rounds += commit.rounds as u64;
        self.status.spent.tokens += commit.tokens.unwrap_or(0);
        // Authored revisions invalidate even unranked decisions. A merge reuses
        // matching judgments of the survivor. Earlier work cannot settle an
        // endpoint revised in this commit.
        // Mirrors docs/compiler/graph.md#change-records.
        let revised = |id: &str| dirt.revised.get(id).is_some_and(|(_, via)| *via != "merge");
        self.decisions
            .pairs
            .retain(|_, decision| !decision.statements.keys().any(|id| revised(id)));
        for record in &mut self.status.changes {
            if matches!(
                record.kind.as_str(),
                CHANGE_REQ_CREATED | CHANGE_REQ_REVISED
            ) {
                if let Some(judged) = record
                    .detail
                    .get_mut("judged")
                    .and_then(|v| v.as_array_mut())
                {
                    judged.retain(|id| !id.as_str().is_some_and(revised));
                }
            }
        }
        let review_base = commit
            .base
            .as_deref()
            .filter(|_| commit.rebased_from.is_some());
        self.mark_pairs_judged(&commit.resolved, |id| {
            revised(id)
                || dirt.created.contains_key(id)
                || review_base.is_some_and(|base| {
                    let reviewed = base.graph.requirements.get(id);
                    let current = before.graph.requirements.get(id);
                    !reviewed.zip(current).is_some_and(|(reviewed, current)| {
                        normalize_statement(&reviewed.statement)
                            == normalize_statement(&current.statement)
                    })
                })
        });
        self.settle_lookalikes(&commit.resolved, generation, &mut batch);
        self.prune_records();
        let changes = self.commit_records(batch);
        if let Some(progress) = &commit.progress {
            self.status.changes.retain(|c| {
                !progress.clear_records.contains(&c.id)
                    || matches!(c.kind.as_str(), CHANGE_REQ_CREATED | CHANGE_REQ_REVISED)
            });
            self.status
                .failed
                .retain(|f| !progress.failed.iter().any(|new| new.goal.id == f.goal.id));
            self.status.failed.extend(progress.failed.iter().cloned());
            self.status
                .parked
                .retain(|p| !progress.finished.contains(&p.goal.id));
        }
        self.mark_answered_pairs_judged(&applied);
        // What the commit deleted stays known while something names it, and a node
        // that came back drops its tombstone at the save below.
        // Mirrors docs/compiler/graph.md#tombstones.
        self.bury(&before.graph, &reasons_of(&applied), commit.policy);
        let revived: Vec<String> = self
            .tombstones
            .keys()
            .filter(|id| self.holds_node(id))
            .cloned()
            .collect();
        let mut mutations: Vec<serde_json::Value> = applied
            .iter()
            .map(|o| serde_json::to_value(o).unwrap_or_default())
            .collect();
        // A mutation that decreed over a quoted value carries the prior value and
        // source it replaced; one that moved a parent carries the prior parent.
        // Mirrors docs/compiler/graph.md#journal.
        for (i, extra) in annotations {
            let (Some(mv), Some(fields)) = (mutations.get_mut(i), extra.as_object()) else {
                continue;
            };
            for (k, v) in fields {
                mv[k] = v.clone();
            }
        }
        let (field_changes, overwrites) = self.audit_fields(&before_fields, commit);
        super::rebase::mark_unchanged(&mut mutations, &field_changes);
        self.overwrite_diagnostics(&overwrites, generation);
        let mut entry = self.journal_entry(&build, commit, mutations);
        entry.work_id = commit.work_id.clone();
        entry.actor = commit.actor.clone();
        let moved = doc_sync.entries.iter().flat_map(|synced| &synced.mutations);
        let wrote = (field_changes.iter().map(|change| &change["node"]))
            .chain(moved.map(|mutation| &mutation["anchor"]))
            .filter_map(|id| id.as_str().map(str::to_string))
            .collect();
        entry.field_changes = field_changes;
        entry.overwrites = overwrites;
        let publication = crate::sys::CheckpointTrace::phase("publication");
        let _commit_marker = CommitMarker::begin(&self.out);
        if commit.work_id.is_some() {
            if let Err(error) = self.prepare_redo(&entry, &doc_sync) {
                *self = recovery_before;
                return CommitReport {
                    skipped: vec![format!("commit recovery could not be persisted: {error}")],
                    generation: self.status.generation,
                    ..Default::default()
                };
            }
        }
        for synced in &doc_sync.entries {
            self.write_journal(synced);
        }
        self.write_journal(&entry);
        if let Err(error) = self.persist_retiring_sources(&doc_sync.retired_sources) {
            return CommitReport {
                skipped: vec![error],
                generation: read_generation(&self.out),
                ..Default::default()
            };
        }
        let mut read_back = None;
        if commit.work_id.is_some() {
            let _verify = crate::sys::CheckpointTrace::phase("publication_verify");
            match self.verify_publication() {
                Ok(store) => read_back = Some(Box::new(store)),
                Err(error) => {
                    return CommitReport {
                        skipped: vec![format!("commit-recovery-pending: {error}")],
                        generation,
                        ..Default::default()
                    };
                }
            }
        }
        if commit.work_id.is_some() && read_generation(&self.out) == generation {
            crate::vfs::remove_file(super::recovery::redo_path(&self.out)).ok();
        }
        drop(_commit_marker);
        drop(publication);
        // The renderer redraws the views the commit touched; a view whose emitted
        // `.puml` matches the file on disk is skipped.
        // Mirrors docs/compiler/diagrams.md#rendering.
        crate::render::render_all(self, &self.out);
        // The sweep runs at every commit, whichever path committed: a session's
        // done, a decree, a dual write, a ratification, an answer, a triage. It
        // lands behind this commit's entry under the same lock, as entries of its
        // own when it did anything. Mirrors docs/compiler/graph.md#changesets.
        let kept = if open {
            self.not_emptied_since(&before.graph)
        } else {
            BTreeSet::new()
        };
        let part: Option<BTreeSet<String>> =
            about.map(|about| about.union(&doc_sync.took_in.sections).cloned().collect());
        let swept = self.sweep_locked(&kept, part.as_ref());
        // The copies a revert restores, taken after the sweep so they cover it.
        // Mirrors docs/compiler/follow-ups.md#undo.
        if open {
            self.keep_undo(before, &pending_before, generation, commit, &applied);
        }
        if doc_sync.entries.is_empty() && finishes_requested_work(commit) {
            crate::control::carry_generate(
                &self.out,
                recovery_before.status.generation,
                self.status.generation,
            );
        }
        CommitReport {
            applied: applied.len(),
            skipped,
            revived,
            generation,
            changes,
            touched_entities: dirt.entities.keys().cloned().collect(),
            changed_requirements: dirt
                .created
                .keys()
                .chain(dirt.revised.keys())
                .cloned()
                .collect(),
            read_back: read_back.filter(|_| swept.is_empty()),
            swept,
            took_in: doc_sync.took_in,
            wrote,
        }
    }
}

// Whether a commit finishes criteria and ledger goals and nothing else.
// Mirrors docs/compiler/control-plane.md#modes-and-releases.
fn finishes_requested_work(commit: &Commit) -> bool {
    let failed = commit.progress.iter().flat_map(|p| &p.failed);
    let mut goals = commit
        .resolved
        .iter()
        .map(|r| r.goal.as_str())
        .chain(failed.map(|f| f.goal.id.as_str()))
        .peekable();
    goals.peek().is_some()
        && goals.all(|id| {
            crate::goals::parse_goal_id(id).is_some_and(|(kind, _)| crate::board::on_request(kind))
        })
}
