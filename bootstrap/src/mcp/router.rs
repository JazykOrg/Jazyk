use super::*;

impl McpServer {
    // A user conversation multiplexes set-local sessions. There is no ambient selection.
    pub(super) fn cancelled(&self) -> bool {
        self.bridge
            .cancel_file
            .as_ref()
            .is_some_and(|p| crate::vfs::exists(p))
    }

    pub async fn handle_async(&self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        if method != "tools/call" || params["name"] != "compile_document_sets" {
            return self.handle(method, params);
        }
        if self.cancelled() {
            return Err((-32602, "the build was stopped".into()));
        }
        // Neither a read-only nor a scoped serving lists the tool, so neither serves it.
        if !self.serves_project_writes()
            || self.project.set_id.is_some()
            || self.bridge.only.is_some()
            || self.bridge.build_token.is_some()
        {
            return Err((-32602, format!("{UNKNOWN_TOOL} `compile_document_sets`")));
        }
        let workspace =
            crate::document_sets::Workspace::load(&self.project.root).map_err(|e| (-32602, e.1))?;
        let response = crate::webapi::dispatch::request_at_async(
            &workspace.root,
            "POST",
            "/api/compile",
            &params["arguments"].to_string(),
        )
        .await;
        let response: Value =
            serde_json::from_str(&response).map_err(|e| (-32603, e.to_string()))?;
        if let Some(reason) = compile_interruption(&response) {
            return Err((-32603, reason));
        }
        Ok(result_value(response))
    }

    // A refusal inside a tool call is a tool result the agent can read and repair; a
    // JSON-RPC error stays for an unknown method or tool, a call without a name, and a
    // stopped or suspended run. Mirrors docs/frontends/mcp.md#toolsets.
    pub fn handle(&self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        if method == "tools/call"
            && params["name"] == "begin_goals"
            && params["arguments"]["goals"]
                .as_array()
                .is_some_and(Vec::is_empty)
            && self
                .modes
                .iter()
                .any(|mode| mode == "compile" || mode == "chat")
        {
            return Ok(text_result(
                json!({"error": {"rule": "empty-goal-selection",
                    "message": "pass at least one ready goal ID, or omit goals and batch to let the scheduler pick the next ready batch"}}),
                true,
            ));
        }
        if method == "tools/call" {
            if let Some(reply) = self.ahead_of_a_build_call(params) {
                return reply;
            }
        }
        let mut reply = match self.scoped() {
            true => self.on_batches(method, params, || self.route(method, params)),
            false => self.route(method, params),
        };
        // A serving scoped to one batch never holds several.
        let several =
            self.bridge.only.is_none() && self.modes.iter().any(|m| m == "compile" || m == "chat");
        if let (true, Ok(list)) = (method == "tools/list", reply.as_mut()) {
            if several {
                Self::add_batch_argument(list);
            }
            self.keep_to_a_build(list);
            self.keep_long_replies(list);
            super::hints::add_hints(list);
        }
        if method != "tools/call" || !params["name"].is_string() {
            return reply;
        }
        let reply = match reply {
            Err((code, message))
                if code != -32601
                    && !message.starts_with(UNKNOWN_TOOL)
                    && !crate::session_recovery::is_interruption(&message)
                    && message != "execution suspended"
                    && !self.cancelled() =>
            {
                Ok(text_result(
                    json!({"error": {"rule": "refused", "message": message}}),
                    true,
                ))
            }
            other => other,
        };
        let reply = reply.map(|value| self.name_ignored(params, value));
        // The skill tools name every skill's tools by design: no hint there.
        if crate::agent_workflows::TOOLS.contains(&params["name"].as_str().unwrap_or_default()) {
            return reply;
        }
        reply.map(|value| self.hint_locked_tools(value))
    }

    // An argument that the tool of a call does not know changed nothing, and the reply says so.
    // Mirrors docs/compiler/tools.md#validation-and-errors.
    fn name_ignored(&self, params: &Value, mut reply: Value) -> Value {
        let name = params["name"].as_str().unwrap_or_default();
        let given = crate::tools::call_args(name, &params["arguments"]);
        let given = given.as_object().filter(|given| !given.is_empty());
        let Some(given) = given.filter(|_| !super::loop_tools::LOOP_TOOLS.contains(&name)) else {
            return reply;
        };
        let Some(known) = self.arguments_of(name) else {
            return reply;
        };
        let ignored: Vec<&String> = given.keys().filter(|key| !known.contains(*key)).collect();
        let text = reply["content"][0]["text"].as_str();
        let value = text.and_then(|text| serde_json::from_str::<Value>(text).ok());
        if let (false, Some(Value::Object(mut value))) = (ignored.is_empty(), value) {
            let ignored = json!({"given": ignored, "known": known});
            value.insert("ignoredArguments".into(), ignored);
            let text = serde_json::to_string_pretty(&value).unwrap_or_default();
            reply["content"][0]["text"] = json!(text);
        }
        reply
    }

