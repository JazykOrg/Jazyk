// Session updates → trace events. The runner feeds a worker session's update stream
// through one translator, so the trace, the transcript, and the GUI panels do not
// care which agent ran the turn. Mirrors docs/frontends/acp.md#worker-sessions and
// docs/compiler/sessions.md#trace-events.
use crate::session::{Trace, TraceEvent};
use agent_client_protocol::schema::v1::{SessionUpdate, ToolCallStatus};
use std::collections::HashMap;

// Streamed chunks are tiny; the trace wants readable lines. Chunks accumulate and
// flush on a tool call, at the cap, or at the end of the turn.
const FLUSH_AT: usize = 2_000;

pub struct UpdateTranslator {
    label: String,
    // The batch's document, when it has one: reconcile-section sessions emit Section
    // events so the editor bands follow the work
    // (docs/compiler/sessions.md#trace-events).
    doc: Option<String>,
    at_section: Option<String>,
    thought: String,
    message: String,
    // The name and the arguments of each tool call, so an update row can name what finished.
    calls: HashMap<String, (String, serde_json::Value)>,
    // The calls whose input still streams: their rows wait for it.
    waiting: Vec<String>,
    // The tokens the agent reported billed (the embedded agent's usage meta), and the
    // input tokens among them its endpoint served from its prompt cache.
    pub tokens: u64,
    pub cached: u64,
}

impl UpdateTranslator {
    pub fn new(label: &str) -> UpdateTranslator {
        // A goal label still drives the Section events: `reconcile-section
        // docs/x.md#/ref` names its document. A batch id label carries none; the
        // runner supplies it through with_doc.
        let doc =
            label.strip_prefix("reconcile-section ").map(
                |t| match crate::model::split_section_ref(t) {
                    Some((d, _)) => d,
                    None => t.to_string(),
                },
            );
        UpdateTranslator {
            label: label.to_string(),
            doc,
            at_section: None,
            thought: String::new(),
            message: String::new(),
            calls: HashMap::new(),
            waiting: Vec::new(),
            tokens: 0,
            cached: 0,
        }
    }

    // The batch's document, for sessions labeled by their batch id.
    pub fn with_doc(mut self, doc: Option<String>) -> UpdateTranslator {
        if doc.is_some() {
            self.doc = doc;
        }
        self
    }

    fn flush_into(&mut self, trace: &Trace) {
        self.flush_text(trace, true);
        self.flush_text(trace, false);
    }

    // The row of one call, and the section that its arguments name.
    fn tell_call(&mut self, id: &str, trace: &Trace) {
        self.waiting.retain(|waiting| waiting != id);
        let Some((name, args)) = self.calls.get(id).cloned() else {
            return;
        };
        trace.event(TraceEvent::ToolCall {
            activity: crate::live_preview::activity(&name, &args, None),
            label: self.label.clone(),
            name: name.clone(),
            summary: crate::session::condense(&args, 160),
            full: crate::session::full_payload(&args),
        });
        // An accepted call that names a section says where the turn is.
        let Some(doc) = self.doc.clone() else { return };
        let Some(section) = crate::session::named_section(&args, &doc) else {
            return;
        };
        if self.at_section.as_ref() != Some(&section) {
            self.at_section = Some(section.clone());
            trace.event(TraceEvent::Section {
                label: self.label.clone(),
                doc,
                section,
                tool: name,
            });
        }
    }

    // What the model wrote after a call follows the row of that call.
    fn tell_waiting(&mut self, trace: &Trace) {
        for id in std::mem::take(&mut self.waiting) {
            self.tell_call(&id, trace);
        }
    }

    // Emit one buffer as a `modelText` chunk; `thought` picks the reasoning buffer.
    fn flush_text(&mut self, trace: &Trace, thought: bool) {
        let buf = if thought {
            &mut self.thought
        } else {
            &mut self.message
        };
        let text = std::mem::take(buf);
        if !text.is_empty() {
            trace.event(TraceEvent::ModelText {
                summary: false,
                label: self.label.clone(),
                text,
                reply: !thought,
            });
        }
    }

