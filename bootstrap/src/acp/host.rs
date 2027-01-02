// The ACP host: jazyk as the client of one downstream agent process. One dedicated
// thread drives the async connection; the rest of jazyk talks to it through a sync
// facade (open a session, prompt, cancel), the same shape run_turn had. Sessions
// multiplex on the one connection. Mirrors docs/frontends/acp.md#roles.
use super::config::ResolvedAgent;
use super::policy::{self, PermissionPolicy};
use agent_client_protocol::schema::v1::{
    CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities, HttpHeader,
    InitializeRequest, McpServer, McpServerHttp, McpServerStdio, NewSessionRequest,
    ReadTextFileRequest, ReadTextFileResponse, RequestPermissionRequest, RequestPermissionResponse,
    SessionNotification, SessionUpdate, WriteTextFileRequest, WriteTextFileResponse,
};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::util::MatchDispatch;
use agent_client_protocol::{
    AcpAgent, AcpAgentConfig, ActiveSession, Agent, Client, ConnectionTo, Dispatch, SessionMessage,
};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::{FutureExt, StreamExt};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

// An MCP server to inject into a session over stdio, in jazyk's own terms.
#[derive(Clone, Debug)]
pub struct McpSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

// An MCP server entry for `session/new`: the agent spawns a stdio command, or calls
// an HTTP URL jazyk serves for the session (docs/frontends/mcp.md#mcp-over-http).
#[derive(Clone, Debug)]
pub enum McpEntry {
    Stdio(McpSpec),
    Http {
        name: String,
        url: String,
        headers: Vec<(String, String)>,
    },
}

impl McpEntry {
    fn into_protocol(self) -> McpServer {
        match self {
            McpEntry::Stdio(s) => {
                let mut stdio = McpServerStdio::new(s.name, s.command).args(s.args);
                stdio = stdio.env(
                    s.env
                        .into_iter()
                        .map(|(k, v)| agent_client_protocol::schema::v1::EnvVariable::new(k, v))
                        .collect::<Vec<_>>(),
                );
                McpServer::Stdio(stdio)
            }
            McpEntry::Http { name, url, headers } => McpServer::Http(
                McpServerHttp::new(name, url).headers(
                    headers
                        .into_iter()
                        .map(|(k, v)| HttpHeader::new(k, v))
                        .collect::<Vec<_>>(),
                ),
            ),
        }
    }
}

// What the initialize handshake learned about the agent, kept for the session path.
#[derive(Clone, Copy, Debug, Default)]
pub struct AgentInfo {
    // The reply advertised `mcpCapabilities.http`.
    pub mcp_http: bool,
    pub steering: bool,
    pub input_delivery_events: bool,
    // The agent is Claude Code, through the adapter that takes its options.
    pub claude: bool,
}

// What a session is for, which decides what jazyk asks of its agent.
// Mirrors docs/frontends/acp.md#lean-claude-sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    // A conversation with a person.
    Chat,
    // Work that can need the agent's own tools.
    Worker,
    // Work that needs jazyk's tools alone, or none.
    Lean,
}

// What `session/new` tells the agent about the session. `env` is the one of the agent's
// profile, whose variables keep their values.
// Mirrors docs/frontends/acp.md#lean-claude-sessions.
pub(super) fn session_meta(
    purpose: Purpose,
    claude: bool,
    env: &[(String, String)],
) -> serde_json::Value {
    let told = match purpose {
        Purpose::Chat => "chat",
        Purpose::Worker | Purpose::Lean => "worker",
    };
    let mut meta = serde_json::json!({"jazyk": {"purpose": told}});
    if claude && purpose == Purpose::Lean {
        let own = super::config::LEAN_CLAUDE_ENV.iter();
        let own = own.filter(|(name, _)| !env.iter().any(|(set, _)| set == name));
        let own: std::collections::BTreeMap<&str, &str> = own.copied().collect();
        meta["claudeCode"] = serde_json::json!({"options": {
            "tools": [],
            "strictMcpConfig": true,
            "promptSuggestions": false,
            "env": own,
        }});
    }
    meta
}

// What a prompt reports while it runs: session updates, and (for Forward-policy
// sessions) permission requests awaiting an answer.
pub enum HostEvent<'a> {
    Update(&'a SessionUpdate),
    Permission {
        id: String,
        request: &'a RequestPermissionRequest,
    },
}

pub type OnUpdate = Arc<dyn Fn(&HostEvent) + Send + Sync>;

#[derive(Clone, Debug)]
pub struct PromptOutcome {
    // The protocol stop reason (`end_turn`, `max_turn_requests`, `cancelled`, ...).
    pub stop: String,
    // The idle watchdog fired and cancelled the turn.
    pub idled: bool,
    pub used: super::turn::Used,
}

// How long a cancelled turn may take to stop before its session is closed.
const CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

enum Cmd {
    Steer {
        request: super::steering::SteeringRequest,
        reply: std::sync::mpsc::Sender<Result<serde_json::Value, String>>,
    },
    Open {
        meta: serde_json::Value,
        cwd: PathBuf,
        mcp: Vec<McpEntry>,
        policy: PermissionPolicy,
        reply: std::sync::mpsc::Sender<Result<String, String>>,
    },
    Answer {
        session: String,
        id: String,
        option: Option<String>,
    },
    Prompt {
        session: String,
        text: String,
        on_update: OnUpdate,
        reply: std::sync::mpsc::Sender<Result<PromptOutcome, String>>,
    },
    Cancel {
        session: String,
    },
    Listen {
        session: String,
        on_update: OnUpdate,
    },
    Close {
        session: String,
        reply: std::sync::mpsc::Sender<()>,
    },
    Shutdown,
}

