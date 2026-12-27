use super::*;

// A quote without the backslashes a text codec puts before punctuation.
fn unescaped(quote: &str) -> String {
    let mut unescaped = String::with_capacity(quote.len());
    let mut chars = quote.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(char::is_ascii_punctuation) {
            continue;
        }
        unescaped.push(c);
    }
    unescaped
}

impl ToolSession {
    // Validates the quote and returns the form that locates in the source, so the
    // stored provenance stays verbatim to the document. A text-codec model often
    // backslash-escapes markdown inside JSON (\` for `); the source never carries
    // the backslashes, so the unescaped form is tried as a fallback and stored.
    // Mirrors docs/compiler/graph.md#validation-gates.
    pub(super) fn check_quote(
        &self,
        doc: &str,
        sec: &str,
        quote: &str,
    ) -> Result<String, ToolError> {
        let q = quote.trim();
        if q.is_empty() {
            return Err(ToolError::new(
                "bad-quote",
                include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/tools-anchors_coverage/quote-is-empty-copy-the-sentence-verbatim-cf779.md")).into(),
            ));
        }
        // The heading is the section's title, not its body: a model that quotes it
        // hears why (docs/compiler/graph.md#validation-gates).
        if self.snapshot.is_title(doc, sec, q) {
            let title = &self.snapshot.docs[doc].sections[sec].title;
            return Err(ToolError::new(
                "quote-not-found",
                format!(
                    "`{}` is the heading of {}#{}, a title rather than body text, and headings are not quotable; quote a sentence of the section's body (a fact the heading names is stated in the body or nowhere)",
                    title, doc, sec
                ),
            ));
        }
        if self.snapshot.quote_locates(doc, sec, q) {
            return Ok(q.to_string());
        }
        let unescaped = unescaped(q);
        if unescaped != q && self.snapshot.quote_locates(doc, sec, &unescaped) {
            return Ok(unescaped);
        }
        // It was copied right and placed wrong.
        if let Some(other) = self.snapshot.section_holding(doc, sec, &unescaped) {
            return Err(ToolError::new(
                "quote-not-found",
                format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-anchors_coverage/quote-stands-in-another-section.md"
                    )),
                    doc, other, doc, sec
                )
                .trim()
                .into(),
            ));
        }
        Err(ToolError::new(
            "quote-not-found",
            format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-anchors_coverage/quote-not-found-in-copy-the-sentence-35663.md"
                )),
                doc, sec
            ),
        ))
    }

    // The section a mention belongs to: the one the call names, or the one of the document
    // that holds its sentence. A single word is no sentence.
    // Mirrors docs/compiler/graph.md#validation-gates.
    pub(super) fn mention_section(&mut self, doc: &str, named: String, quote: &str) -> String {
        let quote = unescaped(quote.trim());
        let there = self.snapshot.quote_locates(doc, &named, &quote);
        let word = quote.split_whitespace().count() < 2;
        if there || word || self.snapshot.is_title(doc, &named, &quote) {
            return named;
        }
        let Some(other) = self.snapshot.section_holding(doc, &named, &quote) else {
            return named;
        };
        let other = other.to_string();
        self.advise(
            "mention-placed",
            &format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-anchors_coverage/mention-placed.md"
                )),
                doc, other, doc, named
            ),
        );
        other
    }

    pub(super) fn anchor_tool(&mut self, name: &str, args: &Value) -> Result<Value, ToolError> {
        let raw = Self::str_arg(args, "id")?;
        // A batch decides the placements its goals list, a conversation any pending one.
        // Mirrors docs/compiler/graph.md#validation-gates.
        let batch = !self.scope.goals.is_empty();
        let listed: Vec<String> = if batch {
            self.scope.proposals()
        } else {
            let pending = self.snapshot.pending_placements();
            pending.map(|p| p.anchor.clone()).collect()
        };
        let nothing_pending = |id: &str| {
            let text = if batch {
                format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-anchors_coverage/no-pending-placement.md"
                    )),
                    id
                )
            } else {
                format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-anchors_coverage/no-pending-placement-chat.md"
                    )),
                    id
                )
            };
            ToolError::new("unknown-anchor", text)
        };
        let live = self.canon_entity_id(&raw).into_iter();
        let Some(id) = live
            .chain(self.canon_req_id(&raw).ok())
            .find(|id| listed.contains(id))
        else {
            // An edit since the batch opened can have deleted what the goal still lists.
            if !batch || listed.contains(&raw) {
                return Err(nothing_pending(&raw));
            }
            return Err(ToolError::new(
                "unknown-anchor",
                format!(
                    "`{}` is not one of this batch's proposals ({}); decide only the anchors the goal lists",
                    raw,
                    listed.join(", ")
                ),
            ));
        };
        // The proposals name the anchor's old location and quote; the op carries
        // them so the store can tell one entity mention from another. An entity
        // with several proposed mentions is decided in one call: every one of
        // them goes to the same section.
        let mut placed = self.scope.docs_of("place-anchors");
        if placed.is_empty() {
            placed.extend(self.scope.doc());
        }
        let selector: Option<SourceRef> = args
            .get("from")
            .filter(|s| !s.is_null())
            .map(|s| {
                serde_json::from_value(s.clone())
                    .map_err(|e| ToolError::new("bad-source", e.to_string()))
            })
            .transpose()?;
        let proposals: Vec<AnchorProposal> = self
            .snapshot
            .status
            .alignment
            .iter()
            .filter(|b| !batch || placed.contains(&b.doc))
            .flat_map(|b| b.proposals.iter())
            .filter(|p| p.anchor == id)
            .filter(|p| {
                selector.as_ref().is_none_or(|s| {
                    p.from == format!("{}#{}", s.doc, s.section) && same_quote(&p.quote, &s.quote)
                })
            })
            .cloned()
            .collect();
        if id.starts_with("req:") && proposals.len() > 1 {
            return Err(ToolError::new(
                "source-selection-required",
                "Ambiguous requirement source: several proposals share this id.".into(),
            ));
        }
        if proposals.is_empty() {
            return Err(nothing_pending(&id));
        }
        let mut froms: Vec<SourceRef> = Vec::new();
        for p in &proposals {
            let (from_doc, from_sec) = split_section_ref(&p.from).ok_or_else(|| {
                ToolError::new("bad-section", format!("bad proposal location `{}`", p.from))
            })?;
            froms.push(SourceRef {
                doc: from_doc,
                section: from_sec,
                quote: p.quote.clone(),
            });
        }
        if name == "orphan_anchor" {
            self.undecide(&id, &froms);
            for from in froms {
                self.stage(Op::OrphanAnchor {
                    id: id.clone(),
                    from,
                })?;
            }
            return Ok(json!({"id": id, "orphaned": true}));
        }
        let (doc, sec) = self.resolve_section(&Self::str_arg(args, "section")?)?;
        let given = match Self::opt_str(args, "quote") {
            Some(_) if froms.len() > 1 => {
                return Err(ToolError::new(
                    "bad-argument",
                    format!(
                        include_str!(concat!(
                            env!("OUT_DIR"),
                            "/payloads/goals/prompts/inline/tools-anchors_coverage/has-proposed-mentions-omit-quote-so-each-61d84.md"
                        )),
                        id,
                        froms.len()
                    ),
                ))
            }
            Some(q) => Some(self.check_quote(&doc, &sec, &q)?),
            None => None,
        };
        let reevaluate = args["reevaluate"].as_bool().unwrap_or(false);
        let mut all_locate = true;
        self.undecide(&id, &froms);
        for from in froms {
            let quote = given.clone().unwrap_or_else(|| from.quote.clone());
            all_locate &= self.snapshot.quote_locates(&doc, &sec, &quote);
            self.stage(Op::PlaceAnchor {
                id: id.clone(),
                from,
                to: SourceRef {
                    doc: doc.clone(),
                    section: sec.clone(),
                    quote,
                },
                reevaluate,
            })?;
        }
        Ok(json!({
            "id": id,
            "placed": true,
            "reevaluate": reevaluate || !all_locate,
            "note": if all_locate { "quote locates in the new section" } else { "the stored quote does not locate there; the extraction turn will re-anchor or delete it" },
        }))
    }

    // Take back what the batch decided about an anchor. The next decision replaces it.
    fn undecide(&mut self, id: &str, froms: &[SourceRef]) {
        self.staged.retain(|op| match op {
            Op::PlaceAnchor { id: x, from, .. } | Op::OrphanAnchor { id: x, from } => {
                x != id || !froms.contains(from)
            }
            _ => true,
        });
    }

    pub(super) fn set_coverage_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let section = Self::str_arg(args, "section")?;
        let state = Self::str_arg(args, "state")?;
        if !SETTABLE_COVERAGE.contains(&state.as_str()) {
            return Err(ToolError::new(
                "bad-state",
                format!(
                    include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/tools-anchors_coverage/state-must-be-one-of-90d0c.md")),
                    state,
                    SETTABLE_COVERAGE.join(", ")
                ),
            ));
        }
        // A placeholder note counts as absent; weak models emit these literally.
        let note = Self::opt_str(args, "note").filter(|n| {
            !matches!(
                n.trim().to_lowercase().as_str(),
                "<nil>" | "nil" | "null" | "none" | "n/a" | "na" | "-"
            )
        });
        if state == "non-normative" && note.is_none() && !self.open() {
            return Err(ToolError::new(
                "note-required",
                "non-normative requires a note saying why the section states no requirements"
                    .into(),
            ));
        }
        let (doc, sec) = self.resolve_section(&section)?;
        // The mark must land on a section a reconcile-section goal of this
        // batch owns; the rejection names the owning goals' sections.
        let owned = self.scope.reconcile_scopes();
        if !owned.is_empty()
            && !owned
                .iter()
                .any(|g| g.doc.as_deref() == Some(doc.as_str()) && g.sections.contains(&sec))
        {
            let listing: Vec<String> = owned
                .iter()
                .flat_map(|g| {
                    g.sections
                        .iter()
                        .map(|s| format!("{} ({})", s, g.goal))
                        .collect::<Vec<_>>()
                })
                .collect();
            return Err(ToolError::new(
                "wrong-section",
                format!(
                    "{} is owned by no goal of this batch; the batch's sections: {}",
                    sec,
                    listing.join(", ")
                ),
            ));
        }
        // A mark says that somebody read the section, and this batch reads a part of it.
        // Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
        let asked = (owned.iter())
            .find(|g| g.doc.as_deref() == Some(doc.as_str()) && g.sections.contains(&sec));
        if asked.is_some_and(|g| crate::goals::part_of(&g.change).is_some()) {
            let said = note.as_deref().unwrap_or_default();
            let (store, staged) = (&self.snapshot, &self.staged);
            let rest = crate::goals::unread_sentences(store, staged, &doc, &sec, said);
            if !rest.is_empty() {
                let count = rest.len().to_string();
                let why = crate::mcp::SERVING.fill("part-mark", &[("count", &count)]);
                return Ok(json!({"leftOut": "coverage", "note": why}));
            }
        }
        // A section that yielded a statement is not non-normative. The two claims
        // contradict, and the harness settles it deterministically rather than
        // journaling a mark the graph itself refutes.
        if state == "non-normative" {
            let mut yielded: Vec<String> = self
                .snapshot
                .graph
                .requirements
                .iter()
                .filter(|(_, r)| r.anchored_at(&doc, &sec))
                .map(|(id, _)| id.clone())
                .collect();
            for op in &self.staged {
                if let Op::CreateRequirement { id, requirement } = op {
                    if requirement.anchored_at(&doc, &sec) {
                        yielded.push(id.clone());
                    }
                }
            }
            if !yielded.is_empty() {
                yielded.sort();
                yielded.dedup();
                self.gate(ToolError::new(
                    "contradicts-extraction",
                    format!(
                        "{}#{} already yielded {}; a section that states a requirement is covered, not non-normative. Mark it covered, or delete the statement first if it was a mistake",
                        doc,
                        sec,
                        yielded.join(", ")
                    ),
                ))?;
            }
        }
        if crate::input::is_blob(&self.snapshot, &doc, &sec) {
            use crate::goals::GoalKind;
            let candidate = Op::SetCoverage {
                doc: doc.clone(),
                section: sec.clone(),
                state: state.clone(),
                note: note.clone(),
            };
            let mut projected = self.staged.clone();
            projected.retain(|op| !matches!(op, Op::SetCoverage { .. }));
            projected.push(candidate);
            if let Some(violation) = crate::goals::ReconcileSection
                .gates(&self.snapshot, &projected)
                .first()
            {
                self.gate(ToolError::new(&violation.rule, violation.message.clone()))?;
            }
        }
        // One coverage mark per section per changeset: restaging replaces the
        // earlier mark instead of journaling contradictory states.
        self.staged
            .retain(|op| !matches!(op, Op::SetCoverage { doc: d, section: s, .. } if d == &doc && s == &sec));
        self.stage(Op::SetCoverage {
            doc,
            section: sec,
            state,
            note,
        })?;
        Ok(json!({"set": true}))
    }
}

