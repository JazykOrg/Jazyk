use crate::vfs::VPathExt;
use crate::{acp, benchmark, cli, docsgen, gen, lsp, mcp, render, replay, store};
// Load a .env file by walking up from the current directory. Does not override existing env vars.
fn load_dotenv() {
    let mut dir = std::env::current_dir().ok();
    while let Some(d) = dir {
        let f = d.join(".env");
        if f.vexists() {
            if let Ok(content) = crate::vfs::read_to_string(&f) {
                for line in content.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = line.split_once('=') {
                        let k = k.trim();
                        let v = v.trim().trim_matches('"');
                        if std::env::var(k).is_err() {
                            std::env::set_var(k, v);
                        }
                    }
                }
            }
            break;
        }
        dir = d.parent().map(|p| p.to_path_buf());
    }
}

// The commands in four groups, what a person types most first and what programs
// spawn last, in the order docs/frontends/cli.md#help lists them.
pub(crate) const COMMAND_GROUPS: &[(&str, &[(&str, &str)])] = &[
    ("start here", &[
        ("", "choose a launcher target; the recent choice is highlighted"),
        ("<choice> [--agent NAME]", "set up and start one launcher choice: code, vscode, paseo, cursor, zed, idea, phpstorm, webstorm, pycharm, goland, rustrover, clion, rider, rubymine, claude, codex, gemini, opencode, pi, droid"),
        ("init [--mcp LIST] [--agent NAME] [--acp LIST]", "initialize a project here: an empty .jazyk/jazyk.toml and the jazyk section of AGENTS.md"),
        ("setup [ide] [--list] [--remove NAMES]", "check, add, or remove jazyk in IDEs and coding agents"),
        ("gui [--port N]", "open Jazyk Web (alias: jazyk web); serve the local API, events, and LSP"),
        ("sets list|add|update|remove|preview", "manage independent document sets"),
        ("status [--set ID] [--json] [--costs]", "every set's state and board on one line each; with --set, that set in full"),
        ("version [--json]", "this jazyk's version, commit, store version, and protocol; --version prints the version line alone"),
        ("compile [path...] [--sessions N] [--select PATH] [--record]", "run one build: sessions resolve goals until the board converges"),
        ("benchmark [case...]", "grade the configured agent and model"),
    ]),
    ("actions on the project", &[
        ("sync [--link INTENT=FILE] [--confirm change]", "link the change's sections to their code, and list what it left open"),
        ("check [--strict]", "compile with model sessions, then exit non-zero on error diagnostics (CI); --strict checks the change without a model"),
        ("watch", "recompile on change, one line per goal"),
        ("gen [entity...]", "resolve the bind and generate goals into the deliverable (--force)"),
        ("test [target...]", "resolve the verify goals (--kind programmatic|llm, --list, --audit, --force)"),
        ("decompile [path...]", "draft docs describing what unclaimed code does"),
        ("docsgen", "render the requirements documents, entity cards, level and diagram pages"),
        ("release [compile|generate]", "ask an attached agent to compile, approve generation, without running anything"),
        ("answer <diag|goal> [--option N | --text T]", "answer a prompted diagnostic; without a reply, list its options"),
        ("ratify [document...] [--accept | --retract]", "read and answer the sentences proposed for a document together"),
        ("dismiss <follow-up> --reason TEXT", "accept one follow-up as it is, until what it is about changes"),
        ("revert <generation>", "undo one conversational graph edit"),
        ("spend <generation> <tokens> [--cached N]", "record what an external agent's session billed on its journal entry"),
        ("replay [file|dir...]", "run scripted tool-call replays against the harness, no model"),
        ("tasks | runs", "the project's task definitions (runs: with recent run history), as JSON"),
        ("run <task-id>", "submit one finite task and print its durable run"),
        ("run-status | run-log | run-cancel <run-id>", "inspect, read the log of, or cancel one task run"),
    ]),
    ("inspect", &[
        ("trace [path...] [--suggest]", "what implements a document, and what a source file is for"),
        ("follow-ups [path] [--all] [--strict]", "what the change, or the project, left open; --strict exits non-zero on what the change broke"),
        ("preview [goal|target|batch]", "the next session's prompt, exactly as the model receives it"),
        ("explain [goal|target]", "why a goal exists, or what a change to a target opens"),
        ("ripple [root] [--back]", "walk a change's cascade through the journal (id, g412, or doc)"),
        ("context <target>", "what the `load` tool renders (--depth N, --expand HANDLE)"),
        ("query <text> [--json]", "search entities"),
        ("viewer [--out FILE]", "render the graph to a self-contained HTML page"),
    ]),
    ("run by IDEs and agents, not by hand", &[
        ("call <tool> [JSON] [--work ID]", "one tool of the MCP server, in a folder that no server serves; --list names the tools"),
        ("mcp <toolsets>", "the MCP server: all, compile,generate,verify,runtime,decompile,benchmark,chat,graph"),
        ("acp [install --ide CLIENT]", "the IDE-facing ACP proxy; `install` registers it with an editor"),
        ("lsp", "language server over stdio (reads the graph; writes only through its explicit commands)"),
        ("agent", "the embedded ACP agent over stdio (spawned by the bridge)"),
        ("monitor [--json] [--once]", "print ready and blocked goals as the state changes; --once exits at the first"),
    ]),
];

pub(crate) fn top_usage() -> String {
    let mut s = String::new();
    s.push_str("jazyk: natural language compiler (goal-based)\n\n");
    s.push_str("usage: jazyk [command] [options]\n");
    let width = COMMAND_GROUPS
        .iter()
        .flat_map(|(_, cs)| cs.iter().map(|(u, _)| u.len()))
        .max()
        .unwrap_or(0)
        + 2;
    for (group, commands) in COMMAND_GROUPS {
        s.push_str(&format!("\n{}:\n", group));
        for (usage, what) in *commands {
            s.push_str(&format!(
                "  jazyk {:<width$} {}\n",
                usage,
                what,
                width = width
            ));
        }
    }
    s.push_str("\noptions: --agent NAME  --llm-base-url URL  --model M  --api-key K  --llm-api API  --reasoning-summary MODE  --out DIR\n");
    s.push_str(
        "         --verbose, -v   the full session trace: prompts, payloads, the goal cascade\n",
    );
    s.push_str("         --quiet, -q     only the board summary, gc bursts, and the verdict\n");
    s.push_str("         --help, -h      print help and exit\n");
    s.push_str("         --version, -V   print the version and exit\n");
    s.push_str("         --setup         choose a launcher target and agent again\n");
    s.push_str(
        "\n`jazyk <command> --help` prints that command's arguments, options, and exit codes.\n",
    );
    s
}

fn usage() -> ! {
    eprintln!("{}", top_usage());
    std::process::exit(2);
}

// A usage error: the message, then where the right form is written. Exit 2, the
// code every usage error carries. Mirrors docs/frontends/cli.md#help.
fn usage_error(cmd: &str, msg: &str) -> ! {
    if cmd.is_empty() || cmd_usage(cmd).is_none() {
        eprintln!("jazyk: {}; `jazyk --help` lists the commands", msg);
    } else {
        eprintln!(
            "jazyk: {}; `jazyk {} --help` shows its arguments and options",
            msg, cmd
        );
    }
    std::process::exit(2);
}

// The options every command accepts: the common options and the trace levels.
const COMMON_OPTIONS: &[&str] = &[
    "--set",
    "--setup",
    "--help",
    "-h",
    "--out",
    "--llm-base-url",
    "--model",
    "--api-key",
    "--llm-api",
    "--reasoning-summary",
    "--agent",
    "--verbose",
    "-v",
    "--quiet",
    "-q",
];

