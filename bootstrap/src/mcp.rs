use crate::vfs::VPathExt;
// The MCP server: the tool registry served over stdio as line-delimited JSON-RPC.
// `jazyk mcp <toolsets>` names what the serving is for (compile, generate, verify,
// graph); compilation claims goal batches and holds an open changeset between calls,
// exactly one at a time. Mirrors docs/frontends/mcp.md.
use crate::model::{Goal, OpenedGoal, WorkItem};
use crate::session::Delivered;
use crate::store::{ProseEdit, Store};
use crate::tools::{catalog, toolset, toolset_for_kinds, ToolSession, WorkScope};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

// The toolsets of `all`: what an agent working a whole project needs. `benchmark` and
// `graph` stay out. Mirrors docs/frontends/mcp.md#toolsets.
pub const ALL: &[&str] = &["compile", "generate", "verify", "decompile", "chat"];

pub struct McpServer {
    children: std::sync::Mutex<BTreeMap<String, McpServer>>,
    project: crate::project::Project,
    config_revision: std::sync::Mutex<String>,
    out: PathBuf,
    // The toolsets served: any of "compile", "generate", "verify", "graph".
    modes: Vec<String>,
    // graph mode only: --write adds the raw write tools, each call its own changeset.
    write: bool,
    mutation_limit: usize,
    context_budget: usize,
    // The client name from `initialize`, recorded on feedback entries so an external
    // agent's report is distinguishable from a compilation turn's.
    client: std::sync::Mutex<Option<String>>,
    identity: std::sync::Mutex<Value>,
    // The open goal batch: a ToolSession holding the staged changeset across calls.
    // Single-flight per serving. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    open: std::sync::Mutex<Option<OpenBatch>>,
    // The serving's other open batches, by id. A tool call naming `batch` swaps that
    // batch in as `open`. Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    parked: std::sync::Mutex<BTreeMap<String, OpenBatch>>,
    // The session transcript: one event per call under <out>/trace, reviewable beside
    // a build. Mirrors docs/frontends/mcp.md#transcripts.
    trace: crate::session::Trace,
    preview: std::sync::Mutex<Option<crate::live_preview::Preview>>,
    // The agent-run benchmark: the open case's sandbox and the run's accumulated
    // scores. Mirrors docs/benchmark/benchmark.md#agent-run-benchmarks.
    bench: std::sync::Mutex<BenchRun>,
    // The serving's registration in the worker registry, heartbeated while the
    // process lives. Mirrors docs/compiler/control-plane.md#workers-and-open-work.
    worker: std::sync::Arc<std::sync::Mutex<Option<crate::control::WorkerHandle>>>,
    // Bridge-spawned serving flags: this serving belongs to one ACP session.
    // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
    bridge: BridgeFlags,
    // What this serving already delivered: the agent contract after the first batch,
    // and each goal contract and skill payload once. Later batches elide them; full: true repeats.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    delivered: std::sync::Mutex<Delivered>,
    // The batch this serving already committed through done: a scoped serving asking
    // for more work afterwards is told the session is complete instead of bouncing
    // between wrong-target and stale-batch refusals.
    finished: std::sync::Mutex<Option<String>>,
    // The goal kinds of the batch that a build gave this session.
    // Mirrors docs/frontends/mcp.md#the-open-batch-of-a-build.
    build_kinds: std::sync::OnceLock<BTreeSet<String>>,
    // The part of the documents a conversation works on, until it names another one.
    // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
    selection: std::sync::Mutex<Option<Vec<crate::selection::Item>>>,
    // Ownership for optional file tools between a ledger begin and successful record.
    ledger_target: std::sync::Mutex<Option<String>>,
    // Each ledger row as this serving last saw it (at begin or its own record), so a
    // record can tell another worker recorded it meanwhile.
    ledger_seen: std::sync::Mutex<BTreeMap<String, Value>>,
    // Distinguishes servings in one process that never registered, so each has its own
    // open entries.
    serving_seq: u64,
    // What the transport saw while a call runs: cancelled request ids and end of
    // input, so a long poll stops waiting. Mirrors docs/frontends/mcp.md#the-work-loop.
    interrupts: std::sync::Arc<Interrupts>,
    // The guard and feedback cap across per-call sessions outside a batch, keyed by
    // the ledger claim they ran under. Mirrors docs/compiler/sessions.md#repeated-calls.
    call_memory: std::sync::Mutex<(Option<String>, crate::tools::CallMemory)>,
    // The document hash each read_document or write_document of a path last
    // returned: the version a write_document literal edit applies to without
    // baseHash. Mirrors docs/compiler/tools.md#conversational-document-writes.
    doc_hashes: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    // The arguments of the tools this serving listed, for a call that gives another one.
    // Mirrors docs/compiler/tools.md#validation-and-errors.
    arguments: std::sync::Mutex<BTreeMap<String, BTreeSet<String>>>,
    // The workflow skills this serving's agent read: their tools join a
    // skill-gated catalog. Mirrors docs/frontends/agent-workflows.md#skill-gated-tools.
    skills: std::sync::Mutex<std::collections::BTreeSet<String>>,
    // Whether the transport carries server-to-client notifications (the stdio loop
    // does), and the tool names the client last listed: the baseline a
    // `notifications/tools/list_changed` compares against.
    // Mirrors docs/frontends/mcp.md#the-work-loop.
    notifies: std::sync::atomic::AtomicBool,
    listed: std::sync::Mutex<Option<Vec<String>>>,
}

