//! Exact pair selection for unscoped MCP servings. See docs/frontends/mcp.md#exact-pair-review-scope.
use super::*;
use crate::board::{Batch, Board};
use crate::project::Project;
use sha2::{Digest, Sha256};

pub(super) fn exact_call(params: &Value) -> bool {
    matches!(params["name"].as_str(), Some("goals" | "begin_goals"))
        && (params["arguments"].get("reviewPairs").is_some()
            || params["arguments"].get("reviewScope").is_some())
}

#[derive(serde::Serialize)]
pub(super) struct ReviewPair<'a> {
    #[serde(skip)]
    index: usize,
    goal: &'a str,
    fingerprint: String,
}

pub(super) struct ReviewSelection<'a> {
    pub(super) batch: Batch,
    pub(super) scope: Vec<ReviewPair<'a>>,
    pub(super) endpoints: BTreeMap<&'a str, Value>,
}

pub(super) struct ReviewSnapshot {
    pub(super) store: Store,
    pub(super) project: Project,
    pub(super) control: crate::control::Control,
    pub(super) board: Board,
    pub(super) pending_docs: Option<(u64, crate::reconcile::ParsedDocs)>,
    pub(super) inputs: Option<(u64, BTreeMap<String, String>)>,
}

fn evidence_bytes(scope: &[ReviewPair<'_>], endpoints: &BTreeMap<&str, Value>) -> usize {
    serde_json::to_vec(&(scope, endpoints)).unwrap().len()
}

impl ReviewSelection<'_> {
    pub(super) fn initial_context(
        &self,
        store: &Store,
        goals: &[Goal],
        budget: usize,
    ) -> Result<(crate::context::LoadedSet, crate::session::SkillState), Value> {
        let (mut loaded, skills) = crate::session::initial_loaded_excluding(store, goals, |id| {
            self.endpoints.contains_key(id)
        });
        let evidence = evidence_bytes(&self.scope, &self.endpoints);
        if loaded
            .used()
            .saturating_add(skills.rendered_chars())
            .saturating_add(evidence)
            > budget
        {
            return Err(does_not_fit(&self.scope));
        }
        loaded.budget = budget - evidence;
        loaded.high_water = loaded.high_water.min(loaded.budget);
        Ok((loaded, skills))
    }
}

impl McpServer {
    pub(super) fn exact_review_allowed(&self) -> Result<(), Value> {
        if self.bridge.only.is_some() || self.bridge.build_token.is_some() || self.bridge.packaged {
            return Err(
                json!({"error":{"rule":"wrong-target","message":"exact pair review requires an unscoped serving"}}),
            );
        }
        Ok(())
    }

    pub(super) fn review_snapshot(&self) -> Result<ReviewSnapshot, Value> {
        let mut store = Store::load_read_only(&self.out);
        if !store.load_errors.is_empty() {
            return Err(
                json!({"error":{"rule":"store-unreadable","message":store.load_errors.join("; ")}}),
            );
        }
        let project = self.current_project();
        let (parsed, _) = crate::reconcile::parse_all(&project);
        let base_generation = store.status.generation;
        let docs_changed = store.docs.len() != parsed.len()
            || parsed.iter().any(|(doc, (hash, _))| {
                store
                    .docs
                    .get(doc)
                    .is_none_or(|record| &record.content_hash != hash)
            });
        let hashes = parsed
            .iter()
            .map(|(doc, (hash, _))| (doc.clone(), hash.clone()))
            .collect();
        store.sync_docs_in_memory(&parsed);
        let control = crate::control::Control::load(&project, &self.out);
        let board = Board::derive_for_selection(&store, &project, &control);
        Ok(ReviewSnapshot {
            store,
            project,
            control,
            board,
            pending_docs: docs_changed.then_some((base_generation, parsed)),
            inputs: Some((base_generation, hashes)),
        })
    }

    pub(super) fn list_review_scope(&self, pairs: &Value) -> Result<Value, Value> {
        self.exact_review_allowed()?;
        let pairs = request_items(pairs)?;
        let ReviewSnapshot {
            store,
            project,
            board,
            ..
        } = self.review_snapshot()?;
        let review = select(&store, &board, &project, pairs, Some(self.context_budget))?;
        Ok(json!({"reviewScope": review.scope, "reviewEndpoints": review.endpoints}))
    }
}

