mod chat;
mod claude;
use crate::vfs::VPathExt;
// `jazyk acp`: the IDE-facing proxy. Upstream it serves the protocol on stdio (the
// IDE spawned it as its agent); downstream it drives the configured agent. In
// between: tool injection, doc edit delegation, slash commands, and transparent
// passthrough outside a jazyk project. Mirrors docs/frontends/acp.md#the-ide-proxy.
use agent_client_protocol::schema::v1::{
    CancelNotification, ContentBlock, ContentChunk, InitializeRequest, McpServerStdio,
    NewSessionRequest, PromptRequest, PromptResponse, ReadTextFileRequest,
    RequestPermissionRequest, RequestPermissionResponse, SessionId, SessionNotification,
    SessionUpdate, StopReason, WriteTextFileRequest,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client, ConnectionTo, Stdio};
use serde_json::json;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone)]
struct Downstream {
    connection: ConnectionTo<Agent>,
    targeted_steering: bool,
}

struct ProxyState {
    up: OnceLock<ConnectionTo<Client>>,
    chat: chat::Routing,
    chat_explicit: bool,
    // One connection per downstream agent, spawned on first use.
    // Mirrors docs/frontends/acp.md#switching-agents.
    downs: Mutex<std::collections::HashMap<String, Downstream>>,
    // The IDE's initialize, replayed to every agent spawned after the first.
    initialize: Mutex<Option<InitializeRequest>>,
    // The [acp] settings when no project is open, so a bare directory still resolves.
    acp_settings: crate::project::AcpSettings,
    // The IDE's file-system capabilities, learned at initialize.
    client_fs_write: Mutex<bool>,
    // The session the IDE is talking in: where delegated edits and command output go.
    last_session: Mutex<Option<String>>,
    // The delegation socket the injected servings write through.
    sink_path: Mutex<Option<std::path::PathBuf>>,
    // None outside a jazyk project. `/jazyk-init` fills it in without a restart, so
    // it is behind a lock. Mirrors docs/frontends/acp.md#the-ide-proxy.
    project: Mutex<Option<crate::project::Project>>,
    // The agent new conversations open on.
    agent_name: Mutex<String>,
    // The agent each conversation runs on, by the id the IDE knows it by.
    session_agents: Mutex<std::collections::HashMap<String, String>>,
    // Whether each agent can reopen one of its own sessions, learned at initialize.
    down_loads: Mutex<std::collections::HashMap<String, bool>>,
    // Stable client IDs route to downstream sessions, including after a switch or load.
    // Mirrors docs/frontends/acp.md#session-store.
    routes: Mutex<std::collections::HashMap<String, String>>,
    // Compiler LLM settings are separate from human chat selection.
    llm: Mutex<crate::llm::Llm>,
    // True while this proxy runs a build itself: the build's narrated trace owns the
    // plan, and the board watcher stays quiet. Mirrors docs/frontends/acp.md#plans.
    building: std::sync::atomic::AtomicBool,
    // The last plan pushed or recorded, so the watcher republishes only on change.
    plan_seen: Mutex<String>,
    runtime_fences: Mutex<std::collections::HashMap<String, std::path::PathBuf>>,
    out: std::path::PathBuf,
}

impl ProxyState {
    fn in_project(&self) -> bool {
        self.project.lock().unwrap().is_some()
    }

    // The conversation's active agent, with the configured default as fallback.
    fn agent_of(&self, sid: &str) -> String {
        self.session_agents
            .lock()
            .unwrap()
            .get(sid)
            .cloned()
            .unwrap_or_else(|| self.agent_name.lock().unwrap().clone())
    }

    fn down_of(&self, sid: &str) -> Result<ConnectionTo<Agent>, agent_client_protocol::Error> {
        self.down_for(&self.agent_of(sid))
            .map(|down| down.connection)
    }

    fn down_for(&self, name: &str) -> Result<Downstream, agent_client_protocol::Error> {
        self.downs
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .ok_or_else(not_initialized)
    }

    // The spawn configuration of a named agent (None: the configured one), resolved
    // from the settings as they are on disk now, so `/agent` sees its own write.
    fn agent_config(&self, name: Option<&str>) -> Result<(String, AcpAgentConfig, bool), String> {
        let proj_acp = self
            .project
            .lock()
            .unwrap()
            .as_ref()
            .map(|p| crate::project::Project::load(&p.root).acp)
            .unwrap_or_else(|| self.acp_settings.clone());
        let agent = crate::acp::config::resolve_acp(
            name,
            &proj_acp,
            &crate::project::load_global_acp(),
            |n| {
                if name.is_some() {
                    None
                } else {
                    std::env::var(n).ok()
                }
            },
        )?;
        let llm = self.llm.lock().unwrap().clone();
        Ok((
            agent.name.clone(),
            spawn_config(&agent, &llm, self.chat_explicit),
            supports_targeted_steering(&agent),
        ))
    }

    fn add_route(&self, up: &str, down: &str) {
        self.routes
            .lock()
            .unwrap()
            .insert(up.to_string(), down.to_string());
    }

    // The id the downstream agent knows a session by.
    fn route_down(&self, sid: &str) -> String {
        self.routes
            .lock()
            .unwrap()
            .get(sid)
            .cloned()
            .unwrap_or_else(|| sid.to_string())
    }

    // Scope reverse routing by backend. Retired sessions cannot address the client.
    fn route_up(&self, backend: &str, sid: &str) -> Option<String> {
        let agents = self.session_agents.lock().unwrap();
        let routes = self.routes.lock().unwrap();
        agents
            .iter()
            .find(|(up, name)| {
                name.as_str() == backend
                    && routes.get(*up).map_or(up.as_str(), String::as_str) == sid
            })
            .map(|(up, _)| up.clone())
    }

    // `/jazyk-init` in a bare directory: scaffold, then adopt the project without a
    // restart. The commands this proxy runs itself work in the open session; the
    // agent's own jazyk tools are injected at session/new, so they arrive with the
    // next session. Mirrors docs/frontends/acp.md#the-ide-proxy.
    fn init_here(self: &Arc<Self>) -> String {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        if cwd.join(crate::document_sets::CONFIG).vexists() {
            return format!("{} already holds a jazyk.toml.", cwd.display());
        }
        if let Err(e) = crate::vfs::write(
            {
                let path = cwd.join(".jazyk/jazyk.toml");
                crate::vfs::create_dir_all(path.parent().unwrap()).unwrap();
                path
            },
            crate::cli::INIT_TOML,
        ) {
            return format!("jazyk: cannot write jazyk.toml: {}", e);
        }
        let made = match crate::cli::init_scaffold(&cwd) {
            Ok(made) => made,
            Err(e) => return format!("jazyk: cannot scaffold the project: {}", e),
        };
        *self.project.lock().unwrap() = Some(crate::project::Project::load(&cwd));
        start_sink(self);
        watch_runs(self);
        watch_board(self);
        format!(
            "Initialized a jazyk project in {}: jazyk.toml{}{}.\n\
             Describe what you are building in docs/README.md, then run /compile.\n\
             Start a new conversation to give the agent the jazyk tools; the commands work here now.",
            cwd.display(),
            if made.is_empty() { "" } else { ", " },
            made.join(", ")
        )
    }
}

fn supports_targeted_steering(agent: &super::config::ResolvedAgent) -> bool {
    let embedded = super::config::embedded_profile();
    agent.name == embedded.name && agent.command == embedded.command && agent.args == embedded.args
}

// Mirrors docs/frontends/acp.md#claude-transcript-forwarding.
fn steering_targets_child(
    backend: &str,
    targeted_steering: bool,
    req: &super::steering::SteeringRequest,
) -> Result<bool, agent_client_protocol::Error> {
    let Some(jazyk) = req.meta.as_ref().and_then(|meta| meta.get("jazyk")) else {
        return Ok(false);
    };
    let id = jazyk.get("agentId");
    if id.is_none() && jazyk.get("cancelAgent").is_none() && jazyk.get("deleteAgent").is_none() {
        return Ok(false);
    }
    if !id
        .and_then(serde_json::Value::as_str)
        .is_some_and(|id| !id.trim().is_empty())
    {
        return Err(agent_client_protocol::Error::invalid_params()
            .data("_meta.jazyk.agentId must be a nonempty string"));
    }
    if !targeted_steering {
        return Err(agent_client_protocol::Error::invalid_params().data(format!(
            "ACP backend `{backend}` does not support targeted sub-agent steering"
        )));
    }
    Ok(true)
}

