// Control commands: `release`, `ratify`, `answer`, `monitor`, and `spend`.
// Mirrors docs/frontends/cli.md#jazyk-release.
use super::{resolve, Options};
use crate::project::Project;
use crate::store::Store;
use std::path::Path;

// Record a release for a stage (both when unnamed) without running anything: ask an
// attached agent to compile, approve the generate stage. The scriptable form of the GUI's
// release button. Mirrors docs/frontends/cli.md#jazyk-release.
pub fn run_release(paths: &[String], opts: &Options) -> i32 {
    let stage = paths.first().map(String::as_str);
    if let Some(s) = stage {
        if s != "compile" && s != "generate" {
            eprintln!("jazyk: release takes `compile` or `generate` (or nothing for both)");
            return 2;
        }
    }
    let (proj, _llm, out) = resolve(&[], opts);
    // Mirrors docs/compiler/control-plane.md#modes-and-releases.
    let part = !opts.select.is_empty();
    if part && stage != Some("compile") {
        eprintln!("jazyk: --select goes with `jazyk release compile`");
        return 2;
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let items = match super::build::selection_in(&proj, &cwd, &opts.select) {
        Ok(items) if items.is_empty() && part => {
            eprintln!("jazyk: --select: the change touched no section");
            return 2;
        }
        Ok(items) => items,
        Err(e) => {
            eprintln!("jazyk: --select {e}");
            return 2;
        }
    };
    use crate::selection::{enter, Handle};
    let _selection = part.then(|| enter(Handle::new(Some(items))));
    let before = crate::board::Board::compute(&proj, &out);
    crate::control::release(&proj, &out, stage);
    let board = crate::board::Board::compute(&proj, &out);
    let asked = before.unasked.len().saturating_sub(board.unasked.len());
    let approved = before.gated.len().saturating_sub(board.gated.len());
    let mut did = Vec::new();
    if stage != Some("generate") {
        did.push(format!("{asked} changed section(s) asked for"));
    }
    if stage != Some("compile") {
        did.push(format!("{approved} gated goal(s) approved"));
    }
    let ready_compile = board.ready_of(&crate::board::Board::graph_kinds());
    let ready_bind = board.ready_of(&["bind"]);
    let ready_generate = board.ready_of(&["generate"]);
    println!(
        "jazyk: released {}: {}; ready now: {} compile, {} bind, {} generate",
        stage.unwrap_or("compile and generate"),
        did.join(", "),
        ready_compile,
        ready_bind,
        ready_generate,
    );
    if before.unasked.is_empty() && before.gated.is_empty() {
        println!("jazyk: nothing waited for a release; in auto mode it changes nothing");
    }
    if ready_compile > 0 {
        let run = match part {
            true => "`jazyk compile` with the same --select",
            false => "`jazyk compile`",
        };
        println!("next: {run} runs the compile goals (or an attached worker claims them)");
    }
    if ready_bind + ready_generate > 0 {
        println!("next: `jazyk gen` runs the bind and generate goals");
    } else if board.gated.is_empty() && ready_compile == 0 && !board.open_goals().is_empty() {
        println!("next: no goal is ready yet; `jazyk explain` says what each waits for");
    }
    0
}

// `jazyk ratify`: the sentences proposed for a document, read and answered together.
// Mirrors docs/frontends/cli.md#jazyk-ratify.
pub fn run_ratify(documents: &[String], opts: &Options) -> i32 {
    use crate::ratify::{self, Decision};
    let (proj, _llm, out) = resolve(&[], opts);
    let store = crate::store::Store::load(&out);
    let cwd = std::env::current_dir().unwrap_or_default();
    let named: Vec<String> = documents
        .iter()
        .map(|d| super::trace::from_root(&proj.root, &cwd, d))
        .collect();
    let decision = match (opts.accept, opts.retract) {
        (true, _) => Some(Decision::Accept),
        (_, true) => Some(Decision::Retract),
        _ => None,
    };
    let print = |v: &serde_json::Value, text: String| {
        if opts.json {
            println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
        } else {
            print!("{text}");
        }
    };
    if named.is_empty() {
        let v = ratify::queue_value(&store);
        print(&v, queue_text(&store));
        return 0;
    }
    let mut code = 0;
    let mut replies = Vec::new();
    let mut text = String::new();
    for document in &named {
        let reply = match decision {
            Some(decision) => ratify::answer_document(&proj, &out, document, decision, None),
            None => Ok(ratify::draft_value(&store, document)),
        };
        match reply {
            Ok(v) => {
                let nothing = v["proposals"].as_array().is_some_and(Vec::is_empty);
                if nothing || !v["open"].is_null() {
                    code = 1;
                }
                text.push_str(&match decision {
                    Some(_) => answered_text(&v),
                    None => draft_text(&v),
                });
                replies.push(v);
            }
            Err(e) => {
                eprintln!("jazyk: {e}");
                code = 1;
            }
        }
    }
    print(&serde_json::json!({"documents": replies}), text);
    code
}

fn queue_text(store: &crate::store::Store) -> String {
    let queue = crate::ratify::queue(store);
    if queue.is_empty() {
        return "nothing waits for ratification\n".into();
    }
    let place = |doc: &Option<String>| {
        doc.clone()
            .unwrap_or_else(|| "(no section to go to)".into())
    };
    let width = queue
        .iter()
        .map(|(d, _)| place(d).chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for (doc, list) in &queue {
        let facts: Vec<String> = crate::ratify::facts(list)
            .iter()
            .map(|(kind, n)| format!("{n} {kind}"))
            .collect();
        out.push_str(&format!(
            "{:width$}   {} proposal{} ({})\n",
            place(doc),
            list.len(),
            if list.len() == 1 { "" } else { "s" },
            facts.join(", ")
        ));
        if doc.is_none() {
            for p in list {
                out.push_str(&format!("  jazyk answer {}\n", p.id));
            }
        }
    }
    out
}

fn draft_text(v: &serde_json::Value) -> String {
    let list = v["proposals"].as_array().map_or(&[][..], Vec::as_slice);
    let word = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    if list.is_empty() {
        return format!("{}: no open proposals\n", word(&v["document"]));
    }
    let indented = |text: String| {
        let lines = text
            .lines()
            .map(|l| format!("  {l}").trim_end().to_string());
        lines.collect::<Vec<_>>().join("\n")
    };
    let mut out = String::new();
    for p in list {
        let subjects: Vec<&str> = p["subjects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str())
            .collect();
        out.push_str(&format!(
            "{}  {}  {}{}\n{}\n",
            word(&p["id"]),
            subjects.join(", "),
            word(&p["section"]),
            if p["handling"].is_null() {
                ""
            } else {
                "  (an answer session has it)"
            },
            indented(word(&p["sentence"]))
        ));
        if let Some(old) = p["replaces"].as_str() {
            out.push_str(&format!("  replaces: {}\n", old.trim()));
        }
    }
    out
}

fn answered_text(v: &serde_json::Value) -> String {
    let done = v["answered"].as_array().map_or(0, Vec::len);
    let open = v["open"].as_array().map_or(&[][..], Vec::as_slice);
    let word = if v["decision"] == "accept" {
        "accepted"
    } else {
        "retracted"
    };
    let mut out = format!(
        "{}: {done} {word}",
        v["document"].as_str().unwrap_or_default()
    );
    if !open.is_empty() {
        out.push_str(&format!(", {} open", open.len()));
    }
    out.push('\n');
    for o in open {
        out.push_str(&format!(
            "  {} stays open: {}\n",
            o["id"].as_str().unwrap_or_default(),
            o["reason"].as_str().unwrap_or_default()
        ));
    }
    out
}

// What a person reads before they answer: the question, why it is asked, and what each
// option does. Mirrors docs/frontends/cli.md#jazyk-answer.
fn question_text(id: &str, d: &crate::model::Diagnostic) -> String {
    const SESSION: &str = " (starts a model session)";
    let mut out = format!("{id}  {} on {}\n", d.rule, d.subjects.join(", "));
    match &d.prompt {
        Some(p) => {
            out.push_str(&format!("  {}\n", p.question));
            if let Some(why) = crate::trace::why(d) {
                out.push_str(&format!("  why: {why}\n"));
            }
            for (i, o) in p.options.iter().enumerate() {
                let cost = if crate::answer::starts_session(&d.rule, o) {
                    SESSION
                } else {
                    ""
                };
                out.push_str(&format!("  {i}  {}{cost}\n", o.label));
                if let Some(e) = &o.edit {
                    let (gone, new) = crate::trace::replaced(&e.old_text, &e.new_text);
                    for (mark, sentences) in [('-', gone), ('+', new)] {
                        for s in sentences {
                            out.push_str(&format!("     {mark} {s}\n"));
                        }
                    }
                }
            }
            if p.freeform && d.rule == crate::trace::QUESTION {
                out.push_str("  --text \"...\" answers it for the next agent\n");
            } else if p.freeform {
                out.push_str(&format!(
                    "  --text \"...\" tells an agent what to do instead{SESSION}\n"
                ));
            }
        }
        None => out.push_str("  no prompt: nothing to choose\n"),
    }
    if let Some(a) = &d.answer {
        out.push_str(&format!("  answered: {} ({})\n", a.text, a.status));
    }
    out
}

// The document sets a question can be in: the one an option names, else all of them.
fn sets_of(opts: &Options) -> Vec<crate::project::Project> {
    let (proj, _, _) = resolve(&[], opts);
    if opts.set.is_none() && opts.out.is_none() {
        if let Ok(w) = crate::document_sets::Workspace::load(&proj.root) {
            let sets = w.sets.iter().filter_map(|s| w.resolve(Some(&s.id)).ok());
            let sets: Vec<_> = sets.collect();
            if sets.len() > 1 {
                return sets;
            }
        }
    }
    vec![proj]
}

// What a person can answer now, one paragraph each.
// Mirrors docs/frontends/cli.md#jazyk-answer.
fn waiting_text(sets: &[(crate::project::Project, crate::store::Store)]) -> String {
    let mut out = String::new();
    for (proj, store) in sets {
        for (id, d) in crate::webapi::inbox::unanswered(store) {
            let set = match &proj.set_name {
                Some(name) if sets.len() > 1 => format!("  ({name})"),
                _ => String::new(),
            };
            out.push_str(&format!("{id}  {}{set}\n", d.subjects.join(", ")));
            let asked = d.prompt.as_ref().map_or(&d.message, |p| &p.question);
            out.push_str(&format!("  {asked}\n"));
            if let Some(why) = crate::trace::why(d) {
                out.push_str(&format!("  why: {why}\n"));
            }
        }
    }
    if out.is_empty() {
        out.push_str("no question waits for a person\n");
    } else {
        out.push_str("`jazyk answer ID` shows how to answer one\n");
    }
    let proposals = |(_, store): &(_, _)| crate::ratify::proposals(store).len() as u64;
    let proposals: u64 = sets.iter().map(proposals).sum();
    if proposals > 0 {
        let waiting = super::trace::counted(proposals, "ratification proposal");
        out.push_str(&format!("{waiting}: `jazyk ratify`\n"));
    }
    out
}

// The diagnostic a target names in one set: itself, or the one its goal asks about.
fn asked_in(proj: &crate::project::Project, target: &str) -> Option<String> {
    let id = match target.strip_prefix("g:answer:") {
        Some(id) => id.to_string(),
        None if target.starts_with("g:ratify:") => {
            let board = crate::board::Board::compute(proj, &proj.out);
            board.goal(target)?.change["proposal"].as_str()?.to_string()
        }
        None => target.to_string(),
    };
    let store = crate::store::Store::load(&proj.out);
    let id = store.resolve_id(&id).to_string();
    store.graph.diagnostics.contains_key(&id).then_some(id)
}

// Answer one prompted diagnostic from the terminal: list what waits, print one prompt with
// its options numbered, or hand the reply to the one answer engine every frontend calls. A
// `handling` reply runs its answer session in the foreground.
// Mirrors docs/frontends/cli.md#jazyk-answer.
pub fn run_answer(args: &[String], opts: &Options) -> i32 {
    if opts.option.is_some() && opts.text.is_some() {
        eprintln!("jazyk: `answer` takes one reply: --option N or --text \"...\", not both");
        return 2;
    }
    let sets = sets_of(opts);
    let Some(target) = args.first() else {
        if opts.option.is_some() || opts.text.is_some() {
            eprintln!("jazyk: name the question to answer; `jazyk answer` lists them");
            return 2;
        }
        let load = |p: crate::project::Project| {
            let store = crate::store::Store::load(&p.out);
            (p, store)
        };
        let sets: Vec<_> = sets.into_iter().map(load).collect();
        print!("{}", waiting_text(&sets));
        return 0;
    };
    let mut found = sets
        .iter()
        .filter_map(|p| Some((p, asked_in(p, target)?)))
        .collect::<Vec<_>>();
    if found.len() > 1 {
        let sets: Vec<&str> = found
            .iter()
            .filter_map(|(p, _)| p.set_id.as_deref())
            .collect();
        eprintln!(
            "jazyk: `{target}` is in more than one document set; name one with --set: {}",
            sets.join(", ")
        );
        return 2;
    }
    let Some((proj, rid)) = found.pop() else {
        match target.starts_with("g:ratify:") {
            true => eprintln!("jazyk: `{target}` names no ratify goal with a proposal"),
            false => eprintln!(
                "jazyk: unknown diagnostic `{}`; `jazyk answer` lists what waits for a person",
                target.strip_prefix("g:answer:").unwrap_or(target)
            ),
        }
        return 1;
    };
    let out = &proj.out;
    let reply = match (opts.option, opts.text.as_ref()) {
        (Some(i), _) => crate::answer::Reply::Choice(i),
        (None, Some(t)) => crate::answer::Reply::Text(t.clone()),
        (None, None) => {
            let store = crate::store::Store::load(out);
            print!("{}", question_text(&rid, &store.graph.diagnostics[&rid]));
            return 1;
        }
    };
    match crate::answer::answer(proj, out, &rid, reply, None) {
        Ok(v) if v["status"] == "handling" => {
            println!("jazyk: recorded; an answer session acts on it");
            match crate::answer::run_handler(proj, out, &rid) {
                Ok(()) => {
                    println!("jazyk: handled");
                    0
                }
                Err(e) => {
                    eprintln!("jazyk: answer session failed: {}", e);
                    1
                }
            }
        }
        Ok(v) if v["status"] == "handled" => {
            println!("jazyk: {}", v["note"].as_str().unwrap_or_default());
            0
        }
        Ok(v) => {
            println!("jazyk: applied: {}", v["note"].as_str().unwrap_or_default());
            // The fact changes that rode with the prose, and the transitions left to
            // review. Mirrors docs/compiler/model/diagnostic.md#answers.
            for f in v["facts"].as_array().into_iter().flatten() {
                println!(
                    "  fact: {} {} = {}",
                    f["id"].as_str().unwrap_or_default(),
                    f["field"].as_str().unwrap_or_default(),
                    f["value"]
                );
            }
            for f in v["followed"].as_array().into_iter().flatten() {
                let t = &f["transition"];
                println!(
                    "  transition: {} {} -> {}",
                    f["id"].as_str().unwrap_or_default(),
                    t["from"].as_str().unwrap_or_default(),
                    t["to"].as_str().unwrap_or_default()
                );
            }
            for id in v["review"].as_array().into_iter().flatten() {
                println!(
                    "  transition left to review: {} (the rewrite does not map one to one)",
                    id.as_str().unwrap_or_default()
                );
            }
            0
        }
        Err(e) => {
            eprintln!("jazyk: {}", e);
            1
        }
    }
}

// The external agent's trigger: watch the same surfaces `watch` does, perform nothing,
// print the ready work and which MCP tool begins it on every state change. One block
// per notice, quiet otherwise; --json prints one object per line.
// Mirrors docs/frontends/cli.md#jazyk-monitor.
pub fn run_monitor(opts: &Options) -> i32 {
    let (proj, _llm, out) = resolve(&[], opts);
    let json_mode = opts.json;
    let gs = crate::gen::GenSettings::resolve(&proj);
    // The watched surfaces: docs plus the ledger and its files, same as await_changes.
    let fingerprint = |proj: &Project| -> String {
        let mut s = String::new();
        let mut files = proj.doc_files();
        files.extend(crate::gen::Ledger::files(&out));
        // A release or mode change is a state change: the notice fires on the click.
        files.push(crate::control::Control::path(&out));
        let ledger = crate::gen::Ledger::load(&out);
        for row in ledger.requirements.values() {
            for f in &row.files {
                files.push(gs.deliverable.join(f));
            }
        }
        files.sort();
        files.dedup();
        for f in files {
            if let Ok(md) = std::fs::metadata(&f) {
                s.push_str(&format!(
                    "{}:{}:{:?};",
                    f.display(),
                    md.len(),
                    md.modified().ok()
                ));
            }
        }
        s
    };
    // Prints the queue notice and reports whether work exists that wakes an agent (ready,
    // not gated, asked for). Under --once the monitor stays silent until it does: one
    // notice, then exit 0. Gated work prints as awaiting release.
    let once = opts.once;
    let notice = |last: &mut String| -> bool {
        let board = crate::board::Board::compute(&proj, &out);
        let unasked = board.unasked.len();
        let mut ready = board.ready_goals();
        ready.retain(|g| !board.unasked.contains(&g.id));
        let due = board.due_goals();
        let has_work = !due.is_empty();
        if once && !has_work {
            return false;
        }
        // One JSON object per line: the object, then the newline a line reader waits
        // for. Mirrors docs/frontends/cli.md#jazyk-monitor.
        let rendered = if json_mode {
            let mut answer = board.answer();
            answer["unasked"] = serde_json::json!(unasked);
            format!("{answer}\n")
        } else {
            let counts = board.counts();
            let mut s = String::new();
            if board.open_goals().is_empty() && counts.blocked == 0 {
                s.push_str(&format!("jazyk: nothing to do ({})\n", board.verdict));
            } else {
                s.push_str(&format!(
                    "jazyk: {} goals ready, {} blocked\n",
                    ready.iter().filter(|g| g.mandatory).count(),
                    counts.blocked
                ));
                for g in ready.iter().take(5) {
                    s.push_str(&format!(
                        "  {} {} ({})\n",
                        g.kind,
                        g.target,
                        g.hints.first().cloned().unwrap_or_default()
                    ));
                }
                if ready.len() > 5 {
                    s.push_str(&format!("  ... and {} more ready\n", ready.len() - 5));
                }
                // What a human owes prints before what a release owes: the gated
                // goals share one line below, the human-blocked ones name their ask.
                let mut blocked: Vec<&crate::model::Goal> = board
                    .goals
                    .iter()
                    .filter(|g| matches!(g.state, crate::model::GoalState::Blocked { .. }))
                    .collect();
                blocked.sort_by_key(|g| !crate::goals::blocked_on_human(&g.kind));
                for g in blocked.iter().take(3) {
                    s.push_str(&format!(
                        "  blocked: {} {} ({})\n",
                        g.kind,
                        g.target,
                        board
                            .readiness
                            .get(&g.id)
                            .and_then(|r| r.reason())
                            .unwrap_or("")
                    ));
                }
                if blocked.len() > 3 {
                    s.push_str(&format!("  ... and {} more blocked\n", blocked.len() - 3));
                }
                if counts.gated > 0 {
                    s.push_str(&format!(
                        "  {} gated, awaiting release (`jazyk release generate` or the GUI)\n",
                        counts.gated
                    ));
                }
                // Mirrors docs/frontends/cli.md#changed-text-nobody-asked-for.
                if unasked > 0 {
                    let sections = super::trace::counted(unasked as u64, "changed section");
                    s.push_str(&format!(
                        "  {sections} to compile when you want (begin_goals takes them at any time)\n"
                    ));
                }
                if has_work {
                    let ledger_only = due
                        .iter()
                        .all(|g| crate::board::LEDGER_KINDS.contains(&g.kind.as_str()));
                    s.push_str(if ledger_only {
                        "  → call binding_tasks, generation_tasks, or verification_tasks on the jazyk MCP server\n"
                    } else {
                        "  → call goals on the jazyk MCP server, then begin_goals to claim a batch\n"
                    });
                }
            }
            s
        };
        if rendered != *last {
            print!("{}", rendered);
            if !json_mode {
                println!();
            }
            use std::io::Write;
            std::io::stdout().flush().ok();
            *last = rendered;
        }
        has_work
    };
    let mut last_notice = String::new();
    if notice(&mut last_notice) && once {
        return 0;
    }
    use notify::Watcher;
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let mut watcher =
        match notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
            if res.is_ok() {
                tx.send(()).ok();
            }
        }) {
            Ok(w) => w,
            Err(_) => {
                // Polling fallback.
                let mut last_fp = fingerprint(&proj);
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    let fp = fingerprint(&proj);
                    if fp != last_fp {
                        last_fp = fp;
                        if notice(&mut last_notice) && once {
                            return 0;
                        }
                    }
                }
            }
        };
    if let Err(e) = watcher.watch(&proj.root, notify::RecursiveMode::Recursive) {
        eprintln!("jazyk: cannot watch {}: {}", proj.root.display(), e);
        return 1;
    }
    // The out directory can live outside the root (--out); watch it too so releases
    // fire events. Best effort: inside the root it is already covered.
    if !out.starts_with(&proj.root) {
        watcher
            .watch(&out, notify::RecursiveMode::NonRecursive)
            .ok();
    }
    let mut last_fp = fingerprint(&proj);
    loop {
        if rx.recv().is_err() {
            break;
        }
        // Debounce the burst, then re-check the fingerprint.
        std::thread::sleep(std::time::Duration::from_millis(300));
        while rx.try_recv().is_ok() {}
        let fp = fingerprint(&proj);
        if fp != last_fp {
            last_fp = fp;
            if notice(&mut last_notice) && once {
                return 0;
            }
        }
    }
    0
}