pub(super) fn bad_request(message: &str) -> Value {
    json!({"error":{"rule":"invalid-review-scope","message":message}})
}

pub(super) fn request_items(value: &Value) -> Result<&[Value], Value> {
    value
        .as_array()
        .filter(|items| !items.is_empty())
        .map(Vec::as_slice)
        .ok_or_else(|| bad_request("exact pair review requires a nonempty array"))
}

fn digest(value: &Value) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(value).unwrap()))
}

fn pair_sides(id: &str) -> Option<(&str, &str)> {
    let (a, b) = crate::goals::pair_members(id.strip_prefix("g:rejudge-pair:")?)?;
    let valid = |side: &str| {
        side.strip_prefix("req:").is_some_and(|slug| {
            !slug.is_empty() && !slug.contains('~') && !slug.chars().any(char::is_whitespace)
        })
    };
    (a < b && valid(a) && valid(b)).then_some((a, b))
}

fn endpoint(store: &Store, id: &str) -> Value {
    let resolved = store.resolve_id(id);
    let Some(r) = store.graph.requirements.get(resolved) else {
        return json!({"state":"missing","resolvedId":resolved});
    };
    json!({
        "state": if id == resolved { "live" } else { "redirected" },
        "resolvedId": resolved,
        "statement": r.statement,
        "sources": r.sources,
        "provenance": r.provenance,
        "entities": r.entities,
        "edges": r.edges,
        "transition": r.transition,
    })
}

fn endpoint_fingerprint(store: &Store, endpoint: &Value) -> String {
    let entities: Vec<_> = endpoint["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|id| {
            let resolved = store.resolve_id(id);
            let fact = store.graph.entities.get(resolved).map(|e| {
                json!({
                    "name":e.name, "definition":e.definition, "aliases":e.aliases,
                    "scope":e.scope, "stereotype":e.stereotype, "parent":e.parent,
                })
            });
            (resolved, fact)
        })
        .collect();
    digest(&json!([endpoint, entities]))
}

