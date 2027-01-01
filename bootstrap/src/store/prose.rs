// Prose edits and ratification: dual writes, quote rewrites, re-anchoring, and
// ratification proposals. Mirrors docs/compiler/compilation.md#edit-paths.
use super::*;

impl Store {
    // Absorb a dual-write prose edit: replace the document's stored section tree and
    // content hash with the post-edit text, keeping coverage marks for sections whose
    // references survive. Mirrors docs/compiler/graph.md#mutations.
    pub fn absorb_doc_edit(&mut self, doc: &str, text: &str) {
        let sections = crate::md::parse_document(Path::new(doc), text);
        let rec = self.docs.entry(doc.to_string()).or_default();
        rec.content_hash = crate::model::hash_hex(text);
        rec.coverage.retain(|r, _| sections.contains_key(r));
        rec.sections = sections;
    }

    // Commit a prose replacement with the graph mutations it carries as one changeset.
    // The file is written first (through `write` when a frontend delegates it), then the
    // edit and the mutations apply together; a commit that skips anything puts the
    // prose back, so neither side moved. Overlapping requirement sources, criterion
    // quotes, and entity mentions in the section are re-anchored mechanically, unless
    // an op already handles them. Requirement statements can follow verbatim edits.
    // Mirrors docs/compiler/compilation.md#edit-paths.
    pub fn dual_write(
        &mut self,
        root: &Path,
        edit: &ProseEdit,
        ops: Vec<Op>,
        commit: &Commit,
        write: Option<WriteEdit>,
    ) -> Result<CommitReport, String> {
        if ops.is_empty() {
            return Err(
                "edit-needs-mutation: a prose edit rides with the graph mutation it carries"
                    .to_string(),
            );
        }
        self.dual_write_all(root, std::slice::from_ref(edit), ops, commit, write)
    }

    // Several replacements of one document as one changeset, each starting from the text
    // the one before left. Mirrors docs/compiler/goals/ratify.md#by-document.
    pub fn dual_write_all(
        &mut self,
        root: &Path,
        edits: &[ProseEdit],
        ops: Vec<Op>,
        commit: &Commit,
        write: Option<WriteEdit>,
    ) -> Result<CommitReport, String> {
        let (Some(first), Some(last)) = (edits.first(), edits.last()) else {
            return Err("nothing to write".to_string());
        };
        let mut all = Vec::new();
        for edit in edits {
            all.push(Op::EditDocProse {
                doc: edit.doc.clone(),
                section: edit.section.clone(),
                old_text: edit.old_text.clone(),
                new_text: edit.new_text.clone(),
                text: edit.full.clone(),
            });
            all.extend(self.reanchor_ops(edit, &ops));
        }
        all.extend(ops);
        // An editor that takes the write shows one replacement: the edit itself, or the
        // whole document when there are several.
        let whole = match edits {
            [one] => one.clone(),
            _ => ProseEdit {
                old_text: first.old_full.clone(),
                new_text: last.full.clone(),
                full: last.full.clone(),
                ..first.clone()
            },
        };
        let report = self.write_beside(root, &whole, all, commit, write)?;
        crate::control::carry_release(&self.out, &whole.doc, &whole.old_full, &whole.full);
        Ok(report)
    }

    // Write a prose replacement, then commit what goes with it. A commit that skips
    // anything puts the prose back.
    pub fn write_beside(
        &mut self,
        root: &Path,
        edit: &ProseEdit,
        ops: Vec<Op>,
        commit: &Commit,
        write: Option<WriteEdit>,
    ) -> Result<CommitReport, String> {
        let path = root.join(&edit.doc);
        let current = crate::vfs::read_to_string(&path)
            .map_err(|error| format!("read {} before editing: {error}", path.display()))?;
        if current != edit.old_full {
            return Err(format!(
                "edit-stale: {} changed before the prose write",
                edit.doc
            ));
        }
        let put = |text: &str, old: &str, new: &str| -> Result<(), String> {
            match write {
                Some(w) => w(&edit.doc, old, new, text),
                None => crate::vfs::write(&path, text)
                    .map_err(|e| format!("write {}: {}", path.display(), e)),
            }
        };
        put(&edit.full, &edit.old_text, &edit.new_text)?;
        let mut commit = commit.clone();
        commit.all_or_nothing = true;
        commit.base.get_or_insert_with(|| Arc::new(self.clone()));
        let report = self.apply(ops, &commit);
        if !report.skipped.is_empty() {
            let reason = report.skipped.join("; ");
            return match put(&edit.old_full, &edit.new_text, &edit.old_text) {
                Ok(()) => Err(reason),
                Err(error) => Err(format!(
                    "{reason}; could not restore the previous prose: {error}"
                )),
            };
        }
        Ok(report)
    }