pub fn run(opts: &crate::cli::Options) -> i32 {
    // An arbitrary folder can acquire its first document set through project tools.
    let in_project = true;
    let (mut proj, llm, mut out) = crate::cli::resolve(&[], opts);
    // Stderr reaches the IDE's agent log; stdout carries the protocol.
    for note in crate::acp::config::shadow_notes(
        &proj.acp,
        Some(&proj.root.join(crate::document_sets::CONFIG)),
        &crate::project::load_global_acp(),
    ) {
        eprintln!("jazyk acp: {}", note);
    }
    if opts.set.is_none() {
        if let Ok(workspace) = crate::document_sets::Workspace::load(&proj.root) {
            proj = workspace.files_project();
            out = proj.out.clone();
        }
    }
    let state = Arc::new(ProxyState {
        chat: chat::Routing::default(),
        chat_explicit: opts.base_url.is_some() || crate::chat_provider::configured(&proj.root),
        up: OnceLock::new(),
        downs: Mutex::new(std::collections::HashMap::new()),
        initialize: Mutex::new(None),
        acp_settings: proj.acp.clone(),
        client_fs_write: Mutex::new(false),
        last_session: Mutex::new(None),
        sink_path: Mutex::new(None),
        project: Mutex::new(in_project.then(|| proj.clone())),
        agent_name: Mutex::new(String::new()),
        session_agents: Mutex::new(std::collections::HashMap::new()),
        down_loads: Mutex::new(std::collections::HashMap::new()),
        routes: Mutex::new(std::collections::HashMap::new()),
        llm: Mutex::new(llm),
        building: std::sync::atomic::AtomicBool::new(false),
        plan_seen: Mutex::new(String::new()),
        runtime_fences: Mutex::new(Default::default()),
        out,
    });
    let (agent_name, config, targeted_steering) = match state.agent_config(None) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("jazyk acp: {}", e);
            return 2;
        }
    };
    *state.agent_name.lock().unwrap() = agent_name.clone();
    chat::watch(&state);
    if state.in_project() {
        start_sink(&state);
    }

    let st_init = state.clone();
    let st_new = state.clone();
    let st_prompt = state.clone();
    let st_list = state.clone();
    let st_load = state.clone();
    let st_config = state.clone();
    let st_mode = state.clone();
    let st_cancel = state.clone();
    let st_steer = state.clone();
    let st_close = state.clone();
    if state.in_project() {
        watch_runs(&state);
        watch_board(&state);
    }

    let result = futures::executor::block_on(
        Agent
            .builder()
            .name("jazyk-acp")
            .on_receive_request(
                async move |req: InitializeRequest, responder, cx: ConnectionTo<Client>| {
                    let _ = st_init.up.set(cx.clone());
                    *st_init.client_fs_write.lock().unwrap() =
                        req.client_capabilities.fs.write_text_file;
                    *st_init.initialize.lock().unwrap() = Some(req.clone());
                    let down = ensure_down(&st_init, &cx, &agent_name, config.clone(), targeted_steering)?;
                    let mirror = st_init.in_project();
                    let st_caps = st_init.clone();
                    let name = agent_name.clone();
                    down.send_request(req).on_receiving_result(async move |result| {
                        // Inside a project the proxy answers session/list and
                        // session/load itself, mirroring recorded runs; advertise it
                        // whatever the downstream agent supports.
                        // Mirrors docs/frontends/acp.md#mirroring-into-ides.
                        let result = result.map(|mut r| {
                            st_caps.down_loads.lock().unwrap().insert(name, r.agent_capabilities.load_session);
                            if mirror {
                                r.agent_capabilities.load_session = true;
                                r.agent_capabilities.session_capabilities = r
                                    .agent_capabilities
                                    .session_capabilities
                                    .list(agent_client_protocol::schema::v1::SessionListCapabilities::new());
                            }
                            r
                        });
                        responder.respond_with_result(result)
                    })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |mut req: super::steering::SteeringRequest, responder, _cx| {
                    if req.session_id.starts_with("jazyk-run-") { return responder.respond_with_internal_error("recorded runs are read-only"); }
                    let backend = st_steer.agent_of(&req.session_id);
                    let down = st_steer.down_for(&backend)?;
                    let child = steering_targets_child(&backend, down.targeted_steering, &req)?;
                    if !child && st_steer.in_project() {
                        let text=req.prompt.iter().filter_map(|block|match block {ContentBlock::Text(text)=>Some(text.text.as_str()),_=>None}).collect::<Vec<_>>().join("\n");
                        crate::acp::sessions::append_checked(&st_steer.out,&req.session_id,json!({"kind":"user","at":crate::verify::now_iso(),"text":text,"steering":true,"request":req})).map_err(|error|agent_client_protocol::Error::internal_error().data(error))?;
                    }
                    req.session_id = st_steer.route_down(&req.session_id);
                    down.connection.send_request(req).on_receiving_result(async move |result| responder.respond_with_result(result))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: NewSessionRequest, responder, _cx| {
                    let st=st_new.clone();
                    std::thread::spawn(move || {
                        let result=chat::new(&st,req,None).map_err(|e|agent_client_protocol::Error::internal_error().data(e));
                        let sid=result.as_ref().ok().map(|r|r.session_id.to_string());
                        let _=responder.respond_with_result(result);
                        if let (Some(sid),Some(up))=(sid,st.up.get()) {
                            advertise_commands(&st,up,&sid);
                            if chat::choice(&st,&sid)!="setup" {
                                if let Some(questions)=crate::answer::questions_summary(&st.out) {
                                    let _=up.send_notification(SessionNotification::new(sid_of(&sid),SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(questions)))));
                                }
                            }
                        }
                    });
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: PromptRequest, responder, _cx| {
                    let st=st_prompt.clone();
                    std::thread::spawn(move || {
                        let sid=req.session_id.to_string();
                        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||chat::prompt(&st,req)));
                        let result=match result {Ok(r)=>r,Err(p)=>{st.building.store(false,std::sync::atomic::Ordering::Relaxed);Err(format!("the chat turn panicked: {}",crate::sys::panic_text(p.as_ref())))}};
                        match result {
                            Ok(response)=>{let _=responder.respond(response);}
                            Err(error)=>{
                                if let Some(up)=st.up.get() {let _=up.send_notification(SessionNotification::new(sid_of(&sid),SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(error)))));}
                                let _=responder.respond(PromptResponse::new(StopReason::Refusal));
                            }
                        }
                    });
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |_req: agent_client_protocol::schema::v1::ListSessionsRequest,
                            responder,
                            _cx| {
                    // Conversations first, then the automated runs: a person looking
                    // through history wants what they said before, and the runs are
                    // the machine's own record.
                    // Mirrors docs/frontends/acp.md#session-store.
                    let sessions = st_list
                        .project
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|p| {
                            let mut all = recorded_sessions(&p.root, &st_list.out);
                            all.extend(mirrored_sessions(&p.root, &st_list.out));
                            all
                        })
                        .unwrap_or_default();
                    responder.respond(
                        agent_client_protocol::schema::v1::ListSessionsResponse::new(sessions),
                    )
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: agent_client_protocol::schema::v1::LoadSessionRequest,
                            responder,
                            cx: ConnectionTo<Client>| {
                    let sid = req.session_id.to_string();
                    if let Some(stem) = sid.strip_prefix("jazyk-run-") {
                        // Replay the recorded run as session updates, then answer:
                        // the protocol's own attach-to-history flow.
                        // Mirrors docs/frontends/acp.md#mirroring-into-ides.
                        for update in replay_transcript(&st_load.out, stem) {
                            let _ = cx.send_notification(SessionNotification::new(
                                sid_of(&sid),
                                update,
                            ));
                        }
                        return responder.respond(
                            agent_client_protocol::schema::v1::LoadSessionResponse::new(),
                        );
                    }
                    let st=st_load.clone();
                    std::thread::spawn(move || {
                        let result=chat::load(&st,req).map_err(|e|agent_client_protocol::Error::internal_error().data(e));
                        let _=responder.respond_with_result(result);
                    });
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |mut req: agent_client_protocol::schema::v1::CloseSessionRequest, responder, _cx| {
                    let sid=req.session_id.to_string();
                    let route=st_close.routes.lock().unwrap().get(&sid).cloned();
                    let down=route.and_then(|route|st_close.down_of(&sid).ok().map(|down|(down,route)));
                    // Closing retires the route before the adapter can emit final traffic.
                    chat::remove(&st_close,&sid);
                    if let Some((down,route))=down {
                        req.session_id=sid_of(&route);
                        let _=down.send_notification(CancelNotification::new(sid_of(&route)));
                        return down.send_request(req).on_receiving_result(async move |_result| {
                            responder.respond(agent_client_protocol::schema::v1::CloseSessionResponse::new())
                        });
                    }
                    responder.respond(agent_client_protocol::schema::v1::CloseSessionResponse::new())
                },
                agent_client_protocol::on_receive_request!(),
            )
            // Jazyk owns the unified model selector; other backend options pass through.
            .on_receive_request(
                async move |mut req: agent_client_protocol::schema::v1::SetSessionConfigOptionRequest,
                            responder, _cx| {
                    let sid=req.session_id.to_string();
                    if req.config_id.to_string()=="model" {
                        let Some(value)=req.value.as_value_id().map(|v|v.to_string()) else {return responder.respond_with_internal_error("model requires a value id");};
                        let st=st_config.clone();
                        std::thread::spawn(move || {
                            let result=chat::select(&st,&sid,&value).map(agent_client_protocol::schema::v1::SetSessionConfigOptionResponse::new).map_err(|e|agent_client_protocol::Error::internal_error().data(e));
                            let _=responder.respond_with_result(result);
                        });
                        return Ok(());
                    }
                    let down=st_config.down_of(&sid)?;
                    req.session_id=sid_of(&st_config.route_down(&sid));
                    let st=st_config.clone();
                    down.send_request(req).on_receiving_result(async move |result| {
                        responder.respond_with_result(result.map(|response| {chat::backend_options(&st,&sid,response.config_options);agent_client_protocol::schema::v1::SetSessionConfigOptionResponse::new(chat::options(&st,&sid))}))
                    })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |mut req: agent_client_protocol::schema::v1::SetSessionModeRequest,
                            responder,
                            _cx| {
                    let down = st_mode.down_of(&req.session_id.to_string())?;
                    req.session_id = sid_of(&st_mode.route_down(&req.session_id.to_string()));
                    down.send_request(req).on_receiving_result(async move |result| {
                        responder.respond_with_result(result)
                    })
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_notification(
                async move |mut n: CancelNotification, _cx| {
                    let fence=st_cancel.runtime_fences.lock().unwrap().get(&n.session_id.to_string()).cloned();
                    let project=st_cancel.project.lock().unwrap().clone();
                    if let (Some(fence),Some(project))=(fence,project) {
                        // Persist ownership cancellation before forwarding. Observers do not own runs.
                        if let Err(error)=crate::task_runtime::cancel_owned(&project.root,&fence) { eprintln!("jazyk: child run cancellation failed: {error}"); }
                    }
                    if let Ok(down) = st_cancel.down_of(&n.session_id.to_string()) {
                        n.session_id = sid_of(&st_cancel.route_down(&n.session_id.to_string()));
                        let _ = down.send_notification(n);
                    }
                    Ok(())
                },
                agent_client_protocol::on_receive_notification!(),
            )
            .connect_to(Stdio::new()),
    );
    if let Some(sink) = state.sink_path.lock().unwrap().take() {
        let _ = crate::vfs::remove_file(sink);
    }
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("jazyk acp: {}", e);
            1
        }
    }
}

