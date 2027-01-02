use super::*;

impl ToolSession {
    // upsert_criterion: the observable evidence of one requirement, staged with the
    // same natural-key resolution the store applies (requirement plus statement).
    // Mirrors docs/compiler/tools.md#write-tools and docs/compiler/model/criterion.md.
    pub(super) fn upsert_criterion(&mut self, args: &Value) -> Result<Value, ToolError> {
        let statement = Self::str_arg(args, "statement")?;
        statement_present(&statement)?;
        let rid = self.canon_req_id(&Self::str_arg(args, "requirement")?)?;
        let kind = Self::opt_str(args, "kind")
            .or_else(|| self.criterion_kind(&rid, &statement))
            .unwrap_or_else(|| crate::model::CRITERION_KINDS[0].to_string());
        if !crate::model::CRITERION_KINDS.contains(&kind.as_str()) {
            return Err(ToolError::new(
                "bad-kind",
                format!(
                    "kind `{}`; one of: {}",
                    kind,
                    crate::model::CRITERION_KINDS.join(", ")
                ),
            ));
        }
        let has_source = Self::present(&args["section"]) || Self::present(&args["quote"]);
        self.one_provenance(
            has_source,
            args,
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/tools-requirements/a-criterion-enters-with-exactly-one-provenance-093c8.md"
            )),
        )?;
        let decided = self.decided(args)?;
        if let Some(req_statement) = self.requirement_statement(&rid) {
            if crate::store::normalize_statement(&req_statement)
                == crate::store::normalize_statement(&statement)
            {
                self.gate(ToolError::new(
                    "criterion-restates",
                    format!(
                        "the criterion restates {} (\"{}\"); a criterion is one concrete condition and its observable outcome, not the rule again",
                        rid, req_statement
                    ),
                ))?;
            }
        }
        // Another requirement's sentence is that requirement, not evidence for this
        // one (docs/compiler/model/criterion.md#what-a-good-criterion-is).
        let norm = crate::store::normalize_statement(&statement);
        let other = self
            .snapshot
            .graph
            .requirements
            .iter()
            .filter(|(id, _)| id.as_str() != rid)
            .map(|(id, r)| (id.clone(), r.statement.clone()))
            .chain(self.staged.iter().filter_map(|o| match o {
                Op::CreateRequirement { id, requirement } if id != &rid => {
                    Some((id.clone(), requirement.statement.clone()))
                }
                _ => None,
            }))
            .find(|(_, st)| crate::store::normalize_statement(st) == norm);
        if let Some((oid, ost)) = other {
            self.gate(ToolError::new(
                "criterion-restates",
                format!(
                    "the criterion restates {} (\"{}\"), another requirement: it is that requirement, not evidence for {}; state one concrete situation of {} and its observable outcome",
                    oid, ost, rid, rid
                ),
            ))?;
        }
        // The id follows the requirement's document, so a requirement's criteria read
        // as one family whatever section each quotes (criterion.md#identity).
        let req_source: Option<SourceRef> = self
            .snapshot
            .graph
            .requirements
            .get(&rid)
            .and_then(|r| r.sources.first().cloned())
            .or_else(|| {
                self.staged.iter().find_map(|o| match o {
                    Op::CreateRequirement { id, requirement } if *id == rid => {
                        requirement.sources.first().cloned()
                    }
                    _ => None,
                })
            });
        let req_doc = req_source.as_ref().map(|s| s.doc.clone());
        let (source, provenance, _stem_doc) = if has_source {
            let section = Self::str_arg(args, "section")?;
            let quote = Self::str_arg(args, "quote")?;
            let (doc, sec) = self.resolve_section(&section)?;
            let stem = req_doc.clone().unwrap_or_else(|| doc.clone());
            match self.quoted(doc, sec, &quote)? {
                Quoted::Found(source) => (Some(source), None, stem),
                Quoted::Missing(source) => (
                    None,
                    Some(Provenance::unquoted(vec![rid.clone()], &source)),
                    stem,
                ),
            }
        } else if decided.is_some() {
            let stem = req_doc.unwrap_or_else(|| "x".to_string());
            (None, decided.clone(), stem)
        } else {
            self.takes_derivations(&args["provenance"])?;
            let derived = &args["provenance"]["derived"];
            let reasoning = derived["reasoning"]
                .as_str()
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .ok_or_else(|| {
                    ToolError::new(
                        "bad-provenance",
                        "provenance.derived carries reasoning: which part of the statement this criterion covers (the bound, the negative, the measure)".into(),
                    )
                })?
                .to_string();
            let mut from: Vec<String> = derived["from"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if from.is_empty() {
                from.push(rid.clone());
            }
            (
                None,
                Some(Provenance::Derived { from, reasoning }),
                req_doc.unwrap_or_else(|| "x".to_string()),
            )
        };
        let entities = self.entity_refs(args)?;
        let criterion = Criterion {
            requirement: rid.clone(),
            statement: statement.clone(),
            given: Self::opt_str(args, "given"),
            when: Self::opt_str(args, "when"),
            then: Self::opt_str(args, "then"),
            kind,
            measure: Self::opt_str(args, "measure"),
            entities,
            source,
            provenance,
            reasoning: Self::opt_str(args, "reasoning"),
            ..Default::default()
        };
        let key = crate::store::normalize_statement(&statement);
        // Staged this turn: refresh in place.
        let staged_pos = self.staged.iter().position(|o| {
            matches!(o, Op::CreateCriterion { criterion: c, .. }
                if c.requirement == rid && crate::store::normalize_statement(&c.statement) == key)
        });
        if let Some(pos) = staged_pos {
            let Op::CreateCriterion { id, criterion: c } = &mut self.staged[pos] else {
                unreachable!()
            };
            let id = id.clone();
            *c = criterion;
            return Ok(json!({"id": id, "updated": true}));
        }
        // Recorded: the store folds onto the existing id.
        let existing = self
            .snapshot
            .graph
            .criteria
            .iter()
            .find(|(_, c)| {
                c.requirement == rid && crate::store::normalize_statement(&c.statement) == key
            })
            .map(|(cid, _)| cid.clone());
        if let Some(cid) = existing {
            if decided.is_some() {
                let text = format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-requirements/a-criterion-is-there-already.md"
                    )),
                    cid
                );
                self.advise("decision-kept-out", &text);
            }
            self.stage(Op::CreateCriterion {
                id: cid.clone(),
                criterion,
            })?;
            return Ok(json!({"id": cid, "updated": true}));
        }
        let taken: BTreeSet<String> = self
            .staged
            .iter()
            .filter_map(|o| match o {
                Op::CreateCriterion { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect();
        let id = self
            .snapshot
            .mint_crit_id(&criterion, req_source.as_ref(), &taken);
        self.stage(Op::CreateCriterion {
            id: id.clone(),
            criterion,
        })?;
        Ok(json!({"id": id, "created": true}))
    }

    // The kind of a criterion that is staged or recorded already: a call that leaves the
    // kind out does not change it.
    fn criterion_kind(&self, requirement: &str, statement: &str) -> Option<String> {
        let key = crate::store::normalize_statement(statement);
        let staged = self.staged.iter().filter_map(|o| match o {
            Op::CreateCriterion { criterion, .. } => Some(criterion),
            _ => None,
        });
        staged
            .chain(self.snapshot.graph.criteria.values())
            .find(|c| {
                c.requirement == requirement
                    && crate::store::normalize_statement(&c.statement) == key
            })
            .map(|c| c.kind.clone())
    }

    pub(super) fn update_criterion_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let id = Self::str_arg(args, "id")?;
        if ![
            "statement",
            "kind",
            "measure",
            "given",
            "when",
            "then",
            "entities",
            "section",
            "quote",
        ]
        .iter()
        .any(|field| args.get(*field).is_some_and(|v| !v.is_null()))
        {
            return Err(ToolError::new("bad-args", "Pass id and at least one criterion field to change: statement, kind, measure, given, when, then, entities, or section plus quote.".into()));
        }

        if !self.criterion_known(&id) {
            return Err(ToolError::new(
                "unknown-id",
                format!("unknown criterion id `{}`; the requirement's criteria are listed under it in the loaded set", id),
            ));
        }
        if let Some(k) = Self::opt_str(args, "kind") {
            if !crate::model::CRITERION_KINDS.contains(&k.as_str()) {
                return Err(ToolError::new(
                    "bad-kind",
                    format!(
                        "kind `{}`; one of: {}",
                        k,
                        crate::model::CRITERION_KINDS.join(", ")
                    ),
                ));
            }
        }
        let entities = match args["entities"].as_array() {
            Some(_) => Some(self.entity_refs(args)?),
            None => None,
        };
        let source = if Self::present(&args["section"]) || Self::present(&args["quote"]) {
            if self.staged.len() + 2 > self.mutation_limit {
                return Err(ToolError::new("mutation-budget", "Linking a criterion needs room for its update and provenance change; finish this batch first.".into()));
            }
            let section = Self::str_arg(args, "section")?;
            let quote = Self::str_arg(args, "quote")?;
            let (doc, section) = self.resolve_section(&section)?;
            match self.quoted(doc, section, &quote)? {
                Quoted::Found(source) => Some(source),
                Quoted::Missing(source) => {
                    self.kept_provenance(&id, &source, args)?;
                    None
                }
            }
        } else {
            None
        };
        self.stage(Op::UpdateCriterion {
            id: id.clone(),
            statement: Self::opt_str(args, "statement"),
            kind: Self::opt_str(args, "kind"),
            measure: Self::opt_str(args, "measure"),
            given: Self::opt_str(args, "given"),
            when: Self::opt_str(args, "when"),
            then: Self::opt_str(args, "then"),
            entities,
        })?;
        if let Some(to) = source {
            // The quote it stands on, as this changeset leaves it.
            let staged = self.staged.iter().rev().find_map(|op| match op {
                Op::CreateCriterion { id: x, criterion } if *x == id => {
                    Some(criterion.source.clone())
                }
                Op::PlaceAnchor { id: x, to, .. } if *x == id => Some(Some(to.clone())),
                Op::RatifyProvenance { id: x, source } if *x == id => Some(Some(source.clone())),
                _ => None,
            });
            let recorded = || self.snapshot.graph.criteria.get(&id)?.source.clone();
            let id = id.clone();
            match staged.unwrap_or_else(recorded) {
                Some(from) if from == to => {}
                Some(from) => self.stage(Op::PlaceAnchor {
                    id,
                    from,
                    to,
                    reevaluate: false,
                })?,
                None => self.stage(Op::RatifyProvenance { id, source: to })?,
            }
        }
        Ok(json!({"id": id, "updated": true}))
    }

    pub(super) fn delete_criterion_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let id = Self::str_arg(args, "id")?;
        let reason = Self::str_arg(args, "reason")?;
        if !self.criterion_known(&id) {
            return Err(ToolError::new(
                "unknown-id",
                format!("unknown criterion id `{}`", id),
            ));
        }
        self.stage(Op::DeleteCriterion {
            id: id.clone(),
            reason,
        })?;
        Ok(json!({"id": id, "deleted": true}))
    }

    pub(super) fn upsert_requirement_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let statement = Self::str_arg(args, "statement")?;
        statement_present(&statement)?;
        // Exactly one provenance: the source sentence, a derivation, or a decision. Empty
        // fields count as absent (docs/compiler/tools.md#validation-and-errors).
        let has_source = Self::present(&args["section"]) || Self::present(&args["quote"]);
        self.one_provenance(
            has_source,
            args,
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/tools-requirements/a-requirement-enters-with-exactly-one-provenance-2af07.md"
            )),
        )?;
        if let Some(decree) = self.decided(args)? {
            return self.decided_requirement(args, statement, decree);
        }
        if Self::present(&args["provenance"]) {
            return self.upsert_derived_requirement(args, statement);
        }
        // Provenance is validated first: a quote that does not locate is the
        // clearest signal a statement was invented, and it must not be masked
        // by an entity-id error the model would keep retrying around.
        let section = Self::str_arg(args, "section")?;
        let quote = Self::str_arg(args, "quote")?;
        let (doc, sec) = self.resolve_section(&section)?;
        if let Some(wd) = self.scope.reads_without(&doc) {
            return Err(ToolError::new(
                "wrong-document",
                format!(
                    "source cites {} but this batch reconciles {}; quote the sentence from {}'s own sections (text this document merely links to cannot anchor a requirement here)",
                    doc, wd, wd
                ),
            ));
        }
        let source = match self.quoted(doc, sec, &quote)? {
            Quoted::Found(source) => source,
            Quoted::Missing(source) => return self.unquoted_requirement(args, statement, source),
        };
        let (entities, edges, transition) = self.requirement_ends(args)?;
        let requirement = Requirement {
            statement,
            entities,
            edges,
            transition,

            sources: vec![source.clone()],
            reasoning: Self::opt_str(args, "reasoning"),
            ..Default::default()
        };
        // Stage-time natural-key resolution: the model sees the resolved id,
        // never a misleading fresh one. Same predicate as the commit-time fold.
        let norm_statement = crate::store::normalize_statement(&requirement.statement);
        let norm_quote = crate::store::normalize_statement(&source.quote);
        let same_key = |r: &Requirement| {
            (!r.sources.is_empty()
                && crate::store::normalize_statement(&r.statement) == norm_statement
                && self.snapshot.requirement_scopes(r)
                    == self.snapshot.requirement_scopes(&requirement))
                || r.sources.iter().any(|rs| {
                    rs.doc == source.doc
                        && rs.section == source.section
                        && crate::store::normalize_statement(&rs.quote) == norm_quote
                        && crate::store::statement_rewords(&r.statement, &requirement.statement)
                })
        };
        // A statement this turn already staged: refresh that staged call in
        // place, so a repeated upsert is idempotent within the turn.
        let staged_pos = self.staged.iter().position(
            |op| matches!(op, Op::CreateRequirement { requirement: r, .. } if same_key(r)),
        );
        if let Some(pos) = staged_pos {
            let Op::CreateRequirement { id, requirement: r } = &mut self.staged[pos] else {
                unreachable!()
            };
            for e in &requirement.entities {
                if !r.entities.contains(e) {
                    r.entities.push(e.clone());
                }
            }
            for edge in requirement.edges {
                if !r
                    .edges
                    .iter()
                    .any(|x| x.a == edge.a && x.b == edge.b && x.rel_type == edge.rel_type)
                {
                    r.edges.push(edge);
                }
            }
            if requirement.transition.is_some() {
                r.transition = requirement.transition;
            }

            let matched = (crate::store::normalize_statement(&r.statement) != norm_statement)
                .then(|| r.statement.clone());
            r.statement = requirement.statement;
            for src in requirement.sources {
                if !r.sources.contains(&src) {
                    r.sources.push(src);
                }
            }
            let mut v = json!({"id": id.clone(), "updated": true});
            if let Some(m) = matched {
                v["matched"] = json!(m);
            }
            return Ok(v);
        }
        // A statement the store already holds updates in place. A stale anchor
        // in the same section whose statement subsumes (or is subsumed by) the
        // new one is that statement reworded: it resolves to the anchor's id.
        let existing = self
            .snapshot
            .graph
            .requirements
            .iter()
            .find(|(_, r)| same_key(r))
            .map(|(rid, _)| rid.clone())
            .or_else(|| {
                self.scope
                    .stale_anchors()
                    .iter()
                    .find(|a| {
                        self.snapshot.graph.requirements.get(*a).is_some_and(|r| {
                            r.sources.iter().any(|rs| {
                                rs.doc == source.doc
                                    && rs.section == source.section
                                    && !self.snapshot.quote_locates(&rs.doc, &rs.section, &rs.quote)
                            }) && crate::store::statement_subsumes(
                                &r.statement,
                                &requirement.statement,
                            )
                        })
                    })
                    .cloned()
            });
        if let Some(rid) = existing {
            // The reply names the statement the call landed on when it differs,
            // so a fold is never silent. Mirrors docs/compiler/tools.md#write-tools.
            let matched = self
                .snapshot
                .graph
                .requirements
                .get(&rid)
                .filter(|r| crate::store::normalize_statement(&r.statement) != norm_statement)
                .map(|r| r.statement.clone());
            self.staged_reqs.insert(rid.clone());
            self.taken_ids.insert(rid.clone());
            self.stage(Op::CreateRequirement {
                id: rid.clone(),
                requirement,
            })?;
            let mut v = json!({"id": rid, "updated": true});
            if let Some(m) = matched {
                v["matched"] = json!(m);
            }
            return Ok(v);
        }
        // A new statement: the store mints the id; a supplied id is ignored.
        self.create_requirement(requirement)
    }

    // Stage a requirement no node matches. A create under a deleted requirement's
    // statement brings that requirement back (docs/compiler/graph.md#tombstones).
    fn create_requirement(&mut self, requirement: Requirement) -> Result<Value, ToolError> {
        let mut taken = self.taken_ids.clone();
        taken.extend(self.staged_reqs.iter().cloned());
        let revived = self
            .snapshot
            .revivable_requirement(&requirement.statement)
            .filter(|id| !taken.contains(id));
        let back = revived.is_some();
        let id = revived.unwrap_or_else(|| self.snapshot.mint_req_id(&requirement, &taken));
        self.staged_reqs.insert(id.clone());
        self.taken_ids.insert(id.clone());
        self.stage(Op::CreateRequirement {
            id: id.clone(),
            requirement,
        })?;
        let mut reply = json!({"id": id, "created": true});
        if back {
            reply["revived"] = json!(true);
        }
        Ok(reply)
    }

    // The entities, edges, and transition a requirement call names. A conversational
    // edit may name none, and the ends of its edges and transition join the list.
    // Mirrors docs/compiler/follow-ups.md#what-an-edit-refuses.
    fn requirement_ends(
        &self,
        args: &Value,
    ) -> Result<(Vec<String>, Vec<ReqEdge>, Option<Transition>), ToolError> {
        let entities = self.entity_refs(args)?;
        if entities.is_empty() && !self.open() {
            return Err(ToolError::new(
                "no-entities",
                include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/tools-requirements/a-requirement-must-reference-at-least-one-aaa54.md")).into(),
            ));
        }
        let edges = match args["edges"].as_array() {
            Some(arr) => parse_edges(self, arr, Some(&entities))?,
            None => Vec::new(),
        };
        let transition = if !Self::present(&args["transition"]) {
            None
        } else {
            Some(self.parse_transition(&args["transition"], &entities)?)
        };
        let mut ends = Requirement {
            entities,
            edges,
            transition,
            ..Default::default()
        };
        if self.open() {
            ends.list_ends();
        }
        Ok((ends.entities, ends.edges, ends.transition))
    }

    // A conversational upsert whose quote its section does not contain. A requirement
    // that already states this keeps its sources; a new one is derived, with the quote
    // in its reasoning. Mirrors docs/compiler/follow-ups.md#what-an-edit-refuses.
    fn unquoted_requirement(
        &mut self,
        args: &Value,
        statement: String,
        source: SourceRef,
    ) -> Result<Value, ToolError> {
        let ends = self.requirement_ends(args)?;
        let said = self.said_already(&statement);
        if let Some((id, r)) = said.filter(|(_, r)| !r.sources.is_empty()) {
            self.kept_provenance(&id, &source, args)?;
            return self.join_requirement(id, r, statement, ends, None);
        }
        let (entities, edges, transition) = ends;
        let from = entities
            .iter()
            .filter(|e| self.known_entity(e))
            .cloned()
            .collect();
        self.stage_unquoted_requirement(Requirement {
            statement,
            entities,
            edges,
            transition,
            provenance: Some(Provenance::unquoted(from, &source)),
            reasoning: Self::opt_str(args, "reasoning"),
            ..Default::default()
        })
    }

    // upsert_requirement with the decision of a person. A requirement that says this already
    // keeps its ID. Its quote stays, because a document states it, and a derivation gives way.
    // Mirrors docs/compiler/tools.md#a-decision-no-document-states.
    fn decided_requirement(
        &mut self,
        args: &Value,
        statement: String,
        decree: Provenance,
    ) -> Result<Value, ToolError> {
        let ends = self.requirement_ends(args)?;
        if let Some((id, r)) = self.said_already(&statement) {
            let stated = r.sources.first();
            if let Some(source) = stated {
                let text = format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-requirements/a-document-says-it-already.md"
                    )),
                    id,
                    format_args!("{}#{}", source.doc, source.section)
                );
                self.advise("decision-kept-out", &text);
            }
            let decree = stated.is_none().then_some(decree);
            return self.join_requirement(id, r, statement, ends, decree);
        }
        let (entities, edges, transition) = ends;
        self.stage_unquoted_requirement(Requirement {
            statement,
            entities,
            edges,
            transition,
            provenance: Some(decree),
            reasoning: Self::opt_str(args, "reasoning"),
            ..Default::default()
        })
    }

    // The committed requirement with this statement, one with a quote before the others.
    fn said_already(&self, statement: &str) -> Option<(String, Requirement)> {
        let norm = crate::store::normalize_statement(statement);
        let requirements = self.snapshot.graph.requirements.iter();
        let same =
            requirements.filter(|(_, r)| crate::store::normalize_statement(&r.statement) == norm);
        let found = same.min_by_key(|(_, r)| r.sources.is_empty());
        found.map(|(id, r)| (id.clone(), r.clone()))
    }

    // A requirement that is there already takes the entities, edges, and transition of a
    // call beside its own, and a new origin when the call gives one.
    fn join_requirement(
        &mut self,
        id: String,
        r: Requirement,
        statement: String,
        (entities, edges, transition): (Vec<String>, Vec<ReqEdge>, Option<Transition>),
        provenance: Option<Provenance>,
    ) -> Result<Value, ToolError> {
        let mut all = r.entities;
        for entity in entities {
            if !all.contains(&entity) {
                all.push(entity);
            }
        }
        let mut tied = r.edges;
        for edge in edges {
            if !tied
                .iter()
                .any(|x| x.a == edge.a && x.b == edge.b && x.rel_type == edge.rel_type)
            {
                tied.push(edge);
            }
        }
        self.stage(Op::UpdateRequirement {
            id: id.clone(),
            statement: Some(statement),
            entities: Some(all),
            edges: Some(tied),
            transition,
            clear_transition: false,
            source: None,
            provenance,
        })?;
        Ok(json!({"id": id, "updated": true}))
    }

    pub(super) fn update_requirement_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let id = self.canon_req_id(&Self::str_arg(args, "id")?)?;
        const FIELDS: [&str; 7] = [
            "statement",
            "entities",
            "edges",
            "transition",
            "remove_transition",
            "section",
            "quote",
        ];
        Self::names_a_field(
            args,
            &FIELDS,
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/tools-requirements/name-a-field-to-change.md"
            )),
        )?;
        // An empty statement counts as absent: statement unchanged.
        let statement = Self::opt_str(args, "statement");
        // Empty means absent: [] (or [""]) leaves the entity list unchanged.
        let entities = if !Self::present(&args["entities"]) {
            None
        } else {
            match args["entities"].as_array() {
                Some(_) => Some(self.entity_refs(args)?),
                None => None,
            }
        };
        // Under an abstract-entity goal a re-point is a swap: the goal's target
        // may leave the list for a sub-entity, and no other entity the
        // statement names may be dropped. Mirrors
        // docs/compiler/goals/abstract-entity.md#gate.
        if let Some(new) = &entities {
            let splits: Vec<&str> = self
                .scope
                .goals
                .iter()
                .filter(|g| g.kind == "abstract-entity")
                .map(|g| g.target.as_str())
                .collect();
            let stored: Vec<String> = self
                .snapshot
                .graph
                .requirements
                .get(&id)
                .map(|r| {
                    r.entities
                        .iter()
                        .map(|e| self.snapshot.resolve_id(e).to_string())
                        .collect()
                })
                .unwrap_or_default();
            let dropped: Vec<&String> = stored
                .iter()
                .filter(|e| !new.contains(e) && !splits.contains(&e.as_str()))
                .collect();
            if !splits.is_empty() && !dropped.is_empty() {
                let added: Vec<&String> = new.iter().filter(|e| !stored.contains(e)).collect();
                let mut send: Vec<String> = Vec::new();
                for e in &stored {
                    if splits.contains(&e.as_str()) {
                        for a in &added {
                            if !send.contains(a) {
                                send.push((*a).clone());
                            }
                        }
                        if added.is_empty() && !send.contains(e) {
                            send.push(e.clone());
                        }
                    } else if !send.contains(e) {
                        send.push(e.clone());
                    }
                }
                return Err(ToolError::new(
                    "entities-dropped",
                    format!(
                        "{} would lose {}; a re-point under an abstract-entity goal swaps the target for the sub-entity and keeps every other entity the statement names: send entities [{}]",
                        id,
                        dropped.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
                        send.join(", ")
                    ),
                ));
            }
        }
        // The entities the edges and the transition are checked against: the
        // revised list, or the one the requirement has by now.
        let listed: Vec<String> = entities.clone().unwrap_or_else(|| {
            let held = self.requirement_after(&id);
            held.map(|r| r.entities).unwrap_or_default()
        });
        // A filled-in blank is gone by here, so an empty list takes the edges off.
        // Mirrors docs/compiler/tools.md#validation-and-errors.
        let edges = args["edges"]
            .as_array()
            .map(|arr| parse_edges(self, arr, Some(&listed)))
            .transpose()?;
        let clear_transition = args["remove_transition"].as_bool() == Some(true);
        let transition = if clear_transition || !Self::present(&args["transition"]) {
            None
        } else {
            Some(self.parse_transition(&args["transition"], &listed)?)
        };
        let (entities, edges) = match entities {
            Some(listed) => {
                let settled = clear_transition || transition.is_some();
                let (listed, edges) = self.with_ends(&id, listed, edges, settled);
                (Some(listed), edges)
            }
            None => (None, edges),
        };

        // A revision may re-anchor its provenance: section plus quote, both or
        // neither. The quote must locate, same gate as a fresh upsert.
        // The common miscall is passing the statement as the quote while only
        // meaning to change `entities`; name the existing anchor so the repair
        // is to drop the two fields, not to guess another sentence.
        let anchor_hint = || {
            match self.snapshot.graph.requirements.get(&id).and_then(|r| r.sources.first()) {
            Some(src) => format!(
                "{} is anchored at {}#{} quoting \"{}\". `quote` is the document's own sentence, never the statement. To change only the entities or edges, omit `section` and `quote`",
                id,
                src.doc,
                src.section,
                crate::llm::truncate(&src.quote, 120)
            ),
            None => include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/tools-requirements/quote-is-the-document-s-own-sentence-d01d1.md")).to_string(),
        }
        };
        let mut missing: Option<SourceRef> = None;
        let source = match (Self::opt_str(args, "section"), Self::opt_str(args, "quote")) {
            (Some(section), Some(q)) => {
                let (doc, sec) = self
                    .resolve_section(&section)
                    .map_err(|e| ToolError::new(&e.rule, format!("{}; {}", e.message, anchor_hint())))?;
                if let Some(wd) = self.scope.reads_without(&doc) {
                    let reference_repair = crate::input::is_blob(&self.snapshot, &wd, "/")
                        && self.snapshot.graph.requirements.get(&id)
                            .and_then(|r| r.sources.first())
                            .is_some_and(|source| source.doc == doc && source.section == sec)
                        && crate::input::staged_requirement_links(
                            &self.snapshot,
                            &[Op::UpdateRequirement {
                                id: id.clone(),
                                source: Some(SourceRef { doc: doc.clone(), section: sec.clone(), quote: q.clone() }),
                                statement: None, entities: None, edges: None,
                                transition: None,
                                clear_transition: false,  provenance: None,
                            }],
                        ).get(&wd).is_some_and(|linking| linking.contains(&id));
                    if !reference_repair {
                        return Err(ToolError::new(
                            "wrong-document",
                            format!(
                                "source cites {} but this batch reconciles {}; quote the sentence from {}'s own sections",
                                doc, wd, wd
                            ),
                        ));
                    }
                }
                match self
                    .quoted(doc, sec, &q)
                    .map_err(|e| ToolError::new(&e.rule, format!("{}; {}", e.message, anchor_hint())))?
                {
                    Quoted::Found(source) => Some(source),
                    Quoted::Missing(source) => {
                        missing = Some(source);
                        None
                    }
                }
            }
            (None, None) => None,
            _ => {
                return Err(ToolError::new(
                    "bad-argument",
                    format!("re-anchoring needs both section and quote; pass the two together or neither. {}", anchor_hint()),
                ))
            }
        };
        // A quote that does not locate leaves the sources that still do. With none left
        // the requirement is derived, and the quote stays in its reasoning.
        // Mirrors docs/compiler/follow-ups.md#what-an-edit-refuses.
        let provenance = match missing {
            Some(source) if self.states_a_source(&id) => {
                self.kept_provenance(&id, &source, args)?;
                None
            }
            Some(source) => Some(Provenance::unquoted(
                entities
                    .as_ref()
                    .unwrap_or(&listed)
                    .iter()
                    .filter(|e| self.known_entity(e))
                    .cloned()
                    .collect(),
                &source,
            )),
            None => None,
        };
        self.stage(Op::UpdateRequirement {
            id: id.clone(),
            statement,
            entities,
            edges,
            transition,
            clear_transition,
            source,
            provenance,
        })?;
        Ok(json!({"id": id, "updated": true}))
    }

    // Whether a recorded requirement has a source its section still contains.
    fn states_a_source(&self, id: &str) -> bool {
        self.snapshot.graph.requirements.get(id).is_some_and(|r| {
            r.sources
                .iter()
                .any(|s| self.snapshot.quote_locates(&s.doc, &s.section, &s.quote))
        })
    }

    pub(super) fn delete_requirement_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let id = self.canon_req_id(&Self::str_arg(args, "id")?)?;
        let reason = Self::str_arg(args, "reason")?;
        self.stage(Op::DeleteRequirement {
            id: id.clone(),
            reason,
        })?;
        Ok(json!({"id": id, "deleted": true}))
    }

    // upsert_requirement with derived provenance: a statement the documents do not
    // state, keyed on the statement within its `from` set, minted as `req:x-<n>`.
    // Mirrors docs/compiler/model/requirement.md#identity.
    fn upsert_derived_requirement(
        &mut self,
        args: &Value,
        statement: String,
    ) -> Result<Value, ToolError> {
        let (entities, edges, transition) = self.requirement_ends(args)?;
        let provenance = self.parse_derived(&args["provenance"])?;
        self.stage_unquoted_requirement(Requirement {
            statement,
            entities,
            edges,
            transition,
            provenance: Some(provenance),
            reasoning: Self::opt_str(args, "reasoning"),
            ..Default::default()
        })
    }

    // A requirement that no document states, derived or decided by a person.
    fn stage_unquoted_requirement(&mut self, requirement: Requirement) -> Result<Value, ToolError> {
        let norm = crate::store::normalize_statement(&requirement.statement);
        let origin = requirement.provenance.clone();
        let same_key = |r: &Requirement| {
            r.sources.is_empty()
                && crate::store::same_origin(&r.provenance, &origin)
                && crate::store::normalize_statement(&r.statement) == norm
        };
        let staged_pos = self.staged.iter().position(
            |op| matches!(op, Op::CreateRequirement { requirement: r, .. } if same_key(r)),
        );
        if let Some(pos) = staged_pos {
            let Op::CreateRequirement { id, requirement: r } = &mut self.staged[pos] else {
                unreachable!()
            };
            for e in &requirement.entities {
                if !r.entities.contains(e) {
                    r.entities.push(e.clone());
                }
            }
            for edge in requirement.edges {
                if !r
                    .edges
                    .iter()
                    .any(|x| x.a == edge.a && x.b == edge.b && x.rel_type == edge.rel_type)
                {
                    r.edges.push(edge);
                }
            }
            if requirement.transition.is_some() {
                r.transition = requirement.transition;
            }

            r.statement = requirement.statement;
            return Ok(json!({"id": id.clone(), "updated": true}));
        }
        if let Some(rid) = self
            .snapshot
            .graph
            .requirements
            .iter()
            .find(|(_, r)| same_key(r))
            .map(|(rid, _)| rid.clone())
        {
            self.staged_reqs.insert(rid.clone());
            self.taken_ids.insert(rid.clone());
            self.stage(Op::CreateRequirement {
                id: rid.clone(),
                requirement,
            })?;
            return Ok(json!({"id": rid, "updated": true}));
        }
        let decided = matches!(requirement.provenance, Some(Provenance::Decree { .. }));
        let mut reply = self.create_requirement(requirement)?;
        reply["note"] = json!(match decided {
            true => include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/tools-requirements/decided-by-a-person.md"
            ))
            .trim(),
            false => "a derived statement; a ratification proposal asks the owner to state it in the documents",
        });
        Ok(reply)
    }
}