    // The requirements a prose replacement touches: those quoted from the edited
    // section whose quote contains the replaced text, each with its rewritten quote.
    pub fn quote_rewrites(&self, edit: &ProseEdit) -> Vec<(String, String)> {
        if edit.old_text.trim().is_empty() {
            return Vec::new();
        }
        self.graph
            .requirements
            .iter()
            .flat_map(|(qid, r)| {
                r.sources.iter().filter_map(move |src| {
                    if src.doc != edit.doc || src.section != edit.section {
                        return None;
                    }
                    edit.splice(&src.quote).map(|q| (qid.clone(), q))
                })
            })
            .collect()
    }

    // The mechanical re-anchoring a prose replacement owes for locators in the
    // edited section whose quote contains the replaced text.
    fn reanchor_ops(&self, edit: &ProseEdit, ops: &[Op]) -> Vec<Op> {
        let mut out = Vec::new();
        if edit.old_text.trim().is_empty() {
            return out;
        }
        let handled = |id: &str| {
            ops.iter().any(|o| match o {
                Op::UpdateRequirement {
                    id: x,
                    source: Some(_),
                    ..
                }
                | Op::RatifyProvenance { id: x, .. }
                | Op::DeleteRequirement { id: x, .. }
                | Op::RetractDecree { id: x, .. }
                | Op::PlaceAnchor { id: x, .. } => x == id,
                _ => false,
            })
        };
        let splice = |text: &str| edit.splice(text);
        for (qid, r) in &self.graph.requirements {
            if ops.iter().any(|o| matches!(o,
                Op::RatifyProvenance {id,..} | Op::DeleteRequirement {id,..} | Op::RetractDecree {id,..} if id == qid)) {
                continue;
            }
            let mut changed = false;
            for src in &r.sources {
                if src.doc != edit.doc || src.section != edit.section {
                    continue;
                }
                let Some(new_quote) = splice(&src.quote) else {
                    continue;
                };
                let replaced = ops.iter().any(|o| match o {
                    Op::PlaceAnchor { id, from, .. }
                    | Op::RemoveRequirementSource {
                        id, source: from, ..
                    } => id == qid && from == src,
                    Op::UpdateRequirement {
                        id,
                        source: Some(source),
                        ..
                    } => id == qid && source.doc == src.doc && source.section == src.section,
                    _ => false,
                });
                if replaced {
                    continue;
                }
                out.push(Op::PlaceAnchor {
                    id: qid.clone(),
                    from: src.clone(),
                    to: SourceRef {
                        quote: new_quote,
                        ..src.clone()
                    },
                    reevaluate: false,
                });
                changed = true;
            }
            if changed
                && !ops.iter().any(
                    |o| matches!(o, Op::UpdateRequirement {id,statement:Some(_),..} if id == qid),
                )
            {
                if let Some(statement) = splice(&r.statement) {
                    out.push(Op::UpdateRequirement {
                        id: qid.clone(),
                        statement: Some(statement),
                        entities: None,
                        edges: None,
                        transition: None,
                        clear_transition: false,
                        source: None,
                        provenance: None,
                    });
                }
            }
        }
        if !edit.new_text.trim().is_empty() {
            for (id, criterion) in &self.graph.criteria {
                let Some(source) = criterion
                    .source
                    .as_ref()
                    .filter(|source| source.doc == edit.doc && source.section == edit.section)
                else {
                    continue;
                };
                let Some(quote) = splice(&source.quote) else {
                    continue;
                };
                if handled(id)
                    || ops.iter().any(|op| match op {
                        Op::DeleteCriterion { id: target, .. } => target == id,
                        Op::DeleteRequirement { id: target, .. } => {
                            self.resolve_id(target) == criterion.requirement.as_str()
                        }
                        Op::CreateCriterion {
                            criterion: replacement,
                            ..
                        } => {
                            replacement.source.is_some()
                                && self.resolve_id(&replacement.requirement)
                                    == criterion.requirement.as_str()
                                && normalize_statement(&replacement.statement)
                                    == normalize_statement(&criterion.statement)
                        }
                        _ => false,
                    })
                {
                    continue;
                }
                out.push(Op::PlaceAnchor {
                    id: id.clone(),
                    from: source.clone(),
                    to: SourceRef {
                        quote,
                        ..source.clone()
                    },
                    reevaluate: false,
                });
            }
        }
        for (eid, e) in &self.graph.entities {
            if handled(eid) {
                continue;
            }
            for m in &e.mentions {
                if m.doc != edit.doc || m.section != edit.section {
                    continue;
                }
                let Some(new_quote) = splice(&m.quote) else {
                    continue;
                };
                if new_quote.trim().is_empty()
                    && ops.iter().any(|op| matches!(op, Op::RemoveRequirementSource { source, .. } if source == m))
                {
                    continue;
                }
                // Requirement placements move identical entity mentions with them.
                if out.iter().chain(ops).any(|op| matches!(op,
                    Op::PlaceAnchor {id,from,to,..} if self.graph.requirements.contains_key(id)
                        && from == m && to.doc == m.doc && to.section == m.section && to.quote == new_quote)) {
                    continue;
                }
                out.push(Op::PlaceAnchor {
                    id: eid.clone(),
                    from: m.clone(),
                    to: SourceRef {
                        doc: edit.doc.clone(),
                        section: edit.section.clone(),
                        quote: new_quote,
                    },
                    reevaluate: false,
                });
            }
        }
        out
    }