fn sid_of(s: &str) -> SessionId {
    SessionId::new(std::sync::Arc::from(s))
}

// Inside a project, every session the downstream agent opens carries the jazyk chat
// serving, whether it came from session/new or session/load.
// Mirrors docs/frontends/acp.md#session-store.
fn runtime_fence(st: &Arc<ProxyState>) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    crate::layout::local_dir(&st.out).join(format!(
        "runtime-cancel-{}-{}-{}",
        crate::sys::process_id(),
        crate::sys::now_millis(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))
}
fn with_jazyk_serving(
    st: &Arc<ProxyState>,
    mut servers: Vec<agent_client_protocol::schema::v1::McpServer>,
    fence: &std::path::Path,
) -> Vec<agent_client_protocol::schema::v1::McpServer> {
    if !st.in_project() {
        return servers;
    }
    // One jazyk serving per session: an IDE that forwards its own `jazyk` MCP entry
    // (agent setup) would otherwise hand the agent an unscoped second one.
    // Mirrors docs/frontends/acp.md#the-ide-proxy.
    servers.retain(|s| mcp_server_name(s) != Some("jazyk"));
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "jazyk".to_string());
    let mut args = vec![
        "mcp".to_string(),
        "chat".to_string(),
        "--ephemeral".to_string(),
        "--cancel-file".to_string(),
        fence.to_string_lossy().into_owned(),
    ];
    if let Some(sink) = st.sink_path.lock().unwrap().as_ref() {
        args.push("--edit-sink".to_string());
        args.push(sink.to_string_lossy().into_owned());
    }
    servers.push(agent_client_protocol::schema::v1::McpServer::Stdio(
        McpServerStdio::new("jazyk", exe).args(args),
    ));
    servers
}

