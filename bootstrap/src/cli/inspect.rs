// Inspection commands: `status`, `preview`, `explain`, `ripple`, `context`, `viewer`,
// and `query`. Mirrors docs/frontends/cli.md#jazyk-status.
use super::trace::{counted, severities};
use super::{resolve, Options};
use crate::context;
use crate::project::{self, Project};
use crate::reconcile;
use crate::store::Store;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

// status.yaml and the board: the store version, the last verdict with its counts,
// the live board counts, coverage, diagnostics, the last build's cost, and the
// unclaimed report. Mirrors docs/frontends/cli.md#jazyk-status.
pub fn run_status(opts: &Options) -> i32 {
    // No set: the aggregate read over every set, as text unless JSON is asked for.
    // Mirrors docs/frontends/cli.md#jazyk-status.
    if opts.set.is_none() {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let root = project::find_root(&cwd).unwrap_or(cwd);
        return match crate::document_sets::Workspace::load(&root) {
            Ok(workspace) => {
                let (mut summary, meters) =
                    beside_meters(&root, None, None, || workspace.summary());
                if opts.json || opts.costs {
                    if !meters.is_null() {
                        summary["meters"] = meters;
                    }
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).unwrap_or_default()
                    );
                    return 0;
                }
                print!(
                    "{}{}",
                    render_sets_overview(&summary),
                    render_meters(&meters)
                );
                // The last line names where this project's logs live
                // (docs/frontends/cli.md#jazyk-status).
                println!("logs: {}", crate::layout::log_dir_for_root(&root).display());
                // A set holding a newer store is not a working set
                // (docs/compiler/graph.md#store-version).
                let newer = summary["sets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|s| s["state"] == "store-newer");
                i32::from(newer)
            }
            Err((_, e)) => {
                eprintln!("jazyk: {}", e);
                2
            }
        };
    }

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (proj, _llm, out) = resolve(&[], opts);
    if let Some(why) = crate::store::newer_store(&out) {
        println!("{}: {}", proj.set_name.as_deref().unwrap_or("store"), why);
        return 1;
    }
    // Outside a project the store is the ad hoc one at the working directory: say
    // so, because every other line would otherwise read as a project's.
    if project::find_root(&cwd).is_none() {
        eprintln!(
            "jazyk: no jazyk.toml above {}; reading the ad hoc store at {} (`jazyk init` starts a project here)",
            cwd.display(),
            out.display()
        );
    }
    if opts.costs {
        let report = crate::costs::report_at(&out);
        if opts.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
        } else {
            print!("{}", crate::costs::render(&report));
        }
        return 0;
    }
    let (mut report, meters) =
        beside_meters(&proj.root, Some(&proj), proj.set_id.as_deref(), || {
            status_report(&proj, &out)
        });
    report["meters"] = meters;
    if opts.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        print!("{}", render_status(&report));
        println!("logs: {}", crate::layout::project_log_dir(&out).display());
    }
    0
}

// The meters of a project or of one set, read while `other` reads the board: both take
// seconds on a large graph. Null when no set selects a document.
fn beside_meters<T>(
    root: &Path,
    project: Option<&Project>,
    set: Option<&str>,
    other: impl FnOnce() -> T,
) -> (T, serde_json::Value) {
    std::thread::scope(|threads| {
        let meters = threads.spawn(|| {
            let at = crate::trace::At {
                root,
                project,
                set,
                base: None,
                looks: false,
            };
            match crate::trace::meters(&at) {
                Ok(v) => v,
                Err(e) => {
                    if e.rule != "no-document-set" {
                        eprintln!("jazyk: {}", e.message);
                    }
                    serde_json::Value::Null
                }
            }
        });
        (other(), meters.join().unwrap_or_default())
    })
}