    // The section a fact belongs to: the one it is quoted from or first mentioned in. A
    // fact no document states belongs where the facts it was derived from do.
    // Mirrors docs/compiler/model/diagnostic.md#ratification-proposals.
    fn home_of(&self, id: &str, seen: &mut BTreeSet<String>) -> Option<(String, String)> {
        let id = self.resolve_id(id);
        if !seen.insert(id.to_string()) {
            return None;
        }
        let (source, provenance) = if let Some(r) = self.graph.requirements.get(id) {
            (r.sources.first(), &r.provenance)
        } else {
            let e = self.graph.entities.get(id)?;
            (e.mentions.first(), &e.provenance)
        };
        match (source, provenance) {
            (Some(s), _) => Some((s.doc.clone(), s.section.clone())),
            (None, Some(Provenance::Derived { from, .. })) => self.home_of_most(from, seen),
            _ => None,
        }
    }

    // The section most of these facts belong to.
    fn home_of_most(
        &self,
        ids: &[String],
        seen: &mut BTreeSet<String>,
    ) -> Option<(String, String)> {
        let mut counts: Vec<((String, String), usize)> = Vec::new();
        for id in ids {
            let Some(home) = self.home_of(id, seen) else {
                continue;
            };
            match counts.iter_mut().find(|(h, _)| *h == home) {
                Some((_, n)) => *n += 1,
                None => counts.push((home, 1)),
            }
        }
        let most = counts.into_iter().max_by_key(|(_, n)| *n);
        most.map(|(home, _)| home)
    }

