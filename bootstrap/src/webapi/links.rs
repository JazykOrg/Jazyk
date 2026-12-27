//! Links, follow-ups, and proposals for a page: what an agent does with the loop tools,
//! by route. They are about the whole project, so no document set is picked first.
//! Mirrors docs/frontends/gui.md#links-and-follow-ups.
use super::{sets, Refusal};
use crate::document_sets::Workspace;
use crate::project::Project;
use crate::ratify::{self, Decision};
use crate::store::Store;
use crate::trace::{self, At};
use serde_json::{json, Map, Value};
use std::path::Path;

#[derive(Clone, Copy)]
enum Call {
    FollowUps,
    Dismiss,
    Trace,
    Sync,
    Revert,
    Proposals,
    Decide,
}

const ROUTES: [(&str, &str, Call); 7] = [
    ("GET", "/follow-ups", Call::FollowUps),
    ("POST", "/follow-ups/dismiss", Call::Dismiss),
    ("GET", "/links", Call::Trace),
    ("POST", "/links", Call::Sync),
    ("POST", "/graph/revert", Call::Revert),
    ("GET", "/proposals", Call::Proposals),
    ("POST", "/proposals", Call::Decide),
];

// The call a request makes and the document set its path names: `/sets/<id>/links` is
// `/links` of that set.
fn route(method: &str, uri: &str) -> Option<(Call, Option<String>)> {
    let path = uri.split('?').next().unwrap_or(uri);
    let path = path.strip_prefix("/api").unwrap_or(path);
    let (set, path) = match path.strip_prefix("/sets/").and_then(|t| t.split_once('/')) {
        Some((set, rest)) => (Some(set.to_string()), format!("/{rest}")),
        None => (None, path.to_string()),
    };
    let found = ROUTES.iter().find(|(m, r, _)| *m == method && *r == path)?;
    Some((found.2, set))
}

pub fn serves(method: &str, uri: &str) -> bool {
    route(method, uri).is_some()
}

// The arguments of a call, from its query and its body.
fn arguments(uri: &str, body: &Value) -> Map<String, Value> {
    let mut args = body.as_object().cloned().unwrap_or_default();
    let query = uri.split_once('?').map_or("", |(_, q)| q);
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        let value = value.into_owned();
        match key.as_ref() {
            // A request repeats the name for each value.
            "path" | "kind" => {
                let list = args.entry(format!("{key}s")).or_insert_with(|| json!([]));
                if let Some(list) = list.as_array_mut() {
                    list.push(json!(value));
                }
            }
            "suggest" => {
                args.insert(key.into(), json!(value == "true"));
            }
            "limit" => {
                args.insert(key.into(), json!(value.parse::<u64>().ok()));
            }
            _ => {
                args.insert(key.into(), json!(value));
            }
        }
    }
    args
}

// The answer of one of these routes, or None for any other. It takes the request as it
// came, since one call can name nodes of several document sets.
pub fn answer(
    root: &Path,
    method: &str,
    uri: &str,
    body: &Value,
) -> Option<Result<Value, Refusal>> {
    let (call, set) = route(method, uri)?;
    Some(reply(root, call, set, arguments(uri, body)))
}

fn reply(
    root: &Path,
    call: Call,
    set: Option<String>,
    mut args: Map<String, Value>,
) -> Result<Value, Refusal> {
    let workspace = Workspace::load(root)?;
    let named = args.remove("setId");
    let set = set.or_else(|| named.and_then(|v| v.as_str().map(str::to_string)));
    let mut args = Value::Object(args);
    // The API's ids name their set even when there is one. With several, the trace writes
    // them so itself.
    let only = (workspace.sets.len() == 1).then(|| workspace.sets[0].id.clone());
    if only.is_some() {
        args = sets::route("/", args)?.body;
    }
    let project = Project::load(root);
    let at = At {
        root,
        project: Some(&project),
        set: set.as_deref(),
        base: args["base"].as_str().filter(|b| !b.trim().is_empty()),
        looks: true,
    };
    let refused = |r: trace::Refusal| (400, r.message);
    let v = match call {
        Call::FollowUps => trace::follow_ups(&at, &args).map_err(refused)?,
        Call::Dismiss => trace::dismiss(&at, &args).map_err(refused)?,
        Call::Trace => trace::trace(&at, &args).map_err(refused)?,
        Call::Sync => trace::sync(&at, &args, &crate::mcp::record_requirements).map_err(refused)?,
        Call::Revert => {
            let project = workspace.resolve(set.as_deref())?;
            let generation = crate::mcp::generation(&args["generation"])
                .ok_or((400, "pass the generation to revert".to_string()))?;
            crate::followups::revert(&project, generation).map_err(|v| {
                let message = v["error"]["message"].as_str().unwrap_or_default();
                (400, message.to_string())
            })?
        }
        Call::Proposals => proposals(&workspace, set.as_deref(), args["document"].as_str())?,
        Call::Decide => decide(&workspace, set.as_deref(), &args)?,
    };
    Ok(match only {
        Some(set) => sets::qualify_value(v, &set),
        None => v,
    })
}

