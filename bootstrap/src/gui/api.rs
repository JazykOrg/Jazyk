// JSON API handlers. Mirrors docs/frontends/gui.md#api.
use super::state::SharedState;
use crate::store::Store;
pub use crate::webapi::status::{diag_counts_by_doc, rel_doc, status_value};
// The state-bound form every GUI caller uses; the values live in crate::webapi.
pub fn workers_snapshot(st: &SharedState) -> serde_json::Value {
    crate::webapi::workers::workers_snapshot(&st.proj(), &st.out, &st.gs(), &st.control())
}
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

// Uniform error shape: the server's words, rendered verbatim by the client.
pub fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

// A refusal from a crate::webapi value, in the same error shape.
pub fn refused((status, msg): crate::webapi::Refusal) -> Response {
    err(
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        msg,
    )
}

// Load the store off the async runtime. Reads are lock-free with generation retry.
pub async fn load_store(st: &SharedState) -> Store {
    let out = st.out.clone();
    tokio::task::spawn_blocking(move || Store::load(&out))
        .await
        .expect("store load task panicked")
}

// Unauthenticated: lets a second instance (and a curious human) see which project a
// running server owns. Nothing secret: the root path of a localhost-only process.
pub async fn ping(State(st): State<SharedState>) -> Json<Value> {
    Json(json!({
        "app": "jazyk-gui",
        "version": crate::version::VERSION,
        "protocol": crate::protocol::EDITOR_PROTOCOL_VERSION,
        "root": st.proj().root.to_string_lossy(),
    }))
}

pub async fn project(State(st): State<SharedState>) -> Json<Value> {
    let p = st.proj();
    Json(json!({
        "root": p.root.to_string_lossy(),
        "out": st.out.to_string_lossy(),
        "docsGlob": p.docs_glob,
        "roots": p.roots,
        "deliverable": st.gs().deliverable.to_string_lossy(),
        "budgets": {
            "sessionRounds": crate::limits::SESSION_ROUNDS,
            "sessionMutations": crate::limits::SESSION_MUTATIONS,
            "contextBudget": crate::limits::CONTEXT_BUDGET,
            "buildSessionFactor": crate::limits::BUILD_SESSION_FACTOR,
        },
        "executors": p.executors.by_kind,
        // Never the api key.
        "llm": { "model": st.llm().model, "baseUrl": st.llm().base_url },
        "version": crate::version::VERSION,
        // --dev: the app starts with the Developer toggle on.
        "dev": st.dev,
    }))
}

// The `jazyk status` summary as JSON: status.yaml plus counts derived from the
// shards and the board counts. Mirrors docs/frontends/gui.md#api.
pub async fn status(State(st): State<SharedState>) -> Json<Value> {
    let proj = st.proj();
    let out = st.out.clone();
    Json(
        tokio::task::spawn_blocking(move || {
            let store = Store::load(&out);
            let mut v = status_value(&store);
            let board = crate::board::Board::compute(&proj, &out);
            v["board"] = json!(board.counts());
            v
        })
        .await
        .expect("status task panicked"),
    )
}

pub async fn shutdown(State(st): State<SharedState>) -> Json<Value> {
    st.shutdown.notify_waiters();
    Json(json!({ "ok": true }))
}

// The project settings for the form: set keys, effective defaults, unknown keys, and
// the file hash for the conditional write. Mirrors docs/frontends/gui.md#api.
pub async fn settings_get(State(st): State<SharedState>) -> Json<Value> {
    let root = st.root.clone();
    Json(
        tokio::task::spawn_blocking(move || crate::project::settings_read(&root))
            .await
            .expect("settings read"),
    )
}

// Rewrite jazyk.toml from the form values and apply live: the running server reloads
// the project, the LLM resolution, and the generation settings without a restart.
pub async fn settings_put(State(st): State<SharedState>, Json(body): Json<Value>) -> Response {
    let root = st.root.clone();
    let result = tokio::task::spawn_blocking(move || crate::project::settings_write(&root, &body))
        .await
        .expect("settings write");
    match result {
        Ok(v) => {
            super::reload_project(&st);
            st.events.emit("settings.changed", json!({}));
            Json(v).into_response()
        }
        Err((code, msg)) => err(
            StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            msg,
        ),
    }
}