    // The ratification proposal for a fact that stands with derived or decree
    // provenance: a `ratification-pending` diagnostic whose prompt carries one `edit`
    // option inserting the proposed sentence and one `answer` option that retracts.
    // `sentence` is the fact's own text. A decree over a quoted fact (`former`) targets
    // the former source and overwrites the former quote; otherwise the target is the
    // section sourcing most of a derivation's `from` nodes, or the first entity's first
    // mention, and the sentence is appended. `attribute` names the attribute when the
    // fact is one. Mirrors docs/compiler/model/diagnostic.md#ratification-proposals.
    pub fn ratification_proposal(
        &self,
        subject: &str,
        sentence: &str,
        provenance: &Provenance,
        former: Option<&SourceRef>,
        entities: &[String],
        attribute: Option<&str>,
    ) -> Diagnostic {
        let (kind, reasoning) = match provenance {
            Provenance::Derived { from, reasoning } => (
                "derived",
                format!("{} (from {})", reasoning, from.join(", ")),
            ),
            Provenance::Decree { author, at, note } => (
                "decreed",
                format!(
                    "decreed by {} at {}{}",
                    author,
                    at,
                    note.as_ref()
                        .map(|n| format!(": {}", n))
                        .unwrap_or_default()
                ),
            ),
            Provenance::Quote(s) => ("quoted", format!("{}#{}", s.doc, s.section)),
        };
        let target: Option<(String, String, String)> = match (former, provenance) {
            (Some(f), _) => Some((f.doc.clone(), f.section.clone(), f.quote.clone())),
            (None, Provenance::Derived { from, .. }) => self
                .home_of_most(from, &mut BTreeSet::new())
                .map(|(d, s)| (d, s, String::new())),
            _ => None,
        }
        .or_else(|| {
            std::iter::once(subject)
                .chain(entities.iter().map(String::as_str))
                .find_map(|id| self.home_of(id, &mut BTreeSet::new()))
                .map(|(d, s)| (d, s, String::new()))
        });
        let what = match attribute {
            Some(a) => format!("{}'s attribute `{}`", subject, a),
            None => subject.to_string(),
        };
        let mut options = Vec::new();
        let question = match &target {
            Some((doc, section, old)) => {
                options.push(PromptOption {
                    label: if old.is_empty() {
                        format!("Insert into {} {}", doc, section)
                    } else {
                        format!("Replace the sentence in {} {}", doc, section)
                    },
                    edit: Some(SuggestedEdit {
                        doc: doc.clone(),
                        section: section.clone(),
                        old_text: old.clone(),
                        new_text: sentence.to_string(),
                        facts: Vec::new(),
                    }),
                    answer: None,
                });
                format!("Should {} state it? \"{}\"", doc, sentence)
            }
            None => format!("Should the documents state it? \"{}\"", sentence),
        };
        options.push(PromptOption {
            label: "Retract".to_string(),
            edit: None,
            answer: Some("retract".to_string()),
        });
        Diagnostic {
            goal: None,
            rule: "ratification-pending".to_string(),
            severity: "info".to_string(),
            subjects: vec![subject.to_string()],
            message: format!("{} is {} and no document states it.", what, kind),
            reasoning: Some(reasoning),
            lifecycle: "open".to_string(),
            triage: None,
            prompt: Some(DiagnosticPrompt {
                question,
                options,
                freeform: true,
            }),
            answer: None,
            created: None,
            updated: None,
        }
    }