fn mcp_server_name(server: &agent_client_protocol::schema::v1::McpServer) -> Option<&str> {
    use agent_client_protocol::schema::v1::McpServer;
    match server {
        McpServer::Stdio(s) => Some(s.name.as_str()),
        McpServer::Http(s) => Some(s.name.as_str()),
        McpServer::Sse(s) => Some(s.name.as_str()),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

// Mirrors docs/frontends/acp.md#slash-commands.
fn advertise_commands(st: &Arc<ProxyState>, up: &ConnectionTo<Client>, sid: &str) {
    use agent_client_protocol::schema::v1::{AvailableCommand, AvailableCommandsUpdate};
    let setup = chat::choice(st, sid) == "setup";
    let mut commands: Vec<AvailableCommand> = crate::acp::commands::available(st.in_project())
        .filter(|c| !setup || ["help", "model", "agent", "login", "setup"].contains(&c.name))
        .map(|c| {
            let description = match c.name {
                "model" => "select a provider or model for this conversation",
                "agent" => "switch the current conversation's agent",
                _ => c.description,
            };
            let cmd = AvailableCommand::new(c.name, description);
            match c.hint {
                Some(h) => cmd.input(
                    agent_client_protocol::schema::v1::AvailableCommandInput::Unstructured(
                        agent_client_protocol::schema::v1::UnstructuredCommandInput::new(h),
                    ),
                ),
                None => cmd,
            }
        })
        .collect();
    commands.insert(
        0,
        AvailableCommand::new(
            "jazyk",
            "Show configuration, login/logout, and manage OpenAI endpoints",
        ),
    );
    let _ = up.send_notification(SessionNotification::new(
        sid_of(sid),
        SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(commands)),
    ));
    if setup {
        return;
    }
    // The pending-work plan rides session start beside the commands, so the chat
    // surface opens onto what the board already owes.
    // Mirrors docs/frontends/acp.md#lsp-and-the-proxy.
    if let Some(proj) = st.project.lock().unwrap().clone() {
        let plan = crate::acp::plan::pending_plan(&proj, &st.out);
        *st.plan_seen.lock().unwrap() = crate::acp::plan::fingerprint(&plan);
        if !plan.entries.is_empty() {
            let _ = up.send_notification(SessionNotification::new(
                sid_of(sid),
                SessionUpdate::Plan(plan),
            ));
        }
    }
}

fn not_initialized() -> agent_client_protocol::Error {
    agent_client_protocol::Error::internal_error().data("initialize first")
}

// Spawn the downstream agent connection once, with handlers that forward its traffic
// to the IDE: updates, permission requests, and file-system calls pass through.
fn ensure_down(
    state: &Arc<ProxyState>,
    cx: &ConnectionTo<Client>,
    name: &str,
    config: AcpAgentConfig,
    targeted_steering: bool,
) -> Result<ConnectionTo<Agent>, agent_client_protocol::Error> {
    if let Some(d) = state.downs.lock().unwrap().get(name) {
        return Ok(d.connection.clone());
    }
    let up_n = state.up.get().cloned();
    let st_rec = state.clone();
    let st_p = state.clone();
    let st_r = state.clone();
    let st_w = state.clone();
    let name_n = name.to_string();
    let name_p = name.to_string();
    let name_r = name.to_string();
    let name_w = name.to_string();
    let up_p = up_n.clone();
    let up_r = up_n.clone();
    let up_w = up_n.clone();
    let backend = Client
        .builder()
        .name("jazyk-acp-down")
        .on_receive_notification(
            async move |mut n: SessionNotification, _cx| {
                // Traffic from a routed session carries the id the IDE knows.
                // Mirrors docs/frontends/acp.md#session-store.
                let Some(sid) = st_rec.route_up(&name_n, &n.session_id.to_string()) else {
                    return Ok(());
                };
                n.session_id = sid_of(&sid);
                let child = name_n == "claude" && claude::tag_transcript(&sid, &mut n.update);
                if !child {
                    chat::record(&st_rec, &sid, &n.update);
                }
                if let SessionUpdate::AvailableCommandsUpdate(update) = &mut n.update {
                    update.available_commands.retain(|c| c.name != "jazyk");
                    update.available_commands.insert(
                        0,
                        agent_client_protocol::schema::v1::AvailableCommand::new(
                            "jazyk",
                            "Configure providers, login/logout, and manage OpenAI endpoints",
                        ),
                    );
                }
                if let SessionUpdate::ConfigOptionUpdate(update) = &n.update {
                    chat::backend_options(&st_rec, &sid, update.config_options.clone());
                    n.update = SessionUpdate::ConfigOptionUpdate(
                        agent_client_protocol::schema::v1::ConfigOptionUpdate::new(chat::options(
                            &st_rec, &sid,
                        )),
                    );
                }
                // Every update the agent sends passes through here on its way to the
                // IDE, which is where the conversation is recorded.
                // Mirrors docs/frontends/acp.md#session-store.
                if st_rec.in_project() {
                    if let Ok(v) = serde_json::to_value(&n.update) {
                        crate::acp::sessions::record_update(
                            &st_rec.out,
                            &n.session_id.to_string(),
                            &v,
                        );
                    }
                }
                // A jazyk tool reply with effects reaches the IDE as a native diff.
                // Mirrors docs/frontends/acp.md#edit-effects.
                crate::acp::decorate_effects(&mut n.update);
                if let Some(up) = &up_n {
                    let _ = up.send_notification(n);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |mut req: RequestPermissionRequest, responder, _cx| {
                // Mirrors docs/frontends/acp.md#permissions.
                if let Some(outcome) = crate::acp::policy::answer_in_chat(&req) {
                    return responder.respond(RequestPermissionResponse::new(outcome));
                }
                let up = up_p.clone().ok_or_else(not_initialized)?;
                let Some(sid) = st_p.route_up(&name_p, &req.session_id.to_string()) else {
                    return responder.respond_with_internal_error("retired conversation route");
                };
                req.session_id = sid_of(&sid);
                up.send_request(req)
                    .on_receiving_result(async move |result| responder.respond_with_result(result))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |mut req: ReadTextFileRequest, responder, _cx| {
                let up = up_r.clone().ok_or_else(not_initialized)?;
                let Some(sid) = st_r.route_up(&name_r, &req.session_id.to_string()) else {
                    return responder.respond_with_internal_error("retired conversation route");
                };
                req.session_id = sid_of(&sid);
                up.send_request(req)
                    .on_receiving_result(async move |result| responder.respond_with_result(result))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |mut req: WriteTextFileRequest, responder, _cx| {
                let up = up_w.clone().ok_or_else(not_initialized)?;
                let Some(sid) = st_w.route_up(&name_w, &req.session_id.to_string()) else {
                    return responder.respond_with_internal_error("retired conversation route");
                };
                req.session_id = sid_of(&sid);
                up.send_request(req)
                    .on_receiving_result(async move |result| responder.respond_with_result(result))
            },
            agent_client_protocol::on_receive_request!(),
        );
    // An adapter's transport failure must not terminate the IDE connection or other chats.
    let (ready, receive) = std::sync::mpsc::sync_channel(1);
    let upstream = cx.clone();
    let failed_state = state.clone();
    let registered = state.clone();
    let register_name = name.to_string();
    let backend_name = name.to_string();
    std::thread::spawn(move || {
        let result = futures::executor::block_on(backend.connect_with(
            AcpAgent::new(config),
            async move |down| {
                registered.downs.lock().unwrap().insert(
                    register_name,
                    Downstream {
                        connection: down.clone(),
                        targeted_steering,
                    },
                );
                let _ = ready.send(down.clone());
                futures::future::select(
                    Box::pin(upstream.incoming_closed()),
                    Box::pin(down.incoming_closed()),
                )
                .await;
                Ok(())
            },
        ));
        if let Err(error) = result {
            eprintln!("jazyk: ACP adapter {backend_name}: {error}");
        }
        failed_state.downs.lock().unwrap().remove(&backend_name);
        failed_state
            .down_loads
            .lock()
            .unwrap()
            .remove(&backend_name);
    });
    let down = receive
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| {
            agent_client_protocol::Error::internal_error()
                .data(format!("cannot connect to ACP adapter: {e}"))
        })?;
    // The new transport may already have failed. Its first request reports that failure.
    Ok(down)
}

// How to spawn a resolved agent. The embedded one prompts the configured endpoint,
// so it inherits the resolved LLM settings.
fn spawn_config(
    agent: &crate::acp::config::ResolvedAgent,
    llm: &crate::llm::Llm,
    chat_explicit: bool,
) -> AcpAgentConfig {
    let mut config = AcpAgentConfig::new(&agent.command).args(agent.args.clone());
    for (k, v) in &agent.env {
        config = config.env(k, v);
    }
    if agent.name == crate::acp::config::EMBEDDED {
        config = config
            .env(
                "JAZYK_CHAT_CONFIGURED",
                if chat_explicit { "true" } else { "false" },
            )
            .env("JAZYK_LLM_API", &llm.api)
            .env("JAZYK_LLM_BASE_URL", &llm.base_url)
            .env("JAZYK_MODEL", &llm.model);
        if let Some(summary) = &llm.reasoning_summary {
            config = config.env("JAZYK_REASONING_SUMMARY", summary);
        }
        if !llm.api_key.is_empty() {
            config = config.env("JAZYK_API_KEY", &llm.api_key);
        }
    }
    config
}

// A delegated edit lands in the IDE's buffer when the client can take it, and on
// disk otherwise. Mirrors docs/frontends/acp.md#doc-edit-delegation.
fn start_sink(state: &Arc<ProxyState>) {
    use std::io::{BufRead, BufReader, Write};
    remove_stale_sinks(&state.out);
    let path = crate::layout::edit_sink_socket(&state.out, crate::sys::process_id());
    let _ = crate::vfs::remove_file(&path);
    if let Some(parent) = path.parent() {
        let _ = crate::vfs::create_dir_all(parent);
    }
    let Ok(listener) = crate::local_socket::UnixListener::bind(&path) else {
        return;
    };
    *state.sink_path.lock().unwrap() = Some(path);
    let st = state.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let st = st.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                    return;
                };
                // `unavailable` says the IDE cannot take edits at all, so the serving
                // writes the disk itself; any other failure stays a failure.
                let reply = match delegate_edit(&st, &v) {
                    Ok(()) => json!({"ok": true}),
                    Err(DelegateError::Unavailable(e)) => {
                        json!({"ok": false, "unavailable": true, "error": e})
                    }
                    Err(DelegateError::Failed(e)) => json!({"ok": false, "error": e}),
                };
                let mut w = &stream;
                let _ = writeln!(w, "{}", reply);
            });
        }
    });
}