enum SessCmd {
    Prompt {
        text: String,
        on_update: OnUpdate,
        reply: std::sync::mpsc::Sender<Result<PromptOutcome, String>>,
    },
    Answer {
        id: String,
        option: Option<String>,
    },
    Listen {
        on_update: OnUpdate,
    },
    Close {
        reply: std::sync::mpsc::Sender<()>,
    },
}

pub struct AcpHost {
    cmd_tx: UnboundedSender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
    // The driver's end, once it ended with an error: a prompt in flight then fails
    // with the agent's own words rather than a dropped channel
    // (docs/frontends/acp.md#worker-sessions).
    ended: Arc<std::sync::Mutex<Option<String>>>,
    #[allow(dead_code)]
    pub agent: ResolvedAgent,
    info: AgentInfo,
}

// A handle to one open session. Cloneable; prompts on the same session queue.
#[derive(Clone)]
pub struct SessionHandle {
    id: String,
    cmd_tx: UnboundedSender<Cmd>,
    agent: String,
    ended: Arc<std::sync::Mutex<Option<String>>>,
    pub steering: bool,
    pub input_delivery_events: bool,
}

fn err_s(e: agent_client_protocol::Error) -> String {
    format!("{}", e)
}

// How many of the agent's last stderr lines a session failure quotes.
const STDERR_TAIL: usize = 40;

type OpenReply = std::sync::mpsc::Sender<Result<String, String>>;

impl AcpHost {
    // Spawn the agent and complete the initialize handshake. `extra_env` rides on the
    // agent process (the embedded profile gets the resolved LLM settings this way).
    // `root` bounds the file-system methods the agent may call back.
    pub fn start(
        agent: ResolvedAgent,
        root: PathBuf,
        extra_env: Vec<(String, String)>,
    ) -> Result<AcpHost, String> {
        let (cmd_tx, cmd_rx) = unbounded::<Cmd>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<AgentInfo, String>>();
        let spawn_agent = agent.clone();
        let ended: Arc<std::sync::Mutex<Option<String>>> = Default::default();
        let ended_thread = ended.clone();
        let thread = std::thread::Builder::new()
            .name("acp-host".into())
            .spawn(move || {
                let mut config =
                    AcpAgentConfig::new(&spawn_agent.command).args(spawn_agent.args.clone());
                for (k, v) in spawn_agent.env.iter().chain(extra_env.iter()) {
                    config = config.env(k, v);
                }
                // The agent's stderr, last lines only: an agent's refusal is usually
                // explained there and nowhere in the protocol.
                let stderr: Arc<std::sync::Mutex<std::collections::VecDeque<String>>> =
                    Default::default();
                let stderr_sink = stderr.clone();
                let transport = AcpAgent::new(config).with_debug(move |line, dir| {
                    if matches!(dir, agent_client_protocol::LineDirection::Stderr) {
                        let mut q = stderr_sink.lock().unwrap();
                        if q.len() >= STDERR_TAIL {
                            q.pop_front();
                        }
                        q.push_back(line.chars().take(300).collect());
                    }
                });
                // Session requests in flight: an error reply to session/new ends the
                // driver (the client library treats it as fatal), and the requester
                // deserves the agent's error rather than a dropped channel.
                let opening: Arc<std::sync::Mutex<Vec<(u64, OpenReply)>>> = Default::default();
                let opening_ref = opening.clone();
                let result =
                    futures::executor::block_on(Client.builder().name("jazyk").connect_with(
                        transport,
                        |cx: ConnectionTo<Agent>| {
                            main_loop(cx, cmd_rx, ready_tx.clone(), root, opening_ref)
                        },
                    ));
                if let Err(e) = result {
                    let mut e = err_s(e);
                    let tail: Vec<String> = stderr.lock().unwrap().iter().cloned().collect();
                    if !tail.is_empty() {
                        e = format!("{}; agent stderr: {}", e, tail.join(" | "));
                    }
                    // The driver died after initialize: nothing waits on ready_tx
                    // then, so say it out loud instead of dying silently (pending
                    // prompts would surface only as dropped reply channels).
                    eprintln!("[acp] host driver for `{}` ended: {}", spawn_agent.name, e);
                    *ended_thread.lock().unwrap() = Some(e.clone());
                    for (_, reply) in opening.lock().unwrap().drain(..) {
                        let _ = reply.send(Err(format!(
                            "acp host for `{}` ended while creating a session: {}",
                            spawn_agent.name, e
                        )));
                    }
                    // If initialize never completed, start() is still waiting.
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| format!("cannot spawn acp host thread: {}", e))?;
        // The handshake is bounded like a silent session: an agent that never answers
        // initialize fails the start instead of holding the build.
        // Mirrors docs/frontends/acp.md#worker-sessions.
        let wait = super::config::idle_timeout();
        match ready_rx.recv_timeout(wait) {
            Ok(Ok(info)) => Ok(AcpHost {
                cmd_tx,
                thread: Some(thread),
                ended,
                agent,
                info,
            }),
            Ok(Err(e)) => Err(format!(
                "agent `{}` failed to initialize: {}",
                agent.name, e
            )),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!(
                "agent `{}` did not answer initialize within {}s (JAZYK_ACP_IDLE_TIMEOUT)",
                agent.name,
                wait.as_secs()
            )),
            Err(_) => Err(format!("agent `{}` exited during initialize", agent.name)),
        }
    }

    // What the agent's initialize reply advertised.
    pub fn info(&self) -> AgentInfo {
        self.info
    }

    // A session without a serving, which answers one question.
    pub fn new_bare_session(&self, cwd: &std::path::Path) -> Result<SessionHandle, String> {
        self.new_session(cwd, Vec::new(), PermissionPolicy::Auto, Purpose::Lean)
    }

    pub fn new_chat_session(
        &self,
        cwd: &std::path::Path,
        mcp: Vec<McpSpec>,
        policy: PermissionPolicy,
    ) -> Result<SessionHandle, String> {
        let mcp = mcp.into_iter().map(McpEntry::Stdio).collect();
        self.new_session(cwd, mcp, policy, Purpose::Chat)
    }

    // A session with servings of either transport.
    pub fn new_session(
        &self,
        cwd: &std::path::Path,
        mcp: Vec<McpEntry>,
        policy: PermissionPolicy,
        purpose: Purpose,
    ) -> Result<SessionHandle, String> {
        let (reply, rx) = std::sync::mpsc::channel();
        self.cmd_tx
            .unbounded_send(Cmd::Open {
                meta: session_meta(purpose, self.info.claude, &self.agent.env),
                cwd: cwd.to_path_buf(),
                mcp,
                policy,
                reply,
            })
            .map_err(|_| "acp host is gone".to_string())?;
        let wait = super::config::idle_timeout();
        let id = match rx.recv_timeout(wait) {
            Ok(r) => r?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                return Err(format!(
                    "agent `{}` did not answer session/new within {}s (JAZYK_ACP_IDLE_TIMEOUT)",
                    self.agent.name,
                    wait.as_secs()
                ))
            }
            Err(_) => return Err("acp host dropped the session request".to_string()),
        };
        Ok(SessionHandle {
            id,
            cmd_tx: self.cmd_tx.clone(),
            agent: self.agent.name.clone(),
            ended: self.ended.clone(),
            steering: self.info.steering,
            input_delivery_events: self.info.input_delivery_events,
        })
    }
}

