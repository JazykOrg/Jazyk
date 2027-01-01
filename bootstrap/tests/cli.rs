// The command line as a user meets it: the built binary run in a scratch directory
// with a private HOME, no LLM endpoint, and a fake container engine on PATH. Only
// commands that answer before any work starts (help, usage errors) and the task
// commands' read paths run. Mirrors docs/frontends/cli.md#help.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const COMMANDS: &[&str] = &[
    "init",
    "setup",
    "compile",
    "sets",
    "trace",
    "sync",
    "follow-ups",
    "dismiss",
    "revert",
    "call",
    "check",
    "watch",
    "decompile",
    "status",
    "preview",
    "explain",
    "ripple",
    "context",
    "query",
    "gen",
    "test",
    "codegen",
    "testgen",
    "docsgen",
    "agent",
    "lsp",
    "viewer",
    "gui",
    "web",
    "mcp",
    "monitor",
    "release",
    "answer",
    "spend",
    "acp",
    "benchmark",
    "replay",
    "tasks",
    "runs",
    "run",
    "run-status",
    "run-log",
    "run-cancel",
    "claude",
    "vscode",
    "cursor",
    "zed",
];

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jazyk-cli-{}-{}-{}",
            tag,
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("work")).unwrap();
        // A container engine that answers the readiness probe and nothing else.
        let engine = dir.join("bin/docker");
        std::fs::write(
            &engine,
            "#!/bin/sh\nif [ \"$1\" = info ]; then echo '{}'; exit 0; fi\necho \"fake engine refuses $1\" 1>&2\nexit 1\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        Scratch { dir }
    }

    fn work(&self) -> PathBuf {
        self.dir.join("work")
    }

    fn project(&self) -> &Self {
        std::fs::create_dir_all(self.work().join(".jazyk")).unwrap();
        std::fs::write(
            self.work().join(".jazyk/jazyk.toml"),
            "version = 1\n\n[[sets]]\nid = \"ds_main\"\nname = \"Main\"\ndocs = [\"docs/**/*.md\"]\n",
        )
        .unwrap();
        self
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.work(), args)
    }

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_jazyk"))
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("HOME", self.dir.join("home"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.join("bin").display()),
            )
            .env("JAZYK_LLM_BASE_URL", "http://127.0.0.1:9/unreachable")
            .output()
            .unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).to_string()
}

#[test]
fn launcher_setup_skips_summary_during_held_commit() {
    let scratch = Scratch::new("setup-held-commit");
    scratch.project();
    let local = scratch.work().join(".jazyk/ds_main/local");
    std::fs::create_dir_all(&local).unwrap();
    let lock = std::fs::File::create(local.join(".lock")).unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();
    std::fs::write(local.join(".committing"), "1").unwrap();

    let started = std::time::Instant::now();
    let output = scratch.run(&["--setup"]);
    let elapsed = started.elapsed();
    drop(lock);

    let stdout = text(&output.stdout);
    let stderr = text(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stdout.contains("Project summary skipped during setup"),
        "{stdout}"
    );
    assert!(stdout.contains("IDEs"), "{stdout}");
    assert!(!stderr.contains("store-busy:"), "{stderr}");
    assert!(elapsed < std::time::Duration::from_secs(5), "{elapsed:?}");
}

#[track_caller]
fn usage_error(out: &Output, needle: &str) {
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains(needle), "{}", text(&out.stderr));
    assert!(out.stdout.is_empty(), "{}", text(&out.stdout));
}

// Top-level help in each spelling exits 0 on stdout and lists the commands.
#[test]
fn top_level_help_lists_every_command() {
    let s = Scratch::new("top-help");
    for args in [&["--help"][..], &["-h"], &["help"]] {
        let out = s.run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        let help = text(&out.stdout);
        assert!(help.contains("--help, -h"), "{help}");
        // Aliases, launcher choices (listed on one line), and the replay and task
        // commands (documented under their own pages) are not lines of their own.
        let unlisted = [
            "codegen",
            "testgen",
            "vscode",
            "cursor",
            "zed",
            "claude",
            "replay",
            "tasks",
            "runs",
            "run",
            "run-status",
            "run-log",
            "run-cancel",
        ];
        for cmd in COMMANDS.iter().filter(|c| !unlisted.contains(c)) {
            assert!(
                help.contains(cmd),
                "`{cmd}` missing from the top-level help"
            );
        }
    }
}

