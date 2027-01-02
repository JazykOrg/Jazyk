//! Read-only authored-node display while a session's mutations remain staged.
//! This is not a second store or a commit implementation.
use crate::{model::Graph, store::Op};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MAX_BYTES: usize = 96 * 1024;

const OVER_LIMIT: &str = "Live preview paused because this graph exceeds the display limit.";
const WAITS: &str = "Live preview waits for this compound change to commit.";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preview {
    pub label: String,
    pub attempt: String,
    pub revision: u64,
    pub phase: String,
    pub generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

// A graph of so many nodes is over the limit, whatever they say. Nobody has to write it out
// to learn that.
pub fn too_large(graph: &Graph) -> bool {
    const LEAST_NODE_BYTES: usize = 32;
    let nodes = graph.entities.len() + graph.requirements.len() + graph.criteria.len();
    nodes * LEAST_NODE_BYTES > MAX_BYTES
}

pub fn authored(graph: &Graph) -> Value {
    json!({"entities":graph.entities,"requirements":graph.requirements,"criteria":graph.criteria})
}

// Only the authored values already carried by accepted operations are displayed.
// Compound changes wait for the committed store projection rather than reproducing
// merge, provenance, or cascade semantics here.
pub fn staged(graph: &Graph, ops: &[Op]) -> Option<Value> {
    let mut result = authored(graph);
    for op in ops {
        if matches!(
            op,
            Op::MergeRequirements { .. }
                | Op::AddRequirementSource { .. }
                | Op::RemoveRequirementSource { .. }
                | Op::RetractEntityMention { .. }
        ) {
            return None;
        }
        let value = serde_json::to_value(op).ok()?;
        let name = value["op"].as_str()?;
        let id = value["id"].as_str().unwrap_or_default();
        let (collection, singular) = if name.ends_with("_entity") {
            ("entities", "entity")
        } else if name.ends_with("_requirement") {
            ("requirements", "requirement")
        } else if name.ends_with("_criterion") {
            ("criteria", "criterion")
        } else if matches!(
            name,
            "merge_entities"
                | "retract_decree"
                | "ratify_provenance"
                | "place_anchor"
                | "orphan_anchor"
        ) {
            return None;
        } else {
            continue;
        };
        if name.starts_with("create_") {
            result[collection][id] = value[singular].clone();
        } else if name.starts_with("delete_") {
            // Deletion cascades are store semantics, so wait for the commit.
            return None;
        } else if name.starts_with("update_") {
            let target = result[collection].get_mut(id)?.as_object_mut()?;
            for (key, field) in value.as_object()? {
                if key == "id" || key == "op" {
                    continue;
                }
                match key.as_str() {
                    "clear_parent" | "clear_transition" => {
                        if field == true {
                            target.remove(key.trim_start_matches("clear_"));
                        }
                    }
                    "set_attributes" => {
                        target.insert("attributes".into(), field.clone());
                    }
                    "add_aliases" | "add_mention" | "not_about_add" | "add_attributes" => {
                        let dest = match key.as_str() {
                            "add_aliases" => "aliases",
                            "add_mention" => "mentions",
                            "not_about_add" => "not_about",
                            _ => "attributes",
                        };
                        let fields = field
                            .as_array()
                            .cloned()
                            .unwrap_or_else(|| vec![field.clone()]);
                        let values = target
                            .entry(dest.to_string())
                            .or_insert_with(|| json!([]))
                            .as_array_mut()?;
                        for item in fields {
                            if dest == "attributes" {
                                if let Some(existing) =
                                    values.iter_mut().find(|v| v["name"] == item["name"])
                                {
                                    *existing = item;
                                    continue;
                                }
                            }
                            if !values.contains(&item) {
                                values.push(item);
                            }
                        }
                    }
                    "remove_aliases" | "remove_attributes" => {
                        // An alias is its own name.
                        let (list, name) = match key.as_str() {
                            "remove_aliases" => ("aliases", ""),
                            _ => ("attributes", "/name"),
                        };
                        let removed = field.as_array();
                        if let Some(values) = target.get_mut(list).and_then(Value::as_array_mut) {
                            values.retain(|v| {
                                let named = v.pointer(name);
                                !removed.is_some_and(|r| r.iter().any(|n| Some(n) == named))
                            });
                        }
                    }
                    _ => {
                        target.insert(key.clone(), field.clone());
                    }
                }
            }
        } else {
            return None;
        }
    }
    Some(result)
}

impl Preview {
    // Why there is no graph to show, when there is none.
    pub fn absent(graph: &Option<Value>, too_large: bool) -> Option<String> {
        let why = if too_large { OVER_LIMIT } else { WAITS };
        graph.is_none().then(|| why.into())
    }

    // The graph that a session left, after what was shown while it ran. A graph over the
    // limit is not read for that.
    pub fn committed(out: &Path, label: &str, prior: Option<Preview>) -> Preview {
        let over = prior.as_ref().is_some_and(Preview::is_over_limit);
        let store = (!over).then(|| crate::store::Store::load(out));
        let generation = match &store {
            Some(store) => store.status.generation,
            None => crate::store::read_generation(out),
        };
        let graph = store.map(|store| authored(&store.graph));
        let (attempt, revision) = prior.map_or((String::new(), 0), |p| (p.attempt, p.revision));
        Preview {
            label: label.into(),
            attempt,
            revision: revision + 1,
            phase: "committed".into(),
            generation,
            reason: Self::absent(&graph, over),
            graph,
        }
        .bounded()
    }

    pub fn is_over_limit(&self) -> bool {
        self.reason.as_deref() == Some(OVER_LIMIT)
    }

    pub fn bounded(mut self) -> Self {
        if serde_json::to_vec(&self).map_or(true, |v| v.len() > MAX_BYTES) {
            self.graph = None;
            self.reason = Self::absent(&self.graph, true);
        }
        self
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn path(out: &Path, label: &str) -> PathBuf {
    crate::layout::preview_dir(out).join(format!("{}.json", crate::model::hash_hex(label)))
}

// Native ACP's serving is another process. These private, ephemeral display bytes
// never enter the hosted or browser workspace snapshots.
pub fn write(out: &Path, preview: &Preview) {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        let file = path(out, &preview.label);
        let dir = file.parent().unwrap();
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        #[cfg(unix)]
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        let temp = file.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&temp, serde_json::to_vec(preview).unwrap_or_default()).is_ok() {
            #[cfg(unix)]
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
            let _ = std::fs::rename(&temp, file);
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (out, preview);
}

pub fn read(out: &Path, label: &str) -> Option<Preview> {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        let file = path(out, label);
        if std::fs::metadata(&file).ok()?.len() > MAX_BYTES as u64 {
            return None;
        }
        let value: Preview = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        return (value.label == label).then_some(value);
    }
    let _ = (out, label);
    None
}

pub fn clear(out: &Path, label: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        let _ = std::fs::remove_file(path(out, label));
    }
    let _ = (out, label);
}

pub struct SidecarGuard(PathBuf, String);
impl SidecarGuard {
    pub fn start(out: &Path, label: &str) -> Self {
        clear(out, label);
        Self(out.to_path_buf(), label.into())
    }
}
impl Drop for SidecarGuard {
    fn drop(&mut self) {
        clear(&self.0, &self.1);
    }
}

pub fn result_value(value: &Value) -> Value {
    // Codex wraps the result of an MCP call, and Claude Code passes its content alone.
    let wrapped = value["result"]["content"].is_array();
    let result = if wrapped { &value["result"] } else { value };
    let blocks = result["content"].as_array().or_else(|| result.as_array());
    let text = match blocks.map(Vec::as_slice) {
        Some([block]) => block["text"].as_str(),
        _ => value.as_str(),
    };
    text.map_or_else(
        || value.clone(),
        |text| serde_json::from_str(text).unwrap_or_else(|_| text.into()),
    )
}

/// Plain activity from the structured invocation. Never invent a successful result.
pub fn activity(name: &str, args: &Value, result: Option<&Value>) -> String {
    let subject = args["name"]
        .as_str()
        .or_else(|| args["statement"].as_str())
        .or_else(|| args["title"].as_str())
        .or_else(|| args["id"].as_str())
        .or_else(|| args["target"].as_str())
        .unwrap_or_default();
    let subject = crate::llm::truncate(subject, 100);
    let noun = if name.contains("entity") {
        "Entity"
    } else if name.contains("requirement") {
        "Requirement"
    } else if name.contains("criterion") {
        "Criterion"
    } else {
        "Item"
    };
    let subject = if subject.is_empty() { noun } else { &subject };
    if name.starts_with("upsert_") || name.starts_with("update_") {
        match result {
            Some(r) if r.get("error").is_some() || r["isError"] == true => {
                format!("{subject} change refused")
            }
            Some(r) if r["created"] == true => format!("{subject} created"),
            Some(r) if r["updated"] == true || r["created"] == false => {
                format!("{subject} updated")
            }
            Some(_) => format!("{subject} accepted"),
            None => format!("Updating {subject}…"),
        }
    } else if name.starts_with("delete_") {
        if result.is_some() {
            format!("{subject} deletion staged")
        } else {
            format!("Deleting {subject}…")
        }
    } else if name == "set_coverage" {
        let section = args["section"].as_str().unwrap_or("section");
        let state = args["state"].as_str().unwrap_or("reviewed");
        if result.is_some() {
            format!("{section} marked {state}")
        } else {
            format!("Marking {section} {state}…")
        }
    } else if name == "mark_goal_done" {
        if result.is_some() {
            args["justification"]
                .as_str()
                .map(|s| crate::llm::truncate(s, 160))
                .unwrap_or_else(|| "Review completed".into())
        } else {
            "Completing review…".into()
        }
    } else if name == "search" {
        let query = args["query"]
            .as_str()
            .or_else(|| args["text"].as_str())
            .unwrap_or("");
        format!("Searching {}", crate::llm::truncate(query, 100))
            .trim()
            .into()
    } else if name == "done" {
        if result.is_some() {
            "Session saved".into()
        } else {
            "Saving session…".into()
        }
    } else {
        let verb = match name {
            "load" | "expand" | "read_section" | "read_doc" | "get_entity" => "Reading",
            "search" | "lookup_entity" => "Searching",
            "mark_goal_done" => "Completing review",
            "mark_goal_failed" => "Recording a blocked review",
            "done" => "Saving session",
            "report_diagnostic" => "Recording a finding",
            _ => "Running",
        };
        if verb == "Running" {
            name.replace('_', " ")
        } else if subject == noun {
            verb.into()
        } else {
            format!("{verb} {subject}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Entity, Requirement, SourceRef};
    // The count alone says it only when the whole text is over the limit too.
    #[test]
    fn a_graph_is_too_large_by_its_count_only_when_its_text_is() {
        let mut graph = Graph::default();
        let bytes = |graph: &Graph| serde_json::to_vec(&authored(graph)).unwrap().len();
        for n in 0.. {
            let shortest = Requirement {
                statement: "A".into(),
                ..Default::default()
            };
            graph.requirements.insert(format!("req:{n}"), shortest);
            if too_large(&graph) {
                break;
            }
        }
        assert!(bytes(&graph) > MAX_BYTES, "{}", bytes(&graph));
        assert!(!too_large(&Graph::default()));
    }

    #[test]
    fn accepted_facts_are_provisional_and_do_not_mutate_the_base() {
        let graph = Graph::default();
        let ops = vec![
            Op::CreateEntity {
                id: "ent:person".into(),
                entity: Entity {
                    name: "Person".into(),
                    ..Default::default()
                },
            },
            Op::CreateRequirement {
                id: "req:1".into(),
                requirement: Requirement {
                    statement: "A person signs in".into(),
                    entities: vec!["ent:person".into()],
                    ..Default::default()
                },
            },
        ];
        let preview = staged(&graph, &ops).unwrap();
        assert_eq!(preview["entities"]["ent:person"]["name"], "Person");
        assert_eq!(
            preview["requirements"]["req:1"]["entities"][0],
            "ent:person"
        );
        assert!(graph.entities.is_empty());
        assert!(graph.requirements.is_empty());
        assert!(staged(
            &graph,
            &[Op::MergeEntities {
                keep: "ent:a".into(),
                absorb: "ent:b".into(),
                reason: "same".into()
            }]
        )
        .is_none());
    }
    #[test]
    fn a_transition_that_comes_off_leaves_the_preview() {
        let mut graph = Graph::default();
        let ships = crate::model::Transition {
            subject: "ent:order".into(),
            from: "packed".into(),
            to: "shipped".into(),
            trigger: None,
            guard: None,
        };
        let held = Requirement {
            statement: "The order ships".into(),
            transition: Some(ships),
            ..Default::default()
        };
        graph.requirements.insert("req:1".into(), held);
        let update = |clear_transition| Op::UpdateRequirement {
            id: "req:1".into(),
            statement: Some("The order is heavy".into()),
            entities: None,
            edges: None,
            transition: None,
            clear_transition,
            source: None,
            provenance: None,
        };
        let shown = |op| staged(&graph, &[op]).unwrap()["requirements"]["req:1"].clone();
        assert_eq!(shown(update(false))["transition"]["to"], "shipped");
        let off = shown(update(true));
        assert!(off["transition"].is_null(), "{off}");
        assert_eq!(off["statement"], "The order is heavy");
        assert!(off["clear_transition"].is_null(), "{off}");
    }
    #[test]
    fn requirement_and_mention_source_edits_clear_partial_preview() {
        let graph = Graph::default();
        let create = Op::CreateEntity {
            id: "ent:person".into(),
            entity: Entity {
                name: "Person".into(),
                ..Default::default()
            },
        };
        let source = SourceRef {
            doc: "people.md".into(),
            section: "sign-in".into(),
            quote: "A person signs in.".into(),
        };
        assert!(staged(&graph, std::slice::from_ref(&create)).is_some());
        for op in [
            Op::MergeRequirements {
                keep: "req:1".into(),
                absorb: "req:2".into(),
                reason: "Same obligation".into(),
            },
            Op::AddRequirementSource {
                id: "req:1".into(),
                source: source.clone(),
            },
            Op::RemoveRequirementSource {
                id: "req:1".into(),
                source: source.clone(),
                reason: "Obsolete source".into(),
            },
            Op::RetractEntityMention {
                id: "ent:person".into(),
                source,
                reason: "Obsolete mention".into(),
            },
        ] {
            assert!(staged(&graph, &[create.clone(), op]).is_none());
        }
    }
    #[test]
    fn successful_wording_requires_structured_result() {
        let args = json!({"name":"Person"});
        assert_eq!(activity("upsert_entity", &args, None), "Updating Person…");
        assert_eq!(
            activity("upsert_entity", &args, Some(&json!({"created":true}))),
            "Person created"
        );
        assert_eq!(
            activity("upsert_entity", &args, Some(&json!({"created":false}))),
            "Person updated"
        );
    }
}