impl Drop for AcpHost {
    fn drop(&mut self) {
        let _ = self.cmd_tx.unbounded_send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl SessionHandle {
    pub fn steer(&self, text: &str, input: serde_json::Value) -> Result<serde_json::Value, String> {
        if !self.steering {
            return Ok(serde_json::json!({"outcome":"promptRequired","reason":"noRunningTurn"}));
        }
        let request = super::steering::SteeringRequest {
            session_id: self.id.clone(),
            prompt: vec![ContentBlock::from(text.to_string())],
            meta: Some(
                serde_json::json!({"steering":{"idleBehavior":"promptRequired"},"jazyk":input}),
            ),
        };
        let (reply, rx) = std::sync::mpsc::channel();
        self.cmd_tx
            .unbounded_send(Cmd::Steer { request, reply })
            .map_err(|_| "acp host is gone".to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(15))
            .map_err(|_| "steering delivery unknown: acknowledgement timed out".to_string())?
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    // Send one prompt and block until the turn ends. Updates stream through
    // `on_update` as they arrive.
    pub fn prompt(&self, text: &str, on_update: OnUpdate) -> Result<PromptOutcome, String> {
        self.prompt_cancellable(text, on_update, &|| false)
    }

    pub fn prompt_cancellable(
        &self,
        text: &str,
        on_update: OnUpdate,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PromptOutcome, String> {
        let (reply, rx) = std::sync::mpsc::channel();
        self.cmd_tx
            .unbounded_send(Cmd::Prompt {
                session: self.id.clone(),
                text: text.to_string(),
                on_update,
                reply,
            })
            .map_err(|_| "acp host is gone".to_string())?;
        let mut stopping = None;
        loop {
            if cancelled() && stopping.is_none() {
                self.cancel();
                stopping = Some(std::time::Instant::now());
            }
            // An agent that ignores the cancel loses this session, not the host: other
            // sessions (the GUI's other chats) share the host and keep running. The
            // close queues behind the stuck turn, which the idle watchdog ends.
            if stopping.is_some_and(|at| at.elapsed() >= CANCEL_GRACE) {
                let (reply, _) = std::sync::mpsc::channel();
                let _ = self.cmd_tx.unbounded_send(Cmd::Close {
                    session: self.id.clone(),
                    reply,
                });
                return Err(format!(
                    "agent `{}` did not stop within {}s of the cancel; its session was closed",
                    self.agent,
                    CANCEL_GRACE.as_secs()
                ));
            }
            match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                Ok(reply) => return reply,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
                Err(_) => {
                    return Err(match self.ended.lock().unwrap().clone() {
                        Some(e) => format!(
                            "acp host for `{}` ended during the prompt: {}",
                            self.agent, e
                        ),
                        None => "acp host dropped the prompt".to_string(),
                    })
                }
            }
        }
    }

    pub fn cancel(&self) {
        let _ = self.cmd_tx.unbounded_send(Cmd::Cancel {
            session: self.id.clone(),
        });
    }

    // Receive the updates the agent sends between prompts, such as those of a
    // sub-agent turn a person started (docs/frontends/acp.md#sub-agent-updates).
    // Updates during a prompt still go to that prompt's callback.
    pub fn listen(&self, on_update: OnUpdate) {
        let _ = self.cmd_tx.unbounded_send(Cmd::Listen {
            session: self.id.clone(),
            on_update,
        });
    }

    // Answer a forwarded permission request. `None` cancels it.
    pub fn answer_permission(&self, id: &str, option: Option<String>) {
        let _ = self.cmd_tx.unbounded_send(Cmd::Answer {
            session: self.id.clone(),
            id: id.to_string(),
            option,
        });
    }

    // Close the session and block until the agent has torn it down (or answered that
    // it cannot). An ephemeral serving's implicit finish lands before this returns.
    pub fn close(&self) {
        let (reply, rx) = std::sync::mpsc::channel();
        if self
            .cmd_tx
            .unbounded_send(Cmd::Close {
                session: self.id.clone(),
                reply,
            })
            .is_ok()
        {
            // Bounded: a wedged agent that never answers session/close must not hold
            // the thread that is tearing the session down.
            let wait = super::config::idle_timeout();
            if rx.recv_timeout(wait).is_err() {
                eprintln!(
                    "[acp] agent `{}` did not answer session/close within {}s; moving on",
                    self.agent,
                    wait.as_secs()
                );
            }
        }
    }
}

struct SessionEntry {
    tx: UnboundedSender<SessCmd>,
    cancelled: Arc<AtomicBool>,
}

async fn main_loop(
    cx: ConnectionTo<Agent>,
    mut cmd_rx: UnboundedReceiver<Cmd>,
    ready_tx: std::sync::mpsc::Sender<Result<AgentInfo, String>>,
    root: PathBuf,
    opening: Arc<std::sync::Mutex<Vec<(u64, OpenReply)>>>,
) -> Result<(), agent_client_protocol::Error> {
    // Handshake first: capabilities out, the agent's back. File-system methods are
    // advertised and served against the project tree. The reply's MCP capabilities
    // decide the serving's transport for every session on this host.
    let init = cx
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1).client_capabilities(
                ClientCapabilities::new().fs(FileSystemCapabilities::new()
                    .read_text_file(true)
                    .write_text_file(true)),
            ),
        )
        .block_task()
        .await;
    match init {
        Ok(resp) => {
            let handshake = serde_json::to_value(&resp).unwrap_or_default();
            let _ = ready_tx.send(Ok(AgentInfo {
                mcp_http: resp.agent_capabilities.mcp_capabilities.http,
                steering: super::steering::supported(&handshake),
                claude: handshake["agentInfo"]["name"] == super::config::CLAUDE_ADAPTER,
                input_delivery_events: resp
                    .meta
                    .as_ref()
                    .and_then(|m| m.get("steering"))
                    .is_some_and(|m| m["inputDeliveryEvents"] == true),
            }));
        }
        Err(e) => {
            let _ = ready_tx.send(Err(err_s(e)));
            return Ok(());
        }
    }

    let mut sessions: HashMap<String, SessionEntry> = HashMap::new();
    let mut open_seq: u64 = 0;
    while let Some(cmd) = cmd_rx.next().await {
        match cmd {
            Cmd::Steer { request, reply } => {
                cx.send_request(request)
                    .on_receiving_result(async move |result| {
                        let _ = reply.send(result.map_err(err_s));
                        Ok(())
                    })?;
            }
            Cmd::Open {
                meta,
                cwd,
                mcp,
                policy,
                reply,
            } => {
                let servers: Vec<McpServer> =
                    mcp.into_iter().map(McpEntry::into_protocol).collect();
                let meta: Option<agent_client_protocol::schema::v1::Meta> =
                    serde_json::from_value(meta).ok();
                let request = NewSessionRequest::new(&cwd).mcp_servers(servers).meta(meta);
                open_seq += 1;
                let ticket = open_seq;
                opening.lock().unwrap().push((ticket, reply.clone()));
                let started = cx
                    .build_session_from(request)
                    .block_task()
                    .start_session()
                    .await;
                opening.lock().unwrap().retain(|(t, _)| *t != ticket);
                match started {
                    Ok(active) => {
                        let id: String = active.session_id().to_string();
                        let (tx, rx) = unbounded::<SessCmd>();
                        let cancelled = Arc::new(AtomicBool::new(false));
                        sessions.insert(
                            id.clone(),
                            SessionEntry {
                                tx,
                                cancelled: cancelled.clone(),
                            },
                        );
                        let task_root = root.clone();
                        let _ = cx.spawn(session_task(active, rx, cancelled, task_root, policy));
                        let _ = reply.send(Ok(id));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(err_s(e)));
                    }
                }
            }
            Cmd::Prompt {
                session,
                text,
                on_update,
                reply,
            } => match sessions.get(&session) {
                Some(entry) => {
                    entry.cancelled.store(false, Ordering::Relaxed);
                    if entry
                        .tx
                        .unbounded_send(SessCmd::Prompt {
                            text,
                            on_update,
                            reply: reply.clone(),
                        })
                        .is_err()
                    {
                        let _ = reply.send(Err("session task is gone".into()));
                    }
                }
                None => {
                    let _ = reply.send(Err(format!("unknown session {}", session)));
                }
            },
            Cmd::Answer {
                session,
                id,
                option,
            } => {
                if let Some(entry) = sessions.get(&session) {
                    let _ = entry.tx.unbounded_send(SessCmd::Answer { id, option });
                }
            }
            Cmd::Listen { session, on_update } => {
                if let Some(entry) = sessions.get(&session) {
                    let _ = entry.tx.unbounded_send(SessCmd::Listen { on_update });
                }
            }
            Cmd::Cancel { session } => {
                if let Some(entry) = sessions.get(&session) {
                    entry.cancelled.store(true, Ordering::Relaxed);
                }
                let _ = cx.send_notification(CancelNotification::new(session.clone()));
            }
            Cmd::Close { session, reply } => match sessions.remove(&session) {
                Some(entry) => {
                    if entry
                        .tx
                        .unbounded_send(SessCmd::Close {
                            reply: reply.clone(),
                        })
                        .is_err()
                    {
                        let _ = reply.send(());
                    }
                }
                None => {
                    let _ = reply.send(());
                }
            },
            Cmd::Shutdown => break,
        }
    }
    Ok(())
}

