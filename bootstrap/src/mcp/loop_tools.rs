// The tools an agent uses while it implements a feature: the trace between documents and
// code, the follow-ups, and undo. They are about the whole project, so the router answers
// them before it picks a document set. They need no batch and no compile, and none starts
// a session. Mirrors docs/compiler/tools.md#loop-tools.
use super::lifecycle::still_open;
use super::*;
use crate::model::{FactChange, SuggestedEdit};
use crate::project::Project;
use crate::store::{EditPolicy, Op, ProseEdit};
use crate::trace::At;

pub(crate) const LOOP_TOOLS: [&str; 5] = ["trace", "sync", "follow_ups", "dismiss", "revert"];
pub(super) const LOOP_READS: [&str; 2] = ["trace", "follow_ups"];

// What the tool list says about them. Mirrors
// docs/compiler/goals/prompts/serving/loop-tools.md.mustache.
pub(crate) const TEXT: crate::payload::Fragments =
    crate::payload::Fragments(include_str!(concat!(
        env!("OUT_DIR"),
        "/payloads/goals/prompts/serving/loop-tools.md.mustache"
    )));

// Record requirements of one set as one conversational graph edit.
// Mirrors docs/compiler/trace.md#requirements-in-sync.
pub fn record_requirements(project: &Project, facts: &[Value]) -> Value {
    let edits: Vec<(String, Value)> = facts
        .iter()
        .map(|args| ("upsert_requirement".to_string(), args.clone()))
        .collect();
    McpServer::without_transcript(
        project.clone(),
        project.out.clone(),
        vec!["chat".into()],
        true,
        BridgeFlags::default(),
    )
    .commit_graph_edits(&edits, EditPolicy::Open)
}

fn text(name: &str) -> Value {
    json!({"type": "string", "description": TEXT.get(name)})
}

fn texts(name: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": TEXT.get(name)})
}

fn flag(name: &str) -> Value {
    json!({"type": "boolean", "description": TEXT.get(name)})
}

