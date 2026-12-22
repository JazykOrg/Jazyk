// What a conversational edit does where a batch is refused: names no node answers to yet,
// and quotes their section does not contain. Also what goes along with an entity taken off
// a requirement.
// Mirrors docs/compiler/follow-ups.md#what-an-edit-refuses.
use super::*;

// A quote after its gate: located in its section, or kept as given.
pub(super) enum Quoted {
    Found(SourceRef),
    // The fact it was for is derived, and `unquoted-fact` says so.
    Missing(SourceRef),
}

// The prefixes of ids that name no entity.
const OTHER_KINDS: [&str; 8] = [
    "req:", "crit:", "view:", "diag:", "sm:", "rel:", "scope:", "g:",
];

impl ToolSession {
    // An entity a call names. A batch names live entities only. A conversational edit may
    // name one that does not exist: the reference takes the id its name would get, and
    // dangles until the entity is created.
    pub(super) fn entity_ref(&self, raw: &str) -> Result<String, ToolError> {
        if let Some(id) = self.canon_entity_id(raw) {
            return Ok(id);
        }
        let name = raw.trim();
        if !self.open() || name.contains('#') || OTHER_KINDS.iter().any(|k| name.starts_with(k)) {
            return Err(self.unknown_entity_error(raw));
        }
        let name = name.strip_prefix("ent:").unwrap_or(name);
        Ok(format!("ent:{}", crate::ids::slug(name)))
    }

    // The `entities` argument: each one resolved, once.
    pub(super) fn entity_refs(&self, args: &Value) -> Result<Vec<String>, ToolError> {
        let mut out: Vec<String> = Vec::new();
        for raw in Self::str_list(args, "entities") {
            let id = self.entity_ref(&raw)?;
            if !out.contains(&id) {
                out.push(id);
            }
        }
        Ok(out)
    }

    // A new entity list for a requirement, and what goes with it, in a batch as in a
    // conversation. The subject of the recorded transition stays listed, unless the call
    // settles the transition, as nothing else says what changes state. A recorded edge goes
    // along with an end that leaves. Under a goal that swaps its entity for a part of it,
    // the edge names the part.
    // Mirrors docs/compiler/tools.md#write-tools.
    pub(super) fn with_ends(
        &mut self,
        id: &str,
        mut listed: Vec<String>,
        edges: Option<Vec<ReqEdge>>,
        settled: bool,
    ) -> (Vec<String>, Option<Vec<ReqEdge>>) {
        let Some(mut held) = self.requirement_after(id) else {
            return (listed, edges);
        };
        let live = |raw: &str| self.snapshot.resolve_id(raw).to_string();
        let subject = held.transition.as_ref().map(|t| live(&t.subject));
        let kept = subject.filter(|s| !settled && !listed.contains(s));
        listed.extend(kept.clone());
        let edges = edges.or_else(|| {
            let before: Vec<String> = held.entities.iter().map(|e| live(e)).collect();
            let left: Vec<&String> = before.iter().filter(|e| !listed.contains(e)).collect();
            let came: Vec<&String> = listed.iter().filter(|e| !before.contains(e)).collect();
            let splits = (self.scope.goals.iter()).any(|g| g.kind == "abstract-entity");
            let mut swapped = false;
            if let (true, [whole], [part]) = (splits, left.as_slice(), came.as_slice()) {
                for end in held.edges.iter_mut().flat_map(|e| [&mut e.a, &mut e.b]) {
                    if live(end) == **whole {
                        *end = (*part).clone();
                        swapped = true;
                    }
                }
            }
            let fewer = held.edges_among(&listed, live);
            fewer.or_else(|| swapped.then_some(held.edges))
        });
        if let Some(subject) = kept {
            self.advise(
                "transition-subject",
                &format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/tools-open/transition-subject-kept.md"
                    )),
                    subject, id
                ),
            );
        }
        (listed, edges)
    }

    // An entity or requirement a call names, by the same rule.
    pub(super) fn node_ref(&self, raw: &str) -> Option<String> {
        if let Some(id) = self.node_known(raw) {
            return Some(id);
        }
        let id = raw.trim();
        if !self.open() || id.contains('#') {
            return None;
        }
        if id.starts_with("req:") || id.starts_with("crit:") {
            return Some(id.to_string());
        }
        self.entity_ref(id).ok()
    }

    // The quote gate of a write. A batch is refused when the section does not contain the
    // text. A conversational edit goes on with the quote as it was given.
    pub(super) fn quoted(
        &self,
        doc: String,
        section: String,
        quote: &str,
    ) -> Result<Quoted, ToolError> {
        match self.check_quote(&doc, &section, quote) {
            Ok(quote) => Ok(Quoted::Found(SourceRef {
                doc,
                section,
                quote: quote.trim().to_string(),
            })),
            Err(e) if self.open() && e.rule == "quote-not-found" => {
                Ok(Quoted::Missing(SourceRef {
                    doc,
                    section,
                    quote: quote.trim().to_string(),
                }))
            }
            Err(e) => Err(e),
        }
    }

    // A fact that has a provenance keeps it when the quote for it does not locate. A call
    // that gave nothing but the quote has nothing left to apply, so it is refused.
    pub(super) fn kept_provenance(
        &mut self,
        id: &str,
        missing: &SourceRef,
        args: &Value,
    ) -> Result<(), ToolError> {
        let rest = args
            .as_object()
            .into_iter()
            .flatten()
            .any(|(field, value)| {
                !matches!(
                    field.as_str(),
                    "id" | "section" | "quote" | "reason" | "reasoning"
                ) && Self::present(value)
            });
        if !rest {
            self.check_quote(&missing.doc, &missing.section, &missing.quote)?;
        }
        self.advise(
            "quote-not-found",
            &format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-open/quote-not-found-kept.md"
                )),
                missing.doc, missing.section, id
            ),
        );
        Ok(())
    }

    // The nearest entity every one of these parents sits under, `None` for the scope root.
    pub(super) fn common_parent(&self, parents: &[Option<String>]) -> Option<String> {
        let chain = |start: &Option<String>| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            let mut cur = start.clone();
            while let Some(p) = cur {
                if out.contains(&p) {
                    break;
                }
                cur = self.parent_of(&p);
                out.push(p);
            }
            out
        };
        let (first, rest) = parents.split_first()?;
        let rest: Vec<Vec<String>> = rest.iter().map(chain).collect();
        chain(first)
            .into_iter()
            .find(|p| rest.iter().all(|c| c.contains(p)))
    }
}