    // Whether this serving holds batches of its own. A serving of the whole project holds
    // none: a call reaches the serving of the set it selects.
    fn scoped(&self) -> bool {
        self.project.set_id.is_some()
            || self.bridge.only.is_some()
            || self.bridge.build_token.is_some()
    }

    // One call on the batches this serving holds: the batch it names becomes the active one,
    // a begin puts the open one aside, and a skill it loads counts as delivered.
    // Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    fn on_batches(
        &self,
        method: &str,
        params: &Value,
        call: impl FnOnce() -> Result<Value, (i64, String)>,
    ) -> Result<Value, (i64, String)> {
        let plain = method == "tools/call" && !super::review_scope::exact_call(params);
        if plain {
            if let Some(refused) = self.select_batch(params) {
                return Ok(refused);
            }
        }
        let parked = plain && params["name"] == "begin_goals" && self.park_active();
        let reply = call();
        // A begin that opened nothing leaves the batch it parked active again.
        if parked && self.open.lock().unwrap().is_none() {
            self.unpark_latest();
        }
        if let Ok(value) = &reply {
            self.note_loaded_skills(params, value);
        }
        reply
    }

    // A skill the model loaded stands in its context, so the next batch only names it.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    fn note_loaded_skills(&self, params: &Value, reply: &Value) {
        if params["name"] != "load_skill" || reply["isError"] == true {
            return;
        }
        let mut delivered = self.delivered.lock().unwrap();
        if let Some(name) = params["arguments"]["name"].as_str() {
            delivered.skills.insert(name.into());
            return;
        }
        let results = reply["content"][0]["text"]
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok());
        for result in results
            .iter()
            .filter_map(|v| v["results"].as_array())
            .flatten()
        {
            if let (Some(name), true) = (result["skill"].as_str(), result["error"].is_null()) {
                delivered.skills.insert(name.into());
            }
        }
    }

    // Whether any batch is open here, the active one or one put aside.
    pub(super) fn holds_batch(&self) -> bool {
        self.open.lock().unwrap().is_some() || !self.parked.lock().unwrap().is_empty()
    }

    // Several open batches: a call naming `batch` swaps that batch in as the active
    // one; with one open (active or parked) calls act on it; with several, a call that
    // stages into a batch must name it. Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    fn select_batch(&self, params: &Value) -> Option<Value> {
        let name = params["name"].as_str().unwrap_or_default();
        if name == "begin_goals" {
            return None;
        }
        let work_id = params["arguments"]["workId"].as_str();
        if let Some(id) = work_id {
            let mut open = self.open.lock().unwrap();
            let mut parked = self.parked.lock().unwrap();
            if open
                .as_ref()
                .is_some_and(|o| o.work.as_ref().is_some_and(|r| r.id == id))
            {
                return None;
            }
            let key = parked
                .iter()
                .find(|(_, o)| o.work.as_ref().is_some_and(|r| r.id == id))
                .map(|(k, _)| k.clone());
            if let Some(key) = key {
                let batch = parked.remove(&key).unwrap();
                if let Some(old) = open.replace(batch) {
                    parked.insert(old.id.clone(), old);
                }
                return None;
            }
            return Some(text_result(
                json!({"error":{"rule":"unknown-work","message":include_str!(concat!(env!("OUT_DIR"),"/payloads/goals/prompts/inline/open-work/unknown-attached-work.md"))}}),
                true,
            ));
        }
        let wanted = params["arguments"]["batch"].as_str();
        let mut open = self.open.lock().unwrap();
        let mut parked = self.parked.lock().unwrap();
        if let Some(id) = wanted {
            if open.as_ref().is_some_and(|o| o.id == id) {
                return None;
            }
            if let Some(batch) = parked.remove(id) {
                if let Some(active) = open.take() {
                    parked.insert(active.id.clone(), active);
                }
                *open = Some(batch);
            }
            return None;
        }
        if open.is_none() && parked.len() == 1 {
            let id = parked.keys().next().cloned().unwrap();
            *open = parked.remove(&id);
            return None;
        }
        let several = parked.len() + usize::from(open.is_some()) > 1;
        if several && Self::stages_into_batch(name) {
            let mut ids: Vec<String> = parked.keys().cloned().collect();
            ids.extend(open.as_ref().map(|o| o.id.clone()));
            ids.sort();
            return Some(text_result(
                json!({"error": {"rule": "batch-required", "message": format!(
                    "{} batches are open: {}; pass `batch` with the one this call works on",
                    ids.len(),
                    ids.join(", ")
                ), "open": ids}}),
                true,
            ));
        }
        None
    }

    // Calls that act on one open batch.
    fn stages_into_batch(name: &str) -> bool {
        crate::tools::GRAPH_WRITE_TOOLS.contains(&name)
            || crate::tools::GOAL_TOOLS.contains(&name)
            || name == crate::tools::PAIR_SETTLE_TOOL
            || matches!(name, "abandon_goals" | "done" | "stage" | "unstage")
    }

    // Move the active batch aside before another opens. True when one was moved.
    fn park_active(&self) -> bool {
        let Some(active) = self.open.lock().unwrap().take() else {
            return false;
        };
        self.parked
            .lock()
            .unwrap()
            .insert(active.id.clone(), active);
        true
    }

    fn unpark_latest(&self) {
        let mut parked = self.parked.lock().unwrap();
        if let Some(id) = parked.keys().last().cloned() {
            *self.open.lock().unwrap() = parked.remove(&id);
        }
    }

    // Every call that acts on an open batch takes an optional `batch`.
    fn add_batch_argument(list: &mut Value) {
        let Some(tools) = list["tools"].as_array_mut() else {
            return;
        };
        for tool in tools {
            let name = tool["name"].as_str().unwrap_or_default().to_string();
            if !Self::stages_into_batch(&name) {
                continue;
            }
            if let Some(props) = tool["inputSchema"]["properties"].as_object_mut() {
                props
                    .entry("workId")
                    .or_insert(json!({"type":"string","description":"stable attached work ID"}));
                props.entry("batch").or_insert(json!({
                    "type": "string",
                    "description": "the open batch this call works on; required when several are open"
                }));
            }
        }
    }

    // A result that names tools a skill-gated catalog does not list yet carries
    // `lockedTools`: each such tool with the skills that list it.
    // Mirrors docs/frontends/agent-workflows.md#skill-gated-tools.
    fn hint_locked_tools(&self, mut value: Value) -> Value {
        if !self.skill_gated() {
            return value;
        }
        let Some(listed) = self.listed_tools() else {
            return value;
        };
        let Some(text) = value["content"][0]["text"].as_str() else {
            return value;
        };
        let mut locked: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
        for skill in crate::agent_workflows::SKILLS {
            for tool in crate::agent_workflows::skill_tools(skill.name).unwrap_or_default() {
                if !listed.contains(&tool) && mentions(text, &tool) {
                    locked.entry(tool).or_default().push(skill.name);
                }
            }
        }
        if !locked.is_empty() {
            let served = self.served_tools();
            locked.retain(|tool, _| served.contains(tool));
        }
        if locked.is_empty() {
            return value;
        }
        let note = include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/mcp-router/locked-tools-read-their-skill-3b9e1.md"
        ));
        let text = match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(mut object)) => {
                object.insert("lockedTools".into(), json!(locked));
                object.insert("lockedToolsNote".into(), json!(note));
                serde_json::to_string_pretty(&object).unwrap_or_default()
            }
            _ => format!(
                "{text}\n\n{}",
                serde_json::to_string_pretty(
                    &json!({"lockedTools": locked, "lockedToolsNote": note})
                )
                .unwrap_or_default()
            ),
        };
        value["content"][0]["text"] = json!(text);
        value
    }

    fn route(&self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        let _runtime_owner =
            crate::task_runtime::CancellationScope::enter(self.bridge.cancel_file.as_deref());
        if method == "tools/call"
            && crate::agent_workflows::TOOLS.contains(&params["name"].as_str().unwrap_or_default())
        {
            if self.modes.len() == 1 && self.modes[0] == "runtime" {
                return Err((
                    -32601,
                    "workflow skills are not served by the dedicated task runtime".into(),
                ));
            }
            let value = if params["name"] == "list_jazyk_skills" {
                crate::agent_workflows::catalog().map_err(|e| (-32603, e))?
            } else {
                let name = params["arguments"]["name"]
                    .as_str()
                    .ok_or((-32602, "name is required".into()))?;
                let mut value = crate::agent_workflows::read(name).map_err(|e| (-32602, e))?;
                if self.skill_gated() {
                    let before = self.listed_tools().unwrap_or_default();
                    self.activate_skill(name);
                    let served = self.served_tools();
                    let unlocked: Vec<String> = crate::agent_workflows::skill_tools(name)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|t| !before.contains(t) && served.contains(t))
                        .collect();
                    if !unlocked.is_empty() {
                        // The skill's own list would say the same names again.
                        if let Some(fields) = value.as_object_mut() {
                            fields.remove("tools");
                        }
                        value["unlocked"] = json!(unlocked);
                        value["unlockedNote"] = json!(include_str!(concat!(
                            env!("OUT_DIR"),
                            "/payloads/goals/prompts/inline/mcp-router/skill-tools-unlocked-8c27f.md"
                        )));
                    }
                }
                value
            };
            return Ok(text_result(value, false));
        }
        if method == "tools/call" {
            if let Some(error) = self.current_project().config_error {
                return Err((-32602, error));
            }
        }
        if self.cancelled()
            && method == "tools/call"
            && !matches!(
                params["name"].as_str(),
                Some(
                    "project_context"
                        | "abandon_goals"
                        | "cancel_run"
                        | "inspect_run"
                        | "wait_run"
                        | "read_run_log"
                        | "search_run_log"
                        | "read_run_changes"
                        | "task_context"
                )
            )
        {
            return Err((
                -32602,
                "the build was stopped; this session cannot commit".into(),
            ));
        }
        if method == "tools/call" && params["name"] == "recent_edits" && !self.bridge.ephemeral {
            return Ok(text_result(self.recent_edits(&params["arguments"]), false));
        }
        if method == "tools/call" && params["name"] == "project_context" {
            return Ok(text_result(
                crate::project_context::read(&self.project.root),
                false,
            ));
        }
        if method == "tools/call" {
            if let Some(reply) = self.loop_call(params) {
                return reply;
            }
        }
        if self.scoped() {
            if params["arguments"]["setId"]
                .as_str()
                .is_some_and(|id| Some(id) != self.project.set_id.as_deref())
            {
                return Err((
                    -32602,
                    "this worker is scoped to another document set".into(),
                ));
            }
            if method == "tools/list" {
                let mut result = self.handle_local(method, params)?;
                if self.serves_matcher_repairs() {
                    result["tools"]
                        .as_array_mut()
                        .unwrap()
                        .extend(Self::matcher_catalog());
                }
                return Ok(result);
            }
            if method == "tools/call"
                && matches!(
                    params["name"].as_str(),
                    Some("list_document_sets" | "preview_document_set" | "update_document_set")
                )
            {
                return self
                    .scoped_matcher_call(params["name"].as_str().unwrap(), &params["arguments"]);
            }
            return self.handle_local(method, params);
        }
        if method == "tools/call"
            && crate::task_runtime::TOOLS.contains(&params["name"].as_str().unwrap_or_default())
        {
            return self.handle_local(method, params);
        }
        if self.modes.len() == 1 && self.modes[0] == "runtime" {
            return self.handle_local(method, params);
        }
        let w = match crate::document_sets::Workspace::load(&self.project.root) {
            Ok(w) => w,
            // A broken project file refuses tool calls, not the connection: initialize,
            // ping, and tools/list still answer (docs/frontends/mcp.md#mcp-into-acp-sessions).
            Err(e)
                if method == "tools/call"
                    || !matches!(method, "initialize" | "ping" | "tools/list") =>
            {
                return Err((-32602, e.1))
            }
            Err(_) if method == "initialize" => {
                self.watch_edits();
                *self.identity.lock().unwrap() = params["_meta"]["jazyk"]
                    .as_object()
                    .map(|m| Value::Object(m.clone()))
                    .unwrap_or(json!({}));
                if let Some(name) = params["clientInfo"]["name"].as_str() {
                    *self.client.lock().unwrap() = Some(name.into());
                }
                return Ok(
                    json!({"protocolVersion":negotiate_protocol(&params["protocolVersion"]),
                    "capabilities":self.capabilities(),"serverInfo":{"name":"jazyk","version":crate::version::VERSION},
                    "instructions":self.initialize_instructions(self.initialized())?}),
                );
            }
            Err(_) => return self.handle_local(method, params),
        };
        if method == "initialize" {
            self.watch_edits();
            // Registration belongs to each set-local child, created lazily.
            if let Some(name) = params["clientInfo"]["name"].as_str() {
                *self.client.lock().unwrap() = Some(name.into());
            }
            return Ok(
                json!({"protocolVersion":negotiate_protocol(&params["protocolVersion"]),
                "capabilities":self.capabilities(),"serverInfo":{"name":"jazyk","version":crate::version::VERSION},
                "instructions":self.initialize_instructions(w.exists)?}),
            );
        }
        let writable = self.serves_project_writes();
        if method == "tools/list" {
            let mut result = self.handle_local(method, params)?;
            let tools = result["tools"].as_array_mut().unwrap();
            for t in tools.iter_mut() {
                // Project-wide tools take no set: project_context says so in its description,
                // and the loop tools say what a set narrows.
                let name = t["name"].as_str().unwrap_or_default();
                if crate::agent_workflows::TOOLS.contains(&name)
                    || super::loop_tools::LOOP_TOOLS.contains(&name)
                    || name == "project_context"
                {
                    continue;
                }
                t["inputSchema"]["properties"]["setId"] = json!({"type":"string","description":"Document set ID from list_document_sets. Required when multiple sets exist."});
            }
            tools.push(json!({"name":"list_document_sets","description":"List every document set, its file selections, state and configuration hash.","inputSchema":{"type":"object","properties":{}}}));
            tools.push(json!({"name":"read_document","description":include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-router/read-a-project-document-as-compiler-text-716d3.md")),"inputSchema":{"type":"object","properties":{"path":{"type":"string"},"line":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1}},"required":["path"],"additionalProperties":false}}));
            if writable && self.modes.iter().any(|m| m == "chat") {
                tools.push(json!({"name":"write_document","description":include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-router/create-or-replace-one-prose-document-without-92210.md")),"inputSchema":{"type":"object","properties":{"path":{"type":"string"},"text":{"type":"string"},"baseHash":{"type":"string"},"old_text":{"type":"string"},"replaceAll":{"type":"boolean"},"reason":{"type":"string","description":super::loop_tools::TEXT.get("suggestion-reason")}},"required":["path","text"],"additionalProperties":false}}));
            }
            if writable {
                for (name,description) in [("preview_document_set","Preview a document-set edit without writing."),("save_document_set","Create or edit one set, preserving its identity and graph."),("create_document_set","Create a named document set."),("update_document_set","Update a document set while preserving its identity."),("remove_document_set","Remove a set from the project. Documents and its retained graph remain on disk.")] {
                    tools.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":{
                        "baseHash":{"type":"string"},"remove":{"type":"string"},
                        "roleIntents":{"type":"array","items":{"type":"object","properties":{"role":{"type":"string","enum":["docs","source"]},"patterns":{"type":"array","items":{"type":"string"}}},"required":["role","patterns"],"additionalProperties":false}},
                        "set":{"type":"object","properties":{
                            "id":{"type":"string"},"name":{"type":"string"},"docs":{"type":"array","items":{"type":"string"}},
                            "roots":{"type":"array","items":{"type":"string"}},"source":{"type":"array","items":{"type":"string"}}}}},"required":["baseHash"]}}));
                }
            }
            if writable {
                tools.push(json!({"name":"compile_document_sets","description":"Compile selected set IDs sequentially, or all dirty sets when setIds is absent.","inputSchema":{"type":"object","properties":{"setIds":{"type":"array","items":{"type":"string"}}}}}));
            }
            self.scope_catalog(result["tools"].as_array_mut().unwrap());
            return Ok(result);
        }
        if method != "tools/call" {
            return self.handle_local(method, params);
        }
        let name = params["name"].as_str().unwrap_or_default();
        if crate::task_runtime::TOOLS.contains(&name) {
            return self.handle_local(method, params);
        }
        if name == "list_document_sets" {
            return Ok(result_value(w.summary()));
        }
        if name == "write_document" {
            if !writable || !self.modes.iter().any(|m| m == "chat") {
                // Listed only on a writable chat serving: elsewhere it is not served.
                return Err((-32602, format!("{UNKNOWN_TOOL} `write_document`")));
            }
            let args = &params["arguments"];
            let path = args["path"]
                .as_str()
                .ok_or((-32602, "path is required".into()))?;
            let text = args["text"]
                .as_str()
                .ok_or((-32602, "text is required".into()))?;
            let project = w.files_project();
            let mut base = args["baseHash"].as_str().map(str::to_owned);
            // A literal edit: old_text selects the site, text replaces it, and the
            // version it applies to is baseHash or the serving's last read or write
            // of the path. Mirrors docs/compiler/tools.md#conversational-document-writes.
            let edited;
            let text = match args.get("old_text") {
                None => text,
                Some(old) => {
                    let old = old
                        .as_str()
                        .ok_or((-32602, "old_text must be a string".into()))?;
                    if base.is_none() {
                        base = self.doc_hashes.lock().unwrap().get(path).cloned();
                    }
                    let Some(expected) = base.clone() else {
                        return Ok(text_result(
                            json!({"error":{"rule":"edit-needs-read","message":format!(include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-router/document-edit-needs-a-read-first-b7c40.md")), path = path)}}),
                            true,
                        ));
                    };
                    let current = crate::webapi::docs::safe_doc_path_why(&project, path)
                        .ok()
                        .and_then(|abs| crate::vfs::read_to_string(&abs).ok());
                    let Some(current) = current else {
                        return Err((-32602, format!("cannot read `{path}` before editing; read_document shows what exists")));
                    };
                    let disk = crate::model::hash_hex(&current);
                    if disk != expected {
                        return Ok(text_result(
                            json!({"error":{"rule":"stale-document","message":"document changed since your last read; read_document before retrying","diskHash":disk}}),
                            true,
                        ));
                    }
                    let all = args["replaceAll"].as_bool() == Some(true);
                    match crate::tools::literal_edit(&current, old, text, all) {
                        Ok((next, _)) => {
                            edited = next;
                            edited.as_str()
                        }
                        Err(found) => {
                            let error = crate::tools::edit_match_error(path, &found).to_value();
                            return Ok(text_result(error, true));
                        }
                    }
                }
            };
            let base = base.as_deref();
            // A document a person owns gets suggestions; one without text yet is written.
            // Mirrors docs/compiler/authority.md#suggestions.
            let owned = w.is_human(path);
            if owned {
                let abs = crate::webapi::docs::safe_doc_path_why(&project, path)
                    .map_err(|m| (-32602, m))?;
                let current = crate::vfs::read_to_string(&abs).unwrap_or_default();
                if !current.trim().is_empty() {
                    let disk = crate::model::hash_hex(&current);
                    let reply = if base == Some(disk.as_str()) {
                        self.suggest_text(path, text, &args["reason"])
                    } else {
                        json!({"error":{"rule":"stale-document","message":"document changed; read_document before retrying","diskHash":disk}})
                    };
                    let refused = !reply["error"].is_null();
                    return Ok(text_result(reply, refused));
                }
            }
            // Validate and version-check before asking an attached editor to write.
            if let Some(sink) = &self.bridge.edit_sink {
                let abs = crate::webapi::docs::safe_doc_path_why(&project, path)
                    .map_err(|m| (-32602, m))?;
                if std::path::Path::new(path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        e.eq_ignore_ascii_case("docx") || e.eq_ignore_ascii_case("pdf")
                    })
                {
                    return Err((
                        -32602,
                        "binary documents require a format-specific editor".into(),
                    ));
                }
                let old = match crate::vfs::read_to_string(&abs) {
                    Ok(text) => Some(text),
                    Err(error)
                        if error.kind() == std::io::ErrorKind::NotFound
                            && !crate::vfs::exists(&abs) =>
                    {
                        None
                    }
                    Err(error) => {
                        return Err((
                            -32602,
                            format!(
                                "cannot read existing document before editor delegation: {error}"
                            ),
                        ))
                    }
                };
                let hash = old.as_deref().map(crate::model::hash_hex);
                if base != hash.as_deref() || (base.is_none() && old.is_some()) {
                    return Ok(text_result(
                        json!({"error":{"rule":"stale-document","message":"document changed; read_document before retrying","diskHash":hash}}),
                        true,
                    ));
                }
                match sink_write(sink, &abs, old.as_deref().unwrap_or_default(), text, text) {
                    Ok(()) => {
                        self.doc_hashes
                            .lock()
                            .unwrap()
                            .insert(path.to_owned(), crate::model::hash_hex(text));
                        let mut v = json!({"path":path,"hash":crate::model::hash_hex(text),"delegated":true});
                        if owned {
                            self.ask_for_review(path, &mut v);
                        }
                        if let Some(f) =
                            crate::effects::file_effect(&project.root, path, old.as_deref(), text)
                        {
                            v["effects"] = json!({"files": [f]});
                        }
                        return Ok(result_value(v));
                    }
                    // Nothing listening: the direct write below, as for any serving.
                    Err(SinkError::Unavailable(reason)) => self.note(&format!(
                        "edit sink unavailable ({reason}); writing {path} directly"
                    )),
                    Err(SinkError::Failed(m)) => {
                        return Ok(text_result(
                            json!({"error":{"rule":"editor-refused","message":format!("the editor did not apply the edit: {m}")}}),
                            true,
                        ))
                    }
                }
            }
            let before = crate::webapi::docs::safe_doc_path_why(&project, path)
                .ok()
                .and_then(|abs| crate::vfs::read_to_string(&abs).ok());
            return match crate::webapi::docs::doc_write(&project, path, text, base) {
                crate::webapi::docs::DocWrite::Written(mut v) => {
                    if owned {
                        self.ask_for_review(path, &mut v);
                    }
                    self.doc_hashes
                        .lock()
                        .unwrap()
                        .insert(path.to_owned(), crate::model::hash_hex(text));
                    if let Some(f) =
                        crate::effects::file_effect(&project.root, path, before.as_deref(), text)
                    {
                        v["effects"] = json!({"files": [f]});
                    }
                    Ok(result_value(v))
                }
                crate::webapi::docs::DocWrite::Conflict(v) => Ok(text_result(
                    json!({"error":{"rule":"stale-document","message":v}}),
                    true,
                )),
                crate::webapi::docs::DocWrite::Invalid(m)
                | crate::webapi::docs::DocWrite::Failed(m) => Err((-32602, m)),
            };
        }
        if name == "read_document" {
            let path = params["arguments"]["path"]
                .as_str()
                .ok_or((-32602, "path is required".into()))?;
            let project = w.files_project();
            let binary = std::path::Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("docx") || e.eq_ignore_ascii_case("pdf"));
            let mut value = if binary && crate::input::asset_decision(&project, path).is_none() {
                crate::webapi::binary_documents::read(&project, path)
                    .map_err(|(_, message)| (-32602, message))?
            } else {
                match crate::webapi::docs::doc_content(&project, path) {
                    crate::webapi::docs::DocRead::Found(value) => value,
                    crate::webapi::docs::DocRead::Missing(message)
                    | crate::webapi::docs::DocRead::Invalid(message) => {
                        return Err((-32602, message))
                    }
                }
            };
            if let Some(object) = value.as_object_mut() {
                object.remove("base64");
            }
            if let Some(hash) = value["hash"].as_str() {
                self.doc_hashes
                    .lock()
                    .unwrap()
                    .insert(path.to_owned(), hash.to_owned());
            }
            page_document(&mut value, &params["arguments"]);
            return Ok(result_value(value));
        }
        if name == "compile_document_sets" {
            if !writable {
                return Err((-32602, format!("{UNKNOWN_TOOL} `{name}`")));
            }
            #[cfg(target_arch = "wasm32")]
            return Err((
                -32602,
                "compilation requires the asynchronous MCP entry point".into(),
            ));
            #[cfg(not(target_arch = "wasm32"))]
            {
                let response = crate::webapi::dispatch::request_at(
                    &w.root,
                    "POST",
                    "/api/compile",
                    &params["arguments"].to_string(),
                );
                let response: Value =
                    serde_json::from_str(&response).map_err(|e| (-32603, e.to_string()))?;
                if let Some(reason) = compile_interruption(&response) {
                    return Err((-32603, reason));
                }
                return Ok(result_value(response));
            }
        }
        if matches!(
            name,
            "preview_document_set"
                | "save_document_set"
                | "create_document_set"
                | "update_document_set"
                | "remove_document_set"
        ) {
            if !writable {
                return Err((-32602, format!("{UNKNOWN_TOOL} `{name}`")));
            }
            if matches!(name, "preview_document_set" | "update_document_set") {
                if let Some(id) = params["arguments"]["set"]["id"].as_str() {
                    let children = self.children.lock().unwrap();
                    if let Some(child) = children.get(id).filter(|child| {
                        child.serves_matcher_repairs() && child.open.lock().unwrap().is_some()
                    }) {
                        return child.scoped_matcher_call(name, &params["arguments"]);
                    }
                }
            }
            return crate::document_sets::edit(
                &w.root,
                &params["arguments"],
                name == "preview_document_set",
            )
            .map(result_value)
            .map_err(|e| (-32602, e.1));
        }
        if matches!(name, "init_project" | "update_project_settings") {
            return self.handle_local(method, params);
        }
        let routed = crate::webapi::sets::route("/", params["arguments"].clone())
            .map_err(|e| (-32602, e.1))?;
        let exact = super::review_scope::exact_call(params);
        let ids = if let Some(id) = routed.selector.as_deref() {
            vec![w.select(id).map_err(|e| (-32602, e.1))?.id.clone()]
        } else if w.sets.len() == 1 {
            vec![w.sets[0].id.clone()]
        } else if !exact
            && matches!(
                name,
                "search"
                    | "goals"
                    | "graph_status"
                    | "diagnostics"
                    | "binding_tasks"
                    | "generation_tasks"
                    | "verification_tasks"
                    | "decompile_tasks"
            )
        {
            w.sets.iter().map(|s| s.id.clone()).collect()
        } else {
            return Err((
                -32602,
                "pass setId from list_document_sets for this operation".into(),
            ));
        };
        let mut replies = Vec::new();
        let mut children = self.children.lock().unwrap();
        for id in ids {
            let config_moved = name != "abandon_goals"
                && children
                    .get(&id)
                    .is_some_and(|s| *s.config_revision.lock().unwrap() != w.hash);
            if config_moved {
                if children[&id].holds_batch() {
                    return Err((
                        -32602,
                        "configuration changed during the open batch; abandon it before continuing"
                            .into(),
                    ));
                }
                if !exact {
                    children.remove(&id);
                }
            }
            let mut local = params.clone();
            local["arguments"] = routed.body.clone();
            if let Some(o) = local["arguments"].as_object_mut() {
                o.remove("setId");
            }
            let reply = if exact && (config_moved || !children.contains_key(&id)) {
                // Discovery or a refusal must not create a worker or transcript.
                let p = w.resolve(Some(&id)).map_err(|e| (-32602, e.1))?;
                let mut child = Self::without_transcript(
                    p.clone(),
                    p.out.clone(),
                    self.modes.clone(),
                    self.write,
                    self.bridge.clone(),
                );
                child.interrupts = self.interrupts.clone();
                *child.client.lock().unwrap() = self.client.lock().unwrap().clone();
                *child.identity.lock().unwrap() = self.identity.lock().unwrap().clone();
                let reply = child.handle_local(method, &local)?;
                if name == "begin_goals" && reply["isError"] != true {
                    child.start_transcript();
                    children.insert(id.clone(), child);
                }
                reply
            } else {
                if !children.contains_key(&id) {
                    let p = w.resolve(Some(&id)).map_err(|e| (-32602, e.1))?;
                    let mut child = Self::with_bridge(
                        p.clone(),
                        p.out.clone(),
                        self.modes.clone(),
                        self.write,
                        self.bridge.clone(),
                    );
                    // A set's call runs under the transport's request: one interrupt record.
                    child.interrupts = self.interrupts.clone();
                    child.handle_local("initialize",&json!({"clientInfo":{"name":self.client.lock().unwrap().clone().unwrap_or_else(||"agent".into())}}))?;
                    *child.identity.lock().unwrap() = self.identity.lock().unwrap().clone();
                    children.insert(id.clone(), child);
                }
                let child = &children[&id];
                child.on_batches(method, &local, || child.handle_local(method, &local))?
            };
            let text = reply["content"][0]["text"].as_str().unwrap_or_default();
            let mut result: Value = serde_json::from_str(text).unwrap_or_else(|_| json!(text));
            let endpoints = result
                .as_object_mut()
                .and_then(|result| result.remove("reviewEndpoints"));
            let opening = match name {
                "begin_goals" if reply["isError"] != true => Some(&mut result),
                "done" => result.get_mut("began"),
                _ => None,
            };
            let opening_goals = opening
                .and_then(|opening| opening.get_mut("goals")?.as_array_mut())
                .map(std::mem::take);
            let mut result = crate::webapi::sets::qualify_value(result, &id);
            if let Some(goals) = opening_goals {
                let opening = if name == "done" {
                    &mut result["began"]
                } else {
                    &mut result
                };
                opening["goals"] = Value::Array(
                    goals
                        .into_iter()
                        .map(|row| qualify_opening_goal(row, &id))
                        .collect(),
                );
            }
            if matches!(name, "goals" | "begin_goals" | "stage" | "done") {
                without_id_parts(&mut result);
            }
            if let Some(Value::Object(endpoints)) = endpoints {
                // Qualify endpoint IDs without interpreting the verbatim evidence as IDs.
                result["reviewEndpoints"] = Value::Object(
                    endpoints
                        .into_iter()
                        .map(|(key, mut endpoint)| {
                            if let Some(resolved) = endpoint["resolvedId"].as_str() {
                                endpoint["resolvedId"] =
                                    json!(crate::webapi::sets::qualify(resolved, &id));
                            }
                            (crate::webapi::sets::qualify(&key, &id), endpoint)
                        })
                        .collect(),
                );
            }
            replies.push(json!({"setId":id,"name":w.select(&id).unwrap().name,"result":result,"isError":reply["isError"]}));
        }
        if replies.len() == 1 {
            let mut reply = result_value(replies[0]["result"].clone());
            reply["isError"] = replies[0]["isError"].clone();
            Ok(reply)
        } else {
            Ok(result_value(json!({"sets":replies})))
        }
    }
}

// The set and the local spelling of an ID, which the ID itself says. They made a third of a
// long listing. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
fn without_id_parts(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(without_id_parts),
        Value::Object(fields) => {
            if fields.contains_key("id") {
                fields.remove("setId");
                fields.remove("localId");
            }
            fields.values_mut().for_each(without_id_parts);
        }
        _ => {}
    }
}

