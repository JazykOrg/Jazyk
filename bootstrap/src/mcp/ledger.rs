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
    read: impl FnOnce(&Store, &Board, &Control) -> Result<T, Value>,
) -> Result<T, Value> {
    let mut store = Store::load_read_only(out);
    if !store.load_errors.is_empty() {
        return Err(error("store-read", store.load_errors.join("; ")));
    }
    let generation = store.status.generation;
    let (parsed, _) = crate::reconcile::parse_all(project);
    let _ledger = Ledger::lock(out);
    let control = Control::load(project, out);
    store.sync_docs_in_memory(&parsed);
    let mut board = Board::derive(&store, project, &control);
    board.committed_generation = generation;
    let result = read(&store, &board, &control)?;
    if !Store::matches_committed_generation(out, generation) {
        return Err(error(
            "store-moved",
            "The committed graph moved during the ledger read; retry.",
        ));
    }
    Ok(result)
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
        snapshot(&project, &self.out, |store, board, _| {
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