impl ToolSession {
    pub(super) fn classify_input_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let doc = Self::str_arg(args, "path")?;
        let decision = InputDecision {
            mode: Self::str_arg(args, "mode")?,
            sha256: Self::str_arg(args, "sha256")?,
            reason: Self::str_arg(args, "reason")?,
        };
        if !self.scope.goals.is_empty() {
            let owned = self.scope.reconcile_scopes().iter().any(|goal| {
                let Some(source) = goal.doc.as_deref() else { return false };
                source == doc || self.snapshot.docs.get(source).is_some_and(|record| {
                    let text = crate::input::projection_text(&record.sections);
                    crate::input::reference_links(source,&text).iter().any(|(href,_)| {
                        matches!(crate::gen::assets::target_input(source,href),crate::gen::assets::Target::Local(path) if path == doc)
                    })
                })
            });
            if !owned {
                return Err(ToolError::new(
                    "out-of-scope",
                    "classify the current reconciliation document or an input it references".into(),
                ));
            }
        }
        let preview = &self.snapshot;
        let (_, sections) = preview
            .classified_input(&doc, &decision, false)
            .map_err(|e| ToolError::new("input-classification", e))?;
        self.stage(Op::ClassifyInput {
            doc: doc.clone(),
            decision: decision.clone(),
        })?;
        Ok(
            json!({"path":doc,"classification":decision,"sections":sections.keys().collect::<Vec<_>>(),"notice":"Classification replaces section coverage. Reconcile the replacement input after commit."}),
        )
    }
}
