// The GUI's server: one local process serving the JSON API, the event stream, and
// the language server over WebSocket. The page itself is jazyk.dev (or --gui-url),
// opened with the port and the token in the address, and connects back over CORS.
// Mirrors docs/frontends/gui.md#serving.
mod agent_tree;
mod agents;
mod api;
mod board_api;
mod card_api;
mod chat;
mod chat_setup;
mod deliverable;
mod diff;
mod docs;
mod events;
mod facts;
mod jobs;
mod lsp_ws;
mod outfiles;
mod product;
mod projfiles;
mod server;
pub(crate) mod state;
mod views_api;

use state::SharedState;

// Auto-compile hook: with `compile: auto` in the control plane a document change
// enqueues a build. Manual only surfaces the change (docs.changed already fired).
// Mirrors docs/compiler/control-plane.md#modes-and-releases.
fn jobs_hook_on_docs_changed(st: &SharedState) {
    // A change resets the retry backoff, as it does for `jazyk watch`.
    st.backoff.lock().unwrap().remove(&st.set_key());
    if st.control().compile == "auto" {
        st.jobs.submit_auto(st, jobs::JobKind::Compile);
    }
}

// Watch-mode retry: a compile that ends incomplete (work left open, e.g. a transient
// endpoint outage) retries with backoff, the same loop `jazyk watch` runs. A document
// change resets the backoff by queueing a fresh compile through the hook above.
fn jobs_hook_on_job_finished(st: &SharedState, kind: &jobs::JobKind) {
    if st.jobs.automatic_stopped(st) || !matches!(kind, jobs::JobKind::Compile) {
        return;
    }
    // Auto generation: a finished compile with a non-empty worklist queues a gen job
    // behind it. Only compile jobs trigger it, so the chain never loops.
    // Mirrors docs/compiler/control-plane.md#modes-and-releases.
    if st.control().generate == "auto" {
        let store = crate::store::Store::load(&st.out);
        if !crate::gen::pending(&store, &st.gs()).is_empty() {
            st.jobs.submit_auto(
                st,
                jobs::JobKind::Gen {
                    entities: vec![],
                    force: false,
                },
            );
        }
    }
    if st.control().compile != "auto" {
        return;
    }
    let verdict = crate::store::Store::load(&st.out).status.verdict;
    let key = st.set_key();
    if verdict.state != "incomplete" {
        st.backoff.lock().unwrap().remove(&key);
        return;
    }
    // Per set, shared across the scoped states every job runs against, so the
    // delay grows across retries (docs/frontends/gui.md#jobs).
    let secs = {
        let mut backoff = st.backoff.lock().unwrap();
        let secs = *backoff.get(&key).unwrap_or(&30);
        backoff.insert(key, (secs * 2).min(300));
        secs
    };
    let st = st.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(secs));
        if st.control().compile == "auto" && st.jobs.running_job().is_none() {
            st.jobs.submit_auto(&st, jobs::JobKind::Compile);
        }
    });
}

use crate::gen::GenSettings;
use crate::llm::Llm;
use crate::project::Project;
use state::AppState;
use std::path::PathBuf;
use std::sync::Arc;

pub struct GuiOptions {
    pub port: Option<u16>,
    pub no_open: bool,
    pub watch: bool,
    pub gui_url: Option<String>,
    pub no_token: bool,
    pub dev: bool,
    // The original invocation, kept so a settings reload re-resolves the LLM with
    // the same flag and env precedence.
    pub cli_opts: crate::cli::Options,
}

// Re-read jazyk.toml and apply it to the running server: the project, the resolved
// LLM, and the generation settings swap in place; every reader takes fresh
// snapshots. Called after PUT /api/settings.
pub(crate) fn reload_project(st: &SharedState) {
    let mut proj = Project::load(&st.root);
    proj.out = st.out.clone();
    let global = crate::project::load_global_llm();
    let llm = crate::cli::resolve_llm(&st.cli_opts, &proj.llm, &global, |n| std::env::var(n).ok());
    *st.gs.write().unwrap() = GenSettings::resolve(&proj);
    *st.llm.write().unwrap() = llm;
    *st.proj.write().unwrap() = proj;
}