    // Related evidence stays atomic in the graph but shares one author decision.
    pub(super) fn combine_criterion_proposals(&mut self, build: &str) -> Vec<Op> {
        let mut ops = Vec::new();
        let combined: Vec<_> = self
            .graph
            .diagnostics
            .iter()
            .filter(|(_, d)| {
                d.rule == "ratification-pending"
                    && d.lifecycle == "open"
                    && d.answer.is_none()
                    && d.subjects.len() > 1
                    && d.subjects.iter().all(|s| s.starts_with("crit:"))
            })
            .map(|(id, d)| (id.clone(), d.clone()))
            .collect();
        for (id, mut d) in combined {
            let before = serde_json::to_value(&d).unwrap();
            d.subjects.retain(|id| {
                self.graph.criteria.get(id).is_some_and(|c| {
                    c.source.is_none() && matches!(c.provenance, Some(Provenance::Derived { .. }))
                })
            });
            if d.subjects.is_empty() {
                d.lifecycle = "resolved".into();
                d.updated = Some(build.into());
                ops.push(Op::ResolveDiagnostic {
                    id: id.clone(),
                    reason: "no proposed criteria remain".into(),
                });
            } else {
                let updated = d.updated.clone();
                self.refresh_criterion_proposal(&mut d, build);
                d.updated = updated;
                if serde_json::to_value(&d).unwrap() == before {
                    continue;
                }
                d.updated = Some(build.into());
                ops.push(Op::ReportDiagnostic {
                    id: id.clone(),
                    diagnostic: d.clone(),
                });
            }
            self.graph.diagnostics.insert(id, d);
        }
        let mut groups: BTreeMap<(String, String, String), Vec<String>> = BTreeMap::new();
        for (id, d) in &self.graph.diagnostics {
            if d.rule != "ratification-pending"
                || d.lifecycle != "open"
                || d.answer.is_some()
                || d.triage.is_some()
            {
                continue;
            }
            let Some(p) = &d.prompt else { continue };
            let Some(e) = p.options.iter().find_map(|o| o.edit.as_ref()) else {
                continue;
            };
            if !e.old_text.is_empty() || !e.facts.is_empty() || d.subjects.is_empty() {
                continue;
            }
            let criteria: Option<Vec<_>> = d
                .subjects
                .iter()
                .map(|s| self.graph.criteria.get(s))
                .collect();
            let Some(criteria) = criteria else { continue };
            let owner = &criteria[0].requirement;
            if criteria.iter().any(|c| {
                c.requirement != *owner || !matches!(c.provenance, Some(Provenance::Derived { .. }))
            }) {
                continue;
            }
            groups
                .entry((owner.clone(), e.doc.clone(), e.section.clone()))
                .or_default()
                .push(id.clone());
        }
        for ids in groups.values_mut().filter(|ids| ids.len() > 1) {
            ids.sort_by_key(|id| {
                let d = &self.graph.diagnostics[id];
                (
                    d.created
                        .as_deref()
                        .and_then(|s| s.strip_prefix('g'))
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0),
                    id.clone(),
                )
            });
            let keep = &ids[0];
            let mut d = self.graph.diagnostics[keep].clone();
            for id in &ids[1..] {
                d.subjects
                    .extend(self.graph.diagnostics[id].subjects.clone());
                let old = self.graph.diagnostics.get_mut(id).unwrap();
                old.lifecycle = "resolved".into();
                old.updated = Some(build.into());
                ops.push(Op::ResolveDiagnostic {
                    id: id.clone(),
                    reason: format!("combined into {}", keep),
                });
            }
            d.subjects.sort();
            d.subjects.dedup();
            self.refresh_criterion_proposal(&mut d, build);
            self.graph.diagnostics.insert(keep.clone(), d.clone());
            ops.push(Op::ReportDiagnostic {
                id: keep.clone(),
                diagnostic: d,
            });
        }
        ops
    }

    fn refresh_criterion_proposal(&self, d: &mut Diagnostic, build: &str) {
        let criteria: Vec<_> = d
            .subjects
            .iter()
            .filter_map(|id| self.graph.criteria.get(id))
            .collect();
        let text = criteria
            .iter()
            .map(|c| c.statement.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let count = criteria.len();
        d.message = format!(
            "Document {} proposed acceptance {} for one requirement.",
            count,
            if count == 1 { "criterion" } else { "criteria" }
        );
        d.reasoning = Some(
            criteria
                .iter()
                .filter_map(|c| match &c.provenance {
                    Some(Provenance::Derived { reasoning, .. }) => {
                        Some(format!("{}: {}", c.statement, reasoning))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n\n"),
        );
        if let Some(p) = &mut d.prompt {
            p.question = "Add these acceptance criteria to the document? Review the proposed text before accepting.".into();
            p.freeform = true;
            if let Some(e) = p.options.iter_mut().find_map(|o| o.edit.as_mut()) {
                e.new_text = text;
            }
        }
        d.updated = Some(build.into());
    }

    // ---- commit ----

    // Resolve the open ratification-pending diagnostics on a fact, returning the
    // journaled resolutions.
    pub(super) fn resolve_ratification_diags(
        &mut self,
        subject: &str,
        build: &str,
        reason: &str,
    ) -> Vec<Op> {
        let mut out = Vec::new();
        let mut refresh = Vec::new();
        for (did, d) in self.graph.diagnostics.iter_mut() {
            if d.lifecycle == "open"
                && d.rule == "ratification-pending"
                && d.subjects.iter().any(|s| s == subject)
            {
                if d.subjects.len() > 1 {
                    d.subjects.retain(|s| s != subject);
                    refresh.push((did.clone(), d.clone()));
                } else {
                    d.lifecycle = "resolved".to_string();
                    out.push(Op::ResolveDiagnostic {
                        id: did.clone(),
                        reason: reason.to_string(),
                    });
                }
                d.updated = Some(build.to_string());
            }
        }
        for (id, mut d) in refresh {
            if d.subjects
                .iter()
                .all(|s| self.graph.criteria.contains_key(s))
            {
                self.refresh_criterion_proposal(&mut d, build);
                self.graph.diagnostics.insert(id.clone(), d.clone());
                out.push(Op::ReportDiagnostic { id, diagnostic: d });
            }
        }
        out
    }

    // ---- document sync (the dirty set) ----
}

impl Store {
    pub(crate) fn input_quote_references(&self, doc: &str) -> serde_json::Value {
        let quoted = |p: &Provenance| matches!(p, Provenance::Quote(s) if s.doc == doc);
        let requirements: Vec<_> = self
            .graph
            .requirements
            .iter()
            .filter(|(_, r)| {
                r.provenance()
                    .is_some_and(|p| matches!(p, ProvenanceRef::Quote(s) if s.doc == doc))
            })
            .map(|(id, _)| id)
            .collect();
        let mut mentions = Vec::new();
        let mut facts = Vec::new();
        for (id, entity) in &self.graph.entities {
            for source in entity.mentions.iter().filter(|s| s.doc == doc) {
                let supplied_by: Vec<_> = self
                    .graph
                    .requirements
                    .iter()
                    .filter(|(_, r)| r.entities.contains(id) && r.sources.contains(source))
                    .map(|(rid, _)| rid)
                    .collect();
                mentions.push(
                    serde_json::json!({"entity":id,"source":source,"requirements":supplied_by}),
                );
            }
            if entity.provenance.as_ref().is_some_and(quoted) {
                facts.push(serde_json::json!({"entity":id,"field":"provenance"}));
            }
            for attribute in &entity.attributes {
                if quoted(&attribute.provenance) {
                    facts.push(
                        serde_json::json!({"entity":id,"field":"attribute","name":attribute.name}),
                    );
                }
            }
        }
        let criteria: Vec<_> = self
            .graph
            .criteria
            .iter()
            .filter(|(_, c)| {
                c.source.as_ref().is_some_and(|s| s.doc == doc)
                    || c.provenance.as_ref().is_some_and(quoted)
            })
            .map(|(id, _)| id)
            .collect();
        serde_json::json!({"requirements":requirements,"entityMentions":mentions,"entityFacts":facts,"criteria":criteria})
    }

    pub(crate) fn classified_input(
        &self,
        doc: &str,
        decision: &InputDecision,
        check_quotes: bool,
    ) -> Result<(String, BTreeMap<String, Section>), String> {
        if !matches!(decision.mode.as_str(), "asset" | "document")
            || decision.reason.trim().is_empty()
        {
            return Err("mode must be asset or document and reason must be specific".into());
        }
        let project =
            crate::input::project_for_store(self).ok_or("cannot resolve the document set")?;
        if !project
            .doc_files()
            .iter()
            .any(|p| p == &project.root.join(doc))
            || !crate::document_sets::safe_relative(&project.root, doc)
        {
            return Err("path must be an eligible selected input".into());
        }
        let bytes = crate::vfs::read(project.root.join(doc)).map_err(|e| e.to_string())?;
        if crate::task_runtime::digest(&bytes) != decision.sha256 {
            return Err("input changed since sha256 was read; inspect the current bytes".into());
        }
        if check_quotes && decision.mode == "asset" {
            let references = self.input_quote_references(doc);
            let stranded = references
                .as_object()
                .unwrap()
                .values()
                .any(|v| v.as_array().is_some_and(|items| !items.is_empty()));
            if stranded {
                return Err(
                    "relocate or retract facts quoting this input before marking it as an asset"
                        .into(),
                );
            }
        }
        let mut modes = self.decisions.inputs.clone();
        modes.insert(doc.into(), decision.clone());
        crate::input::scan_with_decisions(&project, &modes)
            .remove(doc)
            .ok_or_else(|| "input is no longer selected".to_string())?
    }
}