// Edit sockets an earlier version left at the top of `out` whose proxy has ended. A
// live proxy's socket stays until that proxy exits.
// Mirrors docs/compiler/jazyk-folder.md#files-from-earlier-versions.
fn remove_stale_sinks(out: &std::path::Path) {
    let Ok(entries) = crate::vfs::read_dir(out) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(pid) = crate::layout::legacy_edit_sink_pid(&name) {
            if !process_alive(pid) {
                let _ = crate::vfs::remove_file(entry.path());
            }
        }
    }
}

// Whether a process with this id exists. Without a way to ask, assume it does.
fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return true;
        };
        // Signal 0 checks existence; EPERM means it exists under another user.
        // SAFETY: kill with signal 0 sends nothing.
        let r = unsafe { libc::kill(pid, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

enum DelegateError {
    // The IDE cannot take the edit: no file system capability, connection, or session.
    Unavailable(String),
    // The IDE was asked and refused, or did not answer in time.
    Failed(String),
}

fn delegate_edit(st: &Arc<ProxyState>, v: &serde_json::Value) -> Result<(), DelegateError> {
    use DelegateError::{Failed, Unavailable};
    if !*st.client_fs_write.lock().unwrap() {
        return Err(Unavailable(
            "the client has no fs.writeTextFile capability".into(),
        ));
    }
    let up = st
        .up
        .get()
        .ok_or(Unavailable("no upstream connection".into()))?;
    let sid = st
        .last_session
        .lock()
        .unwrap()
        .clone()
        .ok_or(Unavailable("no open session".into()))?;
    let path = v["path"].as_str().ok_or(Failed("missing path".into()))?;
    let content = v["content"]
        .as_str()
        .ok_or(Failed("missing content".into()))?;
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    up.send_request(WriteTextFileRequest::new(
        sid_of(&sid),
        path.to_string(),
        content.to_string(),
    ))
    .on_receiving_result(async move |result| {
        let _ = tx.send(result.map(|_| ()).map_err(|e| format!("{}", e)));
        Ok(())
    })
    .map_err(|e| Failed(format!("{}", e)))?;
    rx.recv_timeout(std::time::Duration::from_secs(20))
        .map_err(|_| Failed("the client did not answer the write".to_string()))?
        .map_err(Failed)
}

// The intercepted commands: the real paths, their progress narrated into the open
// turn. Mirrors docs/frontends/acp.md#slash-commands.
fn run_command(
    st: &Arc<ProxyState>,
    cmd: &str,
    args: &str,
    up: &ConnectionTo<Client>,
    sid: &str,
) -> String {
    use crate::acp::commands;
    // Commands that a directory without a project can answer.
    // Mirrors docs/frontends/acp.md#slash-commands.
    let in_project = st.in_project();
    match cmd {
        "help" => return chat::help(st, sid),
        "agent" | "model" => {
            if args.is_empty() {
                return format!("Current conversation: {}. Select a model in the picker, or use /agent cloud, /agent claude, /agent codex or /model setup.",chat::choice(st,sid));
            }
            return match chat::select(st, sid, args) {
                Ok(_) => format!("This conversation now uses {}.", chat::choice(st, sid)),
                Err(error) => format!("Cannot switch: {error}"),
            };
        }
        "login" | "setup" => {
            return chat::setup(st, sid, if cmd == "login" { "cloud" } else { "endpoint" })
        }
        "init" if !in_project => return st.init_here(),
        _ => {}
    }
    let Some(proj) = st.project.lock().unwrap().clone() else {
        return "not a jazyk project".into();
    };
    let proj = &proj;
    let llm = st.llm.lock().unwrap().clone();
    // A graph command works on one document set, never on the project's shared
    // `.jazyk/`; bare /compile in a project of several sets builds every dirty one.
    // Mirrors docs/frontends/acp.md#slash-commands.
    let scoped;
    let (proj, out) = if commands::GRAPH_COMMANDS.contains(&cmd) {
        match commands::graph_scope(proj, cmd) {
            Ok(p) => {
                scoped = p;
                let out = scoped.out.clone();
                (&scoped, out)
            }
            Err(commands::ScopeRefusal::Several(_)) if cmd == "compile" => {
                let sets = match commands::dirty_sets(&proj.root) {
                    Ok((sets, _)) => sets,
                    Err(e) => return e,
                };
                if sets.is_empty() {
                    return "no dirty document sets".into();
                }
                let mut text = String::new();
                for set in &sets {
                    text.push_str(&format!("\n{}", set.set_name.clone().unwrap_or_default()));
                    text.push_str(&compile_in(st, up, sid, set, &set.out, &llm));
                }
                return text;
            }
            Err(refusal) => return refusal.message(),
        }
    } else {
        (proj, st.out.clone())
    };
    match cmd {
        "init" => format!(
            "{} is already a jazyk project.\n\n{}",
            proj.root.display(),
            commands::init_next_steps(proj, &llm)
        ),
        "config" if args.is_empty() => commands::config_text(proj, &llm),
        "config" => commands::config_set(proj, args),
        "questions" => crate::answer::questions_summary(&out).unwrap_or_else(|| {
            "no standing questions; every open finding is either unprompted or already answered"
                .into()
        }),
        "status" => {
            // The verdict with its counts, and the board summary beside it.
            // Mirrors docs/frontends/acp.md#slash-commands.
            let s = crate::store::Store::load(&out);
            let board = crate::board::Board::compute(proj, &out);
            let c = board.counts();
            format!(
                "generation {}, verdict {}, {} entity(ies), {} requirement(s), diagnostics {:?}\n{}\nboard: {} open, {} ready, {} blocked, {} parked, {} failed",
                s.status.generation,
                s.status.verdict,
                s.graph.entities.len(),
                s.graph.requirements.len(),
                s.open_diag_counts(),
                board.summary_line(),
                c.open,
                c.ready,
                c.blocked,
                c.parked,
                c.failed
            )
        }
        "board" => commands::board_text(proj, &out),
        "preview" => commands::preview_text(proj, &out, args),
        "explain" => commands::explain_text(proj, &out, args),
        "ripple" => commands::ripple_text(proj, &out, args),
        "release" => {
            crate::control::release(proj, &out, None);
            commands::RELEASED.into()
        }
        "compile" => compile_in(st, up, sid, proj, &out, &llm),
        "generate" | "verify" => {
            let runner = match crate::acp::runner::AcpRunner::start(proj, &llm, &out) {
                Ok(r) => r,
                Err(e) => return format!("agent failed to start: {}", e),
            };
            let trace = narrated_trace(up.clone(), sid.to_string(), proj.clone(), out.clone());
            let store = crate::store::Store::load(&out);
            let gs = crate::gen::GenSettings::resolve(proj);
            let result = if cmd == "generate" {
                let guard = match crate::control::begin_internal_build(proj, &out, "generate") {
                    Ok(g) => g,
                    Err(e) => return format!("refused: {}", e),
                };
                st.building
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                runner.set_build_token(Some(guard.token().to_owned()));
                crate::reconcile::before_generation(proj, &out, &runner, &guard, &[], false, &trace)
                    .and_then(|_| {
                        let store = crate::store::Store::load(&out);
                        crate::gen::run_all(&store, &runner, &gs, &[], false, &trace)
                    })
            } else {
                st.building
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                crate::verify::run_all(&store, &runner, &gs, &[], None, false, &trace)
            };
            *st.plan_seen.lock().unwrap() =
                crate::acp::plan::fingerprint(&crate::acp::plan::pending_plan(proj, &out));
            st.building
                .store(false, std::sync::atomic::Ordering::Relaxed);
            match result {
                Ok(v) => format!("\ndone: {}", v),
                Err(e) => format!("\nfailed: {}", e),
            }
        }
        _ => "unknown command".into(),
    }
}

// One set's build narrated into the open prompt. Mirrors docs/frontends/acp.md#slash-commands.
fn compile_in(
    st: &Arc<ProxyState>,
    up: &ConnectionTo<Client>,
    sid: &str,
    proj: &crate::project::Project,
    out: &std::path::Path,
    llm: &crate::llm::Llm,
) -> String {
    let say = |text: String| {
        let _ = up.send_notification(SessionNotification::new(
            sid_of(sid),
            SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(text))),
        ));
    };
    say("compiling…\n".into());
    st.building
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let trace = narrated_trace(up.clone(), sid.to_string(), proj.clone(), out.to_path_buf());
    let report = crate::reconcile::compile(proj, llm, out, &trace);
    // The watcher takes the plan back where the build left it: record what
    // remains without republishing over the finished checklist.
    *st.plan_seen.lock().unwrap() =
        crate::acp::plan::fingerprint(&crate::acp::plan::pending_plan(proj, out));
    st.building
        .store(false, std::sync::atomic::Ordering::Relaxed);
    // The verdict carries its counts; the board summary rides beside it.
    let board = crate::board::Board::compute(proj, out);
    format!(
        "\n{}; {} session(s), {} mutation(s), {} parked, coverage {}%\n{}",
        report.verdict,
        report.sessions,
        report.applied,
        report.parked,
        report.coverage_pct,
        board.summary_line()
    )
}