// Options that take a value; a bare one at the end of the line is a usage error.
const VALUE_OPTIONS: &[&str] = &[
    "--paseo-home",
    "--set",
    "--docs",
    "--source",
    "--roots",
    "--name",
    "--llm-base-url",
    "--model",
    "--api-key",
    "--llm-api",
    "--reasoning-summary",
    "--out",
    "--depth",
    "--expand",
    "--kind",
    "--port",
    "--gui-url",
    "--mcp",
    "--agent",
    "--acp",
    "--ide",
    "--remove",
    "--only",
    "--project",
    "--goal",
    "--sessions",
    "--select",
    "--option",
    "--text",
    "--build-token",
    "--cancel-file",
    "--edit-sink",
    "--cached",
    "--base",
    "--query",
    "--link",
    "--component",
    "--confirm",
    "--unlink",
    "--ask",
    "--propose",
    "--authored",
    "--input",
    "--severity",
    "--reason",
    "--work",
];

// How many positional arguments a command takes (None: any number), and the
// options it honors beyond the common ones. A command's help lists exactly these.
// Mirrors docs/frontends/cli.md#help.
pub(crate) fn command_shape(cmd: &str) -> Option<(Option<usize>, &'static [&'static str])> {
    Some(match cmd {
        "init" => (Some(0), &["--mcp", "--acp"]),
        "setup" => (Some(1), &["--list", "--remove"]),
        "paseo" => (Some(0), &["--paseo-home"]),
        c if c != "gui" && crate::start::choice(c).is_some() => (Some(0), &[]),
        "compile" => (
            None,
            &["--sessions", "--no-backlog", "--select", "--record"],
        ),
        "sets" => (
            Some(2),
            &["--docs", "--source", "--roots", "--name", "--json"],
        ),
        "check" => (Some(0), &["--strict", "--base", "--json"]),
        "watch" => (Some(0), &[]),
        "trace" => (None, &["--query", "--suggest", "--base", "--json"]),
        "sync" => (
            Some(0),
            &[
                "--link",
                "--component",
                "--confirm",
                "--unlink",
                "--ask",
                "--propose",
                "--authored",
                "--input",
                "--dry-run",
                "--base",
                "--json",
            ],
        ),
        "follow-ups" => (
            Some(1),
            &[
                "--all",
                "--kind",
                "--severity",
                "--strict",
                "--base",
                "--json",
            ],
        ),
        "dismiss" => (Some(1), &["--reason", "--undo", "--base", "--json"]),
        "revert" => (Some(1), &["--json"]),
        "call" => (Some(2), &["--input", "--work", "--list", "--json"]),
        "decompile" => (None, &[]),
        "status" => (Some(0), &["--json", "--costs"]),
        "version" => (Some(0), &["--json"]),
        "preview" | "explain" => (Some(1), &[]),
        "ripple" => (Some(1), &["--back"]),
        "context" => (Some(1), &["--depth", "--expand"]),
        "query" => (None, &["--json"]),
        "gen" => (None, &["--force"]),
        "test" => (None, &["--kind", "--list", "--audit", "--force"]),
        "codegen" | "testgen" => (None, &[]),
        "docsgen" | "agent" => (Some(0), &[]),
        // LSP clients append `--stdio` to name the transport (docs/frontends/cli.md#jazyk-lsp).
        "lsp" => (Some(0), &["--stdio"]),
        "viewer" => (Some(0), &[]),
        "gui" => (
            Some(0),
            &[
                "--port",
                "--no-open",
                "--watch",
                "--gui-url",
                "--no-token",
                "--dev",
            ],
        ),
        "mcp" => (
            Some(1),
            &[
                "--write",
                "--ephemeral",
                "--only",
                "--build-token",
                "--cancel-file",
                "--packaged",
                "--serve-files",
                "--all-tools",
                "--edit-sink",
            ],
        ),
        "monitor" => (Some(0), &["--json", "--once"]),
        "release" => (Some(1), &["--select"]),
        "answer" => (Some(1), &["--option", "--text"]),
        "ratify" => (None, &["--accept", "--retract", "--json"]),
        "spend" => (Some(2), &["--cached"]),
        "acp" => (Some(2), &["--ide"]),
        "benchmark" => (None, &["--project", "--goal", "--force"]),
        "replay" => (None, &[]),
        "merge-file" => (Some(4), &[]),
        "tasks" | "runs" => (Some(0), &[]),
        "run" | "run-status" | "run-log" | "run-cancel" => (Some(1), &[]),
        _ => return None,
    })
}

const COMMON_LLM: &str = "common: --llm-base-url URL  --model M  --api-key K  --llm-api API  --reasoning-summary MODE  --out DIR";
const COMMON_OUT: &str =
    "common: --out DIR   the out directory (default <root>/.jazyk/<set-id>/; requires --set)";