// Every command's `--help` (and `-h`, before or after the command) prints its usage
// and exits 0, in a project or not, without starting anything.
#[test]
fn every_command_prints_its_help_and_exits_zero() {
    let s = Scratch::new("cmd-help");
    for cmd in COMMANDS {
        for args in [vec![*cmd, "--help"], vec!["-h", *cmd]] {
            let out = s.run(&args);
            assert_eq!(
                out.status.code(),
                Some(0),
                "{args:?}: {}",
                text(&out.stderr)
            );
            let help = text(&out.stdout);
            let shown = match *cmd {
                "codegen" | "testgen" => "gen",
                "web" => "gui",
                c => c,
            };
            assert!(
                help.starts_with(&format!("usage: jazyk {shown}")),
                "{args:?}: {help}"
            );
        }
    }
    // Nothing was created by asking.
    assert_eq!(std::fs::read_dir(s.work()).unwrap().count(), 0);
}

// An unknown command is a usage error pointing at the top-level help, asked with
// --help or not.
#[test]
fn an_unknown_command_exits_two() {
    let s = Scratch::new("unknown-cmd");
    for args in [&["frobnicate"][..], &["frobnicate", "--help"]] {
        let out = s.run(args);
        usage_error(&out, "unknown command `frobnicate`");
        assert!(text(&out.stderr).contains("`jazyk --help`"));
    }
}

// Unknown options, options a command does not take, a value option without its
// value, and a number option with text are usage errors naming the command's help.
#[test]
fn bad_options_exit_two_naming_the_commands_help() {
    let s = Scratch::new("options");
    s.project();
    usage_error(&s.run(&["status", "--bogus"]), "unknown option `--bogus`");
    usage_error(&s.run(&["--bogus", "status"]), "unknown option `--bogus`");
    usage_error(&s.run(&["status", "-x"]), "unknown option `-x`");
    usage_error(
        &s.run(&["check", "--sessions", "0"]),
        "`check` does not take --sessions",
    );
    usage_error(&s.run(&["status", "--set"]), "--set takes a value");
    usage_error(
        &s.run(&["context", "--depth", "deep", "ent:x"]),
        "--depth takes a whole number, got `deep`",
    );
    usage_error(
        &s.run(&["gui", "--port", "-1"]),
        "--port takes a whole number",
    );
    let out = s.run(&["status", "--bogus"]);
    assert!(
        text(&out.stderr).contains("`jazyk status --help`"),
        "{}",
        text(&out.stderr)
    );
    // Bare `jazyk` with a bad option is a usage error too.
    usage_error(&s.run(&["--bogus"]), "unknown option `--bogus`");
}

// Arity: too many positional arguments is a usage error stating what the command
// takes; a required argument that is missing is one too.
#[test]
fn positional_arity_is_checked_per_command() {
    let s = Scratch::new("arity");
    s.project();
    usage_error(&s.run(&["status", "extra"]), "`status` takes no arguments");
    usage_error(
        &s.run(&["preview", "a", "b"]),
        "`preview` takes one argument (got `a`, `b`)",
    );
    usage_error(&s.run(&["spend", "a", "b", "c"]), "at most 2 arguments");
    usage_error(&s.run(&["tasks", "x"]), "`tasks` takes no arguments");
    usage_error(&s.run(&["run"]), "`run` takes a task id");
    usage_error(&s.run(&["run-status"]), "`run-status` takes a run id");
    usage_error(&s.run(&["run-log"]), "`run-log` takes a run id");
    usage_error(&s.run(&["run-cancel"]), "`run-cancel` takes a run id");
    usage_error(&s.run(&["run", "a", "b"]), "`run` takes one argument");
    usage_error(&s.run(&["query"]), "`query` takes the text");
    usage_error(&s.run(&["context"]), "`context` takes a target");
}