    // Buffer text of one kind. Switching kinds flushes the other buffer first, so
    // chunks keep their order and one chunk never mixes reasoning with a reply.
    fn push_text(&mut self, trace: &Trace, thought: bool, t: &str) {
        self.flush_text(trace, !thought);
        let buf = if thought {
            &mut self.thought
        } else {
            &mut self.message
        };
        buf.push_str(t);
        if buf.len() > FLUSH_AT {
            self.flush_text(trace, thought);
        }
    }

    pub fn on_update(&mut self, update: &SessionUpdate, trace: &Trace) {
        use SessionUpdate::{AgentMessageChunk, AgentThoughtChunk, Plan};
        if matches!(
            update,
            AgentMessageChunk(_) | AgentThoughtChunk(_) | Plan(_)
        ) {
            self.tell_waiting(trace);
        }
        match update {
            SessionUpdate::AgentThoughtChunk(c) => {
                if c.meta.as_ref().is_some_and(|meta| {
                    meta.get("jazyk")
                        .is_some_and(|v| v["reasoningSummary"] == true)
                }) {
                    self.flush_into(trace);
                    if let Some(text) = content_text(&c.content) {
                        trace.event(TraceEvent::ModelText {
                            label: self.label.clone(),
                            text: text.into(),
                            reply: false,
                            summary: true,
                        });
                    }
                    return;
                }
                if let Some(t) = content_text(&c.content) {
                    self.push_text(trace, true, t);
                }
            }
            SessionUpdate::AgentMessageChunk(c) => {
                if let Some(t) = content_text(&c.content) {
                    self.push_text(trace, false, t);
                }
            }
            SessionUpdate::ToolCall(call) => {
                self.flush_into(trace);
                let id = call.tool_call_id.0.to_string();
                let input = call.raw_input.clone().unwrap_or_default();
                // Claude Code tells of a call when its input begins to stream.
                let streams = input.as_object().is_some_and(|input| input.is_empty());
                self.calls.insert(id.clone(), plain(&call.title, input));
                if streams {
                    self.waiting.push(id);
                } else {
                    self.tell_call(&id, trace);
                }
            }
            SessionUpdate::ToolCallUpdate(u) => {
                self.flush_into(trace);
                let id: &str = u.tool_call_id.0.as_ref();
                if let Some(call) = self.calls.get_mut(id) {
                    let title = u.fields.title.as_ref().unwrap_or(&call.0);
                    let input = u.fields.raw_input.as_ref().unwrap_or(&call.1);
                    *call = plain(title, input.clone());
                }
                // Only the whole input comes with the content of the call.
                let whole = u.fields.raw_input.is_some() && u.fields.content.is_some();
                let waits = self.waiting.iter().any(|waiting| waiting == id);
                if waits && (whole || u.fields.status.is_some()) {
                    self.tell_call(id, trace);
                }
                let name = (self.calls.get(id).map(|(name, _)| name.clone()))
                    .or_else(|| u.fields.title.clone())
                    .unwrap_or_else(|| id.to_string());
                let out = u.fields.raw_output.clone().unwrap_or_default();
                let out = crate::live_preview::result_value(&out);
                match u.fields.status {
                    Some(ToolCallStatus::Completed) => trace.event(TraceEvent::ToolResult {
                        activity: crate::live_preview::activity(
                            &name,
                            &self
                                .calls
                                .get(id)
                                .map(|(_, args)| args.clone())
                                .unwrap_or_default(),
                            Some(&out),
                        ),
                        label: self.label.clone(),
                        name,
                        summary: crate::session::condense(&out, 160),
                        full: crate::session::full_payload(&out),
                    }),
                    Some(ToolCallStatus::Failed) => {
                        // The rule the reply carries, so a replay extracted from the
                        // trace expects what the harness answered; the tool name
                        // stands in when the reply is not a jazyk refusal.
                        let rule = out["error"]["rule"]
                            .as_str()
                            .map(String::from)
                            .unwrap_or(name);
                        trace.event(TraceEvent::ToolError {
                            label: self.label.clone(),
                            rule,
                            message: crate::session::condense(&out, 400),
                        })
                    }
                    // Pending/in-progress churn stays off the trace; the start row said it.
                    _ => {}
                }
            }
            SessionUpdate::Plan(p) => {
                let lines: Vec<String> = p
                    .entries
                    .iter()
                    .map(|e| format!("[{:?}] {}", e.status, e.content))
                    .collect();
                trace.event(TraceEvent::Note {
                    label: self.label.clone(),
                    text: format!("plan: {}", lines.join("; ")),
                    verbose: false,
                });
            }
            SessionUpdate::UsageUpdate(u) => {
                // The embedded agent reports each round's billed tokens and its cached
                // input in the meta; other agents may not report usage at all, and
                // both stay 0.
                if let Ok(v) = serde_json::to_value(&u.meta) {
                    if let Some(t) = v["jazyk"]["tokens"].as_u64() {
                        self.tokens += t;
                    }
                    if let Some(c) = v["jazyk"]["cachedTokens"].as_u64() {
                        self.cached += c;
                    }
                }
            }
            // Mode, command, config, and info updates matter to chat surfaces, not to
            // the build trace.
            _ => {}
        }
    }