pub(crate) fn cmd_usage(cmd: &str) -> Option<String> {
    let s = match cmd {
        "sets" => "usage: jazyk sets list|add|update|remove|preview [NAME] [--docs GLOB] [--source GLOB] [--roots GLOB] [--name NAME]\n\nSelections are repeatable. Paths are relative to the project folder. Output is JSON (--json).".to_string(),
        "paseo" => "usage: jazyk paseo [--paseo-home PATH]\n\nRegister Jazyk ACP and reload an existing Paseo server. Opens no GUI and starts no daemon.\n\n--paseo-home PATH selects and remembers the local server home for this project. Without it, reuse the saved home, PASEO_HOME, or ~/.paseo.\n\nexit: 0 when reloaded, 1 when configuration or reload fails".to_string(),
        c if c != "gui" && crate::start::choice(c).is_some() => {
            let ch = crate::start::choice(c).unwrap();
            format!(
                "usage: jazyk {} [--agent NAME]\n\n\
                 Set up {} for this project, then start it: the launcher choice of that\n\
                 name (bare `jazyk` lists them all). Setup is idempotent and corrects a\n\
                 stale entry in place. Outside a project the working directory is\n\
                 initialized first.\n\n\
                 options:\n  \
                 --agent NAME   for an IDE: select its agent, saved in .jazyk/local/launcher.toml\n\n\
                 exit: the started program's code; 1 when it is not installed or a setup step failed\n",
                c, ch.name
            )
        }
        "setup" => "usage: jazyk setup [ide|agents-md|trust] [--list] [--remove NAMES|all]\n\n\
             Check, add, and remove jazyk in IDEs (the Jazyk agent) and coding agents\n\
             (jazyk tools over MCP). With an IDE (e.g. idea), that IDE's agents;\n\
             without one, everything installed. On a terminal it shows a checklist,\n\
             ticked where jazyk is set up: tick to add, untick to remove.\n\
             `agents-md` writes the jazyk section of AGENTS.md; `trust` trusts the\n\
             project's MCP servers and skills for the Jazyk agent.\n\n\
             options:\n  \
             --list           each agent's state (installed, stale, missing) and file\n  \
             --remove NAMES   comma-separated setup names (claude, codex, ..., jazyk,\n                   \
             agents-md, trust), or all\n\n\
             exit: 0 when done, 1 when a file could not be written, 2 on a usage error"
            .to_string(),
        "init" => "usage: jazyk init [--mcp LIST|all|none] [--agent NAME] [--acp LIST|all|none]\n\n\
             Initialize the current directory as a project root: write a minimal\n\
             jazyk.toml, scaffold docs/ (with a placeholder README.md) and\n\
             deliverable/, and offer agent setup (one checklist of every detected\n\
             coding agent and every installed IDE's Jazyk agent) and the agent\n\
             choice. Existing files are merged or left unchanged with a\n\
             warning, never overwritten. Each flag skips its prompt; a\n\
             non-interactive stdin skips or defaults the rest.\n\n\
             options:\n  \
             --mcp LIST     comma-separated agents whose MCP config gains a jazyk entry\n                 \
                (claude, codex, gemini, opencode, pi, droid, cursor, copilot, zed,\n                 \
                junie, roo, copilot-cli, ai-assistant, cline), all, or none\n  \
             --agent NAME   the ACP agent that does the AI work (embedded, claude, codex, opencode, none)\n  \
             --acp LIST     comma-separated ACP clients to register the Jazyk agent with\n                 \
                (vscode, cursor, zed, jetbrains, neovim, ...), all, or none\n\n\
             exit: 0 when something was set up, 1 when nothing was written"
            .to_string(),
        "compile" => format!(
            "usage: jazyk compile [path...] [--set ID] [--agent NAME] [--sessions N] [--no-backlog]\n\
             \x20                    [--select PART]... [--record]\n\n\
             Run one build per document set: the set --set names, else every set\n\
             claiming one of the paths (a path no set claims is a usage error), else\n\
             every dirty set. The reconciler derives the goal board from the documents\n\
             and the graph; sessions resolve ready goals batch by batch until the\n\
             board converges. Prints what the graph holds and the board summary first, a\n\
             `gc burst:` line as each burst starts, goal lines as goals resolve or fail,\n\
             and the verdict with its counts last.\n\n\
             options:\n  \
             --agent NAME    the agent profile of every session, e.g. claude, codex, embedded\n  \
             --sessions N    run at most N sessions, then stop with an honest incomplete\n  \
             \x20               (0 derives the board without an LLM call)\n  \
             --no-backlog    only read the documents; judgment, reviews, and restructuring\n  \
             \x20               stay open for a later build\n  \
             --select PART   only a part of the documents: PATH, PATH:12-40 (lines),\n  \
             \x20               PATH#SECTION, or `change` for what your change touched\n  \
             --verbose, -v   every session's prompt, the goal cascade, raw payloads\n  \
             --quiet, -q     only the board summary, gc bursts, and the verdict\n  \
             --record        write a graph snapshot per batch to the log directory, for replays\n\
             {}\n\n\
             exit: 0 on converged, also with backlog left (`jazyk status` counts it), 1 on\n\
             incomplete, 2 on a usage error, 3 when the --sessions count ran out before\n\
             every section was read and the same command goes on from there",
            COMMON_LLM
        ),
        "check" => format!(
            "usage: jazyk check [--set ID]\n       jazyk check --strict [--base REF] [--json]\n\n\
             Compile, then exit non-zero if the build ends incomplete or open\n\
             diagnostics of severity error remain. The CI gate.\n\n\
             With --strict: the same as `jazyk follow-ups --strict`. It checks what this\n\
             branch and working tree changed, runs no session, calls no model, and\n\
             writes nothing.\n\n\
             options:\n  \
             --strict        check the change instead of compiling\n  \
             --base REF      the branch or commit the change is compared with\n                  \
             (the default branch when left out)\n  \
             --json          with --strict, one JSON object instead of text\n  \
             --verbose, -v   every session's prompt, the goal cascade, raw payloads\n  \
             --quiet, -q     only the board summary, gc bursts, and the verdict\n\
             {}\n\n\
             exit: 0 converged and clean, 1 otherwise; with --strict 0 when the change\n\
             left no error and no warning, 1 when it did, 2 on a usage error",
            COMMON_LLM
        ),
        "trace" => format!(
            "usage: jazyk trace [path...] [--query TEXT] [--suggest] [--base REF] [--json]\n\n\
             Show what connects documents and code. A document or doc.md#section shows\n\
             the files and tests that implement it. A source file or folder shows the\n\
             sections it is for and the component that owns it. Without a path: what\n\
             this branch and working tree changed. Works without a compile, calls no\n\
             model, and writes nothing.\n\n\
             options:\n  \
             --query TEXT   find sections by their text, and requirements and components\n  \
             --suggest      add candidate files and sections, from git history and names\n  \
             --base REF     the branch or commit the change is compared with\n  \
             --json         the reply of the trace tool instead of text\n\
             {}\n\n\
             exit: 0; 2 when a path names nothing or on a usage error",
            COMMON_OUT
        ),
        "sync" => format!(
            "usage: jazyk sync [--link INTENT=FILE[,FILE...]]... [--component COMPONENT=GLOB[,GLOB...]]...\n                  \
             [--confirm change|ID|SECTION|FILE]... [--unlink ID[=FILE,...]]...\n                  \
             [--ask INTENT=QUESTION]... [--propose SECTION=TEXT]... [--authored SECTION]...\n                  \
             [--input FILE] [--dry-run] [--base REF] [--json]\n\n\
             Record which code implements which section, and list what the change left\n\
             open. Without options it only lists. Starts no session.\n\n\
             options:\n  \
             --link INTENT=FILE      link a section (doc.md#section), a document, or a\n                          \
             requirement to files, beside the ones it is linked to; a test\n                          \
             file is recorded as a test, and FILE::NAME as one test in it\n  \
             --component COMPONENT=GLOB\n                          \
             map a component to the source paths it owns; it is an\n                          \
             entity, or the design section that describes the component\n  \
             --confirm change|ID     say that the code implements the text as both stand:\n                          \
             every link whose text and code this change edited, one link,\n                          \
             section, or follow-up, or every link of a file\n  \
             --unlink ID[=FILE]      remove a link or a mapping, or only the named files,\n                          \
             tests, or paths of it\n  \
             --ask INTENT=QUESTION   leave a question about a section for a person\n  \
             --propose SECTION=TEXT  suggest a text to add to a section of a document a\n                          \
             person owns\n  \
             --authored SECTION      say that you wrote a section of a document a person\n                          \
             owns, so they are asked to review it\n  \
             --input FILE            the arguments of the sync tool as YAML or JSON: all that\n                          \
             the options say, and quotes, test results, requirements, and\n                          \
             suggestions that replace a text; - reads standard input\n  \
             --dry-run               say what would be recorded and write nothing\n  \
             --base REF              the branch or commit the change is compared with\n  \
             --json                  the reply of the sync tool instead of text\n\
             {}\n\n\
             an --input file:\n  \
             links:\n    \
             - intent: calendar.md#attendees\n      \
             quote: The editor expands each group into its members.\n      \
             files: [src/attendees.go]\n      \
             tests: [{{path: src/attendees_test.go, name: TestExpand, result: pass}}]\n  \
             components:\n    \
             - component: design.md#attendees\n      \
             paths: [src/attendees/]\n  \
             confirm: change\n  \
             suggestions:\n    \
             - section: calendar.md#reminders\n      \
             old_text: Reminders fire ten minutes before the event.\n      \
             text: Reminders fire fifteen minutes before the event.\n\n\
             exit: 0; 1 when an item was rejected (the valid ones are recorded); 2 on a usage error",
            COMMON_OUT
        ),
        "follow-ups" => format!(
            "usage: jazyk follow-ups [path] [--all] [--kind KIND[,KIND...]] [--severity LEVEL]\n                        \
             [--strict] [--base REF] [--json]\n\n\
             List what is broken or open between documents, graph, and code, each with\n\
             one action that repairs it: what this change left open, what the whole\n\
             project holds (--all), or what is about one document, file, or folder.\n\
             Calls no model.\n\n\
             options:\n  \
             --all              the whole project instead of the change\n  \
             --kind KIND        only these kinds, e.g. intent-changed,code-gone\n  \
             --severity LEVEL   the least severe one to list: error, warning, or info\n  \
             --strict           the gate of a change: list errors and warnings, write\n                     \
             nothing, and fail on one the change opened\n  \
             --base REF         the branch or commit the change is compared with\n  \
             --json             the reply of the follow_ups tool instead of text\n\
             {}\n\n\
             exit: 0 whatever it finds; with --strict 1 when the change opened an error or a\n\
             warning; 2 on a usage error",
            COMMON_OUT
        ),
        "dismiss" => format!(
            "usage: jazyk dismiss <follow-up> --reason TEXT [--json]\n       jazyk dismiss <follow-up> --undo\n\n\
             Accept one follow-up as it is. It leaves the lists until what it is about\n\
             changes. The decision is committed with the project.\n\n\
             options:\n  \
             --reason TEXT   why it stays as it is\n  \
             --undo          take the decision back\n  \
             --base REF      the branch or commit the change is compared with\n  \
             --json          the reply of the dismiss tool instead of text\n\
             {}\n\n\
             exit: 0; 2 when nothing has this id or on a usage error",
            COMMON_OUT
        ),
        "revert" => format!(
            "usage: jazyk revert <generation> [--set ID] [--json]\n\n\
             Undo one conversational graph edit: put back the nodes it changed. A node\n\
             that changed again since then stays. Documents and code revert through git.\n\n\
             arguments:\n  \
             <generation>   the generation the edit committed, g42 or 42\n\n\
             options:\n  \
             --json   the reply of the revert tool instead of text\n\
             {}\n\n\
             exit: 0; 1 when the generation kept no copy; 2 on a usage error",
            COMMON_OUT
        ),
        "call" => format!(
            "usage: jazyk call <tool> [JSON] [--input FILE] [--work ID] [--json]\n       \
             jazyk call [tool] --list [--json]\n\n\
             Call one tool of the MCP server (`jazyk mcp all`) and print its reply, for an\n\
             agent in a folder that no server serves. Paths in the arguments are relative\n\
             to the project root. A batch stays open between two calls: the reply that\n\
             opens it ends with its --work ID, and each later call on it names that ID.\n\n\
             arguments:\n  \
             <tool>   e.g. begin_goals, done, get_entity, update_requirement\n  \
             JSON     the arguments of the tool as one object\n\n\
             options:\n  \
             --list         name the tools; with a tool, show its arguments\n  \
             --input FILE   read the arguments from a JSON or YAML file, - for stdin\n  \
             --work ID      the open batch the call works on; its first characters do\n  \
             --json         the whole reply as JSON\n\
             {}\n\n\
             exit: 0; 1 when the tool refused the call; 2 on a usage error",
            COMMON_OUT
        ),
        "watch" => format!(
            "usage: jazyk watch [--set ID]\n\n\
             Recompile on file change. Event bursts debounce, and a fingerprint over the\n\
             matched documents decides whether a build runs. An incomplete build retries\n\
             on its own with backoff until a file change resets it. Per build: the board\n\
             summary, one line per goal (opened with its cause, taken by a session,\n\
             resolved with its justification, failed, parked), and the verdict.\n\n\
             options:\n  \
             --verbose, -v   the full compile trace instead of goal lines\n  \
             --quiet, -q     only the board summary, gc bursts, and the verdict\n\
             {}",
            COMMON_LLM
        ),
        "status" => format!(
            "usage: jazyk status [--set ID] [--json] [--costs]\n\n\
             Without --set: one line per document set (state, generation, verdict, board\n\
             counts); --json prints the sets summary instead. With --set:\n\
             summarize status.yaml and the board: the store version and generation, the\n\
             last verdict with its counts, the live board counts (derived from disk the\n\
             way compile derives them), coverage, open diagnostics by severity, the\n\
             medium warning, the shape line (entities per depth, the fan-out histogram),\n\
             the last build's cost, the unattached remainder, the unclaimed report, and\n\
             `next:` lines naming the command that moves the board. Reads only.\n\n\
             options:\n  \
             --json    one JSON object with the same fields instead of text\n  \
             --costs   the journal's cost report instead: tokens by goal kind, by\n            \
             document, per requirement and per criterion, across every build,\n            \
             unmeasured sessions counted apart\n\
             {}",
            COMMON_OUT
        ),
        "version" => "usage: jazyk version [--json]\n\n             Print this jazyk's version: the release number for a release, else the last\n             release, `+`, the commits after it, and the commit (0.2.2+31.ge0fff82 is\n             unreleased, 31 commits after 0.2.2). Then the commit, the store version it\n             reads and writes, and the editor protocol. `jazyk --version` (-V) prints the\n             version line alone. Reads nothing from the project.\n\n             options:\n               --json    one JSON object: version, release, released, commitsAfter,\n                         commit, store, protocol\n\n             exit: 0".to_string(),
        "spend" => format!(
            "usage: jazyk spend <generation> <tokens> [--cached N]\n\n\
             Record what an external agent's session billed on its journal entry, after\n\
             the fact: a session an external agent drove over MCP carries no tokens\n\
             unless the agent reported them (report_spend during the batch, or this\n\
             command on the committed entry). The entry takes tokens, cachedTokens when\n\
             given, and tokensSource: agent, so `jazyk status --costs` counts it as\n\
             agent-reported. Refuses an entry that already carries a figure, a\n\
             generation that is not a session entry, and one the journal does not hold.\n\
             Makes no LLM call; writes the one journal file.\n\n\
             arguments:\n  \
             <generation>   the session entry, g42 or 42\n  \
             <tokens>       the tokens the agent's endpoint billed, input and output\n\n\
             options:\n  \
             --cached N   the input tokens among them served from the prompt cache\n\
             {}\n\n\
             exit: 0; 1 when the entry is missing, is not a session, or already carries a figure; 2 on a bad argument",
            COMMON_OUT
        ),
        "preview" => format!(
            "usage: jazyk preview [goal|target|batch]\n\n\
             Render the next session's prompt exactly as the model would receive it:\n\
             the agent contract, the active skills, the project block, the goals\n\
             block, the loaded set with its handles, and the protocol line naming the\n\
             batch the session claims. With a goal id, the batch that goal would join;\n\
             with a target (a node id, a section reference, a document path), the batch\n\
             of the first ready goal on it; with a batch id (b<generation>-<n>), that\n\
             batch; without an argument, the batch the scheduler would claim next. A\n\
             goal that is not ready renders behind a `not ready:` line. `ratify` and\n\
             `answer` goals have no session; preview prints what the human owes\n\
             instead. Makes no LLM call and writes nothing.\n\n\
             {}\n\n\
             exit: 0 when a prompt was rendered, 1 when nothing rendered (the reason prints)",
            COMMON_OUT
        ),
        "explain" => format!(
            "usage: jazyk explain [goal|target]\n\n\
             For a goal: the change record that produced it, its cause, its class and\n\
             whether it is mandatory, its readiness, what blocks it, and its hints.\n\
             For a target (a node id, a section reference, a document path): the cone\n\
             of goals a change to it would open, plus the derived data a commit would\n\
             recompute. Without an argument: the whole board, one line per goal.\n\
             Makes no LLM call and writes nothing.\n\n\
             {}\n\n\
             exit: 0; 1 when the goal or target is unknown",
            COMMON_OUT
        ),
        "ripple" => format!(
            "usage: jazyk ripple [target|generation|doc] [--back]\n\n\
             Print the ripple DAG rooted at a change: every generation the root led\n\
             to, the goals each generation opened and the sessions that resolved\n\
             them, with causes and one-line justifications. A generation (g412, or\n\
             412) roots the whole-build report with its cost totals; a document path\n\
             roots at the last edit entry that dirtied it; a node id roots at the\n\
             last cascade that touched it. Without an argument, the last build.\n\
             Parked and failed goals print after the tree.\n\n\
             options:\n  \
             --back   walk causes instead of consequences, back to the human edit\n\
             {}\n\n\
             exit: 0; 1 when the root is unknown",
            COMMON_OUT
        ),
        "monitor" => format!(
            "usage: jazyk monitor [--json] [--once]\n\n\
             Watch the docs, the ledger, and the control plane; perform nothing. On\n\
             every state change print the ready goals on the board and which MCP tool\n\
             claims them (`goals`, then `begin_goals`), with blocked goals and their\n\
             reasons, then go quiet until the next change. Gated goals print as\n\
             awaiting release. In manual mode changed text nobody asked for is one\n\
             line: an agent compiles it whenever it wants.\n\n\
             options:\n  \
             --json   one JSON object per notice instead of text\n  \
             --once   block until a goal calls for an agent, print that notice, exit 0\n\
             {}",
            COMMON_OUT
        ),
        "answer" => format!(
            "usage: jazyk answer [diagnostic|goal] [--option N | --text \"...\"]\n\n\
             Answer one question from the terminal: a diagnostic id, a ratify goal\n\
             (resolved to its proposal), or an answer goal. Without an argument,\n\
             list the questions that wait for a person. Without a reply, print\n\
             the question, why it is asked, and its options numbered from 0, and\n\
             exit 1. An option that edits a document lands the edit. The listing\n\
             says which options start a model session, which then runs here.\n\
             The answer to a question an agent left is recorded for the next agent.\n\n\
             options:\n  \
             --option N     choose option N (numbered from 0 in the listing)\n  \
             --text \"...\"   a freeform reply; one of --option and --text, never both\n\
             {}\n\n\
             exit: 0 when the answer landed, 1 when nothing was written (the reason prints),\n\
             2 on a usage error",
            COMMON_OUT
        ),
        "ratify" => format!(
            "usage: jazyk ratify [document...] [--accept | --retract] [--json]\n\n\
             Read the sentences Jazyk proposes for the documents, and answer them a\n\
             document at a time. Without a document, one line per document with what\n\
             waits. With documents, their sentences. Nothing is written until --accept\n\
             or --retract. Calls no model.\n\n\
             options:\n  \
             --accept    write every sentence into its document and quote the facts from it\n  \
             --retract   withdraw the facts instead\n  \
             --json      the same as JSON\n\
             {}\n\n\
             exit: 0 when nothing was asked or every proposal was answered, 1 when one\n\
             stayed open (its reason prints) or a document has none, 2 on a usage error",
            COMMON_OUT
        ),
        "release" => format!(
            "usage: jazyk release [compile|generate] [--select PART]...\n\n\
             Record a release for the named stage (both when unnamed) without running\n\
             anything. The watchers wake, whichever worker is attached does the work.\n\n\
             compile    ask an attached agent to read the changed text. It approves\n\
             \x20          nothing: `jazyk compile` and an agent need no release\n\
             generate   approve the gated criteria, bind, and generate goals, as\n\
             \x20          `jazyk gen` does\n\n\
             Decompilation releases through `jazyk decompile`. Prints how many changed\n\
             sections the release asks for, how many gated goals it approved, and what\n\
             is ready now.\n\n\
             options:\n  \
             --select PART   with `compile`, ask for only a part of the documents, as in\n  \
             \x20               `jazyk compile --select`\n\n\
             {}\n\n\
             exit: 0; 2 on an unknown stage",
            COMMON_OUT
        ),
        "context" => format!(
            "usage: jazyk context <ent:…|req:…|view:…|doc.md#/ref|h:…> [--depth N] [--expand HANDLE]...\n\n\
             Print what the `load` tool renders for a target: the target in full, its\n\
             edges, each neighbor as a stub, and the status block of the loaded set\n\
             with its handles. Exactly what a session sees, under the same context\n\
             budget.\n\n\
             options:\n  \
             --depth N        neighbor depth (default 1)\n  \
             --expand HANDLE  follow the named handle before printing (repeatable)\n\
             {}",
            COMMON_OUT
        ),
        "query" => format!(
            "usage: jazyk query <text> [--json]\n\n\
             Search entities. Prints one `id (name): definition` line per match.\n\n\
             options:\n  \
             --json   one {{\"id\", \"name\", \"definition\"}} object per line instead\n\
             {}\n\n\
             exit: 0 when something matched, 1 when nothing did",
            COMMON_OUT
        ),
        "gen" => format!(
            "usage: jazyk gen [entity...]\n\n\
             Run the built-in worker to develop source and tests together,\n\
             choosing their order within one bounded session per\n\
             entity, and record the manifest in the ledger. With no arguments, cover\n\
             every entity that has at least one requirement, leaf entities first,\n\
             skipping entities whose facts are unchanged.\n\n\
             options:\n  \
             --force   regenerate even when facts are unchanged\n\
             {}",
            COMMON_LLM
        ),
        "test" => format!(
            "usage: jazyk test [target...]\n\n\
             Run verification over the ledger: the verify goals. Entity ids select\n\
             their requirements' rows; requirement ids select rows directly.\n\n\
             options:\n  \
             --kind programmatic|llm   only rows of this kind\n  \
             --list                    print the status table (id, statement, status) without running\n  \
             --audit                   rebuild the ledger from the artifact markers\n  \
             --force                   also rerun verified rows\n\
             {}\n\n\
             exit: 0 when every targeted row is verified, 1 otherwise",
            COMMON_LLM
        ),
        "decompile" => format!(
            "usage: jazyk decompile [path...]\n\n\
             Draft documents describing what the code under the named scopes does\n\
             (default: every scope in the unclaimed report). Records the decompile\n\
             release; with an agent attached and preferred, the agent's watcher does\n\
             the drafting, otherwise the built-in worker runs. Drafts land in the docs\n\
             tree carrying an unratified diagnostic until edited; the next compile\n\
             extracts them and binding self-checks the statements against the code.\n\n\
             {}",
            COMMON_LLM
        ),
        "docsgen" => format!(
            "usage: jazyk docsgen\n\n\
             Render the documentation pages into <out>/docsgen/ without compiling:\n\
             the per-entity requirements documents, the entity cards (entities/), the\n\
             level pages (levels/), and the diagram pages (diagrams/<kind>/). The\n\
             summary counts every page written. The diagrams they embed render with\n\
             them, skipped for unchanged .puml content, so every image link resolves.\n\n\
             {}",
            COMMON_OUT
        ),
        "viewer" => "usage: jazyk viewer [--out FILE]\n\n\
             Render the graph to one self-contained HTML page. An --out ending in .html\n\
             names the file (default <out>/derived/graph.html); otherwise --out is the out\n\
             directory."
            .to_string(),
        "gui" => format!(
            "usage: jazyk gui [--port N] [--no-open] [--watch] [--gui-url URL] [--no-token] [--dev]\n\n\
             Start the GUI's server: the JSON API, the event stream, and the language\n\
             server over WebSocket, then open the editor page at jazyk.dev with the port\n\
             and the token in the address, so the page connects to this server. The\n\
             binary carries no page. Binds 127.0.0.1 only. The busy default port falls\n\
             back to an ephemeral one; an explicit --port that is busy is an error.\n\n\
             options:\n  \
             --port N        the port (default 4680)\n  \
             --no-open       print the address instead of opening the browser\n  \
             --watch         start in watch mode: compile on change (default: queue)\n  \
             --gui-url URL   open another copy of the page (a dev server, a fork) and\n                  \
             admit that origin (default https://jazyk.dev, or JAZYK_GUI_URL)\n  \
             --no-token      disable the session token check (frontend development)\n  \
             --dev           start with the Developer toggle on (the compiler workbench)\n  \
\
             {}",
            COMMON_LLM
        ),
        "mcp" => format!(
            "usage: jazyk mcp <toolsets>\n\n\
             Serve the tool registry over stdio as an MCP server. <toolsets> is a comma\n\
             list of: compile (claim goal batches: goals, begin_goals, done), generate\n\
             (the binding and generation workflows), verify (the verification\n\
             workflow), decompile (draft docs for unclaimed code), benchmark (the\n\
             agent under test performs the cases against sandbox stores), chat (the\n\
             chat serving: reads, lifecycles, dual-write tools, no raw writes),\n\
             graph (read tools; --write adds raw write tools), all (compile,\n\
             generate, verify, decompile, chat in one serving; what init writes).\n\n\
             Bridge flags (set by the ACP bridge when it injects a serving into a\n\
             session; not for standalone servings):\n  \
             --ephemeral          the serving belongs to one session\n  \
             --only ID            begin_goals accepts only this batch (or a goal, selecting its batch)\n  \
             --build-token ID     part of the running internal build\n  \
             --cancel-file PATH   stop fence for this session, disables implicit finish\n  \
             --packaged           the prompt was already delivered; begin_goals acks instead of repeating it\n  \
             --serve-files        add the sandboxed file and command tools\n  \
             --all-tools          list every tool at once, for clients that ignore tools/list_changed\n  \
             --edit-sink PATH     delegate document and settings writes to the spawning process\n\n\
             {}",
            COMMON_OUT
        ),
        "agent" => "usage: jazyk agent\n\n\
             The embedded ACP agent over stdio: a generic agent over the configured\n\
             LLM endpoint with no jazyk knowledge. The bridge spawns it when the\n\
             `embedded` profile is selected. Not meant to be run by hand."
            .to_string(),
        "acp" => "usage: jazyk acp [install --ide <client>]\n\n\
             Without arguments: the IDE-facing ACP proxy on stdio. An IDE spawns it\n\
             as its Jazyk agent; it drives the configured downstream agent and adds\n\
             jazyk in between: tool injection, doc edit delegation, slash commands,\n\
             build status. Outside a jazyk project it is a transparent passthrough.\n\
             Not meant to be run by hand.\n\n\
             jazyk acp install --ide <client> registers Jazyk with an ACP client:\n\
             zed, jetbrains, vscode, neovim, emacs, obsidian, paseo, marimo. The\n\
             client may also be given positionally (jazyk acp install zed). A config\n\
             jazyk writes is merged in place, leaving comments and other agents\n\
             alone; for the rest, the snippet to paste is printed.\n\n\
             exit: 0 when the entry was written, was already current, or the snippet\n\
             was printed, 1 when a file could not be written"
            .to_string(),
        "lsp" => format!(
            "usage: jazyk lsp [--stdio]\n\n\
             Language server over stdio. Serves the last committed graph, and a rebuild\n\
             refreshes it. It writes only through its explicit commands (answer a\n\
             diagnostic, edit a document set, jazyk.compile one set with the LLM\n\
             options given here). --stdio is accepted and changes nothing: LSP clients\n\
             append it to name the transport.\n\n\
             {}",
            COMMON_LLM
        ),
        "tasks" | "runs" => format!(
            "usage: jazyk {}\n\n\
             The project's task definitions and runtime availability{}, as JSON.\n\n\
             exit: 0 when printed, 1 when the project or runtime cannot answer, 2 on a usage error",
            cmd,
            if cmd == "runs" { ", with the recent run history" } else { "" }
        ),
        "run" => "usage: jazyk run <task-id>\n\n\
             Submit one finite task and print its durable run, as JSON.\n\n\
             exit: 0 when submitted, 1 when refused, 2 on a usage error".to_string(),
        "run-status" | "run-log" | "run-cancel" => format!(
            "usage: jazyk {} <run-id>\n\n\
             {} one task run, as JSON.\n\n\
             exit: 0 when answered, 1 when refused, 2 on a usage error",
            cmd,
            match cmd { "run-status" => "Inspect", "run-log" => "Read the log of", _ => "Cancel" }
        ),
        "merge-file" => "usage: jazyk merge-file <base> <ours> <theirs> <path>\n\n\
             The git merge driver for committed set files: merges one file field by\n\
             field and writes the result over <ours>. Git runs it; `jazyk setup`\n\
             registers it.\n\n\
             exit: 0 when merged, 1 when a version does not parse, 2 on a usage error".to_string(),
        "replay" => "usage: jazyk replay [file|dir...]\n       jazyk replay extract <trace.jsonl> <label>\n\n\
             Run replays: cases whose tool calls are scripted, graded against the\n\
             harness without a model. No argument runs docs/benchmark/replays.\n\
             `extract` writes one session of a trace as a replay to stdout.\n\n\
             exit: 0 when every step and check holds, 1 otherwise".to_string(),
        "benchmark" => format!(
            "usage: jazyk benchmark [case...]\n\n\
             Grade the configured model: benchmark cases use Goose GDK with native\n\
             tool calls in a sandbox store, scored by\n\
             deterministic checks. Results land in <out>/benchmark/results.yaml.\n\n\
             options:\n  \
             --project <dir> --goal <id>   run one goal's session from a copy of a real project\n  \
             --force                       run the goal even when the board holds it blocked\n\
             {}",
            COMMON_LLM
        ),
        _ => return None,
    };
    Some(s)
}