// One session's owner: services prompts sequentially, answers the agent's callback
// requests (permissions by policy, file system against the project tree), and applies
// the idle watchdog. Commands arriving mid-turn are handled in place (permission
// answers) or queued behind the turn (prompts, close).
// Mirrors docs/frontends/acp.md#worker-sessions and #permissions.
async fn session_task(
    mut session: ActiveSession<'static, Agent>,
    mut rx: UnboundedReceiver<SessCmd>,
    cancelled: Arc<AtomicBool>,
    root: PathBuf,
    policy: PermissionPolicy,
) -> Result<(), agent_client_protocol::Error> {
    use agent_client_protocol::schema::v1::{RequestPermissionOutcome, SelectedPermissionOutcome};
    let idle = super::config::idle_timeout();
    // Forwarded permission requests awaiting the user, keyed by the ask id the
    // HostEvent carried. The Mutex satisfies the Send bound on spawned futures; the
    // task itself never contends on it.
    let pending: std::sync::Mutex<
        HashMap<String, agent_client_protocol::Responder<RequestPermissionResponse>>,
    > = std::sync::Mutex::new(HashMap::new());
    let ask_seq = std::sync::atomic::AtomicU64::new(0);
    let mut queued: std::collections::VecDeque<SessCmd> = Default::default();
    // Where updates go between prompts; without it they wait for the next prompt.
    let mut listener: Option<OnUpdate> = None;
    let session_id = session.session_id().to_string();
    macro_rules! pass_on {
        ($dispatch:expr, $on_update:expr) => {
            handle_dispatch(HandleArgs {
                dispatch: $dispatch,
                on_update: $on_update,
                cancelled: &cancelled,
                root: &root,
                policy,
                pending: &pending,
                ask_seq: &ask_seq,
                session_id: &session_id,
            })
            .await?
        };
    }
    loop {
        let cmd = match (queued.pop_front(), &listener) {
            (Some(c), _) => Some(c),
            (None, None) => rx.next().await,
            (None, Some(listen)) => loop {
                let ev = futures::select! {
                    m = session.read_update().fuse() => Err(m),
                    c = rx.next() => Ok(c),
                };
                match ev {
                    Ok(c) => break c,
                    Err(Ok(SessionMessage::SessionMessage(dispatch))) => pass_on!(dispatch, listen),
                    Err(Ok(_)) => {}
                    Err(Err(_)) => break None,
                }
            },
        };
        let Some(cmd) = cmd else { break };
        match cmd {
            SessCmd::Listen { on_update } => listener = Some(on_update),
            SessCmd::Close { reply } => {
                // session/close is capability-gated; an agent without it answers
                // method-not-found, and dropping our handle is all there is to do.
                // The wait is bounded by the idle timeout, like the synchronous
                // caller's: a wedged agent that never answers must not keep this
                // task, and the session it owns, alive on the host.
                let sid = session.session_id().clone();
                let close = session
                    .connection()
                    .send_request(agent_client_protocol::schema::v1::CloseSessionRequest::new(
                        sid,
                    ))
                    .block_task();
                let answered = futures::select! {
                    _ = close.fuse() => true,
                    _ = FutureExt::fuse(async_io::Timer::after(idle)) => false,
                };
                if !answered {
                    eprintln!(
                        "[acp] session `{}` did not answer session/close within {}s; dropping it",
                        session.session_id(),
                        idle.as_secs()
                    );
                }
                let _ = reply.send(());
                break;
            }
            // A request the agent sent between prompts.
            SessCmd::Answer { id, option } => {
                if let Some(r) = pending.lock().unwrap().remove(&id) {
                    let outcome = match option {
                        Some(oid) => {
                            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(oid))
                        }
                        None => RequestPermissionOutcome::Cancelled,
                    };
                    let _ = r.respond(RequestPermissionResponse::new(outcome));
                }
            }
            SessCmd::Prompt {
                text,
                on_update,
                reply,
            } => {
                // An error ends the driver with the agent's own words, as it does for the
                // library's own prompt (docs/frontends/acp.md#worker-sessions).
                let (answer_tx, mut answer) = futures::channel::oneshot::channel();
                let sent = session
                    .connection()
                    .send_request_to(Agent, super::turn::TurnRequest::new(&session_id, text))
                    .on_receiving_result(async move |result| {
                        let _ = answer_tx.send(result?);
                        Ok(())
                    });
                if let Err(e) = sent {
                    let _ = reply.send(Err(err_s(e)));
                    continue;
                }
                let mut idled = false;
                // One event lives on the stack per loop turn; boxing the message would
                // allocate once per update for nothing.
                #[allow(clippy::large_enum_variant)]
                enum Ev {
                    Msg(Result<SessionMessage, agent_client_protocol::Error>),
                    // None while the driver ends, and this task with it.
                    Answer(Option<serde_json::Value>),
                    Cmd(Option<SessCmd>),
                    Tick,
                }
                let outcome = loop {
                    let ev = futures::select! {
                        m = session.read_update().fuse() => Ev::Msg(m),
                        a = answer => Ev::Answer(a.ok()),
                        c = rx.next() => Ev::Cmd(c),
                        _ = FutureExt::fuse(async_io::Timer::after(idle)) => Ev::Tick,
                    };
                    match ev {
                        Ev::Answer(None) => {}
                        Ev::Answer(Some(answer)) => {
                            // The updates that came before the answer.
                            while let Some(Ok(message)) = session.read_update().now_or_never() {
                                if let SessionMessage::SessionMessage(dispatch) = message {
                                    pass_on!(dispatch, &on_update);
                                }
                            }
                            // The turn is over: unanswered forwarded requests cancel,
                            // per the protocol.
                            for (_, r) in pending.lock().unwrap().drain() {
                                let _ = r.respond(RequestPermissionResponse::new(
                                    RequestPermissionOutcome::Cancelled,
                                ));
                            }
                            let used = super::turn::Used::of(&answer);
                            break match answer["stopReason"].as_str() {
                                Some(stop) => Ok(PromptOutcome {
                                    stop: stop.to_string(),
                                    idled,
                                    used,
                                }),
                                None => Err("the agent's answer names no stopReason".to_string()),
                            };
                        }
                        Ev::Tick => {
                            if idled {
                                // Cancelled already and still silent: the agent is gone.
                                break Err("agent unresponsive after cancel".to_string());
                            }
                            idled = true;
                            cancelled.store(true, Ordering::Relaxed);
                            let sid = session.session_id().clone();
                            let _ = session
                                .connection()
                                .send_notification(CancelNotification::new(sid));
                        }
                        Ev::Cmd(None) => break Err("acp host is gone".to_string()),
                        Ev::Cmd(Some(SessCmd::Answer { id, option })) => {
                            if let Some(r) = pending.lock().unwrap().remove(&id) {
                                let outcome = match option {
                                    Some(oid) => RequestPermissionOutcome::Selected(
                                        SelectedPermissionOutcome::new(oid),
                                    ),
                                    None => RequestPermissionOutcome::Cancelled,
                                };
                                let _ = r.respond(RequestPermissionResponse::new(outcome));
                            }
                        }
                        // Prompts and closes queue behind the running turn.
                        Ev::Cmd(Some(other)) => queued.push_back(other),
                        Ev::Msg(Err(e)) => break Err(err_s(e)),
                        Ev::Msg(Ok(SessionMessage::SessionMessage(dispatch))) => {
                            pass_on!(dispatch, &on_update)
                        }
                        Ev::Msg(Ok(_)) => {}
                    }
                };
                let _ = reply.send(outcome);
            }
        }
    }
    Ok(())
}