fn items(name: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "array",
        "description": TEXT.get(name),
        "items": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

fn entry(name: &str) -> Value {
    let string = json!({"type": "string"});
    let strings = json!({"type": "array", "items": {"type": "string"}});
    let limit = json!({
        "type": "integer",
        "minimum": 1,
        "maximum": crate::limits::FOLLOW_UPS_PER_PAGE,
    });
    let (properties, required): (Value, &[&str]) = match name {
        "trace" => (
            json!({
                "paths": texts("trace-paths"),
                "query": text("trace-query"),
                "suggest": flag("trace-suggest"),
                "base": text("base"),
                "cursor": text("cursor"),
                "setId": text("set"),
            }),
            &[],
        ),
        "sync" => (
            json!({
                "links": items("sync-links", json!({
                    "intent": text("sync-intent"),
                    "quote": text("sync-quote"),
                    "files": texts("sync-files"),
                    "tests": items("sync-tests", json!({
                        "path": string,
                        "name": string,
                        "result": {"type": "string", "enum": ["pass", "fail"]},
                    }), &["path"]),
                    "note": text("sync-note"),
                }), &["intent"]),
                "confirm": texts("sync-confirm"),
                "components": items("sync-components", json!({
                    "component": string,
                    "paths": strings,
                }), &["component", "paths"]),
                "unlink": items("sync-unlink", json!({
                    "intent": string,
                    "quote": string,
                    "files": strings,
                    "tests": strings,
                }), &["intent"]),
                "refines": items("sync-refines", json!({
                    "from": string,
                    "to": string,
                }), &["from", "to"]),
                "requirements": json!({
                    "type": "array",
                    "description": TEXT.get("sync-requirements"),
                    "items": {
                        "type": "object",
                        "properties": {
                            "intent": string,
                            "quote": string,
                            "statement": string,
                            "entities": strings,
                        },
                        "required": ["intent", "quote", "statement", "entities"],
                    },
                }),
                "questions": items("sync-questions", json!({
                    "intent": string,
                    "question": string,
                    "reason": string,
                }), &["intent", "question"]),
                "suggestions": items("sync-suggestions", json!({
                    "section": string,
                    "text": string,
                    "old_text": string,
                    "reason": string,
                }), &["section", "text", "reason"]),
                "authored": texts("sync-authored"),
                "dryRun": flag("sync-dry-run"),
                "base": text("base"),
                "setId": text("set"),
            }),
            &[],
        ),
        "follow_ups" => (
            json!({
                "scope": text("follow-ups-scope"),
                "kinds": texts("follow-ups-kinds"),
                "severity": {
                    "type": "string",
                    "enum": ["error", "warning", "info"],
                    "description": TEXT.get("follow-ups-severity"),
                },
                "base": text("base"),
                "cursor": text("cursor"),
                "limit": limit,
                "setId": text("set"),
            }),
            &[],
        ),
        "dismiss" => (
            json!({
                "id": text("dismiss-id"),
                "reason": string,
                "undo": flag("dismiss-undo"),
                "base": text("base"),
                "setId": text("set"),
            }),
            &["id"],
        ),
        _ => (
            json!({
                "generation": {
                    "type": "integer",
                    "minimum": 1,
                    "description": TEXT.get("revert-generation"),
                },
                "setId": text("revert-set"),
            }),
            &["generation"],
        ),
    };
    json!({
        "name": name,
        "description": TEXT.get(&name.replace('_', "-")),
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

// The field changes of a dual write that revises requirements and does nothing else. A
// moved anchor is the rewrite itself, which the answer repeats.
fn revised_fields(ops: &[Op]) -> Option<Vec<FactChange>> {
    let mut facts = Vec::new();
    for op in ops {
        match op {
            Op::PlaceAnchor { id, .. } if id.starts_with("req:") => {}
            Op::UpdateRequirement {
                id,
                statement,
                entities,
                edges,
                transition,
                clear_transition: false,
                source: None,
                provenance: None,
            } => {
                let fields = [
                    ("statement", json!(statement)),
                    ("entities", json!(entities)),
                    ("edges", json!(edges)),
                    ("transition", json!(transition)),
                ];
                let given = fields.into_iter().filter(|(_, value)| !value.is_null());
                facts.extend(given.map(|(field, value)| FactChange {
                    id: id.clone(),
                    field: field.to_string(),
                    value,
                }));
            }
            _ => return None,
        }
    }
    (!facts.is_empty()).then_some(facts)
}

// The number of a generation, `42` or `g42`.
pub fn generation(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().trim_start_matches('g').parse().ok(),
        _ => None,
    }
}

impl McpServer {
    // The loop tools this serving answers. A worker that holds one goal batch has none.
    pub(super) fn loop_tools(&self) -> &'static [&'static str] {
        let serves = |mode: &str| self.modes.iter().any(|m| m == mode);
        if self.bridge.reader || (serves("graph") && !self.write && !serves("chat")) {
            &LOOP_READS
        } else if serves("chat") || serves("graph") || serves("benchmark") {
            &LOOP_TOOLS
        } else {
            &[]
        }
    }

    pub(super) fn loop_catalog(&self) -> Vec<Value> {
        self.loop_tools().iter().map(|name| entry(name)).collect()
    }

    // Answer a loop tool. None when the call is about another one.
    pub(super) fn loop_call(&self, params: &Value) -> Option<Result<Value, (i64, String)>> {
        let name = params["name"].as_str().unwrap_or_default();
        if !LOOP_TOOLS.contains(&name) {
            return None;
        }
        if !self.loop_tools().contains(&name) {
            return Some(Err((-32602, format!("{UNKNOWN_TOOL} `{name}`"))));
        }
        if self.modes.iter().any(|m| m == "benchmark") {
            return Some(self.case_loop_call(params));
        }
        let own = self.project.set_id.as_deref();
        let set = params["arguments"]["setId"].as_str();
        if own.is_some() && set.is_some() && set != own {
            return Some(Err((
                -32602,
                "this worker is scoped to another document set".into(),
            )));
        }
        let empty = json!({});
        let args = match &params["arguments"] {
            Value::Null => &empty,
            args => args,
        };
        let reply = self.loop_answer(name, args, set.or(own));
        Some(Ok(match reply {
            Ok(mut v) => {
                // What to compile is for a serving that can, and an open batch comes first.
                // Mirrors docs/compiler/trace.md#compiling-the-change.
                if let Some(reply) = v.as_object_mut() {
                    let batches = self.batches_open_anywhere();
                    match reply.get_mut("unread").and_then(Value::as_object_mut) {
                        Some(_) if !self.serves_goals() => drop(reply.remove("unread")),
                        Some(unread) if !batches.is_empty() => {
                            let open = still_open(&batches);
                            let note = SERVING.fill("unread-beside-batch", &[("open", &open)]);
                            unread.insert("note".into(), json!(note));
                            unread.remove("call");
                        }
                        _ => {}
                    }
                }
                text_result(v, false)
            }
            Err(v) => text_result(v, true),
        }))
    }

    // In a benchmark the tools act on the sandbox of an open conversation case, never on
    // the project the serving runs in.
    // Mirrors docs/benchmark/benchmark.md#agent-run-benchmarks.
    fn case_loop_call(&self, params: &Value) -> Result<Value, (i64, String)> {
        let mut bench = self.bench.lock().unwrap();
        if let Some(open) = bench.open.as_mut() {
            if let CaseWork::Conversation(serving) = &open.work {
                open.calls += 1;
                return serving.handle("tools/call", params);
            }
        }
        Ok(text_result(
            json!({"error": {"rule": "no-open-case",
                "message": SERVING.get("benchmark-no-conversation")}}),
            true,
        ))
    }

    // Whether this serving lists the goal tools and takes any goal.
    fn serves_goals(&self) -> bool {
        let goals = |mode: &String| matches!(mode.as_str(), "compile" | "chat");
        self.bridge.only.is_none() && !self.bridge.reader && self.modes.iter().any(goals)
    }

    // The whole project, for a call that is about one of its documents.
    fn project_at(&self) -> At<'_> {
        At {
            root: &self.project.root,
            project: Some(&self.project),
            set: None,
            base: None,
            looks: false,
        }
    }

    // Whether a person owns a document. Mirrors docs/compiler/authority.md#settings.
    pub(super) fn person_owns(&self, path: &str) -> bool {
        crate::document_sets::Workspace::load(&self.project.root).is_ok_and(|w| w.is_human(path))
    }

    // What an agent wrote for a document a person owns, filed as suggestions.
    // Mirrors docs/compiler/authority.md#suggestions.
    pub(super) fn suggest_text(&self, path: &str, text: &str, reason: &Value) -> Value {
        let reason = reason.as_str().unwrap_or_default();
        crate::trace::suggest_text(&self.project_at(), path, text, reason)
            .unwrap_or_else(|refused| refused.to_value())
    }

    // The same for a dual write: one that only revises a requirement carries its fields,
    // so both land with the answer.
    pub(super) fn suggest_dual_write(&self, edit: &ProseEdit, ops: &[Op], reason: &Value) -> Value {
        let Some(facts) = revised_fields(ops) else {
            return self.suggest_text(&edit.doc, &edit.full, reason);
        };
        let edit = SuggestedEdit {
            doc: edit.doc.clone(),
            section: edit.section.clone(),
            old_text: edit.old_text.clone(),
            new_text: edit.new_text.clone(),
            facts,
        };
        let reason = reason.as_str().unwrap_or_default();
        crate::trace::suggest_edit(&self.project_at(), edit, reason)
            .unwrap_or_else(|refused| refused.to_value())
    }

    // Text written into a document that did not exist: its person is asked to review it.
    // Mirrors docs/compiler/authority.md#edits-by-hand.
    pub(super) fn ask_for_review(&self, path: &str, reply: &mut Value) {
        if self.person_owns(path) && crate::trace::wrote(&self.project_at(), path).is_ok() {
            reply["note"] = json!(crate::trace::TEXT.get("written-for-review"));
        }
    }

    fn loop_answer(&self, name: &str, args: &Value, set: Option<&str>) -> Result<Value, Value> {
        // `sync` names a wrong argument beside what it recorded.
        if name != "sync" {
            let known = entry(name)["inputSchema"]["properties"].clone();
            let wrong = args
                .as_object()
                .into_iter()
                .flat_map(|fields| fields.keys())
                .find(|key| known.get(key.as_str()).is_none());
            if let Some(key) = wrong {
                let known: Vec<&str> = known
                    .as_object()
                    .into_iter()
                    .flat_map(|fields| fields.keys().map(String::as_str))
                    .collect();
                return Err(json!({"error": {
                    "rule": "unknown-argument",
                    "message": TEXT.fill("no-such-argument", &[
                        ("tool", name),
                        ("name", key),
                        ("known", &known.join(", ")),
                    ]),
                }}));
            }
        }
        let at = At {
            root: &self.project.root,
            project: Some(&self.project),
            set,
            base: args["base"].as_str().filter(|b| !b.trim().is_empty()),
            looks: true,
        };
        let refused = |r: crate::trace::Refusal| r.to_value();
        match name {
            "trace" => crate::trace::trace(&at, args).map_err(refused),
            "sync" => crate::trace::sync(&at, args, &record_requirements).map_err(refused),
            "follow_ups" => crate::trace::follow_ups(&at, args).map_err(refused),
            "dismiss" => crate::trace::dismiss(&at, args).map_err(refused),
            _ => {
                let generation = generation(&args["generation"]).ok_or_else(|| {
                    json!({"error": {
                        "rule": "missing-argument",
                        "message": TEXT.get("bad-generation"),
                    }})
                })?;
                crate::followups::revert(&self.set_project(set)?, generation)
            }
        }
    }

    // The project of one document set, for a call about one graph.
    fn set_project(&self, set: Option<&str>) -> Result<Project, Value> {
        let failed =
            |rule: &str, message: String| json!({"error": {"rule": rule, "message": message}});
        let workspace = crate::document_sets::Workspace::load(&self.project.root)
            .map_err(|(_, m)| failed("project-unloadable", m))?;
        if !workspace.exists {
            return Ok(self.project.clone());
        }
        workspace
            .resolve(set)
            .map_err(|(_, m)| failed("unknown-set", m))
    }

    // The batches that are open here or on another set of the project.
    fn batches_open_anywhere(&self) -> Vec<String> {
        let mut batches = self.open_batches();
        for child in self.children.lock().unwrap().values() {
            batches.extend(child.batches_open_anywhere());
        }
        batches
    }
}