// Opening evidence contains verbatim text that can itself look like a wire ID.
fn qualify_opening_goal(mut row: Value, set: &str) -> Value {
    use crate::webapi::sets::{qualify, qualify_value};

    let fields = match row["kind"].as_str() {
        Some("place-anchors") => ["change", "alignmentProposals"],
        Some("reconcile-section") => ["change", "pendingReevaluation"],
        _ => return qualify_value(row, set),
    };
    let evidence: Vec<_> = fields
        .into_iter()
        .filter_map(|key| row.as_object_mut()?.remove(key).map(|value| (key, value)))
        .collect();
    let mut row = qualify_value(row, set);
    for (key, mut value) in evidence {
        match key {
            "change" => {
                for key in ["anchors", "staleAnchors"] {
                    if let Some(ids) = value.get_mut(key) {
                        *ids = qualify_value(ids.take(), set);
                    }
                }
            }
            "alignmentProposals" => {
                for proposal in value.as_array_mut().into_iter().flatten() {
                    if let Some(anchor) = proposal["anchor"].as_str() {
                        proposal["anchor"] = json!(qualify(anchor, set));
                    }
                }
            }
            "pendingReevaluation" => value = qualify_value(value, set),
            _ => unreachable!(),
        }
        row[key] = value;
    }
    row
}