    // The end of the turn: whatever is buffered lands.
    pub fn finish(&mut self, trace: &Trace) {
        self.tell_waiting(trace);
        self.flush_into(trace);
    }
}

// The tool and the arguments of a call as Jazyk names them. Claude Code and Codex put the server
// in front of the name, and Codex wraps the arguments.
fn plain(title: &str, mut input: serde_json::Value) -> (String, serde_json::Value) {
    let prefixes = ["mcp__jazyk__", "mcp.jazyk."];
    let tool = prefixes
        .iter()
        .find_map(|prefix| title.strip_prefix(prefix));
    let wrapped = input["server"] == "jazyk" && input["tool"].is_string();
    let arguments = match wrapped {
        true => input["arguments"].take(),
        false => input,
    };
    (tool.unwrap_or(title).to_string(), arguments)
}

fn content_text(c: &agent_client_protocol::schema::v1::ContentBlock) -> Option<&str> {
    match c {
        agent_client_protocol::schema::v1::ContentBlock::Text(t) => Some(t.text.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::TraceLevel;
    use agent_client_protocol::schema::v1::ContentChunk;
    use std::sync::{Arc, Mutex};

    #[test]
    fn flushing_streamed_text_preserves_whitespace_at_buffer_boundaries() {
        let events: Arc<Mutex<Vec<TraceEvent>>> = Default::default();
        let sink = events.clone();
        let trace = Trace::to_sink(
            TraceLevel::Normal,
            Arc::new(move |event| sink.lock().unwrap().push(event.clone())),
            Default::default(),
        );
        for thought in [true, false] {
            let mut translator = UpdateTranslator::new("batch");
            let chunks = [
                format!("{} ", "a".repeat(FLUSH_AT)),
                " next\n".into(),
                "  ".into(),
            ];
            for chunk in &chunks {
                let content = ContentChunk::new(chunk.clone().into());
                let update = if thought {
                    SessionUpdate::AgentThoughtChunk(content)
                } else {
                    SessionUpdate::AgentMessageChunk(content)
                };
                translator.on_update(&update, &trace);
            }
            translator.finish(&trace);
            let mut events = events.lock().unwrap();
            let text: String = events
                .iter()
                .map(|event| match event {
                    TraceEvent::ModelText { text, reply, .. } if *reply != thought => text.as_str(),
                    other => panic!("expected modelText, got {:?}", other),
                })
                .collect();
            assert_eq!(text, chunks.concat());
            events.clear();
        }
        // Switching between reasoning and reply flushes, keeping the order.
        let mut translator = UpdateTranslator::new("batch");
        for (thought, chunk) in [(true, "think"), (false, "reply"), (true, "more")] {
            let content = ContentChunk::new(chunk.to_string().into());
            translator.on_update(
                &if thought {
                    SessionUpdate::AgentThoughtChunk(content)
                } else {
                    SessionUpdate::AgentMessageChunk(content)
                },
                &trace,
            );
        }
        translator.finish(&trace);
        let chunks: Vec<(String, bool)> = events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                TraceEvent::ModelText { text, reply, .. } => Some((text.clone(), !*reply)),
                _ => None,
            })
            .collect();
        assert_eq!(
            chunks,
            vec![
                ("think".into(), true),
                ("reply".into(), false),
                ("more".into(), true)
            ]
        );
    }

    // Claude Code tells of a call before its input is there, names the tool with its server, and
    // answers with bare content blocks. The rows read the same for every agent.
    // Mirrors docs/frontends/acp.md#worker-sessions.
    #[test]
    fn the_row_of_a_call_waits_for_its_whole_input() {
        use serde_json::json;
        let events: Arc<Mutex<Vec<String>>> = Default::default();
        let sink = events.clone();
        let row = move |event: &TraceEvent| {
            let row = match event {
                TraceEvent::ToolCall { name, summary, .. } => format!("{name} {summary}"),
                TraceEvent::ToolResult { name, summary, .. } => format!("{name}: {summary}"),
                TraceEvent::ToolError { rule, .. } => format!("refused {rule}"),
                TraceEvent::Section { section, .. } => format!("at {section}"),
                TraceEvent::ModelText { text, .. } => text.clone(),
                other => panic!("{other:?}"),
            };
            sink.lock().unwrap().push(row);
        };
        let trace = Trace::to_sink(TraceLevel::Normal, Arc::new(row), Default::default());
        let mut translator = UpdateTranslator::new("b1-1").with_doc(Some("docs/a.md".into()));
        let mut rows = |update: serde_json::Value| {
            let update = serde_json::from_value(update).unwrap();
            translator.on_update(&update, &trace);
            std::mem::take(&mut *events.lock().unwrap())
        };
        let begins = |id: &str, tool: &str| {
            json!({"sessionUpdate": "tool_call", "toolCallId": id, "status": "pending",
                "title": format!("mcp__jazyk__{tool}"), "rawInput": {}})
        };
        let more = |id: &str, fields: serde_json::Value| {
            let mut update = json!({"sessionUpdate": "tool_call_update", "toolCallId": id});
            let fields = fields.as_object().unwrap().clone();
            update.as_object_mut().unwrap().extend(fields);
            update
        };
        let none: [&str; 0] = [];
        let read = json!({"section": "docs/a.md#/notes"});
        assert_eq!(rows(begins("1", "set_coverage")), none);
        assert_eq!(
            rows(more("1", json!({"rawInput": {"state": "covered"}}))),
            none
        );
        assert_eq!(rows(begins("2", "search")), none);
        assert_eq!(
            rows(more("1", json!({"rawInput": read, "content": []}))),
            [
                r#"set_coverage {"section":"docs/a.md#/notes"}"#,
                "at /notes"
            ]
        );
        // One that gets no more input has its row before its answer, or before later text.
        let reply = |text: &str| json!([{"type": "text", "text": text}]);
        assert_eq!(
            rows(more(
                "2",
                json!({"status": "completed", "rawOutput": reply("{\"hits\": 0}")})
            )),
            ["search {}", r#"search: {"hits":0}"#]
        );
        let refused = reply(r#"{"error": {"rule": "no-open-batch", "message": "..."}}"#);
        assert_eq!(
            rows(more("1", json!({"status": "failed", "rawOutput": refused}))),
            ["refused no-open-batch"]
        );
        // Codex tells of a whole call, in a wrapping of its own.
        let input = json!({"server": "jazyk", "tool": "search", "arguments": {"query": "Order"}});
        let call = json!({"sessionUpdate": "tool_call", "toolCallId": "4", "status": "in_progress",
            "title": "mcp.jazyk.search", "rawInput": input});
        assert_eq!(rows(call), [r#"search {"query":"Order"}"#]);
        let result = json!({"error": null, "result": {"content": reply("{\"hits\": 1}")}});
        let answer = json!({"status": "completed", "rawInput": input, "rawOutput": result});
        assert_eq!(rows(more("4", answer)), [r#"search: {"hits":1}"#]);
        assert_eq!(rows(begins("3", "done")), none);
        let text = json!({"sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "Saved."}});
        assert_eq!(rows(text), ["done {}"]);
    }
}