// `jazyk spend <generation> <tokens> [--cached N]`: an external agent's own report of
// its bill, stamped on a committed session entry that carries none.
// Mirrors docs/frontends/cli.md#jazyk-spend.
pub fn run_spend(args: &[String], opts: &Options) -> i32 {
    let (generation, tokens) = match (args.first(), args.get(1)) {
        (Some(g), Some(t)) => (g.as_str(), t.as_str()),
        _ => {
            eprintln!("jazyk spend: takes a generation (g42 or 42) and the tokens billed; see `jazyk spend --help`");
            return 2;
        }
    };
    let generation = match generation.trim_start_matches('g').parse::<u64>() {
        Ok(g) => g,
        Err(_) => {
            eprintln!(
                "jazyk spend: `{}` is not a generation (g42 or 42)",
                generation
            );
            return 2;
        }
    };
    let tokens = match tokens.parse::<u64>() {
        Ok(t) if t > 0 => t,
        _ => {
            eprintln!(
                "jazyk spend: tokens takes a whole number above zero, got `{}`",
                tokens
            );
            return 2;
        }
    };
    let (_proj, _llm, out) = resolve(&[], opts);
    match spend_at(&out, generation, tokens, opts.cached) {
        Ok(line) => {
            println!("{}", line);
            0
        }
        Err(e) => {
            eprintln!("jazyk spend: {}", e);
            1
        }
    }
}