struct HandleArgs<'a> {
    dispatch: Dispatch,
    on_update: &'a OnUpdate,
    cancelled: &'a Arc<AtomicBool>,
    root: &'a std::path::Path,
    policy: PermissionPolicy,
    pending: &'a std::sync::Mutex<
        HashMap<String, agent_client_protocol::Responder<RequestPermissionResponse>>,
    >,
    ask_seq: &'a std::sync::atomic::AtomicU64,
    session_id: &'a str,
}

async fn handle_dispatch(a: HandleArgs<'_>) -> Result<(), agent_client_protocol::Error> {
    let on_update = a.on_update.clone();
    let was_cancelled = a.cancelled.load(Ordering::Relaxed);
    let root = a.root;
    MatchDispatch::new(a.dispatch)
        .if_notification(async |n: SessionNotification| {
            on_update(&HostEvent::Update(&n.update));
            Ok(())
        })
        .await
        .if_request(async |req: RequestPermissionRequest, responder| {
            // A cancelled turn answers every pending permission request `cancelled`,
            // per the protocol; otherwise the policy decides: automated sessions by
            // rule, chat sessions by rule for Jazyk's own bookkeeping and by forwarding
            // to the user for the rest.
            if was_cancelled {
                return responder.respond(RequestPermissionResponse::new(
                    agent_client_protocol::schema::v1::RequestPermissionOutcome::Cancelled,
                ));
            }
            let by_rule = match a.policy {
                PermissionPolicy::Auto => Some(policy::answer(&req)),
                PermissionPolicy::Forward => policy::answer_in_chat(&req),
            };
            match by_rule {
                Some(outcome) => responder.respond(RequestPermissionResponse::new(outcome)),
                None => {
                    let n = a.ask_seq.fetch_add(1, Ordering::Relaxed) + 1;
                    let id = format!("ask-{}-{}", a.session_id, n);
                    (a.on_update)(&HostEvent::Permission {
                        id: id.clone(),
                        request: &req,
                    });
                    a.pending.lock().unwrap().insert(id, responder);
                    Ok(())
                }
            }
        })
        .await
        .if_request(
            async |req: ReadTextFileRequest, responder| match read_text_file(root, &req) {
                Ok(content) => responder.respond(ReadTextFileResponse::new(content)),
                Err(e) => responder.respond_with_internal_error(e),
            },
        )
        .await
        .if_request(async |req: WriteTextFileRequest, responder| {
            match write_text_file(root, &req) {
                Ok(()) => responder.respond(WriteTextFileResponse::new()),
                Err(e) => responder.respond_with_internal_error(e),
            }
        })
        .await
        .otherwise(|message| async move {
            match message {
                Dispatch::Request(_, responder) => {
                    responder.respond_with_error(agent_client_protocol::Error::method_not_found())
                }
                Dispatch::Notification(_) | Dispatch::Response(_, _) => Ok(()),
            }
        })
        .await
}