pub fn run() {
    load_dotenv();
    let args: Vec<String> = std::env::args().collect();
    #[cfg(feature = "native-documents")]
    if args.get(1).is_some_and(|s| s == "document-read") {
        let result = args
            .get(2)
            .ok_or_else(|| "usage: jazyk document-read FILE".to_string())
            .and_then(|p| crate::documents::read(std::path::Path::new(p)));
        match result {
            Ok(p) => println!("{}", serde_json::to_string_pretty(&p).unwrap()),
            Err(e) => {
                eprintln!("jazyk: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    // `jazyk --version`: the version line alone (docs/frontends/cli.md#jazyk-version).
    if args.len() == 2 && (args[1] == "--version" || args[1] == "-V") {
        println!("jazyk {}", crate::version::VERSION);
        return;
    }
    let mut opts = cli::Options::default();
    let mut positional: Vec<String> = Vec::new();
    let mut cmd = String::new();
    let mut want_help = false;
    // Every option seen, checked against the command's shape once the command is
    // known (it may follow its options: `jazyk --out x status`).
    let mut seen: Vec<String> = Vec::new();
    // Usage errors wait for the command name so the message can point at its help.
    let mut errors: Vec<String> = Vec::new();
    // A whole number, or a usage error naming the option and what it got.
    fn number<T: std::str::FromStr>(flag: &str, v: &str, errors: &mut Vec<String>) -> Option<T> {
        match v.parse::<T>() {
            Ok(n) => Some(n),
            Err(_) => {
                errors.push(format!("{} takes a whole number, got `{}`", flag, v));
                None
            }
        }
    }
    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        if VALUE_OPTIONS.contains(&arg) {
            seen.push(arg.to_string());
            i += 1;
            let Some(v) = args.get(i).cloned() else {
                errors.push(format!("{} takes a value", arg));
                break;
            };
            match arg {
                "--llm-base-url" => opts.base_url = Some(v),
                "--model" => opts.model = Some(v),
                "--api-key" => opts.api_key = Some(v),
                "--llm-api" => opts.llm_api = Some(v),
                "--reasoning-summary" => opts.reasoning_summary = Some(v),
                "--out" => opts.out = Some(v),
                "--set" => opts.set = Some(v),
                "--docs" => opts.docs.push(v),
                "--source" => opts.source.push(v),
                "--roots" => opts.roots.push(v),
                "--name" => opts.name = Some(v),
                "--depth" => opts.depth = number(arg, &v, &mut errors),
                "--expand" => opts.expand.push(v),
                "--kind" => opts.kind = Some(v),
                "--port" => opts.port = number(arg, &v, &mut errors),
                "--gui-url" => opts.gui_url = Some(v),
                "--mcp" => opts.mcp = Some(v),
                "--agent" => opts.agent = Some(v),
                // `--acp` names the editor during init; `--ide` is the same argument
                // spelled for `acp install`. Mirrors docs/frontends/cli.md#jazyk-acp.
                "--acp" | "--ide" => opts.acp_ide = Some(v),
                "--remove" => opts.remove = Some(v),
                "--only" => opts.only = Some(v),
                "--project" => opts.project = Some(v),
                "--goal" => opts.goal = Some(v),
                "--sessions" => opts.sessions = number(arg, &v, &mut errors),
                "--select" => opts.select.push(v),
                "--option" => opts.option = number(arg, &v, &mut errors),
                "--paseo-home" => {
                    if v.is_empty() {
                        errors.push("--paseo-home requires a non-empty path".into());
                    } else {
                        opts.paseo_home = Some(std::path::PathBuf::from(v));
                    }
                }
                "--text" => opts.text = Some(v),
                "--build-token" => opts.build_token = Some(v),
                "--cancel-file" => opts.cancel_file = Some(v),
                "--edit-sink" => opts.edit_sink = Some(v),
                "--cached" => opts.cached = number(arg, &v, &mut errors),
                "--base" => opts.base = Some(v),
                "--query" => opts.query = Some(v),
                "--link" => opts.links.push(v),
                "--component" => opts.components.push(v),
                "--confirm" => opts.confirm.push(v),
                "--unlink" => opts.unlink.push(v),
                "--ask" => opts.ask.push(v),
                "--propose" => opts.propose.push(v),
                "--authored" => opts.authored.push(v),
                "--input" => opts.input = Some(v),
                "--severity" => opts.severity = Some(v),
                "--reason" => opts.reason = Some(v),
                "--work" => opts.work = Some(v),
                _ => unreachable!("every value option is matched"),
            }
            i += 1;
            continue;
        }
        match arg {
            "--setup" => opts.launcher_setup = true,
            "--help" | "-h" => want_help = true,
            "help" if cmd.is_empty() => want_help = true,
            "--back" => opts.back = true,
            "--ephemeral" => opts.ephemeral = true,
            "--packaged" => opts.packaged = true,
            "--serve-files" => opts.serve_files = true,
            "--all-tools" => opts.all_tools = true,
            "--no-open" => opts.no_open = true,
            "--watch" => opts.watch = true,
            "--no-token" => opts.no_token = true,
            "--dev" => opts.dev = true,
            "--verbose" | "-v" => opts.verbose = true,
            "--quiet" | "-q" => opts.quiet = true,
            "--record" => opts.record = true,
            "--write" => opts.write = true,
            "--json" => opts.json = true,
            "--once" => opts.once = true,
            "--costs" => opts.costs = true,
            "--no-backlog" => opts.no_backlog = true,
            "--force" => opts.force = true,
            "--list" => opts.list = true,
            "--audit" => opts.audit = true,
            "--suggest" => opts.suggest = true,
            "--dry-run" => opts.dry_run = true,
            "--all" => opts.all = true,
            "--undo" => opts.undo = true,
            "--accept" => opts.accept = true,
            "--retract" => opts.retract = true,
            "--strict" => opts.strict = true,
            // LSP clients append it to name the transport; `lsp` honors it and it
            // changes nothing (docs/frontends/cli.md#jazyk-lsp).
            "--stdio" => {}
            // An option nobody defined is a typo, never a positional: `status --bogus`
            // must not become an explicit document path.
            s if s.starts_with('-') && s.len() > 1 => {
                errors.push(format!("unknown option `{}`", s));
            }
            "web" if cmd.is_empty() => cmd = "gui".into(),
            s if cmd.is_empty() => cmd = s.to_string(),
            s => positional.push(s.to_string()),
        }
        if arg.starts_with('-') && arg.len() > 1 {
            seen.push(arg.to_string());
        }
        i += 1;
    }

    // The --agent flag rides the environment so every resolver on the ladder sees it
    // (docs/compiler/project-settings.md#acp).
    if opts.base_url.is_some() || opts.model.is_some() {
        std::env::set_var("JAZYK_CHAT_CONFIGURED", "true");
    }
    if let Some(a) = &opts.agent {
        std::env::set_var("JAZYK_ACP_AGENT", a);
    }

    // Help prints to stdout and exits 0; help for a command that does not exist is
    // the unknown-command error. Mirrors docs/frontends/cli.md#help.
    if want_help {
        let key = match cmd.as_str() {
            "codegen" | "testgen" => "gen",
            c => c,
        };
        if key.is_empty() {
            println!("{}", top_usage());
            std::process::exit(0);
        }
        match cmd_usage(key) {
            Some(u) => {
                println!("{}", u);
                std::process::exit(0);
            }
            None => usage_error("", &format!("unknown command `{}`", cmd)),
        }
    }
    // Bare `jazyk` is the launcher (docs/frontends/cli.md#jazyk): init outside a
    // project, the status and a way to start inside one.
    if cmd.is_empty() {
        if let Some(e) = errors.first() {
            usage_error("", e);
        }
        std::process::exit(crate::start::run(&opts, None));
    }
    let Some((arity, extra)) = command_shape(&cmd) else {
        usage_error("", &format!("unknown command `{}`", cmd));
    };
    if let Some(e) = errors.first() {
        usage_error(&cmd, e);
    }
    // The options a command honors are exactly the ones its help lists; anything
    // else is refused rather than ignored (`check --sessions 0` would otherwise run
    // every session). Mirrors docs/frontends/cli.md#help.
    if let Some(stray) = seen
        .iter()
        .find(|o| !COMMON_OPTIONS.contains(&o.as_str()) && !extra.contains(&o.as_str()))
    {
        usage_error(&cmd, &format!("`{}` does not take {}", cmd, stray));
    }
    if let Some(max) = arity {
        if positional.len() > max {
            let got = positional
                .iter()
                .map(|p| format!("`{}`", p))
                .collect::<Vec<_>>()
                .join(", ");
            let takes = match max {
                0 => "no arguments".to_string(),
                1 => "one argument".to_string(),
                n => format!("at most {} arguments", n),
            };
            usage_error(&cmd, &format!("`{}` takes {} (got {})", cmd, takes, got));
        }
    }

    if ![
        "watch",
        "query",
        "init",
        "setup",
        "sets",
        "gui",
        "lsp",
        "acp",
        "agent",
        "mcp",
        "benchmark",
        "compile",
        "status",
        "replay",
        "merge-file",
        "tasks",
        "runs",
        "run",
        "run-status",
        "run-log",
        "run-cancel",
        // One change edits documents and code of several sets.
        "trace",
        "sync",
        "follow-ups",
        "dismiss",
        "call",
    ]
    .contains(&cmd.as_str())
        && !opts.strict
        && crate::start::choice(&cmd).is_none()
    {
        let (proj, _, _) = cli::resolve(&[], &opts);
        if let Some(error) = proj.config_error {
            usage_error(&cmd, &error);
        }
        if proj.set_id.is_none() {
            usage_error(&cmd, "choose a document set with --set NAME");
        }
    }
    // Commands that open a project to work on it keep its AGENTS.md section current.
    // Mirrors docs/frontends/agent-context.md#when-it-is-written.
    if [
        "compile", "watch", "gen", "test", "gui", "acp", "agent", "mcp", "setup",
    ]
    .contains(&cmd.as_str())
    {
        if let Ok(cwd) = std::env::current_dir() {
            crate::agents_md::refresh(&cwd);
        }
    }
    // A set whose store is newer than this binary is refused before any command
    // works on it (docs/compiler/graph.md#store-version).
    if [
        "compile",
        "check",
        "watch",
        "preview",
        "explain",
        "ripple",
        "spend",
        "context",
        "query",
        "monitor",
        "release",
        "answer",
        "ratify",
        "gen",
        "test",
        "decompile",
        "docsgen",
        "viewer",
        "revert",
    ]
    .contains(&cmd.as_str())
    {
        if let Some(code) = cli::refuse_newer_store(&opts) {
            std::process::exit(code);
        }
    }
    let code = match cmd.as_str() {
        "sets" => cli::run_sets(&positional, &opts),
        "init" => cli::run_init(&opts),
        "setup" => crate::setup::run(&positional, &opts),
        c if c != "gui" && crate::start::choice(c).is_some() => crate::start::run(&opts, Some(c)),
        "compile" => cli::run_compile(&positional, &opts),
        "check" if opts.strict => cli::run_follow_ups(&[], &opts),
        "check" => {
            if let Some(stray) = seen.iter().find(|o| *o == "--base" || *o == "--json") {
                usage_error("check", &format!("{} needs --strict", stray));
            }
            cli::run_check(&positional, &opts)
        }
        "trace" => cli::run_trace(&positional, &opts),
        "sync" => cli::run_sync(&opts),
        "follow-ups" => cli::run_follow_ups(&positional, &opts),
        "dismiss" => {
            if positional.is_empty() {
                usage_error("dismiss", "`dismiss` takes the id of a follow-up");
            }
            if opts.reason.is_none() && !opts.undo {
                usage_error("dismiss", "`dismiss` needs --reason TEXT");
            }
            cli::run_dismiss(&positional, &opts)
        }
        "revert" => {
            if positional.is_empty() {
                usage_error("revert", "`revert` takes a generation, e.g. g42");
            }
            cli::run_revert(&positional, &opts)
        }
        "call" => cli::run_call(&positional, &opts),
        "watch" => cli::run_watch(&positional, &opts),
        "status" => cli::run_status(&opts),
        "version" => {
            if opts.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&crate::version::json()).unwrap_or_default()
                );
            } else {
                println!("{}", crate::version::line());
                if !crate::version::COMMIT.is_empty() {
                    println!("commit {}", crate::version::COMMIT);
                }
                println!("store version {}", crate::store::STORE_VERSION);
                println!("protocol {}", crate::protocol::EDITOR_PROTOCOL_VERSION);
            }
            0
        }
        "preview" => cli::run_preview(&positional, &opts),
        "explain" => cli::run_explain(&positional, &opts),
        "ripple" => cli::run_ripple(&positional, &opts),
        "spend" => cli::run_spend(&positional, &opts),
        "context" => match positional.first() {
            Some(target) => cli::run_context(&opts, target),
            None => usage_error(
                "context",
                "`context` takes a target: a node id (ent:..., req:..., view:...) or a section reference (doc.md#/ref)",
            ),
        },
        "query" => {
            if positional.is_empty() {
                usage_error("query", "`query` takes the text to search for");
            }
            let q = positional.join(" ");
            cli::run_query(&opts, &q)
        }
        "mcp" => match positional.first().map(|s| s.as_str()) {
            Some(arg) => {
                // The toolsets served, comma separated: compile, generate, verify,
                // decompile, benchmark, chat, graph.
                let mut modes: Vec<String> = Vec::new();
                for m in arg.split(',').map(|m| m.trim()).filter(|m| !m.is_empty()) {
                    let expanded: &[&str] = if m == "all" {
                        mcp::ALL
                    } else {
                        std::slice::from_ref(&m)
                    };
                    for e in expanded {
                        if !modes.iter().any(|x| x == e) {
                            modes.push((*e).to_string());
                        }
                    }
                }
                let known = [
                    "runtime",
                    "compile",
                    "generate",
                    "verify",
                    "decompile",
                    "benchmark",
                    "graph",
                    "chat",
                ];
                if let Some(bad) = modes.iter().find(|m| !known.contains(&m.as_str())) {
                    usage_error(
                        "mcp",
                        &format!("unknown toolset `{}`; one of {}", bad, known.join(", ")),
                    );
                }
                if modes.is_empty() {
                    usage_error("mcp", "`mcp` takes the toolsets to serve, comma separated");
                }
                if opts.write && !modes.iter().any(|m| m == "graph") {
                    usage_error(
                        "mcp",
                        "--write applies to the graph toolset only; compile gates writes behind begin_goals",
                    );
                } else {
                    let (mut proj, _llm, mut out) = cli::resolve(&[], &opts);
                    if opts.set.is_none() && opts.only.is_none() && opts.build_token.is_none() {
                        if let Ok(w)=crate::document_sets::Workspace::load(&proj.root) {proj=w.files_project();out=proj.root.join(".jazyk");}
                    }
                    let bridge = mcp::BridgeFlags {
                        ephemeral: opts.ephemeral,
                        only: opts.only.clone(),
                        build_token: opts.build_token.clone(),
                        cancel_file: opts.cancel_file.as_ref().map(std::path::PathBuf::from),
                        serve_files: opts.serve_files,
                        edit_sink: opts.edit_sink.clone(),
                        packaged: opts.packaged,
                        reader: false,
                        all_tools: opts.all_tools,
                    };
                    mcp::McpServer::with_bridge(proj, out, modes, opts.write, bridge).run();
                    0
                }
            }
            _ => usage_error("mcp", "`mcp` takes the toolsets to serve, comma separated"),
        },
        "monitor" => cli::run_monitor(&opts),
        "release" => cli::run_release(&positional, &opts),
        "answer" => cli::run_answer(&positional, &opts),
        "ratify" => {
            if opts.accept && opts.retract {
                usage_error("ratify", "one decision: --accept or --retract, not both");
            }
            if positional.is_empty() && (opts.accept || opts.retract) {
                usage_error("ratify", "name the documents the decision is about");
            }
            cli::run_ratify(&positional, &opts)
        }
        "gen" => cli::run_gen(&opts, &positional),
        "test" => cli::run_test(&opts, &positional),
        "decompile" => cli::run_decompile(&opts, &positional),
        // A pointer only, never the work: docs/frontends/cli.md#jazyk-gen.
        "codegen" | "testgen" => {
            eprintln!("jazyk: `{}` is deprecated; generation is one workflow now, use `jazyk gen` (and `jazyk test` to verify)", cmd);
            2
        }
        "docsgen" => {
            let (proj, _llm, out) = cli::resolve(&[], &opts);
            let store = store::Store::load(&out);
            // The diagrams the pages embed render first, skipped for unchanged .puml
            // content, so every image link resolves. Mirrors
            // docs/frontends/cli.md#jazyk-docsgen.
            let dr = render::render_all(&store, &out);
            let n = docsgen::write_all(&store, &gen::GenSettings::resolve(&proj));
            let mut line = format!(
                "jazyk: docsgen: {} page(s) in {}; diagrams: {} drawn, {} unchanged",
                n,
                crate::layout::docsgen_dir(&out).display(),
                dr.rendered.len(),
                dr.skipped.len()
            );
            if !dr.failed.is_empty() {
                line.push_str(&format!(", {} failed", dr.failed.len()));
            }
            println!("{}", line);
            0
        }
        "viewer" => cli::run_viewer(&opts),
        "gui" => cli::run_gui(&positional, &opts),
        "lsp" => {
            let (proj, _llm, out) = cli::resolve(&positional, &opts);
            let gs = gen::GenSettings::resolve(&proj);
            lsp::Lsp::new(proj.root.clone(), if opts.set.is_some() {out} else {proj.root.join(".jazyk")}, gs)
                .with_cli_options(opts.clone())
                .run();
            0
        }
        // Replays: scripted sessions against the harness, no model
        // (docs/benchmark/replays.md).
        "replay" => replay::run_cli(&positional),
        // The git merge driver for set files (docs/frontends/cli.md#jazyk-merge-file).
        "merge-file" => crate::merge_file::run_cli(&positional),
        // Project task commands (docs/frontends/cli.md#project-task-commands).
        "tasks" | "runs" | "run" | "run-status" | "run-log" | "run-cancel" => {
            if cmd.starts_with("run") && cmd != "runs" && positional.is_empty() {
                usage_error(&cmd, &format!("`{}` takes {}", cmd, if cmd == "run" { "a task id" } else { "a run id" }));
            }
            let args: Vec<String> = std::iter::once(cmd.clone()).chain(positional.iter().cloned()).collect();
            match crate::task_runtime::cli(&args) {
                Ok(value) => { println!("{}", serde_json::to_string_pretty(&value).unwrap()); 0 }
                Err(error) => { eprintln!("jazyk: {}", error); 1 }
            }
        }
        "benchmark" => {
            let (_proj, llm, out) = cli::resolve(&[], &opts);
            // `--goal` runs one goal's session from a copy of a real project.
            // Mirrors docs/benchmark/benchmark.md#snippets-from-a-real-project.
            if let Some(goal) = opts.goal.as_deref() {
                let root = opts
                    .project
                    .as_deref()
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
                    });
                benchmark::run_goal(&llm, &root, goal, opts.force)
            } else {
                benchmark::run_filtered(&llm, &out, &positional)
            }
        }
        // The embedded ACP agent, spawned by the host when the `embedded` profile is
        // selected. Not meant to be run by hand. Mirrors docs/frontends/cli.md#jazyk-agent.
        "agent" => acp::agent::run(),
        // The IDE-facing proxy, and its registry installer.
        // Mirrors docs/frontends/cli.md#jazyk-acp.
        "acp" => match positional.first().map(|s| s.as_str()) {
            Some("install") => cli::run_acp_install(
                positional
                    .get(1)
                    .map(|s| s.as_str())
                    .or(opts.acp_ide.as_deref()),
            ),
            _ => acp::proxy::run(&opts),
        },
        _ => usage(),
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests;
