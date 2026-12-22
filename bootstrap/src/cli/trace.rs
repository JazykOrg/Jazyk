// The loop on the command line: `trace`, `sync`, `follow-ups`, `dismiss`, `revert`, and
// `check --strict`. Each is the tool of its name, for an agent without MCP and for a
// person. Mirrors docs/frontends/cli.md#jazyk-trace.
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

pub(super) fn from_root(root: &Path, cwd: &Path, typed: &str) -> String {
    let (path, fragment) = match typed.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (typed, None),
    };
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
    match fragment {
        Some(fragment) => format!("{inside}#{fragment}"),
        None => inside,
    }
}

fn say(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

// A call that did nothing: what is wrong, and the exit code of a usage error.
fn refused(error: &Value, opts: &Options, code: i32) -> i32 {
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

// What the change is, e.g. `change against origin/main: 2 sections, 5 files`.
fn change_line(change: &Value) -> String {
    let mut line = format!(
        "change against {}: {}, {}",
        s(&change["base"]),
        counted(change["sections"].as_u64().unwrap_or(0), "section"),
        counted(change["files"].as_u64().unwrap_or(0), "file"),
    );
    if let Some(note) = change["note"].as_str() {
        line.push_str(&format!("\n{note}"));
    }
    line
}

fn follow_up(f: &Value) -> String {
    let mut out = format!("  {:<8} {}\n", s(&f["severity"]), s(&f["id"]));
    for (key, mark) in [("note", ""), ("excerpt", "\u{201c}"), ("do", "\u{2192} ")] {
        let text = s(&f[key]);
        if text.is_empty() {
            continue;
        }
        let close = if key == "excerpt" { "\u{201d}" } else { "" };
        out.push_str(&format!("           {mark}{text}{close}\n"));
    }
    out
}

fn follow_ups_text(counts: &Value, items: &Value, more: u64) -> String {
    let total = severities(counts);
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
    out
}

fn digest_text(v: &Value) -> String {
    follow_ups_text(&v["counts"], &v["top"], v["more"].as_u64().unwrap_or(0))
}

// What the compiler has left, or nothing when it has nothing.
fn background_text(v: &Value) -> String {
    let parts: Vec<String> = [
        ("unextracted", "sections to extract"),
        ("judgment", "to judge"),
        ("restructuring", "to restructure"),
        ("human", "for a person"),
    ]
    .iter()
    .filter_map(|(key, what)| {
        let n = v[*key].as_u64().unwrap_or(0);
        (n > 0).then(|| format!("{n} {what}"))
    })
    .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("background: {}\n", parts.join(", "))
}

fn tests_text(tests: &Value) -> String {
    list(tests)
        .iter()
        .map(|t| {
            let mut one = s(&t["path"]).to_string();
            if let Some(name) = t["name"].as_str().filter(|n| !n.is_empty()) {
                one.push_str(&format!("::{name}"));
            }
            if let Some(result) = t["result"].as_str() {
                one.push_str(&format!(" ({result})"));
            }
            one
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn section_text(v: &Value) -> String {
    let at = s(&v["section"]);
    let mut out = format!(
        "  {}{}\n",
        at.split_once('#').map_or(at, |(_, section)| section),
        if v["changed"] == true {
            "  changed"
        } else {
            ""
        }
    );
    for r in list(&v["requirements"]) {
        out.push_str(&format!("    {}  {}\n", s(&r["id"]), s(&r["statement"])));
    }
    if let Some(n) = v["moreRequirements"].as_u64() {
        out.push_str(&format!("    and {n} more requirements\n"));
    }
    for l in list(&v["links"]) {
        let id = [&l["id"], &l["requirement"]]
            .into_iter()
            .map(s)
            .find(|id| !id.is_empty())
            .unwrap_or_default();
        out.push_str(&format!("    {}  {}", s(&l["status"]), id));
        let files = joined(&l["files"]);
        if !files.is_empty() {
            out.push_str(&format!("  {files}"));
        }
        let tests = tests_text(&l["tests"]);
        if !tests.is_empty() {
            out.push_str(&format!("  tests: {tests}"));
        }
        out.push('\n');
        if let Some(quote) = l["quote"].as_str() {
            out.push_str(&format!("      \u{201c}{quote}\u{201d}\n"));
        }
    }
    if let Some(n) = v["uncovered"].as_u64() {
        out.push_str(&format!("    {} without a link\n", counted(n, "sentence")));
    }
    for c in list(&v["candidates"]) {
        out.push_str(&format!(
            "    maybe {}  ({})\n",
            s(&c["file"]),
            s(&c["because"])
        ));
    }
    for (key, name) in [
        ("components", "component"),
        ("refines", "refines"),
        ("refinedBy", "refined by"),
    ] {
        let names = joined(&v[key]);
        if !names.is_empty() {
            out.push_str(&format!("    {name} {names}\n"));
        }
    }
    out
}

fn file_text(v: &Value) -> String {
    let mut out = s(&v["path"]).to_string();
    if let Some(how) = v["changed"].as_str() {
        out.push_str(&format!("  {how}"));
    }
    if let Some(c) = v["component"].as_str() {
        out.push_str(&format!("  {c}"));
    }
    out.push('\n');
    for i in list(&v["intent"]) {
        let id = [&i["link"], &i["requirement"]]
            .into_iter()
            .map(s)
            .find(|id| !id.is_empty())
            .unwrap_or_default();
        out.push_str(&format!(
            "  {}  {}  {}\n",
            s(&i["section"]),
            s(&i["status"]),
            id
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
        ("intent", "carries"),
        ("uses", "uses"),
        ("usedBy", "used by"),
    ] {
        let names = joined(&v[key]);
        if !names.is_empty() {
            out.push_str(&format!("  {name} {names}\n"));
        }
    }
    out
}

fn trace_text(v: &Value) -> String {
    let mut out = change_line(&v["change"]);
    out.push('\n');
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
    for u in list(&v["unknown"]) {
        out.push_str(&format!("\nnothing at {}", s(&u["path"])));
        if let Some(repair) = u["repair"].as_str() {
            out.push_str(&format!(": {repair}"));
        }
        out.push('\n');
    }
    out.push('\n');
    out.push_str(&digest_text(&v["followUps"]));
    if let Some(more) = v.get("more") {
        out.push_str(&format!(
            "not shown: {}, {}; name a path to see fewer\n",
            counted(more["sections"].as_u64().unwrap_or(0), "section"),
            counted(more["files"].as_u64().unwrap_or(0), "file"),
        ));
    }
    out
}

fn sync_text(v: &Value) -> String {
    let mut out = String::new();
    if let Some(done) = v["recorded"].as_object() {
        let parts: Vec<String> = [
            ("links", "link"),
            ("components", "component"),
            ("requirements", "requirement"),
            ("suggestions", "suggestion"),
            ("refines", "relation"),
            ("authored", "section written by an agent"),
        ]
        .iter()
        .filter_map(|(key, one)| Some((done.get(*key)?.as_u64()?, one)))
        .map(|(n, one)| match one.strip_prefix("section ") {
            Some(rest) if n != 1 => format!("{n} sections {rest}"),
            _ => counted(n, one),
        })
        .chain(
            [("confirmed", "confirmed"), ("unlinked", "unlinked")]
                .iter()
                .filter_map(|(key, name)| Some(format!("{} {name}", done.get(*key)?.as_u64()?))),
        )
        .collect();
        let what = if v["dryRun"] == true {
            "would record"
        } else {
            "recorded"
        };
        let parts = if parts.is_empty() {
            "nothing".into()
        } else {
            parts.join(", ")
        };
        out.push_str(&format!("{what}: {parts}\n"));
    }
    for r in list(&v["rejected"]) {
        out.push_str(&format!("rejected {}: {}", s(&r["item"]), s(&r["error"])));
        if let Some(repair) = r["repair"].as_str() {
            out.push_str(&format!("; {repair}"));
        }
        out.push('\n');
    }
    out.push_str(&change_line(&v["change"]));
    out.push('\n');
    out.push_str(&digest_text(&v["followUps"]));
    out.push_str(&background_text(&v["background"]));
    if let Some(question) = v["authoredBy"]["question"].as_str() {
        out.push_str(&format!("{question}\n"));
    }
    out
}

fn list_text(v: &Value) -> String {
    let mut out = change_line(&v["change"]);
    out.push('\n');
    out.push_str(&follow_ups_text(&v["counts"], &v["items"], 0));
    if let Some(n) = v["elsewhere"].as_u64() {
        out.push_str(&format!(
            "{} outside the change: jazyk follow-ups --all\n",
            counted(n, "follow-up")
        ));
    }
    out.push_str(&background_text(&v["background"]));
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

// The arguments of a `sync`: the ones of a file, and the ones of the options after them.
// Mirrors docs/frontends/cli.md#jazyk-sync.
fn sync_args(here: &Here, opts: &Options) -> Result<Value, String> {
    let mut args = Map::new();
    if let Some(file) = &opts.input {
        let text = if file == "-" {
            std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())
        } else {
            std::fs::read_to_string(here.cwd.join(file)).map_err(|e| e.to_string())
        }
        .map_err(|e| format!("cannot read --input {file}: {e}"))?;
        let value: Value =
            serde_norway::from_str(&text).map_err(|e| format!("--input {file}: {e}"))?;
        match value {
            Value::Object(fields) => args = fields,
            Value::Null => {}
            _ => return Err(format!("--input {file} holds no mapping of arguments")),
        }
    }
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
    let pair = |option: &str, text: &str| -> Result<(String, Vec<String>), String> {
        let (left, right) = text
            .rsplit_once('=')
            .filter(|(l, r)| !l.trim().is_empty() && !r.trim().is_empty())
            .ok_or_else(|| format!("{option} takes NAME=PATH[,PATH...], got `{text}`"))?;
        let paths = right
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| here.path(p))
            .collect();
        Ok((here.path(left.trim()), paths))
    };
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
    add("links", links);
    add("components", components);
    add(
        "confirm",
        opts.confirm.iter().map(|c| json!(here.path(c))).collect(),
    );
    add(
        "unlink",
        opts.unlink.iter().map(|u| json!(here.path(u))).collect(),
    );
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
    answer(
        trace::all_follow_ups(&here.at(opts), &list_args(&scope, opts)),
        opts,
        list_text,
        |_| 0,
    )
}

// The gate of a change: no session, no model, and nothing written.
// Mirrors docs/frontends/cli.md#strict-check.
pub fn run_strict(opts: &Options) -> i32 {
    let here = Here::of(opts);
    let mut at = here.at(opts);
    at.looks = false;
    answer(
        trace::all_follow_ups(&at, &json!({"scope": "change", "severity": "warning"})),
        opts,
        list_text,
        |v| i32::from(!list(&v["items"]).is_empty()),
    )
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
                        "dismissed: {}\nleft in the change: {left}\n",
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
            links: vec!["b.md#one=y.go, z.go".into()],
            confirm: vec!["lnk:b".into()],
            dry_run: true,
            ..Default::default()
        };
        assert_eq!(
            sync_args(&here, &opts).unwrap(),
            json!({
                "links": [
                    {"intent": "a.md", "files": ["x.go"]},
                    {"intent": "b.md#one", "files": ["y.go", "z.go"]},
                ],
                "confirm": ["change", "lnk:b"],
                "dryRun": true,
            })
        );
        let bad = Options {
            links: vec!["b.md".into()],
            ..Default::default()
        };
        assert!(sync_args(&here, &bad).unwrap_err().contains("--link"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