// ---- proposals ----

// The document sets a call is about, each with its graph.
fn stores(workspace: &Workspace, set: Option<&str>) -> Result<Vec<(Project, Store)>, Refusal> {
    let ids: Vec<String> = match set {
        Some(set) => vec![workspace.select(set)?.id.clone()],
        None => workspace.sets.iter().map(|s| s.id.clone()).collect(),
    };
    ids.iter()
        .map(|id| {
            let project = workspace.resolve(Some(id))?;
            let store = Store::load(&project.out);
            Ok((project, store))
        })
        .collect()
}

// What waits for ratification by document, or one document's proposals as a draft.
// Mirrors docs/compiler/goals/ratify.md#by-document.
fn proposals(
    workspace: &Workspace,
    set: Option<&str>,
    document: Option<&str>,
) -> Result<Value, Refusal> {
    let several = workspace.sets.len() > 1;
    let mut lists = Map::new();
    if let Some(document) = document {
        lists.insert("proposals".into(), json!([]));
        lists.insert("document".into(), json!(document));
    } else {
        lists.insert("documents".into(), json!([]));
    }
    for (project, store) in stores(workspace, set)? {
        let v = match document {
            Some(document) => ratify::draft_value(&store, document),
            None => ratify::queue_value(&store),
        };
        let id = project.set_id.unwrap_or_default();
        let v = if several {
            sets::qualify_value(v, &id)
        } else {
            v
        };
        for (key, list) in v.as_object().into_iter().flatten() {
            for item in list.as_array().into_iter().flatten() {
                let mut item = item.clone();
                if several && item.is_object() {
                    item["setId"] = json!(id);
                }
                let held = lists.entry(key.clone()).or_insert_with(|| json!([]));
                if let Some(held) = held.as_array_mut() {
                    held.push(item);
                }
            }
        }
    }
    Ok(Value::Object(lists))
}

// One answer for every proposal of a document.
fn decide(workspace: &Workspace, set: Option<&str>, args: &Value) -> Result<Value, Refusal> {
    let document = args["document"].as_str().unwrap_or_default();
    let decision = args["decision"].as_str().and_then(Decision::parse);
    let Some(decision) = decision.filter(|_| !document.is_empty()) else {
        return Err((400, "pass document, and decision: accept or retract".into()));
    };
    let mut waiting: Vec<Project> = stores(workspace, set)?
        .into_iter()
        .filter(|(_, store)| {
            let draft = ratify::draft_value(store, document);
            draft["proposals"].as_array().is_some_and(|l| !l.is_empty())
        })
        .map(|(project, _)| project)
        .collect();
    if waiting.len() > 1 {
        let ids: Vec<String> = waiting.into_iter().filter_map(|p| p.set_id).collect();
        return Err((
            400,
            format!(
                "{document} has proposals in several document sets: pass setId, one of {}",
                ids.join(", ")
            ),
        ));
    }
    let Some(project) = waiting.pop() else {
        return Err((404, format!("{document} has no open proposals")));
    };
    let v = ratify::answer_document(&project, &project.out, document, decision, None)
        .map_err(|m| (400, m))?;
    Ok(match &project.set_id {
        Some(id) if workspace.sets.len() > 1 => sets::qualify_value(v, id),
        _ => v,
    })
}

#[cfg(test)]
mod tests;
