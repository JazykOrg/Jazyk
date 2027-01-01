// The loop on the command line: `trace`, `sync`, `follow-ups`, `dismiss`, and `revert`.
// Each is the tool of its name, for an agent without MCP and for a person.
// Mirrors docs/frontends/cli.md#jazyk-trace.
use super::{resolve, Options};
use crate::project::Project;
use crate::trace::{self, At, Refusal};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

// Where a command stands: its project, and the folder its paths are relative to.
struct Here {
    project: Project,
    cwd: PathBuf,
}

impl Here {
    fn of(opts: &Options) -> Here {
        Here {
            project: resolve(&[], opts).0,
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        }
    }

    fn at<'a>(&'a self, opts: &'a Options) -> At<'a> {
        At {
            root: &self.project.root,
            project: Some(&self.project),
            set: opts.set.as_deref(),
            base: opts.base.as_deref(),
            looks: true,
        }
    }

    // A path as the project writes it. One that is not in this folder stays as typed, so
    // a path from the project's root works in every folder.
    fn path(&self, typed: &str) -> String {
        from_root(&self.project.root, &self.cwd, typed)
    }
}

// A section comes after `#`, and the name of a test after `::`.
pub(super) fn from_root(root: &Path, cwd: &Path, typed: &str) -> String {
    let end = typed.find('#').or_else(|| typed.find("::"));
    let (path, rest) = typed.split_at(end.unwrap_or(typed.len()));
    let here = cwd.join(path);
    if path.is_empty() || !here.exists() {
        return typed.to_string();
    }
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let Ok(inside) = real(&here).strip_prefix(real(root)).map(Path::to_path_buf) else {
        return typed.to_string();
    };
    let inside = inside.to_string_lossy().replace('\\', "/");
    let inside = if inside.is_empty() {
        ".".into()
    } else {
        inside
    };
    format!("{inside}{rest}")
}