// Build progress narrated as message chunks: one line per session lifecycle event.
// The machinery of a batch is not news to the person who asked for the build: these
// calls get no row. Mirrors docs/frontends/acp.md#slash-commands.
const LIFECYCLE_TOOLS: &[&str] = &["goals", "begin_goals", "done", "abandon_goals"];

// A row is titled by the decision it carries, not the tool's identifier.
// Mirrors docs/frontends/acp.md#slash-commands.
fn call_title(name: &str, input: &str) -> String {
    let args: serde_json::Value = serde_json::from_str(input).unwrap_or(serde_json::Value::Null);
    let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let short = |t: String| {
        if t.chars().count() > 80 {
            format!("{}…", t.chars().take(80).collect::<String>())
        } else {
            t
        }
    };
    match name {
        "search" => format!("search: {}", s("query")),
        "load" => format!("load {}", s("target")),
        "unload" => format!("unload {}", s("target")),
        "expand" => "expand context".into(),
        "graph_status" => "graph status".into(),
        "load_skill" => format!("skill {}", s("name")),
        "read_section" => format!("read {}", s("section")),
        "get_entity" => format!("read entity {}", s("id")),
        "get_view" => format!("read view {}", s("id")),
        "diagnostics" => "read diagnostics".into(),
        "upsert_entity" => format!("entity {}", s("name")),
        "update_entity" => format!("update entity {}", s("id")),
        "delete_entity" => format!("delete entity {}", s("id")),
        "merge_entities" => format!("merge {} into {}", s("absorb"), s("keep")),
        "upsert_requirement" => format!("requirement: {}", short(s("statement"))),
        "update_requirement" => format!("update requirement {}", s("id")),
        "delete_requirement" => format!("delete requirement {}", s("id")),
        "report_diagnostic" => format!("report {} {}", s("severity"), s("rule")),
        "update_diagnostic" => format!("update finding {}", s("id")),
        "resolve_diagnostic" => format!("resolve finding {}", s("id")),
        "set_coverage" => format!("coverage: {} {}", s("section"), s("state")),
        "upsert_view" => format!("view {} {}", s("kind"), s("title")),
        "update_view" => format!("update view {}", s("id")),
        "delete_view" => format!("delete view {}", s("id")),
        // A goal claim is titled by the goal; the justification rides as the row's
        // payload. Mirrors docs/frontends/acp.md#slash-commands.
        "mark_goal_done" => format!("resolved {}", s("goal")),
        "mark_goal_failed" => format!("failed {}", s("goal")),
        // The batch claim is one row titled by its count; the goal events behind it
        // stay one per pair.
        "settle_pairs" => {
            let n = args["verdicts"].as_array().map(Vec::len).unwrap_or(0);
            format!("settled {} pair{}", n, if n == 1 { "" } else { "s" })
        }
        "edit_doc_prose" => format!("edit {}", s("doc")),
        _ => name.replace('_', " "),
    }
}

// When the result settles what happened, the completed row says so: an upsert is
// retitled `added` or `updated` with the id the store minted.
// Mirrors docs/frontends/acp.md#slash-commands.
fn result_title(name: &str, output: &str) -> Option<String> {
    let mut v: serde_json::Value = serde_json::from_str(output).ok()?;
    // MCP results arrive as a JSON string holding JSON: unwrap the inner document.
    if let serde_json::Value::String(inner) = &v {
        v = serde_json::from_str(inner).ok()?;
    }
    let id = v["id"].as_str()?;
    let verb = match v["created"].as_bool() {
        Some(true) => "added",
        Some(false) => "updated",
        None => return None,
    };
    let kind = match name {
        "upsert_entity" | "update_entity" => "entity",
        "upsert_requirement" | "update_requirement" => "requirement",
        _ => return None,
    };
    Some(format!("{} {} {}", verb, kind, id))
}

