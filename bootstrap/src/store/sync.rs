// Document sync: hashing parsed documents against the stored records, alignment,
// and stale anchors. Mirrors docs/compiler/alignment.md.
use super::followers::Stood;
use super::intake::TookIn;
use super::*;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct DocSync {
    pub entries: Vec<JournalEntry>,
    // Exact paths removed from the committed document roster during intake.
    pub retired_sources: Vec<String>,
    // What changed of the records, for the report of the commit.
    #[serde(skip)]
    pub took_in: TookIn,
}

// Take the placements of the facts that stood outside a scope out of the blocks.
fn set_aside(
    blocks: &mut Vec<DocAlignment>,
    scope: &BTreeSet<crate::align::Full>,
) -> Vec<DocAlignment> {
    let inside = |p: &AnchorProposal| {
        let from = split_section_ref(&p.from);
        from.is_some_and(|(doc, at)| scope.contains(&crate::align::Full::new(&doc, &at)))
    };
    let mut aside = Vec::new();
    for block in blocks.iter_mut() {
        let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut block.proposals)
            .into_iter()
            .partition(inside);
        block.proposals = mine;
        if !others.is_empty() {
            aside.push(DocAlignment {
                proposals: others,
                ..block.clone()
            });
        }
    }
    blocks.retain(|block| !block.proposals.is_empty());
    aside
}

// Put such a block back beside what the scope left of it.
fn put_back(blocks: &mut Vec<DocAlignment>, block: DocAlignment) {
    let Some(mine) = blocks.iter_mut().find(|b| b.doc == block.doc) else {
        blocks.push(block);
        return;
    };
    mine.proposals.extend(block.proposals);
    for op in block.changes {
        if !mine.changes.contains(&op) {
            mine.changes.push(op);
        }
    }
}

