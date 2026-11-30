use super::*;
use crate::board::Board;
use crate::control::Control;
use crate::gen::Ledger;
use crate::project::Project;

type ToolResult = Result<Value, Value>;

fn error(rule: &str, message: impl Into<String>) -> Value {
    json!({"error": {"rule": rule, "message": message.into()}})
}

pub(super) fn reply(result: ToolResult) -> Value {
    match result {
        Ok(value) => text_result(value, false),
        Err(value) => text_result(value, true),
    }
}

// Project every stage from the same graph, control and ledger versions. Taking
// the ledger lock after the graph read avoids waiting for redo while it is held.
fn snapshot<T>(
    project: &Project,
    out: &std::path::Path,
    read: impl FnOnce(&Store, &Board, &Control, &Result<String, Value>) -> Result<T, Value>,
) -> Result<T, Value> {
    let mut store = Store::load_read_only(out);
    if !store.load_errors.is_empty() {
        return Err(error("store-read", store.load_errors.join("; ")));
    }
    let generation = store.status.generation;
    let inputs = crate::input::scan(project);
    let revisions = input_digest(&inputs);
    let (parsed, _) = crate::reconcile::parse_scanned(project, inputs);
    let ledger_lock = Ledger::lock(out);
    if !ledger_lock.acquired() {
        return Err(error(
            "ledger-lock",
            "Could not acquire the ledger snapshot lock.",
        ));
    }
    let control = Control::load(project, out);
    store.sync_docs_in_memory(&parsed);
    let mut board = Board::derive(&store, project, &control);
    board.committed_generation = generation;
    let result = read(&store, &board, &control, &revisions)?;
    if !Store::matches_committed_generation(out, generation) {
        return Err(error(
            "store-moved",
            "The committed graph moved during the ledger read; retry.",
        ));
    }
    Ok(result)
}

fn binding_scope_mismatch() -> Value {
    error(
        "binding-scope-mismatch",
        "Every requested requirement must be ready under the exact lead owner.",
    )
}

fn owner(store: &Store, args: &Value) -> Result<String, Value> {
    let id = args["entity"]
        .as_str()
        .ok_or_else(|| error("bad-argument", "entity must be an entity ID string"))?;
    let canonical = store.resolve_id(id);
    if !store.graph.entities.contains_key(canonical) {
        return Err(error("unknown-id", format!("unknown entity `{id}`")));
    }
    Ok(canonical.to_string())
}

impl McpServer {
    pub(super) fn binding_progress(&self, args: &Value) -> ToolResult {
        let project = self.current_project();
        snapshot(&project, &self.out, |store, board, _, _| {
            let entity = owner(store, args)?;
            let mut progress = json!({
                "entity": entity, "previewGeneration": board.generation,
                "committedGeneration": board.committed_generation,
            });
            for kind in ["bind", "generate", "verify"] {
                let mut count = 0;
                let mut ready = 0;
                let mut gated = 0;
                let mut reasons = BTreeMap::<String, usize>::new();
                let mut blocked_by = BTreeMap::<String, usize>::new();
                for goal in board.goals.iter().filter(|goal| goal.kind == kind) {
                    let target = if kind == "generate" {
                        Some(goal.target.as_str())
                    } else {
                        goal.change["entity"].as_str()
                    };
                    if !target.is_some_and(|id| store.resolve_id(id) == entity) {
                        continue;
                    }
                    count += 1;
                    ready += usize::from(board.is_ready(&goal.id));
                    gated += usize::from(board.gated.contains(&goal.id));
                    if let Some(reason) = goal.change["reason"].as_str() {
                        *reasons.entry(reason.to_string()).or_default() += 1;
                    }
                    if let Some(reason) = board.readiness.get(&goal.id).and_then(|r| r.reason()) {
                        *blocked_by.entry(reason.to_string()).or_default() += 1;
                    }
                }
                progress[kind] = json!({
                    "count": count, "readyCount": ready, "gatedCount": gated,
                    "otherCount": count - ready - gated,
                    "reasons": reasons, "blockedBy": blocked_by,
                });
            }
            Ok(progress)
        })
    }
}

const MAX_COHORT: usize = 20;

fn input_digest(inputs: &BTreeMap<String, crate::input::Input>) -> Result<String, Value> {
    let mut revisions = BTreeMap::new();
    for (doc, input) in inputs {
        let (hash, _) = input.as_ref().map_err(|message| {
            error(
                "input-read",
                format!("Cannot verify input `{doc}`: {message}"),
            )
        })?;
        revisions.insert(doc, hash);
    }
    Ok(crate::task_runtime::digest(
        json!(revisions).to_string().as_bytes(),
    ))
}