// The standing questions: open, unsuppressed, prompted diagnostics. The value lives
// in crate::webapi::inbox. Mirrors docs/frontends/gui.md#api (`GET /api/questions`).
pub async fn questions(State(st): State<SharedState>) -> Response {
    let store = load_store(&st).await;
    Json(crate::webapi::inbox::questions_value(&store)).into_response()
}

// A human answer to a prompted diagnostic: {option} or {text}, through the shared
// core in crate::webapi::inbox. Edit options apply and resolve synchronously;
// anything else records handling and a background answer session acts on it.
// Mirrors docs/compiler/model/diagnostic.md#answers.
pub async fn answer_question(
    State(st): State<SharedState>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let session_id = body["sessionId"]
        .as_str()
        .filter(|sid| st.chat.is_running(sid))
        .map(str::to_owned);
    let out = st.out.clone();
    let project = st.proj();
    let diagnostic = id.clone();
    let in_conversation = session_id.is_some();
    let result = tokio::task::spawn_blocking(move || {
        let v = crate::webapi::inbox::answer_value(&project, &out, &diagnostic, &body)?;
        let handling = if crate::answer::asks_an_agent(&v) && in_conversation {
            crate::answer::handling_prompt(&out, &diagnostic).ok()
        } else {
            None
        };
        if v["status"] == "handling" && handling.is_none() {
            crate::answer::spawn_handler(project, out, diagnostic);
        }
        Ok::<_, crate::webapi::Refusal>((v, handling))
    })
    .await
    .expect("answer task panicked");
    match result {
        Ok((mut v, Some(prompt))) => {
            let sid = session_id.unwrap();
            let message_id = format!("answer:{}:{}", id, crate::model::hash_hex(&prompt));
            let response = super::chat::post_input(
                State(st.clone()),
                axum::extract::Path(sid),
                Json(json!({"messageId":message_id,"text":prompt})),
            )
            .await;
            if response.status().is_success() {
                v["note"] = json!("recorded; the active conversation handles the answer");
            } else if v["status"] == "handling" {
                crate::answer::spawn_handler(st.proj(), st.out.clone(), id);
            }
            Json(v).into_response()
        }
        Ok((v, None)) => Json(v).into_response(),
        Err(r) => refused(r),
    }
}

// The human triage decision on a diagnostic, through the shared core in
// crate::webapi::inbox. The compiler never overwrites human triage.
pub async fn triage(
    State(st): State<SharedState>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let out = st.out.clone();
    let result =
        tokio::task::spawn_blocking(move || crate::webapi::inbox::triage_value(&out, &id, &body))
            .await
            .expect("triage task panicked");
    match result {
        Ok(v) => Json(v).into_response(),
        Err(r) => refused(r),
    }
}

// The workflow modes, the values the tab serves too
// (docs/compiler/control-plane.md#modes-and-releases).
fn watch_state(st: &SharedState) -> Value {
    crate::webapi::workers::watch_value(&st.control())
}

pub async fn watch_get(State(st): State<SharedState>) -> Json<Value> {
    Json(watch_state(&st))
}

pub async fn watch_put(State(st): State<SharedState>, Json(body): Json<Value>) -> Response {
    match crate::webapi::workers::watch_write(&st.proj(), &st.out, &body) {
        Ok(state) => {
            st.events.emit("watch.state", state.clone());
            Json(state).into_response()
        }
        Err(r) => refused(r),
    }
}

// The control plane snapshot the workers strip renders: modes, registered workers,
// live leases, gated counts. Mirrors docs/compiler/control-plane.md#workers-and-open-work.