// The stamp and its one-line report, over an out directory.
pub(super) fn spend_at(
    out: &Path,
    generation: u64,
    tokens: u64,
    cached: Option<u64>,
) -> Result<String, String> {
    let entry = Store::stamp_reported(out, generation, tokens, cached)?;
    Ok(format!(
        "g{}: {} tokens{}, reported by the agent",
        generation,
        tokens,
        entry
            .cached_tokens
            .map(|c| format!(", {} cached", c))
            .unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Mirrors docs/frontends/cli.md#jazyk-answer.
    #[test]
    fn a_question_says_why_it_is_asked_and_what_each_option_does() {
        let d: crate::model::Diagnostic = serde_json::from_value(json!({
            "rule": "doc-suggestion", "severity": "info", "lifecycle": "open",
            "subjects": ["docs/shop.md#/payments"],
            "message": "docs/shop.md#/payments could say: It takes 30 days. Reason: Refunds say 30.",
            "prompt": {"question": "Change docs/shop.md#/payments this way?", "freeform": false,
                "options": [
                    {"label": "Change the text", "edit": {
                        "doc": "docs/shop.md", "section": "/payments",
                        "old_text": "A card pays.\nIt takes 14 days.",
                        "new_text": "A card pays.\nIt takes 30 days."}},
                    {"label": "Leave the document as it is", "answer": "reject"},
                ]},
        }))
        .unwrap();
        assert_eq!(
            question_text("diag:doc-suggestion-1", &d),
            "diag:doc-suggestion-1  doc-suggestion on docs/shop.md#/payments\n  \
             Change docs/shop.md#/payments this way?\n  \
             why: Refunds say 30.\n  \
             0  Change the text\n     \
             - It takes 14 days.\n     \
             + It takes 30 days.\n  \
             1  Leave the document as it is\n"
        );
        // An answer nobody can carry out by rule goes to a session.
        let d: crate::model::Diagnostic = serde_json::from_value(json!({
            "rule": "decision", "severity": "warning", "lifecycle": "open",
            "subjects": ["req:pay-1"], "message": "Two currencies are named.",
            "prompt": {"question": "Which currency?", "freeform": true,
                "options": [{"label": "Euro", "answer": "euro"}]},
        }))
        .unwrap();
        let text = question_text("diag:decision-2", &d);
        assert!(
            text.contains("  0  Euro (starts a model session)\n"),
            "{text}"
        );
        assert!(text.contains("  --text \"...\" tells an agent"), "{text}");
        // An agent asked this one, and the next one acts on the answer.
        let d: crate::model::Diagnostic = serde_json::from_value(json!({
            "rule": "question", "severity": "info", "lifecycle": "open",
            "subjects": ["docs/shop.md#/payments"], "message": "Is it 14 or 30 days?",
            "prompt": {"question": "Is it 14 or 30 days?", "freeform": true, "options": []},
        }))
        .unwrap();
        let text = question_text("diag:question-3", &d);
        assert!(text.ends_with("answers it for the next agent\n"), "{text}");
        assert!(!text.contains("session"), "{text}");
    }

    // Mirrors docs/frontends/cli.md#jazyk-answer.
    #[test]
    fn what_waits_for_a_person_is_listed_with_its_reason() {
        let set = |name: &str, found: serde_json::Value| {
            let mut store = crate::store::Store::default();
            for (id, d) in found.as_object().unwrap() {
                let mut d = d.clone();
                d["lifecycle"] = json!("open");
                d["message"] = d["prompt"]["question"].clone();
                let d = serde_json::from_value(d).unwrap();
                store.graph.diagnostics.insert(id.clone(), d);
            }
            let project = crate::project::Project {
                set_name: Some(name.into()),
                ..Default::default()
            };
            (project, store)
        };
        let prompt = |question: &str| json!({"question": question, "freeform": true});
        let app = set(
            "App",
            json!({
                "diag:question-1": {"rule": "question", "severity": "info",
                    "subjects": ["docs/shop.md#/payments"], "reasoning": "Refunds say 30.",
                    "prompt": prompt("Is it 14 or 30 days?")},
                // Answered, declined, and a proposal: none of them waits here.
                "diag:question-2": {"rule": "question", "severity": "info",
                    "subjects": ["docs/shop.md"], "prompt": prompt("Which one?"),
                    "answer": {"text": "The first.", "status": "handled"}},
                "diag:question-3": {"rule": "question", "severity": "info",
                    "subjects": ["docs/shop.md"], "prompt": prompt("And here?"),
                    "triage": "suppressed"},
                "diag:ratification-pending-1": {"rule": "ratification-pending",
                    "severity": "info", "subjects": ["req:pay"], "prompt": prompt("Keep it?")},
            }),
        );
        let text = waiting_text(std::slice::from_ref(&app));
        assert_eq!(
            text,
            "diag:question-1  docs/shop.md#/payments\n  \
             Is it 14 or 30 days?\n  \
             why: Refunds say 30.\n\
             `jazyk answer ID` shows how to answer one\n\
             1 ratification proposal: `jazyk ratify`\n"
        );
        // Several sets say which one a question is in.
        let site = set("Site", json!({}));
        assert_eq!(
            waiting_text(std::slice::from_ref(&site)),
            "no question waits for a person\n"
        );
        let text = waiting_text(&[app, site]);
        assert!(
            text.starts_with("diag:question-1  docs/shop.md#/payments  (App)\n"),
            "{text}"
        );
    }

    // Mirrors docs/frontends/cli.md#jazyk-ratify.
    #[test]
    fn a_document_reads_as_a_draft_and_reports_its_answer() {
        let draft = json!({"document": "docs/checkout.md", "proposals": [
            {"id": "diag:ratification-pending-6", "subjects": ["crit:funds-1"],
             "section": "docs/checkout.md#/checkout",
             "sentence": "A checkout with too little credit shows the missing amount."},
            {"id": "diag:ratification-pending-7", "subjects": ["req:pay-1"],
             "section": "docs/checkout.md#/checkout", "handling": true,
             "sentence": "A card is charged once.", "replaces": "A card is charged."},
        ]});
        assert_eq!(
            draft_text(&draft),
            "diag:ratification-pending-6  crit:funds-1  docs/checkout.md#/checkout\n  \
             A checkout with too little credit shows the missing amount.\n\
             diag:ratification-pending-7  req:pay-1  docs/checkout.md#/checkout  (an answer session has it)\n  \
             A card is charged once.\n  \
             replaces: A card is charged.\n"
        );
        let none = json!({"document": "docs/a.md", "proposals": []});
        assert_eq!(draft_text(&none), "docs/a.md: no open proposals\n");
        let all = json!({"document": "docs/checkout.md", "decision": "accept", "answered": ["a", "b", "c", "d"]});
        assert_eq!(answered_text(&all), "docs/checkout.md: 4 accepted\n");
        let some = json!({"document": "docs/checkout.md", "decision": "retract", "answered": ["a"],
            "open": [{"id": "diag:ratification-pending-6", "reason": "the store said no"}]});
        assert_eq!(
            answered_text(&some),
            "docs/checkout.md: 1 retracted, 1 open\n  diag:ratification-pending-6 stays open: the store said no\n"
        );
    }
}