// A command's build streams into the open turn at full fidelity: boundaries as
// message text, worker reasoning as thought chunks, and each graph tool call as a
// tool_call row with its result. Ids are namespaced per worker so parallel turns
// never collide. Mirrors docs/frontends/acp.md#slash-commands.
fn narrated_trace(
    up: ConnectionTo<Client>,
    sid: String,
    proj: crate::project::Project,
    out: std::path::PathBuf,
) -> crate::session::Trace {
    use crate::session::TraceEvent;
    use agent_client_protocol::schema::v1::{
        ToolCall, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
    };
    // Per worker label: calls made so far, the id of the one still open, and the
    // summary the suppressed `done` call carried (the runner's SessionDone has none;
    // the model's own words fill the closing line).
    #[derive(Default)]
    struct WorkerRow {
        calls: u64,
        open: Option<String>,
        done_summary: Option<String>,
    }
    let open: Mutex<std::collections::HashMap<String, WorkerRow>> =
        Mutex::new(std::collections::HashMap::new());
    let send = move |update: SessionUpdate| {
        let _ = up.send_notification(SessionNotification::new(sid_of(&sid), update));
    };
    // The build's plan, flipped by the same events and republished whole.
    // Mirrors docs/frontends/acp.md#plans.
    let plan = Mutex::new(crate::acp::plan::PlanTracker::new(&proj, &out));
    let sink: Arc<dyn Fn(&TraceEvent) + Send + Sync> = Arc::new(move |ev| {
        if let Some(p) = plan.lock().unwrap().on_event(ev) {
            send(SessionUpdate::Plan(p));
        }
        let text_update = |text: String| {
            SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(text)))
        };
        match ev {
            TraceEvent::Board {
                goals,
                kinds,
                blocked,
                ..
            } => {
                // The board summary the build prints first.
                // Mirrors docs/frontends/cli.md#jazyk-compile.
                let per_kind: Vec<String> =
                    kinds.iter().map(|(k, n)| format!("{} {}", n, k)).collect();
                let mut line = format!("compile: {} goals", goals);
                if !per_kind.is_empty() {
                    line.push_str(&format!(" ({})", per_kind.join(", ")));
                }
                if *blocked > 0 {
                    line.push_str(&format!(", {} blocked", blocked));
                }
                line.push('\n');
                send(text_update(line));
            }
            TraceEvent::BatchStart {
                label,
                class,
                goals,
                ..
            } => {
                send(text_update(format!(
                    "batch {}: {} ({} goal(s))\n",
                    label,
                    class,
                    goals.len()
                )));
            }
            TraceEvent::GcBurst {
                goal_kind,
                target,
                count,
                limit,
                ..
            } => {
                send(text_update(format!(
                    "gc burst: {} {} ({} > {})\n",
                    goal_kind, target, count, limit
                )));
            }
            TraceEvent::Goal {
                goal,
                event,
                justification,
                reason,
                ..
            } => {
                let tail = justification
                    .as_ref()
                    .or(reason.as_ref())
                    .map(|t| format!(": {}", t))
                    .unwrap_or_default();
                send(text_update(format!("{} {}{}\n", event, goal, tail)));
            }
            TraceEvent::SessionStart { label, .. } => {
                open.lock()
                    .unwrap()
                    .entry(label.clone())
                    .or_default()
                    .done_summary = None;
                send(text_update(format!("▶ {}\n", label)));
            }
            TraceEvent::SessionDone {
                label,
                staged,
                summary,
                ..
            } => {
                // The model's own account of the turn: the answer to "done doing
                // what?". Mirrors docs/frontends/acp.md#slash-commands.
                let said = if summary.trim().is_empty() {
                    open.lock()
                        .unwrap()
                        .get_mut(label)
                        .and_then(|r| r.done_summary.take())
                        .unwrap_or_default()
                } else {
                    summary.trim().to_string()
                };
                let tail = if said.is_empty() {
                    String::new()
                } else {
                    format!(": {}", said)
                };
                send(text_update(format!(
                    "✓ {} ({} staged){}\n",
                    label, staged, tail
                )));
            }
            TraceEvent::SessionFailed { label, error, .. } => {
                send(text_update(format!("✗ {}: {}\n", label, error)));
            }
            TraceEvent::GenEntityDone { entity, files } => {
                send(text_update(format!(
                    "✓ gen {} ({} file(s))\n",
                    entity, files
                )));
            }
            TraceEvent::GenEntityFailed { entity, error, .. } => {
                send(text_update(format!("✗ gen {}: {}\n", entity, error)));
            }
            TraceEvent::VerifyRowDone {
                requirement,
                verdict,
                ..
            } => {
                send(text_update(format!("{} {}\n", verdict, requirement)));
            }
            TraceEvent::ModelText { text, .. } => {
                send(SessionUpdate::AgentThoughtChunk(ContentChunk::new(
                    ContentBlock::from(format!("{}\n", text)),
                )));
            }
            // Jazyk's own narration is commentary, not the model thinking: it
            // renders as message text, so a thought section is never empty.
            // Mirrors docs/frontends/acp.md#slash-commands.
            TraceEvent::Note { text, verbose, .. } if !verbose => {
                send(text_update(format!("{}\n", text)));
            }
            TraceEvent::ToolCall {
                label,
                name,
                summary,
                full,
                ..
            } => {
                let input = full.clone().unwrap_or_else(|| summary.clone());
                if LIFECYCLE_TOOLS.contains(&name.as_str()) {
                    if name == "done" {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&input) {
                            if let Some(s) = v["summary"].as_str().filter(|s| !s.is_empty()) {
                                open.lock()
                                    .unwrap()
                                    .entry(label.clone())
                                    .or_default()
                                    .done_summary = Some(s.to_string());
                            }
                        }
                    }
                    return;
                }
                let id = {
                    let mut map = open.lock().unwrap();
                    let entry = map.entry(label.clone()).or_default();
                    entry.calls += 1;
                    let id = format!("jazyk:{}:{}", label, entry.calls);
                    entry.open = Some(id.clone());
                    id
                };
                send(SessionUpdate::ToolCall(
                    ToolCall::new(id, call_title(name, &input))
                        .status(ToolCallStatus::InProgress)
                        .raw_input(serde_json::Value::String(input)),
                ));
            }
            TraceEvent::ToolResult {
                label,
                name,
                summary,
                full,
                ..
            } => {
                if LIFECYCLE_TOOLS.contains(&name.as_str()) {
                    return;
                }
                if let Some(id) = open
                    .lock()
                    .unwrap()
                    .get_mut(label)
                    .and_then(|e| e.open.take())
                {
                    let output = full.clone().unwrap_or_else(|| summary.clone());
                    let title = result_title(name, &output);
                    send(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                        id,
                        ToolCallUpdateFields::new()
                            .status(ToolCallStatus::Completed)
                            .title(title)
                            .raw_output(serde_json::Value::String(output)),
                    )));
                }
            }
            TraceEvent::ToolError {
                label,
                rule,
                message,
            } => {
                if let Some(id) = open
                    .lock()
                    .unwrap()
                    .get_mut(label)
                    .and_then(|e| e.open.take())
                {
                    send(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                        id,
                        ToolCallUpdateFields::new()
                            .status(ToolCallStatus::Failed)
                            .title(rule.clone())
                            .raw_output(serde_json::Value::String(message.clone())),
                    )));
                }
            }
            _ => {}
        }
    });
    crate::session::Trace::to_sink(crate::session::TraceLevel::Normal, sink, Default::default())
}

// Recorded runs as read-only sessions: one per transcript under the set's log directory (trace/), newest
// first. Mirrors docs/frontends/acp.md#mirroring-into-ides.
fn mirrored_sessions(
    root: &std::path::Path,
    out: &std::path::Path,
) -> Vec<agent_client_protocol::schema::v1::SessionInfo> {
    use agent_client_protocol::schema::v1::SessionInfo;
    let mut entries: Vec<(String, String, String)> = Vec::new();
    if let Ok(rd) = crate::vfs::read_dir(crate::layout::trace_dir(out)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(stem) = name.strip_suffix(".jsonl") else {
                continue;
            };
            let Ok(file) = std::fs::File::open(e.path()) else {
                continue;
            };
            let mut first = String::new();
            use std::io::BufRead;
            if std::io::BufReader::new(file).read_line(&mut first).is_err() {
                continue;
            }
            let Ok(meta) = serde_json::from_str::<serde_json::Value>(first.trim()) else {
                continue;
            };
            let kind = meta["meta"]["kind"]["kind"]
                .as_str()
                .unwrap_or("run")
                .to_string();
            let started = meta["meta"]["startedAt"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            entries.push((stem.to_string(), kind, started));
        }
    }
    entries.sort_by(|a, b| b.2.cmp(&a.2));
    entries.truncate(20);
    entries
        .into_iter()
        .map(|(stem, kind, started)| {
            SessionInfo::new(sid_of(&format!("jazyk-run-{}", stem)), root)
                .title(format!("{} {}", kind, started))
        })
        .collect()
}

// One transcript replayed as session updates, capped to the recent tail.
fn replay_transcript(out: &std::path::Path, stem: &str) -> Vec<SessionUpdate> {
    use agent_client_protocol::schema::v1::{ToolCall, ToolCallStatus};
    let path = crate::layout::trace_dir(out).join(format!("{}.jsonl", stem));
    let Ok(text) = crate::vfs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut updates: Vec<SessionUpdate> = Vec::new();
    let chunk =
        |t: String| SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(t)));
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let ev = &v["event"];
        let n = v["n"].as_u64().unwrap_or(0);
        let label = ev["label"].as_str().unwrap_or("");
        match ev["kind"].as_str().unwrap_or("") {
            "sessionStart" => updates.push(chunk(format!("▶ {}\n", label))),
            "batchStart" => updates.push(chunk(format!(
                "batch {}: {} ({} goal(s))\n",
                label,
                ev["class"].as_str().unwrap_or(""),
                ev["goals"].as_array().map(|a| a.len()).unwrap_or(0)
            ))),
            "board" => updates.push(chunk(format!(
                "compile: {} goals, {} blocked\n",
                ev["goals"].as_u64().unwrap_or(0),
                ev["blocked"].as_u64().unwrap_or(0)
            ))),
            "goal" => {
                let tail = ev["justification"]
                    .as_str()
                    .or(ev["reason"].as_str())
                    .map(|t| format!(": {}", t))
                    .unwrap_or_default();
                updates.push(chunk(format!(
                    "{} {}{}\n",
                    ev["event"].as_str().unwrap_or(""),
                    ev["goal"].as_str().unwrap_or(""),
                    tail
                )));
            }
            "gcBurst" => updates.push(chunk(format!(
                "gc burst: {} {} ({} > {})\n",
                ev["goalKind"].as_str().unwrap_or(""),
                ev["target"].as_str().unwrap_or(""),
                ev["count"].as_u64().unwrap_or(0),
                ev["limit"].as_u64().unwrap_or(0)
            ))),
            "modelText" => updates.push(SessionUpdate::AgentThoughtChunk(ContentChunk::new(
                ContentBlock::from(format!("{}\n", ev["text"].as_str().unwrap_or(""))),
            ))),
            "toolCall" => updates.push(SessionUpdate::ToolCall(
                ToolCall::new(
                    format!("replay-{}", n),
                    format!(
                        "{} → {} {}",
                        label,
                        ev["name"].as_str().unwrap_or(""),
                        ev["summary"].as_str().unwrap_or("")
                    ),
                )
                .status(ToolCallStatus::Completed),
            )),
            "toolError" => updates.push(SessionUpdate::ToolCall(
                ToolCall::new(
                    format!("replay-{}", n),
                    format!(
                        "{} ✗ {}: {}",
                        label,
                        ev["rule"].as_str().unwrap_or(""),
                        ev["message"].as_str().unwrap_or("")
                    ),
                )
                .status(ToolCallStatus::Failed),
            )),
            "sessionDone" => updates.push(chunk(format!("✓ {}\n", label))),
            "sessionFailed" => updates.push(chunk(format!(
                "✗ {}: {}\n",
                label,
                ev["error"].as_str().unwrap_or("")
            ))),
            _ => {}
        }
    }
    if updates.len() > 400 {
        let cut = updates.len() - 400;
        updates.drain(..cut);
    }
    updates
}