// The file-system methods, bounded to the project root. Reads see the disk (jazyk has
// no unsaved-buffer state of its own here); the write path creates parents.
fn checked_path(root: &std::path::Path, path: &std::path::Path) -> Result<PathBuf, String> {
    let mut normal = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                if !normal.pop() {
                    return Err("path escapes the project root".into());
                }
            }
            std::path::Component::CurDir => {}
            other => normal.push(other.as_os_str()),
        }
    }
    let outside = || format!("path {} is outside the project root", path.display());
    if !normal.starts_with(root) {
        return Err(outside());
    }
    // The lexical check alone lets a symlink inside the tree lead out of it: the
    // deepest part of the path that exists is resolved, links and all, and must
    // still sit under the resolved root. A write that creates new components below
    // it stays where that ancestor really is.
    let real_root = crate::vfs::canonicalize(root).map_err(|e| format!("project root: {}", e))?;
    let existing = normal
        .ancestors()
        .find(|p| std::fs::symlink_metadata(p).is_ok())
        .ok_or_else(outside)?;
    let real = crate::vfs::canonicalize(existing).map_err(|_| outside())?;
    if real.starts_with(&real_root) {
        Ok(normal)
    } else {
        Err(outside())
    }
}

fn read_text_file(root: &std::path::Path, req: &ReadTextFileRequest) -> Result<String, String> {
    let path = checked_path(root, &req.path)?;
    let text =
        crate::vfs::read_to_string(&path).map_err(|e| format!("read {}: {}", path.display(), e))?;
    let start = req.line.map(|l| l.saturating_sub(1) as usize).unwrap_or(0);
    let take = req.limit.map(|l| l as usize).unwrap_or(usize::MAX);
    if start == 0 && take == usize::MAX {
        return Ok(text);
    }
    Ok(text
        .lines()
        .skip(start)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn write_text_file(root: &std::path::Path, req: &WriteTextFileRequest) -> Result<(), String> {
    let path = checked_path(root, &req.path)?;
    if let Some(parent) = path.parent() {
        crate::vfs::create_dir_all(parent)
            .map_err(|e| format!("mkdir {}: {}", parent.display(), e))?;
    }
    crate::vfs::write(&path, &req.content).map_err(|e| format!("write {}: {}", path.display(), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::VPathExt;
    use std::io::{Read, Write};

    // `fs/*` paths stay in the project: `..` is refused lexically, and a symlink in
    // the tree that leads out of it is refused once resolved, for reads, writes of
    // existing files, and writes that create new files below the link.
    #[cfg(unix)]
    #[test]
    fn fs_paths_through_a_symlink_out_of_the_project_are_refused() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("proj");
        let outside = base.path().join("outside");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        std::fs::write(root.join("docs/a.md"), "# A").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(root.join("docs"), root.join("inner")).unwrap();
        assert!(checked_path(&root, &root.join("docs/a.md")).is_ok());
        assert!(checked_path(&root, &root.join("docs/new/b.md")).is_ok());
        assert!(checked_path(&root, &root.join("inner/a.md")).is_ok());
        assert!(checked_path(&root, &root.join("../outside/secret.txt")).is_err());
        assert!(checked_path(&root, &root.join("escape/secret.txt")).is_err());
        assert!(checked_path(&root, &root.join("escape/new/c.txt")).is_err());
        assert!(checked_path(&root, &root.join("link.txt")).is_err());
        let read = ReadTextFileRequest::new("s", root.join("escape/secret.txt"));
        assert!(read_text_file(&root, &read).is_err());
        let write = WriteTextFileRequest::new("s", root.join("escape/planted.txt"), "x");
        assert!(write_text_file(&root, &write).is_err());
        assert!(!outside.join("planted.txt").exists());
    }

    // A one-shot fake OpenAI endpoint: every POST answers a canned non-streaming
    // completion. Runs until the listener drops.
    fn fake_endpoint(reply_content: &str) -> (String, std::net::TcpListener) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body = serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": reply_content}}],
            "usage": {"completion_tokens": 5}
        })
        .to_string();
        let l2 = listener.try_clone().unwrap();
        std::thread::spawn(move || {
            for stream in l2.incoming() {
                let Ok(mut s) = stream else { break };
                let body = body.clone();
                std::thread::spawn(move || {
                    // Read headers, then the content-length body, then respond.
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut content_length = 0usize;
                    let header_end = loop {
                        let n = match s.read(&mut tmp) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let headers = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                            for line in headers.lines() {
                                if let Some(v) = line.strip_prefix("content-length:") {
                                    content_length = v.trim().parse().unwrap_or(0);
                                }
                            }
                            break pos + 4;
                        }
                    };
                    while buf.len() < header_end + content_length {
                        let n = match s.read(&mut tmp) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes());
                });
            }
        });
        (format!("http://{}/v1", addr), listener)
    }

    #[test]
    fn embedded_steering_reaches_a_blocked_turn_and_idle_requires_prompt() {
        use std::io::{BufRead, BufReader};
        let bin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/jazyk");
        if !bin.exists() {
            eprintln!("build target/debug/jazyk to exercise ACP subprocess steering");
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let provider = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((key, value)) = line.split_once(':') {
                        if key.eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap();
                        }
                    }
                }
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).unwrap();
                let body = if first.starts_with("GET ") {
                    serde_json::json!({"data":[]}).to_string()
                } else {
                    requests.push(serde_json::from_slice::<serde_json::Value>(&bytes).unwrap());
                    if requests.len() == 1 {
                        started_tx.send(()).unwrap();
                        release_rx
                            .recv_timeout(std::time::Duration::from_secs(10))
                            .unwrap();
                    }
                    serde_json::json!({"choices":[{"message":{"role":"assistant","content":"Answer."},"finish_reason":"stop"}]}).to_string()
                };
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
                if requests.len() == 2 {
                    return requests;
                }
            }
            requests
        });
        let dir = tempfile::tempdir().unwrap();
        let host = AcpHost::start(
            ResolvedAgent {
                name: "embedded".into(),
                command: bin.to_string_lossy().into_owned(),
                args: vec!["agent".into()],
                env: vec![],
                serve_files: true,
            },
            dir.path().into(),
            vec![
                ("JAZYK_LLM_BASE_URL".into(), format!("http://{address}")),
                ("JAZYK_MODEL".into(), "fixture".into()),
                ("JAZYK_MIN_INTERVAL_MS".into(), "0".into()),
            ],
        )
        .unwrap();
        assert!(host.info().steering);
        let session = host
            .new_chat_session(dir.path(), vec![], PermissionPolicy::Auto)
            .unwrap();
        let prompt_session = session.clone();
        let delivered = Arc::new(AtomicBool::new(false));
        let delivered_sink = delivered.clone();
        let prompt = std::thread::spawn(move || {
            prompt_session.prompt(
                "Original",
                Arc::new(move |event| {
                    if let HostEvent::Update(update) = event {
                        let value = serde_json::to_value(update).unwrap();
                        if value["_meta"]["jazyk"]["input"]["messageId"] == "steer-1" {
                            delivered_sink.store(true, Ordering::SeqCst);
                        }
                    }
                }),
            )
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(
            session
                .steer(
                    "Use the existing adapter.",
                    serde_json::json!({"messageId":"steer-1"})
                )
                .unwrap()["outcome"],
            "injected"
        );
        release_tx.send(()).unwrap();
        assert_eq!(prompt.join().unwrap().unwrap().stop, "end_turn");
        let requests = provider.join().unwrap();
        assert!(requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["content"] == "Use the existing adapter."));
        assert!(delivered.load(Ordering::SeqCst));
        assert_eq!(
            session
                .steer("Late message", serde_json::json!({"messageId":"steer-2"}))
                .unwrap()["outcome"],
            "promptRequired"
        );
        session.close();
    }

    // An agent that ignores a cancel loses that session, never the shared host: a
    // second session opens and a third prompt still reaches the agent afterwards.
    #[test]
    fn an_agent_ignoring_a_cancel_loses_its_session_not_the_host() {
        if std::process::Command::new("python3")
            .arg("-c")
            .arg("pass")
            .status()
            .is_err()
        {
            eprintln!("skipping: python3 not available for the fake agent");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("agent.py");
        // Answers initialize, session/new, and session/close; never ends a prompt
        // turn and ignores session/cancel.
        std::fs::write(
            &script,
            r#"
import json, sys
n = 0
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if "id" not in m or method is None:
        continue
    if method == "initialize":
        r = {"protocolVersion": m["params"]["protocolVersion"], "agentCapabilities": {}, "authMethods": []}
    elif method == "session/new":
        n += 1
        r = {"sessionId": "s%d" % n}
    elif method == "session/prompt":
        sys.stderr.write("prompt %s\n" % m["params"]["sessionId"])
        sys.stderr.flush()
        continue
    else:
        r = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}) + "\n")
    sys.stdout.flush()