pub(super) fn say(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

// A call that did nothing: what is wrong, and the exit code of a usage error.
pub(super) fn refused(error: &Value, opts: &Options, code: i32) -> i32 {
    if opts.json {
        say(error);
    } else {
        eprintln!(
            "jazyk: {}",
            error["error"]["message"].as_str().unwrap_or_default()
        );
    }
    code
}

fn refusal(why: &Refusal, opts: &Options) -> i32 {
    refused(&why.to_value(), opts, 2)
}

// ---- what a reply says, in lines ----

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn joined(v: &Value) -> String {
    list(v).iter().map(s).collect::<Vec<_>>().join(", ")
}

pub(super) fn counted(n: u64, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

pub(super) fn severities(counts: &Value) -> String {
    ["error", "warning", "info"]
        .iter()
        .filter_map(|name| {
            let n = counts[*name].as_u64().unwrap_or(0);
            (n > 0).then(|| match *name {
                "info" => format!("{n} info"),
                name => counted(n, name),
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// What the change is, e.g. `change against origin/main: 2 sections, 5 source files`.
fn change_line(change: &Value) -> String {
    let mut line = format!(
        "change against {}: {}, {}",
        s(&change["base"]),
        counted(change["sections"].as_u64().unwrap_or(0), "section"),
        counted(change["files"].as_u64().unwrap_or(0), "source file"),
    );
    if let Some(note) = change["note"].as_str() {
        line.push_str(&format!("\n{note}"));
    }
    line
}

// One word of a shell command, quoted when the shell would read more into it.
fn word(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./:@%+=,-".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

// A follow-up's call as a command to paste. What no option of `sync` says goes in as its
// input. Mirrors docs/frontends/cli.md#jazyk-trace.
fn command(call: &Value) -> Option<String> {
    let args = call.get("sync")?.as_object()?;
    let options: Option<Vec<String>> = args
        .iter()
        .flat_map(|(key, items)| list(items).iter().map(move |item| (key.as_str(), item)))
        .map(|(key, item)| {
            let pair = |name: &str, lists: &[&str]| {
                let fields = item.as_object()?;
                let known = |key: &String| key == name || lists.contains(&key.as_str());
                let names: Vec<&str> = lists.iter().flat_map(|k| list(&item[*k])).map(s).collect();
                let bare = |n: &Value| !s(n).contains("::");
                let told = names.iter().all(|n| !n.is_empty() && !n.contains(','))
                    && !list(&item["tests"]).iter().any(bare);
                (fields.keys().all(known) && !names.is_empty() && told)
                    .then(|| format!("{}={}", s(&item[name]), names.join(",")))
            };
            let (option, value) = match (key, item.as_str()) {
                ("confirm", Some(id)) => ("--confirm", Some(id.to_string())),
                ("unlink", Some(id)) => ("--unlink", Some(id.to_string())),
                ("unlink", None) => ("--unlink", pair("intent", &["files", "tests"])),
                ("components", _) => ("--component", pair("component", &["paths"])),
                ("links", _) => ("--link", pair("intent", &["files"])),
                _ => return None,
            };
            Some(format!("{option} {}", word(&value?)))
        })
        .collect();
    Some(match options {
        Some(options) => format!("jazyk sync {}", options.join(" ")),
        None => format!(
            "echo {} | jazyk sync --input -",
            word(&Value::Object(args.clone()).to_string())
        ),
    })
}

fn follow_up(f: &Value) -> String {
    let older = if f["before"] == true {
        "  (open before this change)"
    } else {
        ""
    };
    let mut out = format!("  {:<8} {}{older}\n", s(&f["severity"]), s(&f["id"]));
    for (key, open, close) in [
        ("note", "", ""),
        ("excerpt", "\u{201c}", "\u{201d}"),
        ("answer", "answered: \u{201c}", "\u{201d}"),
        ("do", "\u{2192} ", ""),
    ] {
        let text = s(&f[key]);
        if !text.is_empty() {
            out.push_str(&format!("           {open}{text}{close}\n"));
        }
    }
    if let Some(command) = command(&f["call"]) {
        out.push_str(&format!("           $ {command}\n"));
    }
    out
}

fn follow_ups_text(counts: &Value, items: &Value, more: u64) -> String {
    let mut total = severities(counts);
    let before = counts["before"].as_u64().unwrap_or(0);
    if before > 0 {
        let older = format!("{before} open before this change");
        total = if total.is_empty() {
            older
        } else {
            format!("{total}, {older}")
        };
    }
    if total.is_empty() {
        return "follow-ups: none\n".into();
    }
    let mut out = format!("follow-ups: {total}\n");
    for f in list(items) {
        out.push_str(&follow_up(f));
    }
    if more > 0 {
        out.push_str(&format!("  and {more} more: jazyk follow-ups\n"));
    }
    // What the items without a command of their own need.
    let links = |f: &&Value| {
        let id = s(&f["id"]);
        id.starts_with("f:unimplemented:") || id.starts_with("f:unlinked-change:")
    };
    if list(items)
        .iter()
        .filter(links)
        .any(|f| f["call"].is_null())
    {
        out.push_str(
            "link code: jazyk sync --link 'docs/a.md#/section=src/file.py,tests/test_file.py'\n",
        );
    }
    if list(items).iter().any(|f| s(&f["id"]).starts_with("f:")) {
        out.push_str("accept one as it is: jazyk dismiss ID --reason TEXT\n");
    }
    out
}

fn digest_text(v: &Value) -> String {
    follow_ups_text(&v["counts"], &v["top"], v["more"].as_u64().unwrap_or(0))
}

// Nothing in the change is not nothing at all.
fn none_of_change(text: String, others: bool) -> String {
    match text.strip_prefix("follow-ups: none\n") {
        Some(rest) if others => format!("follow-ups: none from this change\n{rest}"),
        _ => text,
    }
}

// A list, with what it left out because it asked for more severe ones.
fn narrowed_text(v: &Value) -> String {
    let listed = follow_ups_text(&v["counts"], &v["items"], 0);
    let Some(n) = v["milder"].as_u64() else {
        return listed;
    };
    let milder = counted(n, "milder one");
    if list(&v["items"]).is_empty() {
        format!("follow-ups: only {milder}: jazyk follow-ups\n")
    } else {
        format!("{listed}{milder} not listed: jazyk follow-ups\n")
    }
}

// Answers of a person elsewhere, for whoever works here next.
fn answered_text(v: &Value) -> String {
    match v["answered"].as_u64() {
        Some(n) => format!(
            "{} by a person, for an agent to act on: jazyk follow-ups\n",
            counted(n, "answer"),
        ),
        None => String::new(),
    }
}

// The same answers, in a list of follow-ups.
fn answers_text(v: &Value) -> String {
    let answers = list(&v["answers"]);
    if answers.is_empty() {
        return String::new();
    }
    let mut out = String::from("answered by a person, for an agent to act on:\n");
    out.extend(answers.iter().map(follow_up));
    out
}

// What the compiler and people have left, or nothing when they have nothing.
fn background_text(v: &Value) -> String {
    let count = |key: &str| v[key].as_u64().filter(|n| *n > 0);
    let parts: Vec<String> = [
        count("unextracted").map(|n| format!("{} to extract", counted(n, "section"))),
        count("outdated").map(|n| counted(n, "outdated fact")),
        count("judgment").map(|n| format!("{}, e.g. on contradictions", counted(n, "judgment"))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut out = String::new();
    if !parts.is_empty() {
        out.push_str(&format!(
            "left for the compiler, no part of this change: {}\n",
            parts.join(", ")
        ));
    }
    if let Some(n) = count("human") {
        let one = if n == 1 { "question" } else { "questions" };
        out.push_str(&format!(
            "waiting for a person: {n} {one} (jazyk answer lists them)\n"
        ));
    }
    out
}

// What the change wrote and the graph has not read, with both ways to read it.
// Mirrors docs/frontends/cli.md#jazyk-sync.
fn unread_text(v: &Value) -> String {
    let mut sections = joined(&v["sections"]);
    let left = v["count"].as_u64().unwrap_or(0) as usize - list(&v["sections"]).len();
    if sections.is_empty() {
        return sections;
    }
    if left > 0 {
        sections.push_str(&format!(" and {left} more"));
    }
    let call = &v["call"]["begin_goals"];
    let set = call["setId"].as_str();
    let set = set.map_or(String::new(), |id| format!(" --set {id}"));
    format!(
        "not in the graph yet: {sections}\n  \
         an agent reads them itself: jazyk call begin_goals {}, or begin_goals on the jazyk \
         MCP server\n  \
         jazyk compile --select change{set} starts a model session that does\n",
        word(&call.to_string())
    )
}

fn tests_text(tests: &Value) -> String {
    list(tests)
        .iter()
        .map(|t| {
            let mut one = s(&t["path"]).to_string();
            if let Some(name) = t["name"].as_str().filter(|n| !n.is_empty()) {
                one.push_str(&format!("::{name}"));
            }
            // A result Jazyk did not see is somebody's word.
            let seen = t["source"] == "jazyk" || t["result"] == "gone";
            if let Some(result) = t["result"].as_str() {
                let how = if seen { "" } else { "reported " };
                let day = t["ran"].as_str().map(|day| format!(" on {day}"));
                one.push_str(&format!(" ({how}{result}{})", day.unwrap_or_default()));
            }
            one
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// What names a link: its id, or for a ledger row the requirement it is bound to.
fn holder(v: &Value, key: &str) -> String {
    match v[key].as_str() {
        Some(id) => id.to_string(),
        None => format!("bound {}", s(&v["requirement"])),
    }
}

fn section_text(v: &Value) -> String {
    let at = s(&v["section"]);
    let mut out = format!(
        "  {}",
        at.split_once('#').map_or(at, |(_, section)| section)
    );
    if let Some(how) = v["changed"].as_str() {
        out.push_str(&format!("  {how}"));
    }
    out.push('\n');
    for sentence in list(&v["says"]) {
        out.push_str(&format!("    \u{201c}{}\u{201d}\n", s(sentence)));
    }
    for edit in list(&v["edits"]) {
        for (key, moved, other) in [("was", "moved to", "to"), ("now", "moved from", "from")] {
            let Some(text) = edit[key].as_str() else {
                continue;
            };
            out.push_str(&format!("    {key} \u{201c}{text}\u{201d}"));
            if let Some(place) = edit[other].as_str() {
                // The page stands above, so another section of it goes by its own name.
                let page = at.split_once('#').map_or(at, |(page, _)| page);
                let place = place
                    .strip_prefix(page)
                    .and_then(|rest| rest.strip_prefix('#'))
                    .unwrap_or(place);
                out.push_str(&format!(", {moved} {place}"));
            }
            out.push('\n');
        }
    }
    if let Some(n) = v["moreEdits"].as_u64() {
        out.push_str(&format!("    and {}\n", counted(n, "more edit")));
    }
    for r in list(&v["requirements"]) {
        out.push_str(&format!("    {}  {}\n", s(&r["id"]), s(&r["statement"])));
    }
    if let Some(n) = v["moreRequirements"].as_u64() {
        out.push_str(&match list(&v["requirements"]).is_empty() {
            true => format!("    {}\n", counted(n, "requirement")),
            false => format!("    and {}\n", counted(n, "more requirement")),
        });
    }
    for r in list(&v["outdated"]) {
        out.push_str(&format!(
            "    outdated {}  {}\n",
            s(&r["id"]),
            s(&r["statement"])
        ));
    }
    if let Some(n) = v["moreOutdated"].as_u64() {
        out.push_str(&format!("    and {n} more outdated\n"));
    }
    let files = joined(&v["files"]);
    if !files.is_empty() {
        let more = v["moreFiles"].as_u64().map(|n| format!(" and {n} more"));
        out.push_str(&format!("    in {files}{}\n", more.unwrap_or_default()));
    }
    for l in list(&v["links"]) {
        out.push_str(&format!("    {}  {}", status(l), holder(l, "id")));
        let files = joined(&l["files"]);
        if !files.is_empty() {
            out.push_str(&format!("  {files}"));
        }
        let tests = tests_text(&l["tests"]);
        if !tests.is_empty() {
            out.push_str(&format!("  linked tests: {tests}"));
        }
        out.push('\n');
        if let Some(quote) = l["quote"].as_str() {
            out.push_str(&format!("      \u{201c}{quote}\u{201d}\n"));
        }
        if let Some(note) = l["note"].as_str() {
            out.push_str(&format!("      note: {note}\n"));
        }
    }
    if let Some(n) = v["unlinkedSentences"].as_u64() {
        if list(&v["links"]).is_empty() {
            out.push_str(&format!(
                "    no linked code ({})\n",
                counted(n, "sentence")
            ));
        } else {
            let more = counted(n, "more sentence");
            out.push_str(&format!("    {more} without linked code\n"));
        }
    }
    for c in list(&v["candidates"]) {
        out.push_str(&format!(
            "    maybe {}  ({})\n",
            s(&c["file"]),
            s(&c["because"])
        ));
    }
    // A design section can be a component of its own.
    let own = |c: &&Value| **c == v["section"];
    if list(&v["components"]).iter().any(|c| own(&c)) {
        out.push_str("    a component of its own\n");
    }
    let covering = list(&v["coveredBy"]);
    let others: Vec<Value> = list(&v["components"])
        .iter()
        .filter(|c| !own(c) && !covering.contains(c))
        .cloned()
        .collect();
    for (names, name) in [
        (&v["coveredBy"], "covered by the mapping of"),
        (&json!(others), "component"),
        (&v["refines"], "refines"),
        (&v["refinedBy"], "refined by"),
    ] {
        let names = joined(names);
        if !names.is_empty() {
            out.push_str(&format!("    {name} {names}\n"));
        }
    }
    out
}

// The records belong to the change like its code does.
const RECORDED: &str = "recorded in .jazyk/, commit it with your change";

// Where a link stands. Changed code alone asks nobody to record anything.
// Mirrors docs/compiler/trace.md#status.
fn status(link: &Value) -> String {
    match s(&link["status"]) {
        "code-changed" => "current (code edited since, nothing to record)".into(),
        other => other.into(),
    }
}

fn file_text(v: &Value) -> String {
    let mut out = s(&v["path"]).to_string();
    if let Some(how) = v["changed"].as_str() {
        out.push_str(&format!("  {how}"));
    }
    out.push('\n');
    if let Some(c) = v["component"].as_str() {
        out.push_str(&format!("  part of {c}\n"));
    }
    let named = joined(&v["namedIn"]);
    if !named.is_empty() {
        out.push_str(&format!("  named in {named}\n"));
    }
    for i in list(&v["intent"]) {
        out.push_str(&format!(
            "  {}  {}  {}\n",
            s(&i["section"]),
            status(i),
            holder(i, "link")
        ));
        if let Some(quote) = i["quote"].as_str() {
            out.push_str(&format!("    \u{201c}{quote}\u{201d}\n"));
        }
    }
    if let Some(n) = v["moreIntent"].as_u64() {
        out.push_str(&format!("  and {n} more\n"));
    }
    for c in list(&v["candidates"]) {
        out.push_str(&format!(
            "  maybe {}  ({})\n",
            s(&c["section"]),
            s(&c["because"])
        ));
    }
    out
}

fn component_text(v: &Value) -> String {
    let mut out = format!(
        "{} ({})  {}\n",
        s(&v["component"]),
        s(&v["name"]),
        joined(&v["paths"])
    );
    for (key, name) in [
        ("stated", "stated in"),
        ("intent", "is for"),
        ("uses", "uses"),
        ("usedBy", "used by"),
    ] {
        let names = joined(&v[key]);
        if !names.is_empty() {
            out.push_str(&format!("  {name} {names}\n"));
        }
    }
    if let Some(n) = v["openFollowUps"].as_u64() {
        let open = counted(n, "open follow-up");
        out.push_str(&format!("  {open}: jazyk follow-ups --all\n"));
    }
    out
}

// Text that is gone, with what still stands on it.
fn removed_text(v: &Value) -> String {
    let at = [&v["section"], &v["document"]].into_iter().map(s);
    let mut out = format!("\nremoved {}", at.collect::<String>());
    if let Some(now) = v["now"].as_str() {
        out.push_str(&format!("  now {now}"));
    }
    out.push('\n');
    for r in list(&v["requirements"]) {
        out.push_str(&format!("    {}  {}\n", s(&r["id"]), s(&r["statement"])));
    }
    for l in list(&v["links"]) {
        out.push_str(&format!("    {}\n", s(l)));
    }
    out
}

fn trace_text(v: &Value) -> String {
    let mut out = change_line(&v["change"]);
    out.push('\n');
    if let Some(note) = v["note"].as_str() {
        out.push_str(&format!("\n{note}\n"));
    }
    for d in list(&v["documents"]) {
        out.push_str(&format!("\n{}", s(&d["path"])));
        if let Some(owner) = d["authority"].as_str() {
            out.push_str(&format!("  written by: {owner}"));
        }
        out.push('\n');
        for section in list(&d["sections"]) {
            out.push_str(&section_text(section));
        }
    }
    for one in list(&v["removed"]) {
        out.push_str(&removed_text(one));
    }
    for (key, text) in [
        ("files", file_text as fn(&Value) -> String),
        ("components", component_text),
    ] {
        for (i, one) in list(&v[key]).iter().enumerate() {
            if i == 0 {
                out.push('\n');
            }
            out.push_str(&text(one));
        }
    }
    if let Some(n) = v["moreComponents"].as_u64() {
        out.push_str(&format!("and {}\n", counted(n, "more component")));
    }
    for u in list(&v["unknown"]) {
        out.push_str(&format!("\nnothing at {}", s(&u["path"])));
        if let Some(repair) = u["repair"].as_str() {
            out.push_str(&format!(": {repair}"));
        }
        out.push('\n');
    }
    out.push('\n');
    let answered = answered_text(v);
    if v["followUps"]["top"].is_array() {
        let digest = digest_text(&v["followUps"]);
        let mut components = list(&v["components"]).iter();
        let older = components.any(|c| !c["openFollowUps"].is_null());
        out.push_str(&none_of_change(digest, older || !answered.is_empty()));
    } else {
        // A topic is a question about the project, so the change only gets a count.
        let open = severities(&v["followUps"]["counts"]);
        if !open.is_empty() {
            out.push_str(&format!("the change has {open}: jazyk follow-ups\n"));
        }
    }
    out.push_str(&answered);
    if let Some(more) = v.get("more") {
        let left: Vec<String> = [("sections", "section"), ("files", "file")]
            .iter()
            .filter_map(|(key, one)| Some(counted(more[*key].as_u64().filter(|n| *n > 0)?, one)))
            .collect();
        out.push_str(&format!(
            "not shown: {}; name a path or more words to see fewer\n",
            left.join(", ")
        ));
    }
    out
}

fn sync_text(v: &Value) -> String {
    let mut out = String::new();
    let dry = v["wouldRecord"].is_object();
    let done = if dry {
        &v["wouldRecord"]
    } else {
        &v["recorded"]
    };
    if let Some(done) = done.as_object() {
        let parts: Vec<String> = [
            ("links", "link"),
            ("components", "component"),
            ("requirements", "requirement"),
            ("questions", "question"),
            ("suggestions", "suggestion"),
            ("refines", "relation"),
            ("authored", "section written by an agent"),
        ]
        .iter()
        .filter_map(|(key, one)| Some((done.get(*key)?.as_u64().filter(|n| *n > 0)?, one)))
        .map(|(n, one)| match one.strip_prefix("section ") {
            Some(rest) if n != 1 => format!("{n} sections {rest}"),
            _ => counted(n, one),
        })
        .chain(
            [("confirmed", "confirmed"), ("unlinked", "unlinked")]
                .iter()
                .filter_map(|(key, name)| {
                    let n = done.get(*key)?.as_u64().filter(|n| *n > 0)?;
                    Some(format!("{n} {name}"))
                }),
        )
        .collect();
        let what = match (dry, parts.is_empty()) {
            (true, _) => "would record",
            (false, true) => "recorded",
            (false, false) => RECORDED,
        };
        let parts = if parts.is_empty() {
            "nothing".into()
        } else {
            parts.join(", ")
        };
        out.push_str(&format!("{what}: {parts}\n"));
    }
    let confirmed = joined(&v["confirmed"]);
    if !confirmed.is_empty() {
        out.push_str(&format!("confirmed: {confirmed}\n"));
    }
    for note in list(&v["notes"]) {
        out.push_str(&format!("note: {}\n", s(note)));
    }
    for r in list(&v["rejected"]) {
        out.push_str(&format!("rejected {}: {}", s(&r["item"]), s(&r["error"])));
        if let Some(repair) = r["repair"].as_str() {
            out.push_str(&format!("; {repair}"));
        }
        out.push('\n');
    }
    for new in list(&v["newFiles"]) {
        let files = joined(&new["files"]);
        out.push_str(&format!("new in {}: {files}\n", s(&new["component"])));
    }
    out.push_str(&change_line(&v["change"]));
    out.push('\n');
    let answered = answered_text(v);
    let digest = digest_text(&v["followUps"]);
    out.push_str(&none_of_change(digest, !answered.is_empty()));
    out.push_str(&answered);
    if let Some(question) = v["authoredBy"]["question"].as_str() {
        out.push_str(&format!("{question}\n"));
    }
    out.push_str(&unread_text(&v["unread"]));
    out
}

fn list_text(v: &Value) -> String {
    let mut out = change_line(&v["change"]);
    out.push('\n');
    let answers = answers_text(v);
    let others = !answers.is_empty() || !v["elsewhere"].is_null();
    out.push_str(&none_of_change(narrowed_text(v), others));
    out.push_str(&answers);
    if let Some(n) = v["elsewhere"].as_u64() {
        out.push_str(&format!(
            "{} outside the change: jazyk follow-ups --all\n",
            counted(n, "follow-up")
        ));
    }
    out.push_str(&background_text(&v["background"]));
    out.push_str(&unread_text(&v["unread"]));
    out
}

// ---- the commands ----

fn answer(
    reply: Result<Value, Refusal>,
    opts: &Options,
    text: fn(&Value) -> String,
    code: impl Fn(&Value) -> i32,
) -> i32 {
    match reply {
        Ok(v) => {
            if opts.json {
                say(&v);
            } else {
                print!("{}", text(&v));
            }
            code(&v)
        }
        Err(why) => refusal(&why, opts),
    }
}

// Mirrors docs/frontends/cli.md#jazyk-trace.
pub fn run_trace(paths: &[String], opts: &Options) -> i32 {
    let here = Here::of(opts);
    let mut args = json!({"suggest": opts.suggest});
    if !paths.is_empty() {
        args["paths"] = paths.iter().map(|p| json!(here.path(p))).collect();
    }
    if let Some(query) = &opts.query {
        args["query"] = json!(query);
    }
    answer(trace::trace(&here.at(opts), &args), opts, trace_text, |v| {
        if v["unknown"].is_null() {
            0
        } else {
            2
        }
    })
}

// The arguments that a file holds. `-` is standard input.
pub(super) fn read_args(cwd: &Path, file: &str) -> Result<Map<String, Value>, String> {
    let text = match file {
        "-" => std::io::read_to_string(std::io::stdin()),
        _ => std::fs::read_to_string(cwd.join(file)),
    };
    let text = text.map_err(|e| format!("cannot read --input {file}: {e}"))?;
    parse_args(&text).map_err(|e| format!("--input {file}: {e}"))
}

// Arguments as JSON or YAML. YAML reads most JSON, but not each escape that a JSON writer
// uses, so JSON goes first.
pub(super) fn parse_args(text: &str) -> Result<Map<String, Value>, String> {
    let value = serde_json::from_str::<Value>(text).or_else(|json| {
        let yaml = serde_norway::from_str::<Value>(text);
        yaml.map_err(|yaml| match text.trim_start().starts_with('{') {
            true => json.to_string(),
            false => yaml.to_string(),
        })
    })?;
    match value {
        Value::Object(fields) => Ok(fields),
        Value::Null => Ok(Map::new()),
        _ => Err("it holds no mapping of arguments".into()),
    }
}

// The arguments of a `sync`: the ones of a file, and the ones of the options after them.
// Mirrors docs/frontends/cli.md#jazyk-sync.
fn sync_args(here: &Here, opts: &Options) -> Result<Value, String> {
    let mut args = match &opts.input {
        Some(file) => read_args(&here.cwd, file)?,
        None => Map::new(),
    };
    let mut add = |key: &str, items: Vec<Value>| {
        if items.is_empty() {
            return;
        }
        let slot = args.entry(key).or_insert(Value::Null);
        let mut held = match slot.take() {
            Value::Null => Vec::new(),
            Value::Array(held) => held,
            one => vec![one],
        };
        held.extend(items);
        *slot = json!(held);
    };
    let halves = |option: &str, takes: &str, text: &str| -> Result<(String, String), String> {
        let (left, right) = text
            .split_once('=')
            .map(|(l, r)| (l.trim(), r.trim()))
            .filter(|(l, r)| !l.is_empty() && !r.is_empty())
            .ok_or_else(|| format!("{option} takes {takes}, got `{text}`"))?;
        Ok((here.path(left), right.to_string()))
    };
    let pair = |option: &str, text: &str| -> Result<(String, Vec<String>), String> {
        let (left, right) = halves(option, "NAME=PATH[,PATH...]", text)?;
        let paths = right
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| here.path(p))
            .collect();
        Ok((left, paths))
    };
    let each = |names: &[String]| names.iter().map(|n| json!(here.path(n))).collect();
    let mut links = Vec::new();
    for link in &opts.links {
        let (intent, files) = pair("--link", link)?;
        links.push(json!({"intent": intent, "files": files}));
    }
    let mut components = Vec::new();
    for component in &opts.components {
        let (component, paths) = pair("--component", component)?;
        components.push(json!({"component": component, "paths": paths}));
    }
    let mut unlink = Vec::new();
    for link in &opts.unlink {
        unlink.push(if link.contains('=') {
            let (intent, files) = pair("--unlink", link)?;
            json!({"intent": intent, "files": files})
        } else {
            json!(here.path(link))
        });
    }
    let mut questions = Vec::new();
    for question in &opts.ask {
        let (intent, question) = halves("--ask", "INTENT=QUESTION", question)?;
        questions.push(json!({"intent": intent, "question": question}));
    }
    let mut suggestions = Vec::new();
    for suggestion in &opts.propose {
        let (section, text) = halves("--propose", "SECTION=TEXT", suggestion)?;
        suggestions.push(json!({"section": section, "text": text}));
    }
    add("links", links);
    add("components", components);
    add("confirm", each(&opts.confirm));
    add("unlink", unlink);
    add("questions", questions);
    add("suggestions", suggestions);
    add("authored", each(&opts.authored));
    if opts.dry_run {
        args.insert("dryRun".into(), json!(true));
    }
    Ok(Value::Object(args))
}

pub fn run_sync(opts: &Options) -> i32 {
    let here = Here::of(opts);
    let args = match sync_args(&here, opts) {
        Ok(args) => args,
        Err(e) => {
            return refused(
                &json!({"error": {"rule": "bad-argument", "message": e}}),
                opts,
                2,
            )
        }
    };
    let mut at = here.at(opts);
    let base = args["base"].as_str().map(str::to_string);
    at.base = at.base.or(base.as_deref());
    answer(
        trace::sync(&at, &args, &crate::mcp::record_requirements),
        opts,
        sync_text,
        |v| i32::from(!list(&v["rejected"]).is_empty()),
    )
}

fn list_args(scope: &str, opts: &Options) -> Value {
    let mut args = json!({"scope": scope});
    if let Some(kinds) = &opts.kind {
        args["kinds"] = kinds.split(',').map(|k| json!(k.trim())).collect();
    }
    if let Some(severity) = &opts.severity {
        args["severity"] = json!(severity);
    }
    args
}

// Mirrors docs/frontends/cli.md#jazyk-follow-ups.
pub fn run_follow_ups(args: &[String], opts: &Options) -> i32 {
    let here = Here::of(opts);
    let scope = match args.first() {
        Some(path) => here.path(path),
        None if opts.all => "project".into(),
        None => "change".into(),
    };
    let mut at = here.at(opts);
    let mut args = list_args(&scope, opts);
    if opts.strict {
        // The gate of a change: no session, no model, and nothing written.
        // Mirrors docs/frontends/cli.md#strict-check.
        at.looks = false;
        if args["severity"].is_null() {
            args["severity"] = json!("warning");
        }
    }
    let mut reply = trace::all_follow_ups(&at, &args);
    // The gate is about this change alone.
    if let (true, Ok(Value::Object(v))) = (opts.strict, &mut reply) {
        v.remove("answers");
    }
    answer(reply, opts, list_text, |v| {
        let new = |f: &Value| f["before"] != true && f["severity"] != "info";
        i32::from(opts.strict && list(&v["items"]).iter().any(new))
    })
}

// Mirrors docs/frontends/cli.md#jazyk-dismiss.
pub fn run_dismiss(args: &[String], opts: &Options) -> i32 {
    let here = Here::of(opts);
    let args = json!({
        "id": args.first().map(String::as_str).unwrap_or_default(),
        "reason": opts.reason.as_deref().unwrap_or_default(),
        "undo": opts.undo,
    });
    answer(
        trace::dismiss(&here.at(opts), &args),
        opts,
        |v| match v["withdrawn"].as_str() {
            Some(id) => format!("withdrawn: {id} is a follow-up again\n"),
            None => {
                let left = severities(&v["followUps"]["counts"]);
                let left = if left.is_empty() {
                    "nothing".into()
                } else {
                    left
                };
                match v["note"].as_str() {
                    Some(note) => format!("{note}\n"),
                    None => format!(
                        "dismissed: {}\n{RECORDED}\nleft in the change: {left}\n",
                        s(&v["dismissed"])
                    ),
                }
            }
        },
        |_| 0,
    )
}

// Mirrors docs/frontends/cli.md#jazyk-revert.
pub fn run_revert(args: &[String], opts: &Options) -> i32 {
    let (project, _, _) = resolve(&[], opts);
    let typed = args.first().map(String::as_str).unwrap_or_default();
    let Some(generation) = crate::mcp::generation(&json!(typed)) else {
        let message = format!("`revert` takes a generation, e.g. g42; got `{typed}`");
        return refused(
            &json!({"error": {"rule": "bad-argument", "message": message}}),
            opts,
            2,
        );
    };
    match crate::followups::revert(&project, generation) {
        Ok(v) if opts.json => {
            say(&v);
            0
        }
        Ok(v) => {
            print!("{}", revert_text(&v));
            0
        }
        Err(e) => refused(&e, opts, 1),
    }
}

fn revert_text(v: &Value) -> String {
    let mut out = match v["generation"].as_u64() {
        Some(now) => format!(
            "reverted g{}: {} restored in g{now}\n",
            v["reverted"],
            counted(v["applied"].as_u64().unwrap_or(0), "node"),
        ),
        None => format!("g{}: nothing left to restore\n", v["reverted"]),
    };
    for (key, note) in [("kept", "keptNote"), ("documents", "documentsNote")] {
        let names = joined(&v[key]);
        if !names.is_empty() {
            out.push_str(&format!("{names}: {}\n", s(&v[note])));
        }
    }
    let f = &v["followUps"];
    if f.is_object() {
        let opened = list(&f["opened"]);
        if !opened.is_empty() {
            out.push_str("opened:\n");
            for one in opened {
                out.push_str(&follow_up(one));
            }
        }
        let resolved = f["counts"]["resolved"].as_u64().unwrap_or(0);
        if resolved > 0 {
            out.push_str(&format!("resolved: {}\n", counted(resolved, "follow-up")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_read_from_the_folder_it_was_typed_in() {
        let root = std::env::temp_dir().join(format!("jazyk-here-{}", std::process::id()));
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/a.md"), "# A\n").unwrap();
        let docs = root.join("docs");
        assert_eq!(from_root(&root, &docs, "a.md#/a"), "docs/a.md#/a");
        assert_eq!(from_root(&root, &root, "docs/a.md"), "docs/a.md");
        assert_eq!(from_root(&root, &docs, "."), "docs");
        assert_eq!(from_root(&root, &root, "."), ".");
        // From the root, and what is no path at all.
        assert_eq!(from_root(&root, &docs, "docs/a.md"), "docs/a.md");
        assert_eq!(from_root(&root, &docs, "ent:order"), "ent:order");
        assert_eq!(from_root(&root, &docs, "src/**"), "src/**");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn changed_code_alone_says_that_nothing_is_to_do() {
        let link = |status: &str| json!({"id": "lnk:a", "link": "lnk:a", "section": "docs/a.md#/a", "status": status});
        let shown = |status: &str| {
            let file = file_text(&json!({"path": "src/a.go", "intent": [link(status)]}));
            let section =
                section_text(&json!({"section": "docs/a.md#/a", "links": [link(status)]}));
            [file, section]
        };
        for text in shown("code-changed") {
            assert!(
                text.contains("current (code edited since, nothing to record)  "),
                "{text}"
            );
        }
        for text in shown("intent-changed") {
            assert!(text.contains("intent-changed  "), "{text}");
        }
    }

    // What a component had open before the change is no follow-up of the change.
    #[test]
    fn older_follow_ups_of_a_component_are_not_none() {
        let printed = |open: Value| {
            let mut component =
                json!({"component": "ent:mail", "name": "Mail", "paths": ["src/mail"]});
            if !open.is_null() {
                component["openFollowUps"] = open;
            }
            trace_text(
                &json!({"change": {"base": "HEAD"}, "components": [component],
                "followUps": {"counts": {}, "top": []}}),
            )
        };
        let text = printed(json!(2));
        assert!(
            text.contains("  2 open follow-ups: jazyk follow-ups --all\n")
                && text.ends_with("\nfollow-ups: none from this change\n"),
            "{text}"
        );
        let text = printed(Value::Null);
        assert!(text.ends_with("\nfollow-ups: none\n"), "{text}");
    }

    #[test]
    fn a_moved_sentence_names_the_other_section() {
        let text = section_text(
            &json!({"section": "docs/a.md#/a", "changed": "edited", "edits": [
                {"was": "It rings.", "to": "docs/a.md#/a/bells", "now": "It is quiet."},
                {"now": "It stops.", "from": "docs/b.md#/b"},
            ]}),
        );
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                "    was \u{201c}It rings.\u{201d}, moved to /a/bells",
                "    now \u{201c}It is quiet.\u{201d}",
                "    now \u{201c}It stops.\u{201d}, moved from docs/b.md#/b",
            ]
        );
    }

    #[test]
    fn a_call_reads_as_a_command_to_paste() {
        let said = |args: Value| command(&json!({"sync": args})).unwrap();
        assert_eq!(
            said(json!({"confirm": ["lnk:a-1", "src/x.go"]})),
            "jazyk sync --confirm lnk:a-1 --confirm src/x.go"
        );
        assert_eq!(
            said(json!({"components": [{"component": "docs/a.md#/a", "paths": ["src/a/", "b"]}]})),
            "jazyk sync --component 'docs/a.md#/a=src/a/,b'"
        );
        assert_eq!(
            said(json!({"links": [{"intent": "req:a", "files": ["src/a.go"]}]})),
            "jazyk sync --link req:a=src/a.go"
        );
        // Files and tests come off a link by their paths, and one id can be a section's.
        assert_eq!(
            said(json!({"unlink": [{"intent": "lnk:a-1", "files": ["src/a.go"]}, "lnk:b"]})),
            "jazyk sync --unlink lnk:a-1=src/a.go --unlink lnk:b"
        );
        assert_eq!(
            said(json!({"unlink": [{"intent": "lnk:a-1", "tests": ["tests/a.py::test_b"]}]})),
            "jazyk sync --unlink lnk:a-1=tests/a.py::test_b"
        );
        assert_eq!(
            said(json!({"confirm": ["f:intent-changed:docs/a.md#/a"]})),
            "jazyk sync --confirm 'f:intent-changed:docs/a.md#/a'"
        );
        // A quote and a test without its file have no option of their own.
        assert_eq!(
            said(json!({"links": [{"intent": "a.md", "quote": "It rings.", "files": ["x.go"]}]})),
            r#"echo '{"links":[{"intent":"a.md","quote":"It rings.","files":["x.go"]}]}' | jazyk sync --input -"#
        );
        assert_eq!(
            said(json!({"unlink": [{"intent": "lnk:a-1", "tests": ["it isn't"]}]})),
            r#"echo '{"unlink":[{"intent":"lnk:a-1","tests":["it isn'\''t"]}]}' | jazyk sync --input -"#
        );
        assert_eq!(command(&Value::Null), None);
    }

    #[test]
    fn a_list_ends_with_what_its_items_need() {
        let item = |id: &str, call: Value| {
            let mut f = json!({"id": id, "severity": "warning", "note": "n", "do": "d"});
            if call.is_object() {
                f["call"] = call;
            }
            f
        };
        let counts = json!({"error": 0, "warning": 1, "info": 0, "before": 1});
        let bare = item("f:unimplemented:docs/a.md", Value::Null);
        let text = follow_ups_text(&counts, &json!([bare]), 0);
        assert!(
            text.starts_with("follow-ups: 1 warning, 1 open before this change\n"),
            "{text}"
        );
        assert!(text.contains("link code: jazyk sync --link"), "{text}");
        let call = json!({"sync": {"confirm": ["lnk:a"]}});
        let ready = item("f:intent-changed:lnk:a", call);
        let text = follow_ups_text(&counts, &json!([ready]), 0);
        assert!(text.contains("$ jazyk sync --confirm lnk:a"), "{text}");
        assert!(!text.contains("link code:"), "{text}");
        assert!(text.ends_with("jazyk dismiss ID --reason TEXT\n"), "{text}");
    }

    #[test]
    fn options_and_an_input_file_make_one_call() {
        let root = std::env::temp_dir().join(format!("jazyk-sync-args-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("in.yaml"),
            "confirm: change\nlinks:\n  - {intent: a.md, files: [x.go]}\n",
        )
        .unwrap();
        let here = Here {
            project: Project {
                root: root.clone(),
                ..Default::default()
            },
            cwd: root.clone(),
        };
        let opts = Options {
            input: Some("in.yaml".into()),
            links: vec!["b.md#one=y.go, z.go".into(), "b.md=t.py::test_a".into()],
            confirm: vec!["lnk:b".into()],
            unlink: vec!["lnk:c".into(), "lnk:d=y.go,t.py::test_b".into()],
            ask: vec!["b.md#one=Is a=b on purpose?".into()],
            propose: vec!["b.md#two=A holds when a=b.".into()],
            authored: vec!["b.md#two".into()],
            dry_run: true,
            ..Default::default()
        };
        assert_eq!(
            sync_args(&here, &opts).unwrap(),
            json!({
                "links": [
                    {"intent": "a.md", "files": ["x.go"]},
                    {"intent": "b.md#one", "files": ["y.go", "z.go"]},
                    {"intent": "b.md", "files": ["t.py::test_a"]},
                ],
                "confirm": ["change", "lnk:b"],
                "unlink": ["lnk:c", {"intent": "lnk:d", "files": ["y.go", "t.py::test_b"]}],
                "questions": [{"intent": "b.md#one", "question": "Is a=b on purpose?"}],
                "suggestions": [{"section": "b.md#two", "text": "A holds when a=b."}],
                "authored": ["b.md#two"],
                "dryRun": true,
            })
        );
        let bad = Options {
            links: vec!["b.md".into()],
            ..Default::default()
        };
        assert!(sync_args(&here, &bad).unwrap_err().contains("--link"));
        let bad = Options {
            ask: vec!["b.md#one".into()],
            ..Default::default()
        };
        assert!(sync_args(&here, &bad).unwrap_err().contains("--ask"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_section_reads_in_a_few_lines() {
        let test = |result: &str, source: Value| json!([{"path": "t.py", "name": "test_a", "result": result, "source": source}]);
        // What only the agent saw says so.
        assert_eq!(
            tests_text(&test("pass", Value::Null)),
            "t.py::test_a (reported pass)"
        );
        assert_eq!(
            tests_text(&test("fail", json!("jazyk"))),
            "t.py::test_a (fail)"
        );
        assert_eq!(
            tests_text(&test("gone", Value::Null)),
            "t.py::test_a (gone)"
        );
        // A run of Jazyk has a day, because the code can be newer.
        let mut dated = test("pass", json!("jazyk"));
        dated[0]["ran"] = json!("2026-11-30");
        assert_eq!(tests_text(&dated), "t.py::test_a (pass on 2026-11-30)");
        let own = "docs/a.md#/a/b";
        let text = section_text(&json!({
            "section": own,
            "outdated": [{"id": "req:x", "statement": "It rings."}],
            "moreOutdated": 2,
            "moreRequirements": 3,
            "links": [{"id": "lnk:a", "status": "current", "files": ["a.py"],
                "note": "the bell"},
                {"requirement": "req:x", "status": "current", "files": ["b.py"]}],
            "components": [own, "ent:clock", "ent:bell"],
            "coveredBy": ["ent:bell"],
        }));
        assert_eq!(
            text,
            "  /a/b\n    3 requirements\n    outdated req:x  It rings.\n    and 2 more outdated\n    \
             current  lnk:a  a.py\n      note: the bell\n    current  bound req:x  b.py\n    \
             a component of its own\n    covered by the mapping of ent:bell\n    \
             component ent:clock\n"
        );
    }

    #[test]
    fn a_sync_says_what_it_did() {
        let counts = json!({"error": 0, "warning": 0, "info": 0});
        let text = sync_text(&json!({
            "change": {"base": "main", "sections": 1, "files": 1},
            "recorded": {"links": 1, "questions": 1},
            "notes": ["a.md still names only these tests"],
            "newFiles": [{"component": "ent:clock", "files": ["bell.py", "ring.py"]}],
            "followUps": {"counts": counts, "top": []},
        }));
        assert_eq!(
            text,
            "recorded in .jazyk/, commit it with your change: 1 link, 1 question\n\
             note: a.md still names only these tests\n\
             new in ent:clock: bell.py, ring.py\n\
             change against main: 1 section, 1 source file\n\
             follow-ups: none\n"
        );
        let text = list_text(&json!({
            "change": {"base": "main", "sections": 1, "files": 1},
            "counts": counts, "items": [], "milder": 2,
        }));
        // What is left out is no "none".
        assert!(
            text.ends_with("\nfollow-ups: only 2 milder ones: jazyk follow-ups\n"),
            "{text}"
        );
        // Neither is what stands outside the change.
        let text = list_text(&json!({
            "change": {"base": "main", "sections": 0, "files": 0},
            "counts": counts, "items": [], "elsewhere": 2,
        }));
        assert!(
            text.contains("\nfollow-ups: none from this change\n2 follow-ups outside the change"),
            "{text}"
        );
        let item = json!({"id": "diag:question-1", "severity": "warning",
            "note": "At night too?", "answer": "No.", "do": "act on it"});
        let mut other = item.clone();
        other["id"] = json!("diag:question-2");
        let text = list_text(&json!({
            "change": {"base": "main", "sections": 1, "files": 1},
            "counts": {"error": 0, "warning": 1, "info": 0}, "items": [item],
            "milder": 1, "answers": [other], "elsewhere": 3, "background": {"human": 1},
        }));
        let shown = |id: &str| {
            format!(
                "  warning  {id}\n           At night too?\n           \
                 answered: \u{201c}No.\u{201d}\n           \u{2192} act on it\n"
            )
        };
        assert!(text.contains(&shown("diag:question-1")), "{text}");
        let rest = format!(
            "1 milder one not listed: jazyk follow-ups\n\
             answered by a person, for an agent to act on:\n{}\
             3 follow-ups outside the change: jazyk follow-ups --all\n\
             waiting for a person: 1 question (jazyk answer lists them)\n",
            shown("diag:question-2")
        );
        assert!(text.ends_with(&rest), "{text}");
        let text = trace_text(&json!({
            "change": {"base": "main", "sections": 1, "files": 1}, "answered": 2,
            "followUps": {"counts": counts, "top": []},
        }));
        assert!(
            text.contains("2 answers by a person, for an agent to act on: jazyk follow-ups\n"),
            "{text}"
        );
    }

    // A topic is a question about the project: the follow-ups of the change are a number.
    #[test]
    fn a_topic_ends_with_a_count_or_nothing() {
        let reply = |warnings: u64| {
            trace_text(&json!({
                "change": {"base": "main", "sections": 1, "files": 1},
                "followUps": {"counts": {"error": 0, "warning": warnings, "info": 0}},
            }))
        };
        let text = reply(2);
        assert!(
            text.ends_with("the change has 2 warnings: jazyk follow-ups\n"),
            "{text}"
        );
        assert!(!reply(0).contains("follow-ups"), "{}", reply(0));
    }
}