// Ask whoever holds the default port to identify itself (the unauthenticated ping).
fn probe_occupant(port: u16, our_root: &std::path::Path) -> String {
    let resp = ureq::get(&format!("http://127.0.0.1:{}/api/ping", port))
        .timeout(std::time::Duration::from_millis(400))
        .call();
    match resp
        .ok()
        .and_then(|r| r.into_string().ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    {
        Some(v) if v["app"] == "jazyk-gui" => {
            let root = v["root"].as_str().unwrap_or("?");
            if root == our_root.to_string_lossy() {
                "another jazyk gui already serves this project there".to_string()
            } else {
                format!("a jazyk gui serving {}", root)
            }
        }
        _ => "another process".to_string(),
    }
}

pub const DEFAULT_GUI_URL: &str = "https://jazyk.dev";

// The page to open: --gui-url, then JAZYK_GUI_URL, then jazyk.dev. A trailing slash
// is dropped so the connect route appends cleanly.
pub fn gui_url(flag: Option<&str>, env: Option<&str>) -> String {
    let url = flag
        .map(str::to_string)
        .or_else(|| env.map(str::to_string))
        .unwrap_or_else(|| DEFAULT_GUI_URL.to_string());
    url.trim_end_matches('/').to_string()
}

// The origin of a URL (`scheme://host[:port]`): the one the CORS layer admits.
pub fn origin_of(url: &str) -> String {
    let (scheme, rest) = match url.split_once("://") {
        Some(x) => x,
        None => return url.trim_end_matches('/').to_string(),
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{}://{}", scheme, host)
}

// The address the browser opens: the page's connect route with the port and, unless
// --no-token, the token (docs/frontends/gui.md#connecting-to-a-local-jazyk).
pub fn connect_url(gui_url: &str, port: u16, token: Option<&str>) -> String {
    match token {
        Some(t) => format!("{}/#/connect?port={}&token={}", gui_url, port, t),
        None => format!("{}/#/connect?port={}", gui_url, port),
    }
}

pub fn run(proj: Project, llm: Llm, _out: PathBuf, gopts: GuiOptions) -> i32 {
    if std::env::var("JAZYK_CHAT_SETUP").as_deref() == Ok("cloud-direct") {
        return crate::chat_provider::cloud_login();
    }
    let proj = crate::document_sets::Workspace::load(&proj.root)
        .map(|w| w.files_project())
        .unwrap_or(proj);
    let out = proj.root.join(".jazyk");
    let gs = GenSettings::resolve(&proj);
    let page = gui_url(
        gopts.gui_url.as_deref(),
        std::env::var("JAZYK_GUI_URL").ok().as_deref(),
    );
    let token = if gopts.no_token {
        None
    } else {
        match state::mint_token() {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("jazyk: gui: {}", e);
                return 1;
            }
        }
    };
    let st = Arc::new(AppState {
        agent_choices: Arc::new(agents::Choices::default()),
        agent_selection: None,
        root: proj.root.clone(),
        proj: std::sync::RwLock::new(proj),
        llm: std::sync::RwLock::new(llm),
        out,
        gs: std::sync::RwLock::new(gs),
        cli_opts: gopts.cli_opts.clone(),
        token,
        gui_origin: origin_of(&page),
        dev: gopts.dev,
        shutdown: Arc::new(tokio::sync::Notify::new()),
        events: events::EventHub::new(),
        last_pending: Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
        jobs: Arc::new(jobs::JobManager::new()),
        chat: Arc::new(chat::ChatManager::default()),
        board: Arc::new(events::BoardCoalescer::default()),
        backoff: Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
    });
    // --watch is a mode change, recorded where every worker reads it.
    if gopts.watch {
        if let Ok(w) = crate::document_sets::Workspace::load(&st.root) {
            for set in w.sets {
                if let Ok(scope) = st.scoped(Some(&set.id)) {
                    let mut c = scope.control();
                    c.compile = "auto".into();
                    c.save(&scope.out);
                }
            }
        }
    }
    jobs::sweep_traces(&st.out);
    product::record_opened(&st.root);
    let worker = jobs::spawn_worker(st.clone());

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("jazyk: gui: cannot start runtime: {}", e);
            return 1;
        }
    };
    rt.block_on(async move {
        if std::env::var_os("JAZYK_CHAT_SETUP").is_some() {
            let shutdown = st.shutdown.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                shutdown.notify_one();
            });
        }
        let listener = match server::bind(gopts.port).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("jazyk: gui: {}", e);
                return 1;
            }
        };
        if std::env::var_os("JAZYK_CHAT_SETUP").is_none() {
            events::spawn_store_watcher(st.clone());
            events::spawn_docs_watcher(st.clone());
            events::spawn_control_watcher(st.clone());
        }
        let addr = listener.local_addr().expect("listener addr");
        // Fell back off the busy default port: say who owns it, so a stale tab or
        // bookmark on the default port is explainable at a glance.
        if gopts.port.is_none() && addr.port() != server::DEFAULT_PORT {
            let root = st.proj().root.clone();
            let occupant =
                tokio::task::spawn_blocking(move || probe_occupant(server::DEFAULT_PORT, &root))
                    .await
                    .unwrap_or_default();
            eprintln!(
                "jazyk: gui: port {} is busy: {}",
                server::DEFAULT_PORT,
                occupant
            );
        }
        let url = if std::env::var_os("JAZYK_CHAT_SETUP_READY").is_some() {
            format!(
                "https://jazyk.dev/account/endpoint-setup#port={}&token={}",
                addr.port(),
                chat_setup::nonce(&st)
            )
        } else {
            connect_url(&page, addr.port(), st.token.as_deref())
        };
        if let Err(e) = crate::chat_provider::ready(&url) {
            eprintln!("setup handoff failed: {e}");
            return 1;
        }
        println!(
            "jazyk: gui serving {} on 127.0.0.1:{} at {}",
            st.proj().root.display(),
            addr.port(),
            url
        );
        if !gopts.no_open {
            if let Err(e) = open::that_detached(&url) {
                eprintln!(
                    "jazyk: gui: cannot open browser: {} (open {} yourself)",
                    e, url
                );
            }
        }
        let code = match server::serve(listener, st.clone()).await {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("jazyk: gui: {}", e);
                1
            }
        };
        // Let a cancelled job reach a boundary and release the store lock before exit,
        // but never hang shutdown on a slow LLM call: the lock is only held during the
        // brief commit, so a bounded wait covers the risky window.
        st.jobs.cancel_running();
        st.jobs.stop();
        let join = tokio::task::spawn_blocking(move || {
            let _ = worker.join();
        });
        if tokio::time::timeout(std::time::Duration::from_secs(10), join)
            .await
            .is_err()
        {
            eprintln!("jazyk: gui: a job is still finishing its current step; exiting anyway");
        }
        code
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_the_flag_then_the_env_then_jazyk_dev() {
        assert_eq!(gui_url(None, None), "https://jazyk.dev");
        assert_eq!(
            gui_url(None, Some("http://localhost:5173/")),
            "http://localhost:5173"
        );
        assert_eq!(
            gui_url(Some("https://fork.example/app/"), Some("x")),
            "https://fork.example/app"
        );
    }

    #[test]
    fn the_admitted_origin_is_the_page_url_without_its_path() {
        assert_eq!(origin_of("https://jazyk.dev"), "https://jazyk.dev");
        assert_eq!(
            origin_of("https://fork.example/app"),
            "https://fork.example"
        );
        assert_eq!(
            origin_of("http://localhost:5173/x?y#z"),
            "http://localhost:5173"
        );
    }

    #[test]
    fn the_opened_address_is_the_connect_route_with_port_and_token() {
        assert_eq!(
            connect_url("https://jazyk.dev", 4680, Some("abc")),
            "https://jazyk.dev/#/connect?port=4680&token=abc"
        );
        assert_eq!(
            connect_url("http://localhost:5173", 4681, None),
            "http://localhost:5173/#/connect?port=4681"
        );
    }
}