pub async fn workers(State(st): State<SharedState>) -> Json<Value> {
    let st2 = st.clone();
    Json(
        tokio::task::spawn_blocking(move || workers_snapshot(&st2))
            .await
            .expect("workers snapshot"),
    )
}

// Record a release without running anything: the workers strip's button. The wake
// happens through the control file every watcher watches.
// Mirrors docs/compiler/control-plane.md#modes-and-releases; the strip is
// jazyk-cloud docs/editor/editor.md#workers.
pub async fn release(State(st): State<SharedState>, Json(body): Json<Value>) -> Response {
    let stage = body["stage"].as_str();
    if let Some(s) = stage {
        if s != "compile" && s != "generate" {
            return err(
                StatusCode::BAD_REQUEST,
                "stage must be compile or generate (or absent for both)",
            );
        }
    }
    let stage = stage.map(str::to_string);
    let st2 = st.clone();
    let snap = tokio::task::spawn_blocking(move || {
        crate::control::release(&st2.proj(), &st2.out, stage.as_deref());
        workers_snapshot(&st2)
    })
    .await
    .expect("release");
    st.events.emit("control.changed", snap.clone());
    Json(snap).into_response()
}

pub async fn graph(State(st): State<SharedState>) -> Response {
    let store = load_store(&st).await;
    let locations = crate::diagnostic_locations::locations(&store, &st.proj().root, &st.gs());
    Json(json!({
        "generation": store.status.generation,
        "entities": store.graph.entities,
        "requirements": store.graph.requirements,
        "criteria": store.graph.criteria,
        "views": store.graph.views,
        "relationships": store.graph.relationships,
        "stateMachines": store.graph.state_machines,
        "diagnostics": store.graph.diagnostics,
        "diagnosticLocations": locations,
        "redirects": store.graph.redirects,
    }))
    .into_response()
}

// The entity page aggregate: the node, the requirements referencing it, its
// relationships, and the verification status of each of those requirements.
pub async fn entity(State(st): State<SharedState>, UrlPath(id): UrlPath<String>) -> Response {
    let store = load_store(&st).await;
    let id = store.resolve_id(&id).to_string();
    let Some(ent) = store.graph.entities.get(&id) else {
        return err(StatusCode::NOT_FOUND, format!("no entity {}", id));
    };
    let req_ids = store.requirements_referencing(&id);
    let requirements: BTreeMap<&String, &crate::model::Requirement> = req_ids
        .iter()
        .filter_map(|r| store.graph.requirements.get(r).map(|q| (r, q)))
        .collect();
    let relationships: BTreeMap<&String, &crate::model::Relationship> = store
        .graph
        .relationships
        .iter()
        .filter(|(_, rel)| rel.members.contains(&id))
        .collect();
    let statuses = crate::verify::status_map(&store, &st.gs());
    let verify: BTreeMap<&String, &Value> = req_ids
        .iter()
        .filter_map(|r| statuses.get(r).map(|v| (r, v)))
        .collect();
    let children: Vec<&String> = store
        .graph
        .entities
        .iter()
        .filter(|(_, e)| e.parent.as_deref().map(|p| store.resolve_id(p)) == Some(id.as_str()))
        .map(|(cid, _)| cid)
        .collect();
    let views: Vec<&String> = store
        .graph
        .views
        .iter()
        .filter(|(_, v)| v.members.iter().any(|m| store.resolve_id(m) == id))
        .map(|(vid, _)| vid)
        .collect();
    let machine = store
        .graph
        .state_machines
        .iter()
        .find(|(_, m)| store.resolve_id(&m.subject) == id)
        .map(|(mid, m)| json!({ "id": mid, "machine": m }));
    Json(json!({
        "id": id,
        "entity": ent,
        "children": children,
        "views": views,
        "stateMachine": machine,
        "requirements": requirements,
        "relationships": relationships,
        "verify": verify,
    }))
    .into_response()
}