// How far each part of the project is, one line each. A line with nothing to count is
// left out. Mirrors docs/frontends/cli.md#meters.
pub(crate) fn render_meters(m: &serde_json::Value) -> String {
    if m.is_null() {
        return String::new();
    }
    let of = |part: &str, name: &str| m[part][name].as_u64().unwrap_or(0);
    let mut out = format!(
        "extraction: {}% ({} of {})\n",
        of("extraction", "percent"),
        of("extraction", "covered"),
        counted(of("extraction", "total"), "section"),
    );
    let mut line = |name: &str, parts: Vec<String>| {
        let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        if !parts.is_empty() {
            out.push_str(&format!("{name}: {}\n", parts.join(", ")));
        }
    };
    let some = |n: u64, text: String| if n > 0 { text } else { String::new() };
    let plain = |part: &str, name: &str, what: &str| {
        let n = of(part, name);
        some(n, format!("{n} {what}"))
    };
    line(
        "links",
        vec![
            plain("links", "current", "current"),
            plain("links", "review", "to review"),
            plain("links", "broken", "broken"),
            plain("links", "suggested", "on a suggestion"),
        ],
    );
    let owed = of("backlog", "judgment") + of("backlog", "restructuring");
    let and = if owed > 0 { "and " } else { "" };
    let optional = plain("backlog", "optional", "optional");
    line(
        "backlog",
        vec![
            plain("backlog", "judgment", "to judge"),
            plain("backlog", "restructuring", "to restructure"),
            some(of("backlog", "optional"), format!("{and}{optional}")),
        ],
    );
    let documents = of("person", "documents");
    let proposals = counted(of("person", "proposals"), "proposal");
    line(
        "waits on a person",
        vec![
            some(
                of("person", "proposals"),
                if documents > 0 {
                    format!("{proposals} in {}", counted(documents, "document"))
                } else {
                    proposals
                },
            ),
            some(
                of("person", "questions"),
                counted(of("person", "questions"), "question"),
            ),
            some(
                of("person", "suggestions"),
                counted(of("person", "suggestions"), "suggestion"),
            ),
        ],
    );
    let open = severities(&m["followUps"]);
    if !open.is_empty() {
        line(
            "follow-ups",
            vec![format!("{open} (`jazyk follow-ups --all`)")],
        );
    }
    out
}