// The task commands: outside a project they are refused (1); inside one, `tasks`
// and `runs` print the runtime's JSON with the engine's readiness, and a run id
// that does not exist is refused (1), never a usage error.
#[test]
fn task_commands_answer_json_in_a_project_and_refuse_outside() {
    let s = Scratch::new("tasks");
    let outside = s.run(&["tasks"]);
    assert_eq!(outside.status.code(), Some(1), "{}", text(&outside.stderr));
    assert!(text(&outside.stderr).starts_with("jazyk: "));
    s.project();
    for cmd in ["tasks", "runs"] {
        let out = s.run(&[cmd]);
        assert_eq!(out.status.code(), Some(0), "{cmd}: {}", text(&out.stderr));
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{cmd}: {e}: {}", text(&out.stdout)));
        assert!(v.is_object(), "{v}");
        assert!(text(&out.stdout).contains("available"), "{v}");
    }
    for cmd in ["run-status", "run-log", "run-cancel"] {
        let out = s.run(&[cmd, "no-such-run"]);
        assert_eq!(out.status.code(), Some(1), "{cmd}: {}", text(&out.stderr));
        assert!(text(&out.stderr).starts_with("jazyk: "), "{cmd}");
    }
    let out = s.run(&["run", "no-such-task"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    // From a subfolder the project is found by walking up.
    std::fs::create_dir_all(s.work().join("docs/deep")).unwrap();
    let out = s.run_in(&s.work().join("docs/deep"), &["tasks"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

// The loop of a feature on the command line: what a file is for, a link, a text that
// moves on without its code, and the gate a review runs. No model answers here, so
// none is asked. Mirrors docs/frontends/cli.md#jazyk-trace and #strict-check.
#[test]
fn the_loop_links_documents_to_code_without_a_model() {
    let s = Scratch::new("loop");
    s.project();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(s.work())
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
    };
    let write = |path: &str, content: &str| {
        let file = s.work().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    };
    let ran = |code: i32, args: &[&str]| -> String {
        let out = s.run(args);
        let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
        assert_eq!(out.status.code(), Some(code), "{args:?}: {all}");
        all
    };
    git(&["init", "-q", "-b", "main"]);
    write(
        "docs/alarm.md",
        "# Alarm\n\n## Snooze\n\nAn alarm sleeps nine minutes.\n",
    );
    write("src/alarm/snooze.py", "NAP = 9\n");
    git(&["add", "-A"]);
    git(&["commit", "-qm", "start"]);
    assert!(ran(0, &["trace"]).contains("change against HEAD: 0 sections, 0 source files"));

    let link = "docs/alarm.md#snooze=src/alarm/snooze.py";
    let done = ran(0, &["sync", "--link", link]);
    assert!(
        done.contains("commit it with your change: 1 link"),
        "{done}"
    );
    let shown = ran(0, &["trace", "src/alarm/snooze.py"]);
    assert!(shown.contains("docs/alarm.md#/alarm/snooze"), "{shown}");
    assert!(shown.contains("current"), "{shown}");
    // From a folder below, a path is read from there.
    let below = s.run_in(&s.work().join("src/alarm"), &["trace", "snooze.py"]);
    assert!(text(&below.stdout).contains("docs/alarm.md#/alarm/snooze"));
    assert!(ran(0, &["check", "--strict"]).contains("follow-ups: none"));

    // The text moves on and its code does not: a review stops here.
    write(
        "docs/alarm.md",
        "# Alarm\n\n## Snooze\n\nAn alarm sleeps five minutes.\n",
    );
    let open = ran(1, &["check", "--strict"]);
    let id = open
        .split_whitespace()
        .find(|w| w.starts_with("f:intent-changed:lnk:"))
        .unwrap_or_else(|| panic!("{open}"))
        .to_string();
    // Confirming is offered once the code changed too.
    let offer = format!(
        "$ jazyk sync --confirm {}\n",
        id.trim_start_matches("f:intent-changed:")
    );
    assert!(!open.contains(&offer), "{open}");
    ran(1, &["follow-ups", "--strict"]);
    ran(0, &["follow-ups"]);
    assert!(ran(2, &["dismiss", &id]).contains("--reason"));
    ran(
        0,
        &["dismiss", &id, "--reason", "the code reads the document"],
    );
    ran(0, &["check", "--strict"]);
    ran(0, &["dismiss", &id, "--undo"]);
    let listed = ran(0, &["follow-ups", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(v["items"][0]["id"], id.as_str(), "{v}");
    write("src/alarm/snooze.py", "NAP = 5\n");
    let listed = ran(0, &["follow-ups"]);
    assert!(listed.contains(&offer), "{listed}");
    ran(0, &["sync", "--confirm", "change"]);
    ran(0, &["check", "--strict"]);

    // A wrong item is an exit code, and the right one beside it is recorded.
    let v = ran(
        1,
        &[
            "sync",
            "--link",
            "docs/alarm.md=src/alarm/snoze.py",
            "--link",
            link,
        ],
    );
    assert!(v.contains("src/alarm/snooze.py"), "{v}");
    ran(2, &["trace", "src/alarm/snoze.py"]);
    ran(1, &["revert", "g7"]);
    // Only the link and the store's version were written.
    let out = Command::new("git")
        .arg("-C")
        .arg(s.work())
        .args(["status", "--porcelain", "-uall", "--", ".jazyk/ds_main"])
        .output()
        .unwrap();
    let written = text(&out.stdout);
    let written: Vec<&str> = written.lines().collect();
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(
        written[0].contains("gen/links/lnk~alarm-snooze-"),
        "{written:?}"
    );
    assert!(written[1].ends_with("store.yaml"), "{written:?}");

    // An agent asks, a person answers, and the next agent acts on it. No session starts.
    let waiting = |s: &str| ran(0, &["answer"]).contains(s);
    assert!(waiting("no question waits for a person"));
    let ask = "docs/alarm.md#snooze=Does it sleep twice?";
    ran(0, &["sync", "--ask", ask]);
    let listed = ran(0, &["answer"]);
    let id = listed.split_whitespace().next().unwrap().to_string();
    assert!(id.starts_with("diag:question-"), "{listed}");
    assert!(listed.contains("Does it sleep twice?"), "{listed}");
    assert!(ran(1, &["answer", &id]).contains("for the next agent"));
    ran(2, &["answer", "--text", "No."]);
    ran(1, &["answer", "diag:none", "--text", "No."]);
    let done = ran(0, &["answer", &id, "--text", "No, once."]);
    assert!(done.contains("the next agent finds it"), "{done}");
    assert!(waiting("no question waits for a person"));
    let listed = ran(1, &["follow-ups", "--strict"]);
    assert!(
        listed.contains("answered: \u{201c}No, once.\u{201d}"),
        "{listed}"
    );
    ran(0, &["dismiss", &id, "--reason", "the document says so"]);
    ran(0, &["follow-ups", "--strict"]);
}

// An agent in a folder that no MCP server serves compiles its own change, one process per
// call. Mirrors docs/frontends/cli.md#jazyk-call.
#[test]
fn an_agent_without_a_server_compiles_its_change() {
    let s = Scratch::new("call");
    s.project();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(s.work())
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
    };
    let doc = s.work().join("docs/alarm.md");
    std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
    std::fs::write(&doc, "# Alarm\n\n## Snooze\n\nIt's a short sleep.\n").unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "start"]);
    let quote = "An alarm sleeps nine minutes.";
    std::fs::write(&doc, format!("# Alarm\n\n## Snooze\n\n{quote}\n")).unwrap();

    // `sync` prints the command that opens the text, ready to run.
    let synced = text(&s.run(&["sync"]).stdout);
    let offer = synced.split("itself: jazyk ").nth(1).unwrap();
    let offer = offer.split(", or ").next().unwrap();
    let (command, json) = offer.split_once(" '").unwrap();
    let mut args: Vec<&str> = command.split(' ').collect();
    args.push(json.trim_end_matches('\''));
    let opened = s.run(&args);
    let opened = text(&opened.stdout);
    assert!(opened.contains("\ninstructions:\n"), "{opened}");
    assert!(opened.contains(quote), "{opened}");
    let work = opened.split("--work ").nth(1).unwrap();
    let work = work.split_whitespace().next().unwrap();

    let batch = |quote: &str| {
        serde_json::json!({"summary": "read it", "edits": [{"section": "docs/alarm.md#/alarm/snooze",
            "entities": [{"name": "Alarm", "quote": quote}],
            "requirements": [{"statement": quote, "quote": quote, "entities": ["Alarm"]}],
            "coverage": "covered", "justification": "It is a requirement."}]})
        .to_string()
    };
    let input = s.work().join("batch.json");
    let done = |batch: String| {
        std::fs::write(&input, batch).unwrap();
        s.run(&["call", "done", "--work", work, "--input", "batch.json"])
    };
    let refused = done(batch("An alarm sleeps ten minutes."));
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stdout));
    assert!(text(&refused.stdout).contains("quote-not-found"));
    let saved = done(batch(quote));
    let said = format!("{}{}", text(&saved.stdout), text(&saved.stderr));
    assert_eq!(saved.status.code(), Some(0), "{said}");
    assert!(said.contains("\"verdict\": \"converged\""), "{said}");
    assert!(!text(&s.run(&["sync"]).stdout).contains("not in the graph yet"));
    let gone = s.run(&["call", "done", "--work", "w-none"]);
    assert_eq!(gone.status.code(), Some(2), "{}", text(&gone.stderr));
}

// A release of one section, of the change, and of nothing that does not exist.
// Mirrors docs/frontends/cli.md#jazyk-release.
#[test]
fn a_release_can_cover_a_part() {
    let s = Scratch::new("release");
    s.project();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(s.work())
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
    };
    let page = s.work().join("docs/alarm.md");
    let write = |rings: &str| {
        let alarm =
            format!("# Alarm\n\nIt rings.\n\n## Snooze\n\nIt sleeps.\n\n## Sound\n\n{rings}\n");
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();
        std::fs::write(&page, alarm).unwrap();
    };
    let ran = |code: i32, args: &[&str]| -> String {
        let out = s.run(args);
        let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
        assert_eq!(out.status.code(), Some(code), "{args:?}: {all}");
        all
    };
    let approved = || {
        let set = std::fs::read_dir(s.work().join(".jazyk")).unwrap();
        let mut sets = set.filter_map(|e| Some(e.ok()?.path().join("local/control.yaml")));
        let control = sets.find(|path| path.is_file()).unwrap();
        std::fs::read_to_string(control).unwrap()
    };
    git(&["init", "-q", "-b", "main"]);
    write("It rings.");
    git(&["add", "-A"]);
    git(&["commit", "-qm", "start"]);

    let v = ran(2, &["release", "compile", "--select", "change"]);
    assert!(v.contains("the change touched no section"), "{v}");
    let v = ran(2, &["release", "generate", "--select", "docs/alarm.md"]);
    assert!(v.contains("jazyk release compile"), "{v}");
    ran(2, &["release", "compile", "--select", "docs/none.md"]);
    let v = ran(
        2,
        &["release", "compile", "--select", "docs/alarm.md#snoze"],
    );
    assert!(v.contains("/alarm/snooze"), "{v}");

    let v = ran(
        0,
        &["release", "compile", "--select", "docs/alarm.md#snooze"],
    );
    assert!(v.contains("1 changed section(s) asked for;"), "{v}");
    let one = approved();
    assert!(one.contains("docs/alarm.md#/alarm/snooze:"), "{one}");
    assert!(!one.contains("/alarm/sound"), "{one}");
    write("It rings twice.");
    let v = ran(0, &["release", "compile", "--select", "change"]);
    assert!(v.contains("same --select"), "{v}");
    let both = approved();
    assert!(
        both.contains("/alarm/snooze:") && both.contains("/alarm/sound:"),
        "{both}"
    );
}