// Nudge capable clients when the run list changes. The notification is
// underscore-namespaced, so a client that does not know it ignores it, per the
// protocol's extensibility rules. Mirrors docs/frontends/acp.md#mirroring-into-ides.
fn watch_runs(state: &Arc<ProxyState>) {
    let st = state.clone();
    std::thread::spawn(move || {
        let dir = crate::layout::trace_dir(&st.out);
        let mut last: usize = crate::vfs::read_dir(&dir).map(|r| r.count()).unwrap_or(0);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let now = crate::vfs::read_dir(&dir).map(|r| r.count()).unwrap_or(0);
            if now != last {
                last = now;
                if let Some(up) = st.up.get() {
                    if let Ok(msg) = agent_client_protocol::UntypedMessage::new(
                        "_jazyk/session_list_changed",
                        json!({}),
                    ) {
                        let _ = up.send_notification(msg);
                    }
                }
            }
        }
    });
}

// A build in another process moves the board; the proxy pushes the pending-work
// plan and a session info update into the most recently active jazyk session, and
// only that one, republishing when the board changes. A cheap signal (the store
// generation, the control plane's mtime) gates the recompute.
// Mirrors docs/frontends/acp.md#mirroring-into-ides.
fn watch_board(state: &Arc<ProxyState>) {
    let st = state.clone();
    std::thread::spawn(move || {
        let mut last_sig: Option<(u64, Option<std::time::SystemTime>)> = None;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if st.building.load(std::sync::atomic::Ordering::Relaxed) {
                continue;
            }
            let Some(proj) = st.project.lock().unwrap().clone() else {
                continue;
            };
            let Some(sid) = st.last_session.lock().unwrap().clone() else {
                continue;
            };
            if chat::choice(&st, &sid) == "setup" {
                continue;
            }
            let Some(up) = st.up.get() else {
                continue;
            };
            let sig = (
                crate::store::read_generation(&st.out),
                std::fs::metadata(crate::control::Control::path(&st.out))
                    .ok()
                    .and_then(|m| m.modified().ok()),
            );
            if last_sig.as_ref() == Some(&sig) {
                continue;
            }
            last_sig = Some(sig);
            let plan = crate::acp::plan::pending_plan(&proj, &st.out);
            let fp = crate::acp::plan::fingerprint(&plan);
            {
                let mut seen = st.plan_seen.lock().unwrap();
                if *seen == fp {
                    continue;
                }
                *seen = fp;
            }
            let _ = up.send_notification(SessionNotification::new(
                sid_of(&sid),
                SessionUpdate::Plan(plan),
            ));
            let _ = up.send_notification(SessionNotification::new(
                sid_of(&sid),
                SessionUpdate::SessionInfoUpdate(
                    agent_client_protocol::schema::v1::SessionInfoUpdate::new()
                        .updated_at(crate::verify::now_iso()),
                ),
            ));
        }
    });
}

// The project's recorded conversations, as sessions an IDE can reopen.
// Mirrors docs/frontends/acp.md#session-store.
fn recorded_sessions(
    root: &std::path::Path,
    out: &std::path::Path,
) -> Vec<agent_client_protocol::schema::v1::SessionInfo> {
    use agent_client_protocol::schema::v1::SessionInfo;
    crate::acp::sessions::list(out)
        .into_iter()
        .take(30)
        // The timestamp is what a history picker renders as "5m ago"; without it a
        // row cannot be placed in time. Mirrors docs/frontends/acp.md#session-store.
        .map(|m| {
            SessionInfo::new(sid_of(&m.id), root)
                .title(m.title)
                .updated_at(m.updated_at)
        })
        .collect()
}

// A recorded conversation replayed as updates: what the person asked, and the
// agent's own updates exactly as they were sent.
// Mirrors docs/frontends/acp.md#session-store.
fn replay_conversation(records: &[serde_json::Value]) -> Vec<SessionUpdate> {
    let mut updates = Vec::new();
    for r in records {
        match r["kind"].as_str().unwrap_or("") {
            "user" => {
                let text = r["text"].as_str().unwrap_or_default().to_string();
                updates.push(SessionUpdate::UserMessageChunk(ContentChunk::new(
                    ContentBlock::from(text),
                )));
            }
            "update" => {
                // A recorded update is replayed as itself. One jazyk does not
                // recognize is skipped rather than guessed at.
                if let Ok(u) = serde_json::from_value::<SessionUpdate>(r["update"].clone()) {
                    updates.push(u);
                }
            }
            _ => {}
        }
    }
    if updates.len() > 400 {
        let cut = updates.len() - 400;
        updates.drain(..cut);
    }
    updates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targeted_steering_is_admitted_only_for_the_embedded_backend() {
        let child: super::super::steering::SteeringRequest = serde_json::from_value(json!({
            "sessionId":"root", "prompt":[{"type":"text","text":"check"}],
            "_meta":{"jazyk":{"agentId":"root/claude/toolu_a"}}
        }))
        .unwrap();
        for backend in ["claude", "codex", "opencode", "custom", "embedded"] {
            let error = steering_targets_child(backend, false, &child).unwrap_err();
            assert_eq!(
                error.code,
                agent_client_protocol::Error::invalid_params().code
            );
            assert!(error.data.unwrap().as_str().unwrap().contains(backend));
        }
        assert!(steering_targets_child("embedded", true, &child).unwrap());

        let mut root = child.clone();
        root.meta = Some(json!({"steering":{"idleBehavior":"promptRequired"}}));
        for backend in ["claude", "codex", "opencode", "embedded"] {
            assert!(!steering_targets_child(backend, backend == "embedded", &root).unwrap());
        }
    }

    #[test]
    fn malformed_child_target_never_becomes_a_root_prompt() {
        for jazyk in [
            json!({"agentId":null}),
            json!({"agentId":false}),
            json!({"agentId":""}),
            json!({"cancelAgent":true}),
            json!({"deleteAgent":true}),
            json!({"cancelAgent":true,"agentId":null}),
            json!({"deleteAgent":true,"agentId":7}),
        ] {
            let request = serde_json::from_value(json!({
                "sessionId":"root", "prompt":[{"type":"text","text":"check"}],
                "_meta":{"jazyk":jazyk}
            }))
            .unwrap();
            assert!(steering_targets_child("embedded", true, &request).is_err());
            assert!(steering_targets_child("claude", false, &request).is_err());
        }
    }

    #[test]
    fn a_profile_override_named_embedded_does_not_gain_child_steering() {
        let mut agent = super::super::config::embedded_profile();
        assert!(supports_targeted_steering(&agent));
        agent.command = "opencode".into();
        agent.args = vec!["acp".into()];
        assert!(!supports_targeted_steering(&agent));
    }

    // An edit socket an earlier version left at the top of the folder goes once its
    // proxy has ended; a live proxy's stays.
    #[cfg(unix)]
    #[test]
    fn stale_edit_sockets_of_ended_proxies_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir
            .path()
            .join(format!("acp-edit-sink-{}.sock", std::process::id()));
        let _listener = std::os::unix::net::UnixListener::bind(&live).unwrap();
        // The highest pid is never handed out, so no process holds it.
        let ended = dir.path().join(format!("acp-edit-sink-{}.sock", i32::MAX));
        std::fs::write(&ended, "").unwrap();
        let other = dir.path().join("store.yaml");
        std::fs::write(&other, "").unwrap();
        super::remove_stale_sinks(dir.path());
        assert!(live.exists());
        assert!(!ended.exists());
        assert!(other.exists());
    }
}