// The aggregate status: one line per document set from the sets summary, then its
// selection warnings. Mirrors docs/frontends/cli.md#jazyk-status.
pub(crate) fn render_sets_overview(summary: &serde_json::Value) -> String {
    let sets = summary["sets"].as_array().cloned().unwrap_or_default();
    if sets.is_empty() {
        return "no document sets yet; `jazyk sets add NAME --docs GLOB` creates one\n".into();
    }
    let mut out = String::new();
    for set in &sets {
        if set["state"] == "store-newer" {
            out.push_str(&format!(
                "{}: {}\n",
                set["name"].as_str().unwrap_or("?"),
                set["error"].as_str().unwrap_or("store-newer")
            ));
            continue;
        }
        let verdict = set["verdict"]["state"].as_str().unwrap_or_default();
        let state = if verdict.is_empty() && set["hasGraph"] == true {
            "holds a graph, no build here yet".to_string()
        } else if verdict.is_empty() {
            "not compiled (optional: `jazyk compile` starts model sessions)".to_string()
        } else {
            format!(
                "{}, local generation {}, verdict {verdict}",
                set["state"].as_str().unwrap_or("?"),
                set["generation"].as_u64().unwrap_or(0),
            )
        };
        let n = |k: &str| set["counts"][k].as_u64().unwrap_or(0);
        let counts: Vec<String> = [
            (n("unread"), "to compile"),
            (n("backlog_ready"), "ready"),
            // The backlog counts the parked ones too.
            (
                n("backlog").saturating_sub(n("backlog_ready") + n("parked")),
                "waiting",
            ),
            (n("gated"), "on request (`jazyk release generate`)"),
            (n("blocked").saturating_sub(n("gated")), "for a person"),
            (n("parked"), "parked"),
            (n("failed"), "failed"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        out.push_str(&format!(
            "{}: {state}{}{}\n",
            set["name"].as_str().unwrap_or("?"),
            if counts.is_empty() { "" } else { "; " },
            counts.join(", "),
        ));
        for w in set["warnings"].as_array().into_iter().flatten() {
            out.push_str(&format!("  warning: {}\n", w.as_str().unwrap_or("")));
        }
    }
    out
}

// Interaction coverage is evidence on requirements, independent of ledger coverage.
fn entities_without_interaction_evidence(store: &Store) -> usize {
    let named: HashSet<&str> = store
        .graph
        .requirements
        .values()
        .filter(|requirement| !requirement.edges.is_empty() || requirement.transition.is_some())
        .flat_map(|requirement| requirement.entities.iter().map(String::as_str))
        .collect();
    store
        .graph
        .entities
        .keys()
        .filter(|id| !named.contains(id.as_str()))
        .count()
}

// The board previews pending documents on the same committed graph that supplies
// the report's coverage, diagnostics, and generation.
pub(super) fn status_report(proj: &Project, out: &Path) -> serde_json::Value {
    let (board, (mut report, first_build)) =
        crate::board::Board::compute_with_committed(proj, out, |store, _, _| {
            (
                committed_status(proj, store),
                store.status.verdict.state.is_empty() && !store.graph.holds_facts(),
            )
        });
    add_status_board(&mut report, &board, first_build);
    report
}

pub(super) fn committed_status(proj: &Project, store: &Store) -> serde_json::Value {
    use serde_json::json;
    let s = &store.status;
    let (covered, total) = crate::goals::extracted(store);
    let pct = (covered * 100).checked_div(total).unwrap_or(100);
    let mut by_sev: std::collections::BTreeMap<&str, usize> = Default::default();
    for d in store.graph.diagnostics.values() {
        if d.lifecycle == "open" && d.triage.as_deref() != Some("suppressed") {
            *by_sev.entry(d.severity.as_str()).or_default() += 1;
        }
    }
    let shape = reconcile::shape(store);
    // The last build's cost, with the biggest goal kind's share beside the totals.
    let c = &s.costs;
    let cost = if c.sessions > 0 || c.tokens > 0 {
        let top = c
            .by_kind
            .iter()
            .max_by_key(|(_, l)| (l.tokens, l.sessions))
            .map(|(kind, l)| {
                let share = (l.tokens * 100)
                    .checked_div(c.tokens)
                    .unwrap_or_else(|| l.sessions * 100 / c.sessions.max(1));
                json!({"kind": kind, "share": share})
            });
        json!({
            "sessions": c.sessions,
            "unmeasured": c.unmeasured,
            "tokens": c.tokens,
            "top": top,
            "model": c.main_model(),
        })
    } else {
        serde_json::Value::Null
    };
    // The unattached remainder, summed over the ledger: generated mass no
    // requirement claims. Mirrors docs/consumers/gen.md#the-unattached-remainder.
    let ledger = crate::gen::Ledger::load(&store.out);
    let measured: Vec<(&String, &crate::gen::Unattached)> = ledger
        .entities
        .iter()
        .filter_map(|(slug, e)| e.unattached.as_ref().map(|u| (slug, u)))
        .collect();
    let (ufiles, ulines) = measured
        .iter()
        .fold((0u64, 0u64), |(f, l), (_, u)| (f + u.files, l + u.lines));
    let unattached = if ufiles > 0 || ulines > 0 {
        let worst = measured
            .iter()
            .max_by(|a, b| {
                a.1.ratio
                    .partial_cmp(&b.1.ratio)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        json!({"files": ufiles, "lines": ulines, "worst": {"entity": worst.0, "ratio": worst.1.ratio}})
    } else {
        serde_json::Value::Null
    };
    // The unclaimed report: deliverable files no binding names, the decompilation
    // worklist. Mirrors docs/consumers/bind.md#the-unclaimed-report.
    let gs = crate::gen::GenSettings::resolve(proj);
    let unclaimed = crate::bind::unclaimed(proj, store, &gs);
    // The medium warning: the ledger's toolchain and the recorded run commands
    // disagree. Mirrors docs/consumers/gen.md#the-medium-is-decided-once-before-anything-is-generated.
    let medium = crate::gen::medium_divergence(&ledger);
    json!({
        "root": proj.root.display().to_string(),
        "out": store.out.display().to_string(),
        "version": s.version,
        "generation": s.generation,
        "verdict": s.verdict.to_string(),
        "runs": crate::control::runs(&store.out),
        "board": null,
        "coverage": {"percent": pct, "covered": covered, "total": total},
        "entitiesWithoutInteractionEvidence": entities_without_interaction_evidence(store),
        "diagnostics": by_sev,
        "proposals": store.pending_proposals(),
        "medium": medium,
        "shape": {"perDepth": shape.per_depth, "bands": shape.bands, "line": shape_line(store)},
        "cost": cost,
        "unattached": unattached,
        "unclaimed": unclaimed,
        "next": null,
    })
}

fn add_status_board(
    report: &mut serde_json::Value,
    board: &crate::board::Board,
    first_build: bool,
) {
    use serde_json::json;
    let counts = board.counts();
    let open_of = |class: &str| {
        let open = board.goals.iter().filter(|g| {
            matches!(
                g.state,
                crate::model::GoalState::Open | crate::model::GoalState::Parked
            ) && g.mandatory
                && g.class == class
        });
        open.count()
    };
    // What moves the board from here, one line per owed action, the human's first.
    let human: Vec<&crate::model::Goal> = board
        .goals
        .iter()
        .filter(|g| {
            matches!(g.state, crate::model::GoalState::Blocked { .. })
                && crate::goals::blocked_on_human(&g.kind)
        })
        .collect();
    let failed: Vec<&crate::model::Goal> = board
        .goals
        .iter()
        .filter(|g| matches!(g.state, crate::model::GoalState::Failed { .. }))
        .collect();
    let mut next: Vec<String> = Vec::new();
    // No verdict on record and no graph: nobody compiled this set yet.
    if first_build {
        next.push("`jazyk compile` runs the first build".to_string());
    }
    if let Some(g) = human.first() {
        next.push(format!(
            "{} goal(s) wait on a human: `jazyk answer {}` lists the options",
            human.len(),
            g.id
        ));
    }
    if counts.ready > 0 {
        let ledger_ready = board.ready_of(&crate::board::LEDGER_KINDS);
        let compile_ready = counts.ready.saturating_sub(ledger_ready);
        if compile_ready > 0 {
            next.push(format!(
                "{} goal(s) ready: `jazyk compile` runs them (`jazyk preview` shows the first prompt)",
                compile_ready
            ));
        }
        if ledger_ready > 0 {
            next.push(format!(
                "{} bind, generate, or verify goal(s) ready: `jazyk gen` binds and generates, `jazyk test` verifies",
                ledger_ready
            ));
        }
    }
    if counts.gated > 0 {
        next.push(format!(
            "{} criteria, bind, or generate goal(s) await a generate release: `jazyk release generate` approves them (or `jazyk gen`)",
            counts.gated
        ));
    }
    if let Some(g) = failed.first() {
        next.push(format!(
            "{} failed goal(s): `jazyk explain {}` shows the reason",
            failed.len(),
            g.id
        ));
    }
    if next.is_empty() {
        if board.open_goals().is_empty() {
            next.push("nothing to do; the graph reflects the docs".to_string());
        } else {
            next.push(
                "no goal is ready; `jazyk explain` says what each open goal waits for".to_string(),
            );
        }
    }
    report["board"] = json!({
        "open": counts.open,
        "compile": open_of("compile"),
        "gc": open_of("gc"),
        "blocked": counts.blocked,
        "parked": counts.parked,
        "failed": counts.failed,
        "optional": counts.optional,
        "ready": counts.ready,
        "gated": counts.gated,
        "unread": counts.unread,
        "waiting": board.waiting.len(),
    });
    report["next"] = json!(next);
}

// The text form of the status report, one line per field in the documented order.
pub(crate) fn render_status(r: &serde_json::Value) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "store: version {}, local generation {}\n",
        r["version"], r["generation"]
    ));
    s.push_str(&format!(
        "verdict: {}\n",
        r["verdict"].as_str().unwrap_or("")
    ));
    // One line per running build (docs/frontends/cli.md#jazyk-status).
    for run in r["runs"].as_array().into_iter().flatten() {
        let in_flight: Vec<&str> = run["inFlight"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| b["id"].as_str())
            .collect();
        s.push_str(&format!(
            "running: {} {}, {} session(s), in flight: {}, {} parked\n",
            run["command"].as_str().unwrap_or("build"),
            run["run"].as_str().unwrap_or(""),
            run["sessions"],
            if in_flight.is_empty() {
                "none".to_string()
            } else {
                in_flight.join(", ")
            },
            run["parked"].as_array().map_or(0, |p| p.len()),
        ));
    }
    let b = &r["board"];
    s.push_str(&format!(
        "board: {} open ({} compile, {} gc), {} blocked, {} parked, {} failed, {} optional{}\n",
        b["open"],
        b["compile"],
        b["gc"],
        b["blocked"],
        b["parked"],
        b["failed"],
        b["optional"],
        match b["waiting"].as_u64().unwrap_or(0) {
            0 => String::new(),
            n => format!(", {} pair(s) waiting under the cap", n),
        }
    ));
    s.push_str(&render_meters(&r["meters"]));
    s.push_str(&format!(
        "entities with no interaction evidence: {}\n",
        r["entitiesWithoutInteractionEvidence"]
    ));
    let diags = r["diagnostics"].as_object();
    s.push_str(&format!(
        "diagnostics: {}\n",
        match diags {
            Some(m) if !m.is_empty() => m
                .iter()
                .map(|(k, v)| {
                    let n = v.as_u64().unwrap_or(0);
                    format!("{} {}{}", n, k, if n == 1 { "" } else { "s" })
                })
                .collect::<Vec<_>>()
                .join(", "),
            _ => "none".to_string(),
        }
    ));
    if let Some(m) = r["medium"].as_str() {
        s.push_str(&format!("medium: {}\n", m));
    }
    s.push_str(&format!("{}\n", r["shape"]["line"].as_str().unwrap_or("")));
    let cost = &r["cost"];
    if cost.is_object() {
        let n = |key: &str| cost[key].as_u64().unwrap_or(0);
        let unmeasured = match n("unmeasured") {
            0 => String::new(),
            unmeasured => format!(" ({unmeasured} unmeasured)"),
        };
        // No figure from any session is an unknown spend, never a free one.
        let tokens = match n("tokens") {
            0 if n("unmeasured") > 0 => "tokens unknown".to_string(),
            tokens => format!("{} tokens", crate::costs::short(tokens)),
        };
        let sessions = match n("sessions") {
            1 => "1 session".to_string(),
            sessions => format!("{sessions} sessions"),
        };
        let mut line = format!("cost: {sessions}{unmeasured}, {tokens}");
        if let Some(top) = cost["top"].as_object() {
            if top["share"].as_u64().unwrap_or(0) > 0 {
                line.push_str(&format!(
                    " ({}% {})",
                    top["share"],
                    top["kind"].as_str().unwrap_or("")
                ));
            }
        }
        if let Some(model) = cost["model"].as_str() {
            line.push_str(&format!(", {model}"));
        }
        s.push_str(&line);
        s.push('\n');
    }
    if let Some(u) = r["unattached"].as_object() {
        s.push_str(&format!(
            "unattached: {} file(s), {} line(s) (worst {} at {:.2})\n",
            u["files"],
            u["lines"],
            u["worst"]["entity"].as_str().unwrap_or(""),
            u["worst"]["ratio"].as_f64().unwrap_or(0.0)
        ));
    }
    let un: Vec<&str> = r["unclaimed"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    if !un.is_empty() {
        s.push_str(&format!(
            "unclaimed: {} file(s) no binding names (`jazyk decompile` drafts docs for them)\n",
            un.len()
        ));
        for f in un.iter().take(8) {
            s.push_str(&format!("  - {}\n", f));
        }
        if un.len() > 8 {
            s.push_str(&format!("  ... and {} more\n", un.len() - 8));
        }
    }
    if let Some(next) = r["next"].as_array() {
        for n in next.iter().filter_map(|v| v.as_str()) {
            s.push_str(&format!("next: {}\n", n));
        }
    }
    s
}

// The shape line: the entity count per depth of the containment tree (the parentless
// entities at depth 1), then the fan-out histogram, how many levels hold how many
// direct children, banded against the `children-per-entity` registry values: at or
// under soft, over soft and at or under hard, over hard. An empty tree prints `0`.
// Mirrors docs/frontends/cli.md#jazyk-status.
pub fn shape_line(store: &Store) -> String {
    let shape = reconcile::shape(store);
    let depths = if shape.per_depth.is_empty() {
        "0".to_string()
    } else {
        shape
            .per_depth
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let (soft, hard) = crate::limits::limit(crate::limits::CHILDREN_PER_ENTITY)
        .map(|l| (l.soft, l.hard))
        .unwrap_or((0, 0));
    format!(
        "shape: {} nodes per depth; fan-out 2-{}: {}, {}-{}: {}, over {}: {}",
        depths,
        soft,
        shape.bands[0],
        soft + 1,
        hard,
        shape.bands[1],
        hard,
        shape.bands[2]
    )
}

// The next session's prompt, exactly as the model would receive it. With a goal or a
// target, the batch that goal would join; a goal that is not ready renders behind a
// `not ready:` line; blocked-on-human kinds print what the human owes instead.
// Mirrors docs/frontends/cli.md#jazyk-preview.
pub fn run_preview(args: &[String], opts: &Options) -> i32 {
    let (proj, _llm, out) = resolve(&[], opts);
    let (store, control, board) = board_from_disk(&proj, &out);
    let target = args.first().map(String::as_str).unwrap_or("").trim();
    match preview_text(&store, &control, &board, target, &proj.linting) {
        Ok(text) => {
            print!("{}", text);
            0
        }
        Err(text) => {
            // What the human owes prints on stdout (it is the answer); a reason
            // nothing rendered prints on stderr.
            if text.starts_with("jazyk:") {
                eprintln!("{}", text);
            } else {
                print!("{}", text);
            }
            1
        }
    }
}

// The store read against the documents on disk, the control plane, and the board derived
// from them: what `preview` and `explain` read. Nothing is written.
pub(super) fn board_from_disk(
    proj: &Project,
    out: &std::path::Path,
) -> (Store, crate::control::Control, crate::board::Board) {
    let mut store = Store::load(out);
    let (parsed, _) = reconcile::parse_all(proj);
    store.sync_docs_in_memory(&parsed);
    let control = crate::control::Control::load(proj, out);
    let board = crate::board::Board::derive(&store, proj, &control);
    (store, control, board)
}

// The prompt a batch receives, assembled the way the runner, the MCP serving, and
// the GUI assemble it: the project block carries the mode the control plane holds
// and the batch id the board minted, so the protocol line names the batch
// `begin_goals` will accept. Mirrors docs/frontends/cli.md#jazyk-preview.
fn batch_prompt(
    store: &Store,
    control: &crate::control::Control,
    goals: &[crate::model::Goal],
    batch_id: &str,
    lint: &crate::project::Linting,
) -> String {
    let (loaded, skills) = crate::session::initial_loaded(store, goals);
    let mut pb =
        crate::session::ProjectBlock::compute(store, goals, &control.compile).with_lint(lint);
    pb.batch = batch_id.to_string();
    crate::session::session_prompt(store, goals, &loaded, &skills, &pb)
}

// The text `jazyk preview` prints: Ok with a rendered prompt (exit 0), Err with the
// human path or the reason nothing rendered (exit 1).
pub(crate) fn preview_text(
    store: &Store,
    control: &crate::control::Control,
    board: &crate::board::Board,
    target: &str,
    lint: &crate::project::Linting,
) -> Result<String, String> {
    if target.is_empty() {
        // The batch the scheduler would claim next.
        let Some(batch) = board.batches.first() else {
            return Err(if board.open_goals().is_empty() {
                format!(
                    "jazyk: nothing to preview; the board is empty ({})",
                    board.verdict()
                )
            } else {
                "jazyk: no ready batch; `jazyk explain` says what every open goal waits for"
                    .to_string()
            });
        };
        return Ok(batch_prompt(
            store,
            control,
            &batch_goals(board, batch),
            &batch.id,
            lint,
        ));
    }
    // A batch id, as the board lists them.
    if let Some(batch) = board.batches.iter().find(|b| b.id == target) {
        return Ok(batch_prompt(
            store,
            control,
            &batch_goals(board, batch),
            &batch.id,
            lint,
        ));
    }
    // A goal id, or a target with goals on it: a node id, a section reference, or a
    // document path (whose goals sit on its sections).
    let goal = board.goal(target).cloned().or_else(|| {
        let doc_prefix = (!target.contains('#')).then(|| format!("{}#", target));
        let on_target: Vec<&crate::model::Goal> = board
            .goals
            .iter()
            .filter(|g| {
                g.target == target
                    || doc_prefix
                        .as_ref()
                        .is_some_and(|p| g.target.starts_with(p.as_str()))
            })
            .collect();
        on_target
            .iter()
            .find(|g| board.is_ready(&g.id))
            .or_else(|| on_target.first())
            .map(|g| (*g).clone())
    });
    let Some(goal) = goal else {
        // A pair the degree cap holds back has no session yet; say so instead of
        // a prompt. Mirrors docs/frontends/cli.md#jazyk-explain.
        if let Some(w) = board.waiting_pair(target) {
            return Err(format!(
                "jazyk: g:rejudge-pair:{} waits under the cap (score {}; {} hold(s) {} open pairs); no session runs for it until a slot frees",
                w.target,
                w.score,
                w.full.join(" and "),
                crate::limits::PAIRS_PER_REQUIREMENT_CAP
            ));
        }
        return Err(format!(
            "jazyk: no goal on `{}`; `jazyk explain` lists the board, `jazyk explain {}` what a change there would open",
            target, target
        ));
    };
    // ratify and answer have no session: print the human path instead of a prompt.
    if crate::goals::blocked_on_human(&goal.kind) {
        let mut s = format!(
            "{} is blocked on a human; no session runs for it\n",
            goal.id
        );
        s.push_str(&format!(
            "  owed: {}\n",
            crate::session::gate_line(&goal.kind)
        ));
        s.push_str(&format!(
            "  change: {}\n",
            crate::session::change_line(&goal)
        ));
        for h in &goal.hints {
            s.push_str(&format!("  hint: {}\n", h));
        }
        s.push_str(&format!(
            "  next: `jazyk answer {}` lists the options\n",
            goal.id
        ));
        return Err(s);
    }
    // The batch the goal joins; a goal in no scheduled batch renders alone, behind
    // the readiness reason, under a placeholder id the scheduler has not minted.
    if let Some(batch) = board
        .batches
        .iter()
        .find(|b| b.goals.iter().any(|id| id == &goal.id))
    {
        return Ok(batch_prompt(
            store,
            control,
            &batch_goals(board, batch),
            &batch.id,
            lint,
        ));
    }
    let reason = match board.readiness.get(&goal.id) {
        Some(crate::goals::Ready::Blocked(r)) => r.clone(),
        _ if board.gated.contains(&goal.id) => {
            "gated, awaiting release (`jazyk release generate`, or the GUI)".to_string()
        }
        _ => match board.open_by.get(&goal.id) {
            Some(w) => format!("open by {}", w.join(", ")),
            None => "not scheduled in a ready batch".to_string(),
        },
    };
    let placeholder = format!("b{}-?", store.status.generation);
    Ok(format!(
        "not ready: {} (the batch id {} below is a placeholder until the scheduler forms its batch)\n{}",
        reason,
        placeholder,
        batch_prompt(
            store,
            control,
            std::slice::from_ref(&goal),
            &placeholder,
            lint
        )
    ))
}

fn batch_goals(
    board: &crate::board::Board,
    batch: &crate::board::Batch,
) -> Vec<crate::model::Goal> {
    batch
        .goals
        .iter()
        .filter_map(|id| board.goal(id))
        .cloned()
        .collect()
}

// Why a goal exists, what a change to a target would open, or the whole board.
// Mirrors docs/frontends/cli.md#jazyk-explain.
pub fn run_explain(args: &[String], opts: &Options) -> i32 {
    let (proj, _llm, out) = resolve(&[], opts);
    let (store, _control, board) = board_from_disk(&proj, &out);
    let target = args.first().map(String::as_str).unwrap_or("").trim();
    if target.is_empty() {
        println!("{}", board.summary_line());
        let rendered = board.render();
        if rendered.is_empty() {
            println!("verdict: {}", board.verdict());
        } else {
            println!("{}", rendered);
        }
        return 0;
    }
    match board.explain(&store, target) {
        Some(s) => {
            print!("{}", s);
            0
        }
        None => {
            eprintln!(
                "jazyk: `{}` names no goal and no known target; a goal is g:<kind>:<target>, a target is a node id (ent:..., req:..., view:...), a section reference (doc.md#/ref), or a document path",
                target
            );
            1
        }
    }
}

// The ripple DAG rooted at a change, rendered from the journal.
// Mirrors docs/frontends/cli.md#jazyk-ripple.
pub fn run_ripple(args: &[String], opts: &Options) -> i32 {
    let (_proj, _llm, out) = resolve(&[], opts);
    let store = Store::load(&out);
    match ripple_text_for(&store, args.first().map(String::as_str), opts.back) {
        Ok(text) => {
            print!("{}", text);
            0
        }
        Err(e) => {
            eprintln!("jazyk: {}", e);
            1
        }
    }
}

// The rendered ripple for a root; without one, the last build (the journal from just
// after the previous build's checks entry), so a bare `jazyk ripple` is the
// whole-build report.
pub(super) fn ripple_text_for(
    store: &Store,
    root: Option<&str>,
    back: bool,
) -> Result<String, String> {
    let whole_build = root.is_none();
    let root = match root {
        Some(r) => r.to_string(),
        None => {
            let entries = crate::goals::read_journal(&store.out);
            if entries.is_empty() {
                return Err("nothing to walk; the journal is empty".to_string());
            }
            let start = match entries.iter().rposition(|e| e.kind == "checks") {
                Some(i) => entries[..i]
                    .iter()
                    .rposition(|e| e.kind == "checks")
                    .map(|p| p + 1)
                    .unwrap_or(0),
                None => 0,
            };
            format!("g{}", entries[start].generation)
        }
    };
    match crate::reconcile::ripple(store, &root, back) {
        Some(tree) => {
            let mut text = crate::reconcile::render_ripple(&tree);
            if whole_build {
                text.push_str(&format!(
                    "entities with no interaction evidence: {}\n",
                    entities_without_interaction_evidence(store)
                ));
            }
            Ok(text)
        }
        None => Err(format!(
            "nothing to walk from `{}`; the journal holds no entry touching it",
            root
        )),
    }
}

// `jazyk context <target>`: exactly what `load` renders, then the status block.
// `--expand HANDLE` follows the named handles first, as `expand` would.
// Mirrors docs/frontends/cli.md#jazyk-context.
pub fn run_context(opts: &Options, target: &str) -> i32 {
    let (_proj, _llm, out) = resolve(&[], opts);
    let store = Store::load(&out);
    let depth = opts.depth.unwrap_or(1);
    match context::cli_context(&store, target, depth, &opts.expand) {
        Ok(s) => {
            println!("{}", s);
            0
        }
        Err(e) => {
            eprintln!("jazyk: {}", e);
            1
        }
    }
}

// Render the graph into one self-contained HTML file. An `--out` value ending in .html
// names the file; anything else is the store's out directory as usual.
pub fn run_viewer(opts: &Options) -> i32 {
    let html_target = opts.out.clone().filter(|o| o.ends_with(".html"));
    let mut store_opts = opts.clone();
    if html_target.is_some() {
        store_opts.out = None;
    }
    let (proj, _llm, out) = resolve(&[], &store_opts);
    let store = Store::load(&out);
    let gs = crate::gen::GenSettings::resolve(&proj);
    let html = crate::viewer::render(&store, &gs);
    let path = html_target
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::layout::derived_dir(&out).join("graph.html"));
    if let Some(parent) = path.parent() {
        crate::vfs::create_dir_all(parent).ok();
    }
    match crate::vfs::write(&path, html) {
        Ok(()) => {
            println!("jazyk: wrote {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("jazyk: write {}: {}", path.display(), e);
            1
        }
    }
}

// The search tool from the terminal: one `id (name): definition` line per match, or
// one JSON object per line under --json. Mirrors docs/frontends/cli.md#jazyk-query.
pub fn run_query(opts: &Options, query: &str) -> i32 {
    if opts.set.is_none() {
        let (project, _, _) = resolve(&[], opts);
        if let Ok(w) = crate::document_sets::Workspace::load(&project.root) {
            if w.sets.len() != 1 {
                let mut code = 0;
                for set in w.sets {
                    let mut local = opts.clone();
                    local.set = Some(set.id);
                    println!("{}", set.name);
                    code = code.max(run_query(&local, query));
                }
                return code;
            }
        }
    }
    let (_proj, _llm, out) = resolve(&[], opts);
    let store = Store::load(&out);
    let hits = store.search(query);
    if hits.is_empty() {
        if !opts.json {
            eprintln!("jazyk: no entity matches `{}`", query);
        }
        return 1;
    }
    for (id, name, def) in hits {
        if opts.json {
            println!(
                "{}",
                serde_json::json!({"id": id, "name": name, "definition": def})
            );
        } else {
            println!("{} ({}): {}", id, name, def);
        }
    }
    0
}