#[derive(Default)]
struct Interrupts {
    cancelled: std::sync::Mutex<BTreeSet<String>>,
    current: std::sync::Mutex<Option<String>>,
    eof: std::sync::atomic::AtomicBool,
}

impl Interrupts {
    // Record a `notifications/cancelled` the reader saw, alone or inside a batch.
    fn note(&self, message: &Value) {
        match message {
            Value::Array(items) => items.iter().for_each(|m| self.note(m)),
            m if m["method"] == "notifications/cancelled"
                && !m["params"]["requestId"].is_null() =>
            {
                self.cancelled
                    .lock()
                    .unwrap()
                    .insert(m["params"]["requestId"].to_string());
            }
            _ => {}
        }
    }

    // The running call should stop: the client cancelled it or went away.
    fn stop_current(&self) -> bool {
        self.eof.load(std::sync::atomic::Ordering::SeqCst)
            || self
                .current
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|id| self.cancelled.lock().unwrap().contains(id))
    }
}

// Flags of a serving injected into an ACP session by the bridge. Not for standalone
// servings. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
#[derive(Default, Clone)]
pub struct BridgeFlags {
    // The serving belongs to one session: no worker registration, and end of input
    // with an open batch runs the implicit finish.
    pub ephemeral: bool,
    // begin_goals accepts only this batch id, or the batch holding this goal id.
    pub only: Option<String>,
    // The serving is part of the running internal build: the build-lease refusal and
    // the release gate do not apply to its batch, and leases claim under this id.
    pub build_token: Option<String>,
    // A runner-owned, attempt-specific fence. EOF must discard once it exists.
    pub cancel_file: Option<PathBuf>,
    // Serve the file and command tools, for agents with no editor of their own.
    pub serve_files: bool,
    // Delegate document and settings writes to the spawning process (the IDE proxy).
    pub edit_sink: Option<String>,
    // The bridge already sent the batch's instructions and package as the session
    // prompt; begin_goals answers with a short ack instead of repeating them.
    pub packaged: bool,
    // A reader serving, for a small model in a tab: the read tools alone and a short
    // instruction block, so the prompt fits a small window
    // (docs/frontends/wasm.md#chat).
    pub reader: bool,
    // List every served tool from the start instead of a skill-gated catalog,
    // for a client that does not refresh on tools/list_changed. Mirrors
    // docs/frontends/agent-workflows.md#skill-gated-tools.
    pub all_tools: bool,
}