impl ToolSession {
    pub(super) fn requirement_source_tool(
        &mut self,
        args: &Value,
        remove: bool,
    ) -> Result<Value, ToolError> {
        let id = self.canon_req_id(&Self::str_arg(args, "id")?)?;
        let (doc, section) = self.resolve_section(&Self::str_arg(args, "section")?)?;
        let quote = Self::str_arg(args, "quote")?;
        let quote = if remove {
            quote
        } else {
            self.check_quote(&doc, &section, &quote)?
        };
        let source = SourceRef {
            doc,
            section,
            quote,
        };
        let op = if remove {
            Op::RemoveRequirementSource {
                id: id.clone(),
                source,
                reason: Self::str_arg(args, "reason")?,
            }
        } else {
            Op::AddRequirementSource {
                id: id.clone(),
                source,
            }
        };
        self.stage(op)?;
        Ok(json!({"id": id, "updated": true}))
    }
    pub(super) fn merge_requirements_tool(&mut self, args: &Value) -> Result<Value, ToolError> {
        let keep = self.canon_req_id(&Self::str_arg(args, "keep")?)?;
        let absorb = self.canon_req_id(&Self::str_arg(args, "absorb")?)?;
        let reason = Self::str_arg(args, "reason")?;
        let before = self.ended_by_merges();
        self.stage(Op::MergeRequirements {
            keep: keep.clone(),
            absorb,
            reason,
        })?;
        let mut reply = json!({"id": keep, "merged": true});
        let ended = self.ended_by_merges();
        let ended: Vec<&String> = ended.difference(&before).collect();
        if !ended.is_empty() {
            reply["resolved"] = json!(ended);
        }
        Ok(reply)
    }
}