pub async fn requirement(State(st): State<SharedState>, UrlPath(id): UrlPath<String>) -> Response {
    let store = load_store(&st).await;
    let id = store.resolve_id(&id).to_string();
    let Some(req) = store.graph.requirements.get(&id) else {
        return err(StatusCode::NOT_FOUND, format!("no requirement {}", id));
    };
    let statuses = crate::verify::status_map(&store, &st.gs());
    Json(json!({ "id": id, "requirement": req, "verify": statuses.get(&id) })).into_response()
}

#[derive(Deserialize)]
pub struct SearchQ {
    q: String,
}

pub async fn search(State(st): State<SharedState>, Query(p): Query<SearchQ>) -> Json<Value> {
    let store = load_store(&st).await;
    let hits: Vec<Value> = store
        .search(&p.q)
        .into_iter()
        .map(|(id, name, definition)| json!({ "id": id, "name": name, "definition": definition }))
        .collect();
    Json(json!({ "hits": hits }))
}

// The editor's project-wide search (docs/frontends/gui.md#api): files, sections, and
// the graph, through crate::webapi::find.
pub async fn find(State(st): State<SharedState>, Query(p): Query<SearchQ>) -> Json<Value> {
    let store = load_store(&st).await;
    let root = st.root.clone();
    let out = st.out.clone();
    let deliverable = st.gs.read().expect("settings").deliverable.clone();
    let glob = st.proj.read().expect("project").docs_glob.clone();
    let v = tokio::task::spawn_blocking(move || {
        let listing = crate::webapi::projfiles::project_files(&root, &deliverable, &out, &glob);
        crate::webapi::find::find(
            &store,
            &root,
            &crate::webapi::find::file_paths(&listing),
            &p.q,
        )
    })
    .await
    .expect("project search");
    Json(v)
}

#[derive(Deserialize)]
pub struct ContextQ {
    target: String,
    depth: Option<u32>,
}