fn does_not_fit(scope: &[ReviewPair<'_>]) -> Value {
    let mismatches: Vec<_> = scope
        .iter()
        .map(|pair| json!({"goal":pair.goal,"reason":"scope-does-not-fit"}))
        .collect();
    json!({"error":{"rule":"review-scope-mismatch","message":"the selected pairs do not fit one scheduled batch"},"mismatches":mismatches,"validScope":[]})
}

fn scope_mismatch(mut mismatches: Vec<Value>, valid: &[ReviewPair<'_>]) -> Value {
    mismatches.sort_by_key(|row| row["index"].as_u64());
    json!({"error":{"rule":"review-scope-mismatch","message":"one or more requested pairs could not be selected"},"mismatches":mismatches,"validScope":valid})
}

fn preview_does_not_fit(mut mismatches: Vec<Value>, eligible: &[ReviewPair<'_>]) -> Value {
    mismatches.extend(
        eligible
            .iter()
            .map(|pair| json!({"index":pair.index,"goal":pair.goal,"reason":"scope-does-not-fit"})),
    );
    let mut error = scope_mismatch(mismatches, &[]);
    error["error"]["message"] = json!(
        "The eligible pairs do not fit together. Explicitly choose a smaller scope from eligibleScope."
    );
    error["eligibleScope"] = json!(eligible);
    error
}

pub(super) fn select<'a>(
    store: &Store,
    board: &Board,
    project: &Project,
    items: &'a [Value],
    preview_budget: Option<usize>,
) -> Result<ReviewSelection<'a>, Value> {
    let opening = preview_budget.is_none();
    let id_of = |item: &'a Value| {
        if opening {
            item["goal"].as_str()
        } else {
            item.as_str()
        }
    };
    let mut seen = BTreeSet::new();
    let duplicates: BTreeSet<_> = items
        .iter()
        .filter_map(id_of)
        .filter(|id| !seen.insert(*id))
        .collect();
    let mut candidates = Vec::new();
    let mut mismatches = Vec::new();
    let mut endpoints = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let goal = id_of(item);
        let result = (|| {
            let id = goal.ok_or("invalid-entry")?;
            let (a, b) = pair_sides(id).ok_or("invalid-pair-id")?;
            if duplicates.contains(id) {
                return Err("duplicate-id");
            }
            let supplied = if opening {
                if item.as_object().is_some_and(|entry| {
                    entry
                        .keys()
                        .any(|key| !matches!(key.as_str(), "goal" | "fingerprint"))
                }) {
                    return Err("invalid-entry");
                }
                Some(
                    item["fingerprint"]
                        .as_str()
                        .filter(|hash| {
                            hash.len() == 64
                                && hash
                                    .bytes()
                                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                        })
                        .ok_or("invalid-fingerprint")?,
                )
            } else {
                None
            };
            if !board.open(id) {
                return Err(if board.waiting.contains_key(id) {
                    "waiting"
                } else {
                    "not-open"
                });
            }
            if board.gated.contains(id) {
                return Err("awaiting-release");
            }
            if !board.is_ready(id) {
                return Err("not-ready");
            }
            for side in [a, b] {
                endpoints
                    .entry(side)
                    .or_insert_with(|| endpoint(store, side));
            }
            candidates.push((index, id, a, b, supplied));
            Ok(())
        })();
        if let Err(reason) = result {
            mismatches.push(json!({"index":index,"goal":goal,"reason":reason}));
        }
    }

    let endpoint_hashes: BTreeMap<_, _> = endpoints
        .iter()
        .map(|(&id, value)| (id, endpoint_fingerprint(store, value)))
        .collect();
    // Index only diagnostics that a requested pair could see, once per selection.
    let mut diagnostics: BTreeMap<&str, BTreeMap<&str, String>> = BTreeMap::new();
    for (id, diagnostic) in &store.graph.diagnostics {
        if diagnostic.lifecycle != "open" || crate::tools::harness_owned_rule(&diagnostic.rule) {
            continue;
        }
        let mut subjects = diagnostic
            .subjects
            .iter()
            .filter(|subject| endpoints.contains_key(subject.as_str()))
            .peekable();
        if subjects.peek().is_none() {
            continue;
        }
        let hash = digest(&json!(diagnostic));
        for subject in subjects {
            diagnostics
                .entry(subject)
                .or_default()
                .insert(id, hash.clone());
        }
    }

    let mut scope = Vec::new();
    for (index, goal, a, b, supplied) in candidates {
        let findings: BTreeMap<_, _> = [a, b]
            .into_iter()
            .filter_map(|side| diagnostics.get(side))
            .flatten()
            .collect();
        // Cause, hints and waiting counts can change as other pairs are repacked.
        let fingerprint = digest(&json!([
            "jazyk-review-v1",
            project.set_id,
            goal,
            endpoint_hashes[a],
            endpoint_hashes[b],
            findings
        ]));
        if supplied.is_some_and(|hash| hash != fingerprint) {
            mismatches.push(json!({"index":index,"goal":goal,"reason":"stale-evidence"}));
        } else {
            scope.push(ReviewPair {
                index,
                goal,
                fingerprint,
            });
        }
    }
    if !mismatches.is_empty() && (opening || scope.is_empty()) {
        return Err(scope_mismatch(mismatches, &scope));
    }

    let ready = scope
        .iter()
        .filter_map(|pair| board.goal(pair.goal))
        .collect();
    let mut batches = board.pack_ready(store, project, ready);
    if batches.len() != 1 || batches[0].goals.len() != scope.len() {
        return Err(if mismatches.is_empty() {
            does_not_fit(&scope)
        } else {
            preview_does_not_fit(mismatches, &scope)
        });
    }
    let review = ReviewSelection {
        batch: batches.remove(0),
        scope,
        endpoints,
    };
    if let Some(budget) = preview_budget {
        let goals: Vec<Goal> = review
            .batch
            .goals
            .iter()
            .filter_map(|id| board.goal(id))
            .cloned()
            .collect();
        if let Err(error) = review.initial_context(store, &goals, budget) {
            return Err(if mismatches.is_empty() {
                error
            } else {
                preview_does_not_fit(mismatches, &review.scope)
            });
        }
    }
    if mismatches.is_empty() {
        Ok(review)
    } else {
        // Preview has no supplied fingerprints, so the endpoints belong to this subset.
        let mut error = scope_mismatch(mismatches, &review.scope);
        error["reviewEndpoints"] = json!(review.endpoints);
        Err(error)
    }
}