// A read_document reply's text, cut to the requested lines and to 64 KiB. hash
// still covers the whole document. Mirrors docs/frontends/mcp.md.
fn page_document(value: &mut Value, args: &Value) {
    const BYTES: usize = 64 * 1024;
    let Some(text) = value["text"].as_str() else {
        return;
    };
    let start = args["line"].as_u64().unwrap_or(1).max(1) as usize - 1;
    let limit = args["limit"].as_u64().map(|l| l as usize);
    if start == 0 && limit.is_none() && text.len() <= BYTES {
        return;
    }
    let total = text.split_inclusive('\n').count();
    let mut out = String::new();
    let mut taken = 0usize;
    for line in text
        .split_inclusive('\n')
        .skip(start)
        .take(limit.unwrap_or(usize::MAX))
    {
        if out.len() + line.len() > BYTES {
            if taken == 0 {
                let mut end = BYTES.min(line.len());
                while !line.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&line[..end]);
                taken = 1;
                value["truncated"] = json!(true);
                value["truncatedLine"] = json!(start + 1);
            }
            break;
        }
        out.push_str(line);
        taken += 1;
    }
    value["text"] = json!(out);
    if value["truncatedLine"].is_number() {
        value["notice"] =
            json!("Line exceeds the 64 KiB response limit; only a UTF-8-safe prefix is returned.");
    }
    value["totalLines"] = json!(total);
    if start + taken < total {
        value["truncated"] = json!(true);
        value["nextLine"] = json!(start + taken + 1);
    }
}

// Whether `text` names `tool`: as a whole word, and for a one-word name such as
// `goals` or `done` only as code (in backticks or before a call's parenthesis), so
// ordinary English does not count.
pub(crate) fn mentions(text: &str, tool: &str) -> bool {
    text.match_indices(tool).any(|(at, _)| {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let before = text[..at].chars().next_back();
        let after = text[at + tool.len()..].chars().next();
        !before.is_some_and(word)
            && !after.is_some_and(word)
            && (tool.contains('_')
                || (before == Some('`') && after == Some('`'))
                || after == Some('('))
    })
}