// What `load` renders for the target: the loaded set of that one load, with its
// expansion handles. Mirrors docs/compiler/context.md#tools.
pub async fn context(State(st): State<SharedState>, Query(p): Query<ContextQ>) -> Response {
    let store = load_store(&st).await;
    let depth = p.depth.unwrap_or(1);
    let mut set = crate::context::LoadedSet::new(crate::limits::CONTEXT_BUDGET);
    let result = if p.target.starts_with("h:") {
        crate::context::parse_handle(&p.target)
            .and_then(|(t, _, _)| set.load(&store, &t, depth))
            .and_then(|_| set.expand(&store, &p.target))
    } else {
        set.load(&store, &p.target, depth)
    };
    match result {
        Ok(text) => Json(json!({
            "target": p.target,
            "depth": depth,
            "pack": text,
            "handles": set.open_handles(),
        }))
        .into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

// Per document: the section tree and the coverage map, as stored.
pub async fn coverage(State(st): State<SharedState>) -> Json<Value> {
    let store = load_store(&st).await;
    Json(json!(store.docs))
}

// Viewer-style rollup: the status summary plus verification counts by status.
pub async fn overview(State(st): State<SharedState>) -> Json<Value> {
    let store = load_store(&st).await;
    let statuses = crate::verify::status_map(&store, &st.gs());
    let mut by_status: BTreeMap<String, usize> = BTreeMap::new();
    for v in statuses.values() {
        let s = v["status"].as_str().unwrap_or("unknown").to_string();
        *by_status.entry(s).or_default() += 1;
    }
    let mut v = status_value(&store);
    v["verification"] = json!(by_status);
    Json(v)
}

#[derive(Deserialize)]
pub struct FeedbackQ {
    limit: Option<usize>,
}

// The feedback log, newest first: what models found ambiguous, wrong, or confusing
// about jazyk's own prompts and tools. Mirrors docs/compiler/tools.md#feedback-tool.
pub async fn feedback(State(st): State<SharedState>, Query(p): Query<FeedbackQ>) -> Json<Value> {
    let out = st.out.clone();
    let limit = p.limit.unwrap_or(200).clamp(1, 2000);
    let entries = tokio::task::spawn_blocking(move || crate::feedback::read(&out, limit))
        .await
        .expect("feedback read task panicked");
    Json(json!({ "entries": entries }))
}

#[derive(Deserialize)]
pub struct JournalQ {
    from: Option<u64>,
    to: Option<u64>,
    limit: Option<u64>,
}

// Journal entries for a generation range, newest first. Missing files (GC'd or
// pre-journal builds) are skipped, never an error.
pub async fn journal(State(st): State<SharedState>, Query(p): Query<JournalQ>) -> Json<Value> {
    let out = st.out.clone();
    let entries = tokio::task::spawn_blocking(move || {
        let generation = Store::load(&out).status.generation;
        // Generations without a journal file exist (checks and GC entries are sparse),
        // so the default range walks all the way down and `limit` caps the count.
        let to = p.to.unwrap_or(generation).min(generation);
        let limit = p.limit.unwrap_or(50).clamp(1, 500);
        let from = p.from.unwrap_or(1).max(1);
        let mut entries: Vec<Value> = Vec::new();
        let mut g = to;
        while g >= from && (entries.len() as u64) < limit {
            let f = crate::layout::journal_dir(&out).join(format!("g{}.yaml", g));
            if let Ok(text) = crate::vfs::read_to_string(&f) {
                if let Ok(mut v) = serde_norway::from_str::<Value>(&text) {
                    v["generation"] = json!(g);
                    entries.push(v);
                }
            }
            if g == 0 {
                break;
            }
            g -= 1;
        }
        json!({ "generation": generation, "from": from, "to": to, "entries": entries })
    })
    .await
    .expect("journal task panicked");
    Json(entries)
}

// The matched documents with their on-disk hash, the reconciled hash, staleness,
// open diagnostics by severity, and open goals counted by kind.
pub async fn docs(State(st): State<SharedState>) -> Json<Value> {
    let proj = st.proj();
    let out = st.out.clone();
    Json(
        tokio::task::spawn_blocking(move || {
            let store = Store::load(&out);
            let by_doc = diag_counts_by_doc(&store);
            let board = crate::board::Board::compute(&proj, &out);
            let mut goals_by_doc: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
            for g in board.open_goals() {
                if let Some(doc) = crate::board::target_doc(&g.target) {
                    *goals_by_doc
                        .entry(doc)
                        .or_default()
                        .entry(g.kind.clone())
                        .or_default() += 1;
                }
            }
            let mut list: Vec<Value> = Vec::new();
            for f in proj.doc_files() {
                let rel = rel_doc(&proj.root, &f);
                let text = crate::md::read_doc(&f).unwrap_or_default();
                let hash = crate::model::hash_hex(&text);
                let graph_hash = store.docs.get(&rel).map(|r| r.content_hash.clone());
                let stale = graph_hash.as_deref() != Some(hash.as_str());
                list.push(json!({
                    "path": rel,
                    "contentHash": hash,
                    "graphHash": graph_hash,
                    "stale": stale,
                    "diagnostics": by_doc.get(&rel).cloned().unwrap_or_default(),
                    "goals": goals_by_doc.get(&rel).cloned().unwrap_or_default(),
                }));
            }
            json!({ "docs": list })
        })
        .await
        .expect("docs task panicked"),
    )
}

#[derive(Deserialize)]
pub struct DocQ {
    path: String,
}

pub async fn doc_content(State(st): State<SharedState>, Query(p): Query<DocQ>) -> Response {
    let proj = st.proj();
    let read =
        tokio::task::spawn_blocking(move || crate::webapi::docs::doc_content(&proj, &p.path))
            .await
            .expect("document read");
    match read {
        crate::webapi::docs::DocRead::Found(value) => Json(value).into_response(),
        crate::webapi::docs::DocRead::Missing(message) => err(StatusCode::NOT_FOUND, message),
        crate::webapi::docs::DocRead::Invalid(message) => err(
            StatusCode::from_u16(crate::webapi::docs::invalid_status(&message))
                .unwrap_or(StatusCode::BAD_REQUEST),
            message,
        ),
    }
}

// The last reconciled text, reconstructed from the stored section tree: sections
// ordered by their line spans, raw bodies joined, blank gap lines restored. The
// difference between this and the on-disk text is what the next build's dirty set
// sees. Mirrors docs/frontends/gui.md#api.
pub async fn doc_baseline(State(st): State<SharedState>, Query(p): Query<DocQ>) -> Response {
    let store = load_store(&st).await;
    match crate::webapi::docs::doc_baseline(&store, &p.path) {
        Some(v) => Json(v).into_response(),
        None => err(
            StatusCode::NOT_FOUND,
            format!("{} has never reconciled", p.path),
        ),
    }
}

pub async fn gen_pending(State(st): State<SharedState>) -> Json<Value> {
    let store = load_store(&st).await;
    Json(crate::webapi::product::gen_pending_value(&store, &st.gs()))
}

// The per-entity generation package a session receives.
pub async fn gen_package(State(st): State<SharedState>, UrlPath(id): UrlPath<String>) -> Response {
    let store = load_store(&st).await;
    match crate::webapi::product::gen_package_value(&store, &id, &st.gs()) {
        Ok(v) => Json(v).into_response(),
        Err(r) => refused(r),
    }
}

#[derive(Deserialize)]
pub struct VerifyPendingQ {
    filter: Option<String>,
    entity: Option<String>,
}

pub async fn verify_pending(
    State(st): State<SharedState>,
    Query(p): Query<VerifyPendingQ>,
) -> Json<Value> {
    let store = load_store(&st).await;
    Json(crate::webapi::product::verify_pending_value(
        &store,
        &st.gs(),
        p.filter.as_deref(),
        p.entity.as_deref(),
    ))
}

pub async fn docsgen(State(st): State<SharedState>, UrlPath(slug): UrlPath<String>) -> Response {
    match crate::webapi::outfiles::docsgen_value(&st.out, &slug) {
        Ok(v) => Json(v).into_response(),
        Err(r) => refused(r),
    }
}

// ---- benchmarks ----
// The merged results (docs/benchmark/benchmark.md#machine-wide-history); the page is
// jazyk-cloud docs/editor/editor.md#benchmarks.

pub async fn benchmarks(State(st): State<SharedState>) -> Json<Value> {
    Json(crate::benchmark::all_results(&st.out))
}

#[derive(serde::Deserialize)]
pub struct ModelsQ {
    #[serde(rename = "baseUrl")]
    pub base_url: Option<String>,
}

// The endpoint's own model listing, for the run form's picker. A free-form model name
// works without this; an unreachable endpoint answers with the error, not a 500.
pub async fn benchmark_models(
    State(st): State<SharedState>,
    Query(p): Query<ModelsQ>,
) -> Json<Value> {
    let base = p.base_url.unwrap_or_else(|| st.llm().base_url.clone());
    // The configured key rides only to the configured endpoint: a listing of another
    // base URL goes out without it, so the page cannot be used to send the key away.
    let api_key = if crate::llm::same_endpoint(&base, &st.llm().base_url) {
        st.llm().api_key.clone()
    } else {
        String::new()
    };
    let url = format!(
        "{}/v1/models",
        base.trim_end_matches('/').trim_end_matches("/v1")
    );
    let listing = tokio::task::spawn_blocking(move || {
        let mut req = ureq::get(&url);
        if !api_key.is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", api_key));
        }
        req.timeout(std::time::Duration::from_secs(5))
            .call()
            .map_err(|e| e.to_string())
            .and_then(|r| r.into_string().map_err(|e| e.to_string()))
            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match listing {
        Ok(v) => {
            let models: Vec<String> = v["data"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m["id"].as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            Json(serde_json::json!({"baseUrl": base, "models": models}))
        }
        Err(e) => Json(serde_json::json!({"baseUrl": base, "models": [], "error": e})),
    }
}