"#,
        )
        .unwrap();
        let host = AcpHost::start(
            ResolvedAgent {
                name: "stubborn".into(),
                command: "python3".into(),
                args: vec![script.to_string_lossy().into_owned()],
                env: vec![],
                serve_files: false,
            },
            dir.path().into(),
            vec![],
        )
        .unwrap();
        let first = host
            .new_chat_session(dir.path(), vec![], PermissionPolicy::Auto)
            .unwrap();
        let started = std::time::Instant::now();
        let err = first
            .prompt_cancellable("hang", Arc::new(|_| {}), &|| true)
            .unwrap_err();
        assert!(err.contains("did not stop"), "{}", err);
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        // The host is still up: another session opens on it.
        let second = host
            .new_chat_session(dir.path(), vec![], PermissionPolicy::Auto)
            .expect("the shared host survives one session's cancel timeout");
        assert_ne!(second.id(), first.id());
        assert!(host.ended.lock().unwrap().is_none());
    }

    // The Phase 1 milestone in miniature: spawn the real debug binary as the embedded
    // agent, drive one prompt through the host, and read the streamed reply.
    #[test]
    fn host_runs_a_prompt_through_the_embedded_agent() {
        let bin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/jazyk");
        if !bin.vexists() {
            eprintln!("skipping: {} not built", bin.display());
            return;
        }
        let (url, _listener) = fake_endpoint("hello from the fake endpoint");
        let dir =
            std::env::temp_dir().join(format!("jazyk-acp-host-test-{}", crate::sys::process_id()));
        crate::vfs::create_dir_all(&dir).unwrap();

        let agent = ResolvedAgent {
            name: "embedded".into(),
            command: bin.to_string_lossy().into_owned(),
            args: vec!["agent".into()],
            env: Vec::new(),
            serve_files: true,
        };
        let extra_env = vec![
            ("JAZYK_LLM_BASE_URL".to_string(), url),
            ("JAZYK_MODEL".to_string(), "fake".to_string()),
            ("JAZYK_MIN_INTERVAL_MS".to_string(), "0".to_string()),
            // The probe treats a prose reply under native as a downgrade signal; with
            // no tools in the session the reply ends the turn either way.
        ];
        let host = AcpHost::start(agent, dir.clone(), extra_env).expect("host start");
        let session = host.new_bare_session(&dir).expect("session");
        let got: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let sink = got.clone();
        let outcome = session
            .prompt(
                "say hi",
                Arc::new(move |ev: &HostEvent| {
                    if let HostEvent::Update(SessionUpdate::AgentMessageChunk(c)) = ev {
                        if let ContentBlock::Text(t) = &c.content {
                            sink.lock().unwrap().push(t.text.clone());
                        }
                    }
                }),
            )
            .expect("prompt");
        assert_eq!(outcome.stop, "end_turn");
        assert!(!outcome.idled);
        let text = got.lock().unwrap().join("");
        assert!(text.contains("hello from the fake endpoint"), "{}", text);
        crate::vfs::remove_dir_all(&dir).ok();
    }
}