fn binding_fence(
    store: &Store,
    ledger: &Ledger,
    gs: &crate::gen::GenSettings,
    inputs: &str,
    rid: &str,
) -> String {
    let criteria: BTreeMap<_, _> = store
        .criteria_of(rid)
        .into_iter()
        .filter_map(|id| {
            store
                .graph
                .criteria
                .get(&id)
                .map(|criterion| (id, criterion))
        })
        .collect();
    crate::task_runtime::digest(
        json!({
            "store": store.out, "generation": store.status.generation,
            "inputs": inputs, "settings": gs, "id": rid,
            "requirement": store.graph.requirements.get(rid),
            "criteria": criteria, "row": ledger.requirements.get(rid),
        })
        .to_string()
        .as_bytes(),
    )
}

impl McpServer {
    pub(super) fn begin_binding_cohort(&self, args: &Value) -> ToolResult {
        let requested = args["requirements"]
            .as_array()
            .filter(|ids| (1..=MAX_COHORT).contains(&ids.len()))
            .ok_or_else(|| {
                error(
                    "bad-argument",
                    format!("requirements must contain 1–{MAX_COHORT} IDs"),
                )
            })?;
        let ids = requested
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| error("bad-argument", "requirements must contain only ID strings"))?;
        if args.get("requirement").is_some()
            || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
        {
            return Err(error(
                "bad-argument",
                "choose the cohort selector alone and provide distinct IDs",
            ));
        }
        let project = self.current_project();
        let settings = crate::gen::GenSettings::resolve(&project);
        if project.config_error.is_some() || !settings.configured {
            return Err(error(
                "source-mapping",
                "Configure the current deliverable and source selection before opening a cohort.",
            ));
        }
        if let Some(indices) = args["entity"]
            .as_str()
            .and_then(|entity| Store::committed_binding_mismatches(&self.out, entity, &ids))
            .filter(|indices| !indices.is_empty())
        {
            let mut refusal = binding_scope_mismatch();
            refusal["checked"] = json!({"ownership": true, "release": false, "inputPreview": false, "readiness": false});
            refusal["mismatches"] = json!(indices.iter().map(|&index| json!({
                "index": index, "requirement": ids[index], "reason": "wrong-owner-or-unknown-id",
            })).collect::<Vec<_>>());
            refusal["readinessDeferred"] = json!(ids
                .iter()
                .enumerate()
                .filter(|(index, _)| !indices.contains(index))
                .map(|(index, id)| json!({"index": index, "requirement": id}))
                .collect::<Vec<_>>());
            return Err(refusal);
        }
        snapshot(&project, &self.out, |store, board, control, revisions| {
            let entity = owner(store, args)?;
            if args["entity"].as_str() != Some(entity.as_str()) {
                return Err(error(
                    "bad-argument",
                    "entity must be the canonical lead owner ID",
                ));
            }
            if board.generation != board.committed_generation {
                return Err(error(
                    "input-preview",
                    "Reconcile the current input preview before opening a binding cohort.",
                ));
            }
            if !control.allows_generation(board.committed_generation) {
                return Err(error(
                    "awaiting-release",
                    "Manual binding requires a current generation release.",
                ));
            }
            let mismatches: Vec<Value> = ids
                .iter()
                .enumerate()
                .filter_map(|(index, rid)| {
                    let gid = format!("g:bind:{rid}");
                    let lead = store
                        .graph
                        .requirements
                        .get(*rid)
                        .and_then(|r| r.entities.first())
                        .map(|id| store.resolve_id(id));
                    let reason = if lead != Some(entity.as_str()) {
                        "wrong-owner-or-unknown-id"
                    } else if !board.is_ready(&gid) {
                        board
                            .readiness
                            .get(&gid)
                            .and_then(|r| r.reason())
                            .unwrap_or("no-ready-bind-goal")
                    } else {
                        return None;
                    };
                    Some(json!({"index": index, "requirement": rid, "reason": reason}))
                })
                .collect();
            if !mismatches.is_empty() {
                let mut refusal = binding_scope_mismatch();
                refusal["mismatches"] = json!(mismatches);
                return Err(refusal);
            }
            let ledger = Ledger::load(&self.out);
            if let Some(message) = &ledger.unreadable {
                return Err(error("ledger-read", message.clone()));
            }
            let inputs = revisions.as_ref().map_err(Clone::clone)?;
            let mut shared = serde_json::Map::new();
            let mut rows = Vec::with_capacity(ids.len());
            for rid in ids {
                let mut row = crate::bind::task_with_ledger(store, rid, &settings, &ledger)
                    .map_err(|message| error("binding-scope-mismatch", message))?;
                for key in [
                    "deliverable",
                    "sourceSelection",
                    "criteriaNote",
                    "pathsNote",
                    "medium",
                    "mediumNote",
                    "mediumWarning",
                    "build",
                    "testConventions",
                    "testConventionsNote",
                    "entityFiles",
                ] {
                    if let Some(value) = row.as_object_mut().unwrap().remove(key) {
                        shared.entry(key.to_owned()).or_insert(value);
                    }
                }
                row["bindingFence"] = json!(binding_fence(store, &ledger, &settings, inputs, rid));
                rows.push(row);
            }
            Ok(json!({
                "entity": entity, "committedGeneration": board.committed_generation,
                "instructionSkill": crate::agent_workflows::bind_reference(),
                "shared": shared, "rows": rows,
            }))
        })
    }

    pub(super) fn record_cohort_binding(&self, args: &Value) -> ToolResult {
        let fence = args["bindingFence"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                error(
                    "bad-argument",
                    "bindingFence must be the returned row fence",
                )
            })?;
        let rid = args["requirement"]
            .as_str()
            .ok_or_else(|| error("bad-argument", "requirement must be an ID string"))?;
        let test_run = args
            .get("testRunId")
            .map(|value| {
                value
                    .as_str()
                    .filter(|id| crate::task_runtime::valid_id(id))
                    .ok_or_else(|| {
                        error(
                            "bad-test-receipt",
                            "testRunId must identify a local saved-task run.",
                        )
                    })
            })
            .transpose()?;
        let store = Store::load_read_only(&self.out);
        if !store.load_errors.is_empty() {
            return Err(error("store-read", store.load_errors.join("; ")));
        }
        let generation = store.status.generation;
        Store::with_committed_generation(&self.out, generation, || {
            let project = self.current_project();
            let settings = crate::gen::GenSettings::resolve(&project);
            if project.config_error.is_some() || !settings.configured {
                return Err(error(
                    "source-mapping",
                    "The current deliverable or source selection is unavailable.",
                ));
            }
            let control = Control::load(&project, &self.out);
            if !control.allows_generation(generation) {
                return Err(error(
                    "awaiting-release",
                    "Manual binding requires a current generation release.",
                ));
            }
            let ledger_lock = Ledger::lock(&self.out);
            if !ledger_lock.acquired() {
                return Err(error(
                    "ledger-lock",
                    "Could not acquire the ledger writer lock.",
                ));
            }
            let ledger = Ledger::load(&self.out);
            if let Some(message) = &ledger.unreadable {
                return Err(error("ledger-read", message.clone()));
            }
            let inputs = input_digest(&crate::input::scan(&project))?;
            if !store.graph.requirements.contains_key(rid)
                || binding_fence(&store, &ledger, &settings, &inputs, rid) != fence
            {
                return Err(error(
                    "stale-binding-fence",
                    "Binding evidence or its prior ledger row changed; reopen this requirement.",
                ));
            }
            let mut session = ToolSession::new(
                store,
                WorkScope::serving("mcp-write"),
                self.mutation_limit,
                self.context_budget,
            );
            session.gen = settings;
            if let Some(id) = test_run {
                session
                    .record_binding_evidence(&crate::tools::normalize_args(args), Some(id))
                    .map_err(|error| error.to_value())
            } else {
                session
                    .dispatch("record_binding", args)
                    .map_err(|err| err.to_value())
            }
        })
        .map_err(|message| error("store-moved", message))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fence_inputs_refuse_an_unreadable_source() {
        let inputs = BTreeMap::from([("docs/main.md".into(), Err("permission denied".into()))]);
        assert_eq!(
            input_digest(&inputs).unwrap_err()["error"]["rule"],
            "input-read"
        );
    }

    #[test]
    fn a_cohort_fence_is_independent_of_peer_rows_and_seals_current_evidence() {
        let mut store = Store::default();
        let rid = "req:tested";
        store.graph.requirements.insert(
            rid.into(),
            crate::model::Requirement {
                statement: "The tool returns a result.".into(),
                ..Default::default()
            },
        );
        let criterion = "crit:result";
        store.graph.criteria.insert(
            criterion.into(),
            crate::model::Criterion {
                requirement: rid.into(),
                statement: "The response carries a result.".into(),
                ..Default::default()
            },
        );
        let settings = crate::gen::GenSettings::resolve(&Project::default());
        let mut ledger = Ledger::default();
        let original = binding_fence(&store, &ledger, &settings, "docs", rid);
        let row: crate::gen::ReqRow = serde_json::from_value(json!({
            "entity": "ent:tool",
            "test": {"kind": "programmatic", "label": "result", "artifact": "result.rs", "name": "result", "run": "cargo test result"},
            "hashes": {"requirement": "fact", "test": "test", "files": "files"},
        })).unwrap();
        ledger.requirements.insert("req:peer".into(), row.clone());
        assert_eq!(
            binding_fence(&store, &ledger, &settings, "docs", rid),
            original
        );

        ledger.requirements.insert(rid.into(), row);
        assert_ne!(
            binding_fence(&store, &ledger, &settings, "docs", rid),
            original
        );
        ledger.requirements.remove(rid);
        assert_ne!(
            binding_fence(&store, &ledger, &settings, "new-docs", rid),
            original
        );

        store.graph.criteria.get_mut(criterion).unwrap().statement = "The result is empty.".into();
        assert_ne!(
            binding_fence(&store, &ledger, &settings, "docs", rid),
            original
        );
    }
}