impl Store {
    // An anchor-stale record on a section, its anchors merged with any earlier record
    // on the same section.
    pub(super) fn push_stale_anchor(
        &self,
        batch: &mut RecordBatch,
        mutation: usize,
        section: &str,
        anchor: &str,
    ) {
        let mut anchors: Vec<String> = self
            .status
            .changes
            .iter()
            .filter(|c| c.kind == CHANGE_ANCHOR_STALE && c.subject == section)
            .flat_map(|c| c.detail["anchors"].as_array().cloned().unwrap_or_default())
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        if !anchors.contains(&anchor.to_string()) {
            anchors.push(anchor.to_string());
        }
        anchors.sort();
        if let Some(existing) = batch
            .records
            .iter_mut()
            .find(|c| c.kind == CHANGE_ANCHOR_STALE && c.subject == section)
        {
            let mut merged: Vec<String> = existing.detail["anchors"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            for a in anchors {
                if !merged.contains(&a) {
                    merged.push(a);
                }
            }
            merged.sort();
            existing.detail = serde_json::json!({ "anchors": merged });
            return;
        }
        batch.push(
            mutation,
            CHANGE_ANCHOR_STALE,
            section,
            "quote",
            serde_json::json!({ "anchors": anchors }),
        );
    }

    // Bring the stored document records in line with a fresh parse. Returns the dirty work.
    // Alignment matches the trees (docs/compiler/alignment.md): exact moves rewrite
    // anchored references mechanically and are not dirty; every other relocation is a
    // proposal persisted for the place-anchors session; an anchor with no candidate is
    // stale. Coverage carries over only for sections that are unchanged, exactly moved, or
    // that only lost sentences to others. A save
    // that dirtied sections journals an `edit` entry of its own; the moves and proposals
    // journal an `align` entry. Both write their change records.
    // Mirrors docs/compiler/reconciler.md#dirty-set.
    pub fn sync_docs(&mut self, parsed: &crate::reconcile::ParsedDocs) -> Vec<DirtyDoc> {
        self.sync_docs_inner(parsed, None, true, None)
    }

    // Either of the two for the sections a write is about, and the ones they exchanged
    // something with. The others stay as the store has them.
    // Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
    pub(crate) fn sync_part(
        &mut self,
        parsed: &crate::reconcile::ParsedDocs,
        about: Option<&BTreeSet<String>>,
        persist: bool,
    ) -> TookIn {
        let mut sync = DocSync::default();
        self.sync_docs_inner(parsed, about, persist, Some(&mut sync));
        sync.took_in
    }

    // The same alignment without a write: the section trees, the dirty set, the
    // alignment blocks, and the records land in memory and the `edit` and `align`
    // entries are minted but never written, so a read-only consumer (status, preview,
    // the compile release, monitor, the GUI board) derives from the documents as they
    // stand while the entries stay a build's to write (the generate release writes
    // them, since it approves a generation number: control.rs).
    // Mirrors docs/compiler/reconciler.md#goal-derivation.
    pub fn sync_docs_in_memory(&mut self, parsed: &crate::reconcile::ParsedDocs) -> Vec<DirtyDoc> {
        self.sync_docs_inner(parsed, None, false, None)
    }

    // Whether the store has the documents as they are, so taking them in changes nothing.
    pub(crate) fn holds(&self, parsed: &crate::reconcile::ParsedDocs) -> bool {
        let inputs = self.decisions.inputs.keys();
        self.changed_docs(parsed).is_empty() && inputs.into_iter().all(|d| parsed.contains_key(d))
    }

    // Defer alignment persistence until the enclosing graph transaction succeeds.
    pub(super) fn sync_docs_for_commit(
        &mut self,
        parsed: &crate::reconcile::ParsedDocs,
        about: Option<&BTreeSet<String>>,
    ) -> DocSync {
        let mut sync = DocSync::default();
        self.sync_docs_inner(parsed, about, false, Some(&mut sync));
        sync
    }

    fn sync_docs_inner(
        &mut self,
        parsed: &crate::reconcile::ParsedDocs,
        about: Option<&BTreeSet<String>>,
        persist: bool,
        pending: Option<&mut DocSync>,
    ) -> Vec<DirtyDoc> {
        use crate::align::Full;
        // Persisting alignment is a write like a commit: under the lock, against the
        // generation it loaded. Mirrors docs/compiler/graph.md#concurrency.
        let _flock = persist.then(|| FileLock::acquire(&self.out));
        let persist = persist && self.refuse("align").is_none();
        if about.is_none() {
            let inputs = &mut self.decisions.inputs;
            inputs.retain(|doc, _| parsed.contains_key(doc));
        }
        let mut entries: Vec<JournalEntry> = Vec::new();
        let mut removed_docs: Vec<String> = Vec::new();
        // For a part, the documents count as if nothing else had changed in them. The rest
        // waits. Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
        let part = about.map(|about| self.part_of(parsed, about));
        let parsed = match &part {
            Some(Some(part)) => &part.docs,
            Some(None) => return self.reevaluate_items(Vec::new()),
            None => parsed,
        };
        let changed = self.changed_docs(parsed);
        let mut out = Vec::new();
        if changed.is_empty() {
            return self.reevaluate_items(out);
        }
        let took_in = match &part {
            Some(Some(part)) => part.took_in.clone(),
            _ if pending.is_some() => self.takes_in(parsed, &changed),
            _ => TookIn::default(),
        };
        let mut plan = crate::align::align(&self.docs, parsed, &self.graph, &self.align);
        let held: BTreeSet<_> = self
            .status
            .alignment
            .iter()
            .flat_map(|block| &block.proposals)
            .map(|p| (p.anchor.clone(), p.from.clone(), p.quote.clone()))
            .collect();
        // The placements of the other facts stay as they are.
        let aside = match &part {
            Some(Some(part)) => set_aside(&mut self.status.alignment, &part.reached),
            _ => Vec::new(),
        };
        let refreshed = crate::align::refresh_pending(
            &self.status.alignment,
            &self.docs,
            parsed,
            &self.graph,
            &plan.ops,
        );
        plan.proposals
            .retain(|p| !held.contains(&(p.anchor.clone(), p.from.clone(), p.quote.clone())));
        plan.proposals.extend(refreshed.proposals);
        let history = refreshed.history;
        let changed_proposals: Vec<_> = plan
            .proposals
            .iter()
            .filter(|p| {
                !self
                    .status
                    .alignment
                    .iter()
                    .any(|block| block.proposals.contains(p))
            })
            .collect();

        // Exact moves apply now: references follow, coverage follows.
        let mut marks: BTreeMap<Full, Coverage> = BTreeMap::new();
        for (from, to) in &plan.exact_moves {
            if let Some(c) = self
                .docs
                .get(&from.doc)
                .and_then(|r| r.coverage.get(&from.section))
            {
                marks.insert(to.clone(), c.clone());
            }
        }
        // A rename carries its anchors the same way and its coverage not at all: the
        // section is dirty as an edit and the session that reads the new heading marks
        // it again. So does a section carried to a new place, except for the anchors a
        // placement decides. Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
        let mut asked = held;
        let proposals = plan.proposals.iter();
        asked.extend(proposals.map(|p| (p.anchor.clone(), p.from.clone(), p.quote.clone())));
        plan.placed
            .retain(|a| !asked.contains(&(a.id.clone(), a.from.render(), a.quote.clone())));
        // The earlier questions that this edit leaves with one answer.
        let mut answered = Stood::new();
        for a in refreshed.placed {
            asked.remove(&(a.id.clone(), a.from.render(), a.quote.clone()));
            if let Some(r) = self.graph.requirements.get(&a.id) {
                let said = (r.statement.clone(), r.sources.clone());
                answered.entry(a.id.clone()).or_insert(said);
            }
            plan.placed.push(a);
        }
        self.follow_sections(&plan, &asked);
        let dirtied = || plan.renames.iter().chain(&plan.carried);
        // The requirements whose sentence moved, by the section that has it now and by the
        // one that had it, where that one stands now.
        // Mirrors docs/compiler/goals/reconcile-section.md#created-when.
        let mut moved_here: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
        let mut moved_away: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
        for a in &plan.placed {
            if self.graph.requirements.contains_key(&a.id) {
                // One in other words is stale where it stands now, and is named as that.
                if !a.reworded {
                    let came = serde_json::json!({"anchor": a.id, "from": a.from.render()});
                    moved_here.entry(a.to.render()).or_default().push(came);
                }
                let home = dirtied().find(|(from, _)| *from == a.from);
                let home = home.map_or(&a.from, |(_, to)| to);
                let went = serde_json::json!({"anchor": a.id, "to": a.to.render()});
                moved_away.entry(home.render()).or_default().push(went);
            }
        }
        // What each of them said before and how it was marked, for the diff its reader sees.
        let was: BTreeMap<&Full, (Section, Option<Coverage>)> = dirtied()
            .filter_map(|(from, to)| {
                let rec = self.docs.get(&from.doc)?;
                let said = rec.sections.get(&from.section)?.clone();
                Some((to, (said, rec.coverage.get(&from.section).cloned())))
            })
            .collect();
        let moved_from: BTreeSet<&Full> = (plan.exact_moves.iter())
            .chain(dirtied())
            .map(|(f, _)| f)
            .collect();
        let moved_to: BTreeSet<&Full> = plan.exact_moves.iter().map(|(_, t)| t).collect();
        // Anchors the model will place are not stale: keyed by id plus old location,
        // since an entity can hold several mentions.
        let proposed: BTreeSet<(String, String)> = plan
            .proposals
            .iter()
            .map(|p| (p.anchor.clone(), p.from.clone()))
            .collect();
        let is_proposed = |id: &str, at: &Full| proposed.contains(&(id.to_string(), at.render()));
        // An entity whose mentions in a section all coincide with requirement sources
        // there follows those requirements (placed with them, or pruned by the sweep
        // when they go); it is no anchor of its own.
        let derived_only = |id: &str, at: &Full| -> bool {
            let Some(e) = self.graph.entities.get(id) else {
                return false;
            };
            let sources: Vec<&SourceRef> = self
                .graph
                .requirements
                .values()
                .flat_map(|r| r.sources.iter())
                .filter(|s| s.doc == at.doc && s.section == at.section)
                .collect();
            e.mentions
                .iter()
                .filter(|m| m.doc == at.doc && m.section == at.section)
                .all(|m| sources.contains(&m))
        };
        let covered = |id: &str, at: &Full| {
            is_proposed(id, at) || (id.starts_with("ent:") && derived_only(id, at))
        };

        // (section reference, anchor id): what the edit left stale, for the records.
        let mut stale_at: Vec<(String, String)> = Vec::new();
        let mut removed_refs: Vec<String> = Vec::new();
        let mut dirty_refs: Vec<String> = Vec::new();
        // The line diff each dirtied section carries in its record, against its stored
        // body. Mirrors docs/compiler/goals/reconcile-section.md#created-when.
        let mut dirty_detail: BTreeMap<String, serde_json::Value> = BTreeMap::new();

        // Documents that disappeared from the project entirely.
        let gone: Vec<String> = self
            .docs
            .keys()
            .filter(|d| !parsed.contains_key(*d) && changed.contains(*d))
            .cloned()
            .collect();
        for doc in gone {
            let mut stale: Vec<String> = Vec::new();
            if let Some(rec) = self.docs.get(&doc) {
                for r in rec.sections.keys() {
                    let at = Full::new(&doc, r);
                    if moved_from.contains(&at) {
                        continue;
                    }
                    removed_refs.push(at.render());
                    for a in self
                        .anchors_in_doc(&doc, Some(r))
                        .into_iter()
                        .filter(|a| !covered(a, &at))
                    {
                        stale_at.push((at.render(), a.clone()));
                        stale.push(a);
                    }
                }
            }
            self.docs.remove(&doc);
            removed_docs.push(doc.clone());
            stale.sort();
            stale.dedup();
            if !stale.is_empty() {
                out.push(DirtyDoc {
                    doc,
                    dirty_sections: Vec::new(),
                    stale_anchors: stale,
                });
            }
        }
        for (doc, (content_hash, sections)) in parsed {
            if !changed.contains(doc) {
                continue;
            }
            let old = self.docs.get(doc).cloned().unwrap_or_default();
            // Dirty: new or changed sections (an unchanged or exactly moved one is neither),
            // but for those that only lost sentences to others.
            let (read, mut dirty): (Vec<String>, Vec<String>) = sections
                .keys()
                .filter(|r| {
                    let at = Full::new(doc, r);
                    !plan.unchanged.contains(&at) && !moved_to.contains(&at)
                })
                .cloned()
                .partition(|r| self.stays_read(&plan, &old, &Full::new(doc, r), &sections[r]));
            // Removed: old sections gone from the new parse (excluding exact moves).
            let removed: Vec<String> = old
                .sections
                .keys()
                .filter(|r| !sections.contains_key(*r) && !moved_from.contains(&Full::new(doc, r)))
                .cloned()
                .collect();
            let mut stale = Vec::new();
            for r in &removed {
                let at = Full::new(doc, r);
                removed_refs.push(at.render());
                for a in self
                    .anchors_in_doc(doc, Some(r))
                    .into_iter()
                    .filter(|a| !covered(a, &at))
                {
                    stale_at.push((at.render(), a.clone()));
                    stale.push(a);
                }
            }
            // Also stale: anchors whose section changed and whose quote no longer
            // locates, requirement sources and entity mentions alike.
            for r in &dirty {
                let at = Full::new(doc, r);
                dirty_refs.push(at.render());
                let Some(sec) = sections.get(r) else { continue };
                let prev = old.sections.get(r).map(|s| (s, old.coverage.get(r)));
                let prev = prev.or_else(|| was.get(&at).map(|(s, mark)| (s, mark.as_ref())));
                if let Some((prev, mark)) = prev {
                    let mut detail = section_diff_detail(prev, &sec.raw);
                    if let Some(mark) = mark {
                        detail["wasMarked"] = serde_json::json!(mark.state);
                    }
                    dirty_detail.insert(at.render(), detail);
                }
                for a in self.anchors_in_doc(doc, Some(r)) {
                    if covered(&a, &at) {
                        continue;
                    }
                    let quoted = self.graph.quotes_of(&a).iter();
                    let mut here = quoted.filter(|s| &s.doc == doc && s.section == *r);
                    if !here.all(|s| text_contains(&sec.raw, &s.quote)) {
                        stale_at.push((at.render(), a.clone()));
                        stale.push(a);
                    }
                }
            }
            stale.sort();
            stale.dedup();

            // Carry coverage for the sections that stay read and exact-move targets.
            let mut coverage = BTreeMap::new();
            for (r, c) in &old.coverage {
                if plan.unchanged.contains(&Full::new(doc, r)) || read.contains(r) {
                    coverage.insert(r.clone(), c.clone());
                }
            }
            for (to, c) in &marks {
                if &to.doc == doc {
                    coverage.insert(to.section.clone(), c.clone());
                }
            }
            self.docs.insert(
                doc.clone(),
                DocRecord {
                    content_hash: content_hash.clone(),
                    sections: sections.clone(),
                    coverage,
                },
            );
            if !dirty.is_empty() || !stale.is_empty() {
                dirty.sort();
                out.push(DirtyDoc {
                    doc: doc.clone(),
                    dirty_sections: dirty,
                    stale_anchors: stale,
                });
            }
        }

        self.follow_requirements(&answered, &[], None);

        // Repartition the fresh and replanned proposals by current best destination.
        let mut blocks: BTreeMap<String, Vec<AnchorProposal>> = BTreeMap::new();
        for p in &plan.proposals {
            blocks
                .entry(crate::align::target_doc(p))
                .or_default()
                .push(p.clone());
        }
        let previous: BTreeMap<_, _> = std::mem::take(&mut self.status.alignment)
            .into_iter()
            .map(|block| (block.doc.clone(), block))
            .collect();
        for (doc, proposals) in blocks {
            let origin = |op: &SectionOp| proposals.iter().any(|p| op.from.contains(&p.from));
            let mut changes: Vec<SectionOp> =
                history.iter().filter(|op| origin(op)).cloned().collect();
            if let Some(old) = previous.get(&doc).filter(|old| {
                !changed.contains(&doc)
                    && old.proposals == proposals
                    && changes.iter().all(|op| old.changes.contains(op))
            }) {
                self.status.alignment.push(old.clone());
                continue;
            }
            let touches = |r: &str| split_section_ref(r).map(|(d, _)| d == doc).unwrap_or(false);
            for op in plan
                .ops
                .iter()
                .filter(|op| origin(op) || op.from.iter().chain(op.to.iter()).any(|r| touches(r)))
            {
                if !changes.contains(op) {
                    changes.push(op.clone());
                }
            }
            self.status.alignment.push(DocAlignment {
                doc,
                changes,
                proposals,
            });
        }
        let asks: BTreeSet<String> = self
            .status
            .alignment
            .iter()
            .map(|b| b.doc.clone())
            .collect();
        for block in aside {
            put_back(&mut self.status.alignment, block);
        }
        self.status.alignment.sort_by(|a, b| a.doc.cmp(&b.doc));

        // The human save is a generation of its own: one mutation per dirtied or removed
        // section, with the section records. Mirrors docs/compiler/graph.md#journal.
        dirty_refs.sort();
        dirty_refs.dedup();
        removed_refs.sort();
        removed_refs.dedup();
        if !dirty_refs.is_empty() || !removed_refs.is_empty() {
            self.status.generation += 1;
            let generation = self.status.generation;
            let build = format!("g{}", generation);
            let mut batch = RecordBatch::new(generation);
            let mut mutations = Vec::new();
            for (i, full) in dirty_refs.iter().chain(removed_refs.iter()).enumerate() {
                let removed = i >= dirty_refs.len();
                let (doc, section) = split_section_ref(full).unwrap_or_default();
                let kind = if removed {
                    CHANGE_SECTION_REMOVED
                } else {
                    CHANGE_SECTION_DIRTY
                };
                mutations.push(serde_json::json!({"op": kind, "doc": doc, "section": section}));
                let mut detail = serde_json::json!({"doc": doc, "section": section});
                if let Some(serde_json::Value::Object(diff)) = dirty_detail.get(full) {
                    for (k, v) in diff {
                        detail[k] = v.clone();
                    }
                }
                for (list, moved) in [("movedHere", &moved_here), ("movedAway", &moved_away)] {
                    if let Some(moved) = moved.get(full).filter(|_| !removed) {
                        detail[list] = serde_json::json!(moved);
                    }
                }
                batch.push(i + 1, kind, full, "section", detail);
            }
            let mut entry = self.journal_entry(&build, &Commit::store("edit"), mutations);
            entry.dirtied = dirty_refs
                .iter()
                .chain(removed_refs.iter())
                .cloned()
                .collect();
            entries.push(entry);
            self.commit_records(batch);
        }

        // Mechanical moves and renames, the sentences that moved, and the proposals left
        // pending: one align entry per build.
        let moves = (plan.exact_moves.iter().map(|m| ("move", m)))
            .chain(plan.renames.iter().map(|m| ("rename", m)))
            .chain(plan.carried.iter().map(|m| ("move", m)));
        let mut mutations: Vec<serde_json::Value> = moves
            .map(|(op, (from, to))| {
                serde_json::json!({"op": op, "from": from.render(), "to": to.render()})
            })
            .chain(plan.placed.iter().map(|a| {
                serde_json::json!({"op": "move", "anchor": a.id, "from": a.from.render(),
                    "to": a.to.render()})
            }))
            .collect();
        if !mutations.is_empty() || !changed_proposals.is_empty() {
            self.status.generation += 1;
            let build = format!("g{}", self.status.generation);
            mutations.extend(changed_proposals.iter().map(|p| {
                serde_json::json!({"op": "propose", "anchor": p.anchor, "from": p.from,
                    "candidates": p.candidates.iter().map(|c| c.section.clone()).collect::<Vec<_>>()})
            }));
            let entry = self.journal_entry(&build, &Commit::store("align"), mutations);
            entries.push(entry);
        }
        // Stale anchors and pending proposals, under the last generation written. That
        // generation may already hold records (the edit batch above, or an earlier
        // commit's), so the batch numbers after them.
        let generation = self.status.generation;
        let mut batch = RecordBatch::after(generation, &self.status.changes);
        for (section, anchor) in &stale_at {
            self.push_stale_anchor(&mut batch, 0, section, anchor);
        }
        for b in self
            .status
            .alignment
            .iter()
            .filter(|b| asks.contains(&b.doc))
        {
            let anchors: BTreeSet<String> = b.proposals.iter().map(|p| p.anchor.clone()).collect();
            batch.push(
                0,
                CHANGE_ALIGNMENT_PENDING,
                &b.doc,
                "alignment",
                serde_json::json!({ "proposals": anchors }),
            );
        }
        self.commit_records(batch);
        self.prune_records();
        if persist {
            let _marker = CommitMarker::begin(&self.out);
            for entry in &entries {
                self.write_journal(entry);
            }
            // Persist the synced records so context reads see the new sections.
            if let Err(error) = self.persist_retiring_sources(&removed_docs) {
                eprintln!("[jazyk] error: {error}");
            }
        }
        if let Some(pending) = pending {
            pending.entries = entries;
            pending.retired_sources = removed_docs;
            pending.took_in = took_in;
        }
        self.reevaluate_items(out)
    }

    // Whether an edited section has nothing new to read: it only lost sentences to other
    // sections, every quote in it still locates, and its mark is true of what is left.
    // Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
    fn stays_read(
        &self,
        plan: &crate::align::AlignPlan,
        old: &DocRecord,
        at: &crate::align::Full,
        now: &Section,
    ) -> bool {
        let mark = old.coverage.get(&at.section);
        let Some(mark) = mark.filter(|_| plan.thinned.contains_key(at)) else {
            return false;
        };
        let place = at.render();
        let quotes = crate::align::quotes_at(&self.graph, at);
        let evidence = |id: &str| id.starts_with("req:") || id.starts_with("crit:");
        !plan.proposals.iter().any(|p| p.from == place)
            && quotes.iter().all(|(_, q)| text_contains(&now.raw, q))
            && (mark.state != "covered" || quotes.iter().any(|(id, _)| evidence(id)))
    }

    // Anchors a place-anchors session flagged for re-evaluation ride on their document's
    // reconcile item as stale anchors, their section dirty, whether or not the document
    // changed this build. Mirrors docs/compiler/reconciler.md#dirty-set.
    fn reevaluate_items(&self, mut out: Vec<DirtyDoc>) -> Vec<DirtyDoc> {
        for doc in self.docs.keys() {
            let (stale, sections) = self.stale_extras(doc);
            if stale.is_empty() {
                continue;
            }
            let item = match out.iter_mut().find(|d| &d.doc == doc) {
                Some(d) => d,
                None => {
                    out.push(DirtyDoc {
                        doc: doc.clone(),
                        dirty_sections: Vec::new(),
                        stale_anchors: Vec::new(),
                    });
                    out.last_mut().unwrap()
                }
            };
            for a in stale {
                if !item.stale_anchors.contains(&a) {
                    item.stale_anchors.push(a);
                }
            }
            for sec in sections {
                if !item.dirty_sections.contains(&sec) {
                    item.dirty_sections.push(sec);
                }
            }
            item.dirty_sections.sort();
        }
        out
    }

    pub fn source_needs_reevaluation(&self, requirement: &str, source: &SourceRef) -> bool {
        self.status.reevaluate.iter().any(|id| id == requirement)
            || self
                .status
                .reevaluate_sources
                .iter()
                .any(|entry| entry.requirement == requirement && entry.source == *source)
    }

    // Legacy entries give no source identity. Carry each existing source forward
    // so one section's completion cannot clear, or later recreate, the others.
    pub(super) fn scope_legacy_reevaluation(&mut self) {
        for id in std::mem::take(&mut self.status.reevaluate) {
            if let Some(requirement) = self.graph.requirements.get(&id) {
                for source in &requirement.sources {
                    let entry = SourceReevaluation {
                        requirement: id.clone(),
                        source: source.clone(),
                    };
                    if !self.status.reevaluate_sources.contains(&entry) {
                        self.status.reevaluate_sources.push(entry);
                    }
                }
            }
        }
    }

    // Requirements and criteria of one document that owe the reconcile session a decision:
    // the quote no longer locates, or a place-anchors session flagged the anchor for
    // re-evaluation.
    // Returns the ids and the existing sections they sit in (to be dirtied).
    pub fn stale_extras(&self, doc: &str) -> (Vec<String>, Vec<String>) {
        let mut stale: Vec<String> = Vec::new();
        let mut sections: Vec<String> = Vec::new();
        let mut owes = |id: &str, src: &SourceRef| {
            stale.push(id.to_string());
            if self.has_section(doc, &src.section) && !sections.contains(&src.section) {
                sections.push(src.section.clone());
            }
        };
        // An anchor with a pending proposal is the align session's to place, not stale.
        let proposed: BTreeSet<(String, String, String)> = self
            .status
            .alignment
            .iter()
            .flat_map(|b| b.proposals.iter())
            .map(|p| (p.anchor.clone(), p.from.clone(), p.quote.clone()))
            .collect();
        for (rid, r) in &self.graph.requirements {
            for src in &r.sources {
                if src.doc != doc
                    || proposed.contains(&(
                        rid.clone(),
                        format!("{}#{}", src.doc, src.section),
                        src.quote.clone(),
                    ))
                {
                    continue;
                }
                let unlocated = !self.quote_locates(&src.doc, &src.section, &src.quote);
                if unlocated || self.source_needs_reevaluation(rid, src) {
                    owes(rid, src);
                }
            }
        }
        for (id, src) in self.stale_criteria(doc) {
            owes(id, src);
        }
        (stale, sections)
    }

    // Anchors named by a pending alignment proposal: the model will place them, so the
    // store must not reap them in between.
    pub(super) fn proposed_anchors(&self) -> BTreeSet<String> {
        self.status
            .alignment
            .iter()
            .flat_map(|b| b.proposals.iter().map(|p| p.anchor.clone()))
            .collect()
    }

    // Node ids anchored to a document (optionally to one section of it).
    fn anchors_in_doc(&self, doc: &str, section: Option<&str>) -> Vec<String> {
        let mut out = Vec::new();
        for (id, r) in &self.graph.requirements {
            for src in &r.sources {
                if src.doc == doc && section.map(|s| src.section == s).unwrap_or(true) {
                    out.push(id.clone());
                }
            }
        }
        for (id, e) in &self.graph.entities {
            if e.mentions
                .iter()
                .any(|m| m.doc == doc && section.map(|s| m.section == s).unwrap_or(true))
            {
                out.push(id.clone());
            }
        }
        out
    }

    // ---- garbage collection ----
}