// The browser backend refuses the benchmark, so it never reads a case's fields.
#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct BenchRun {
    open: Option<OpenCase>,
    // One entry per finished case: name, tier, score, calls, par, fail.
    scored: Vec<Value>,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct OpenCase {
    idx: usize,
    work: CaseWork,
    // The sandbox master: staged work applies here at finish, checks read it.
    store: Store,
    calls: u32,
    tmp: std::path::PathBuf,
    gs: crate::gen::GenSettings,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum CaseWork {
    Goal(Box<CaseGoal>),
    // The sandbox project's own chat serving, which answers the loop tools.
    // Mirrors docs/benchmark/cases.md#conversation-cases.
    Conversation(Box<McpServer>),
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct CaseGoal {
    item: WorkItem,
    // The goal the fixture derived, when the kind derives one.
    derived: Option<crate::model::Goal>,
    session: ToolSession,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct OpenBatch {
    #[serde(default)]
    work: Option<crate::open_work::Receipt>,
    #[serde(skip)]
    heartbeat: Option<Heartbeat>,
    // The project configuration the batch opened against; a commit after another
    // configuration write refuses `config-moved` (docs/compiler/control-plane.md#workers-and-open-work).
    #[serde(default)]
    config_hash: String,
    id: String,
    goals: Vec<Goal>,
    // Change record ids each goal stood on when claimed; a resolution clears them.
    records: BTreeMap<String, Vec<String>>,
    // Open goal ids on the board when claimed; the diff after commit is `opened`.
    #[serde(default)]
    known_open: Arc<BTreeSet<String>>,
    // A batch of a conversation opens in memory: the store it found, and every goal on the
    // board that waited to read a section. Its commit takes in what it worked on.
    // Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
    #[serde(default)]
    opened: Option<crate::store::Opened>,
    #[serde(default)]
    unread: Arc<BTreeSet<String>>,
    session: ToolSession,
    // The writes that wait for an entity the batch refused.
    // Mirrors docs/compiler/tools.md#compilation-tools.
    #[serde(default)]
    waiting: Vec<staging::Kept>,
    rounds: u32,
    // The reply that opened it, for an agent that lost it.
    // Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    #[serde(default)]
    opening: Arc<Value>,
}

// What a batch found when it opened. It is the size of the project and never changes, so
// the record of the batch holds it once.
// Mirrors docs/compiler/jazyk-folder.md#open-changeset-records.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Found {
    store: Arc<Store>,
    known_open: Arc<BTreeSet<String>>,
    unread: Arc<BTreeSet<String>>,
    opening: Arc<Value>,
}

impl OpenBatch {
    fn found(&self) -> Found {
        Found {
            store: self.session.snapshot.clone(),
            known_open: self.known_open.clone(),
            unread: self.unread.clone(),
            opening: self.opening.clone(),
        }
    }

    fn with(mut self, found: Found) -> OpenBatch {
        self.session.snapshot = found.store;
        self.known_open = found.known_open;
        self.unread = found.unread;
        self.opening = found.opening;
        self
    }

    // The batch without what it found.
    fn moving(&self) -> Result<Value, String> {
        let rest = self.clone().with(Found::default());
        let mut rest = serde_json::to_value(rest).map_err(|e| e.to_string())?;
        for (at, key) in [
            ("/session", "snapshot"),
            ("", "known_open"),
            ("", "unread"),
            ("", "opening"),
        ] {
            let part = rest.pointer_mut(at).and_then(Value::as_object_mut);
            part.map(|part| part.remove(key));
        }
        Ok(rest)
    }
}

// The thread that renews the lease of a batch. It ends with the batch, and also when it
// finds the lease run out, e.g. after the machine slept.
#[derive(Clone)]
struct Heartbeat {
    _alive: Arc<()>,
    running: std::sync::Weak<()>,
}

impl Heartbeat {
    fn beats(&self) -> bool {
        self.running.strong_count() > 0
    }
}

// The compilation lifecycle: served beside the catalog, implemented on the server
// because they own the board and the open changeset.
const LIFECYCLE: [&str; 5] = ["goals", "begin_goals", "stage", "done", "abandon_goals"];

mod benchmark;
mod beside;
mod build_session;
mod catalog;
mod chat;
mod dispatch;
mod hints;
mod ledger;
mod lifecycle;
mod loop_tools;
mod open_work;
mod part;
mod review_scope;
mod router;
mod server;
mod staging;
mod transport;
mod watch;

pub use chat::{toml_set, try_toml_set};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use hints::is_bookkeeping;
#[cfg(test)]
pub(crate) use loop_tools::TEXT as LOOP_TEXT;
pub use loop_tools::{generation, record_requirements};
pub use server::reader_instructions;
pub(crate) use server::SERVING;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use transport::lists_tools;

// Why a delegated edit did not land: the sink cannot take edits at all (nothing
// listens, or the IDE lacks the capability), or it was asked and failed.
// Mirrors docs/frontends/acp.md#doc-edit-delegation.
#[derive(Debug)]
enum SinkError {
    Unavailable(String),
    // A tab has no sink to fail.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Failed(String),
}

// One edit over the delegation socket: a JSON line out, an acknowledgement line back.
// Mirrors docs/frontends/acp.md#doc-edit-delegation.
#[cfg(not(target_arch = "wasm32"))]
fn sink_write(
    sink: &str,
    path: &std::path::Path,
    old_text: &str,
    new_text: &str,
    full: &str,
) -> Result<(), SinkError> {
    if crate::vfs::is_scoped() {
        return Err(SinkError::Unavailable(
            "hosted workspaces do not connect to editor sockets".into(),
        ));
    }
    use std::io::{BufRead, BufReader, Write};
    let mut stream = crate::local_socket::UnixStream::connect(sink)
        .map_err(|e| SinkError::Unavailable(e.to_string()))?;
    let failed = |e: std::io::Error| SinkError::Failed(e.to_string());
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .map_err(failed)?;
    let line = json!({"path": path.display().to_string(), "oldText": old_text, "newText": new_text, "content": full});
    writeln!(stream, "{}", line).map_err(failed)?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(failed)?;
    let v: Value = serde_json::from_str(reply.trim())
        .map_err(|_| SinkError::Failed("the editor sink sent no acknowledgement".into()))?;
    if v["ok"].as_bool().unwrap_or(false) {
        return Ok(());
    }
    let message = v["error"]
        .as_str()
        .unwrap_or("sink refused the edit")
        .to_string();
    Err(if v["unavailable"] == true {
        SinkError::Unavailable(message)
    } else {
        SinkError::Failed(message)
    })
}

// A tab has no unix socket, so there is no editor to hand the edit to.
#[cfg(target_arch = "wasm32")]
fn sink_write(
    _sink: &str,
    _path: &std::path::Path,
    _old_text: &str,
    _new_text: &str,
    _full: &str,
) -> Result<(), SinkError> {
    Err(SinkError::Unavailable(
        "the browser backend has no editor sink".to_string(),
    ))
}

// The reply pretty-printed, one field per line, so the agent's user reads the tool
// call the way the model does (docs/compiler/tools.md).
fn text_result(v: Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string());
    json!({
        "content": [{"type": "text", "text": text}],
        "isError": is_error
    })
}

fn compile_interruption(value: &Value) -> Option<String> {
    match value {
        Value::Object(object) => {
            for key in ["suspendReason", "error", "stopped"] {
                if let Some(reason) = object
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|reason| crate::session_recovery::is_interruption(reason))
                {
                    return Some(reason.to_owned());
                }
            }
            object.values().find_map(compile_interruption).or_else(|| {
                ["verdict", "state", "stop"]
                    .iter()
                    .any(|key| object.get(*key).and_then(Value::as_str) == Some("suspended"))
                    .then(|| "suspended".into())
            })
        }
        Value::Array(values) => values.iter().find_map(compile_interruption),
        _ => None,
    }
}

// The longest await_changes waits, in seconds (docs/frontends/mcp.md#the-work-loop).
const AWAIT_CAP_SECS: u64 = 3600;

// The prefix of the JSON-RPC error for a tool the serving does not serve.
pub(crate) const UNKNOWN_TOOL: &str = "unknown or disabled tool";

// The MCP protocol versions the serving speaks, oldest first.
const PROTOCOL_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

// The requested version when supported, the latest supported otherwise, and the
// oldest for a client that names none. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
fn negotiate_protocol(requested: &Value) -> &'static str {
    match requested.as_str() {
        None => PROTOCOL_VERSIONS[0],
        Some(v) => PROTOCOL_VERSIONS
            .iter()
            .find(|p| **p == v)
            .copied()
            .unwrap_or(PROTOCOL_VERSIONS[PROTOCOL_VERSIONS.len() - 1]),
    }
}

// A project tool's reply, pretty-printed like every other reply (docs/frontends/mcp.md#toolsets).
fn result_value(value: Value) -> Value {
    text_result(value, false)
}

#[cfg(test)]
mod dispatch_tests;

#[cfg(test)]
mod tests;
