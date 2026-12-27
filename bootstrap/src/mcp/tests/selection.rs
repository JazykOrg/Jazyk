// A conversation that works on a part of the documents.
// Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
use super::follow_ups::refused;
use super::graph_edits::call;
use super::lifecycle::{served, TALK};
use super::*;

const SHOP: &str = "# Shop\n\nA Cart holds items.\n\n## Page\n\nThe Cart shows its items.\n";
const ORDERS: &str =
    "# Orders\n\nAn Order names its Cart.\n\n## Holds\n\nA held Order waits for its payment.\n";
const HOLDS: &str = "docs/orders.md#/orders/holds";

fn control(project: &crate::project::Project) -> crate::control::Control {
    crate::control::Control::load(project, &project.out)
}

// Two documents with two sections each, in a project that starts no compile by itself.
fn manual(tag: &str) -> (std::path::PathBuf, crate::project::Project, McpServer) {
    let docs = [("docs/shop.md", SHOP), ("docs/orders.md", ORDERS)];
    let (dir, project, server) = served(tag, &docs, &TALK);
    let mut control = control(&project);
    control.compile = "manual".into();
    control.save(&project.out);
    (dir, project, server)
}

fn targets(v: &Value) -> Vec<&str> {
    let goals = v["goals"].as_array().unwrap();
    goals.iter().filter_map(|g| g["target"].as_str()).collect()
}

// One section of a batch, read.
fn read(section: &str, sentence: &str, entity: &str) -> Value {
    json!({"summary": "read it", "edits": [
        {"section": section, "coverage": "covered", "justification": "The sentence is recorded.",
         "entities": [{"name": entity, "quote": sentence}],
         "requirements": [{"statement": sentence, "quote": sentence, "entities": [entity]}]}
    ]})
}

#[test]
fn a_release_of_a_part_asks_for_only_it() {
    let (dir, project, server) = manual("select-release");
    let v = call(
        &server,
        "release_work",
        json!({"stage": "compile", "select": ["orders.md#holds"]}),
    );
    assert_eq!(v["selected"], json!([HOLDS]), "{v}");
    assert_eq!(v["sections"], 1, "{v}");
    let released = control(&project).released;
    assert!(released.compile.is_empty());
    let asked: Vec<&String> = released.sections.keys().collect();
    assert_eq!(asked, ["docs/orders.md", HOLDS]);

    // Everything after it stays inside.
    let v = call(&server, "goals", json!({}));
    assert_eq!(v["selection"], json!([HOLDS]), "{v}");
    assert_eq!(v["elsewhere"], 3, "{v}");
    assert_eq!(v["counts"]["ready"], 1, "{v}");
    // A conversation schedules nothing by the other two counters.
    assert!(v["generation"].is_u64(), "{v}");
    for counter in ["committedGeneration", "previewGeneration"] {
        assert!(v.get(counter).is_none(), "{v}");
    }
    let v = call(&server, "goals", json!({"full": true}));
    assert_eq!(targets(&v), [HOLDS], "{v}");
    let v = call(&server, "begin_goals", json!({}));
    assert_eq!(targets(&v), [HOLDS], "{v}");
    let sentence = "A held Order waits for its payment.";
    let v = call(&server, "done", read(HOLDS, sentence, "Order"));
    assert_eq!(v["committed"], true, "{v}");
    let next = v["next"].as_str().unwrap();
    assert!(next.contains("3 section(s) elsewhere"), "{next}");
    // Whoever asks once more hears the same, and it is no mistake.
    for args in [json!({}), json!({"select": ["orders.md#holds"]})] {
        let v = call(&server, "begin_goals", args);
        assert_eq!(v["next"], next, "{v}");
        assert!(v.get("goals").is_none() && v["error"].is_null(), "{v}");
    }
    // The board offers no batch that a later call would refuse.
    let v = call(&server, "goals", json!({}));
    assert!(v.get("next").is_none(), "{v}");
    assert!(v["note"].as_str().unwrap().starts_with(next), "{v}");
    assert_eq!(v["elsewhere"], 3, "{v}");

    // An empty list reads like nothing, so it asks for nothing.
    let nothing = json!({"stage": "compile", "select": []});
    let v = refused(&server, "release_work", nothing);
    assert_eq!(v["error"]["rule"], "bad-argument", "{v}");
    assert!(control(&project).released.compile.is_empty());
    // A release of everything ends it.
    let v = call(&server, "release_work", json!({"stage": "compile"}));
    assert!(v.get("selected").is_none(), "{v}");
    assert_eq!(v["sections"], 3, "{v}");
    let released = control(&project).released;
    assert!(released.sections.is_empty() && released.compile.len() == 2);
    let v = call(&server, "goals", json!({}));
    assert!(v.get("selection").is_none() && v.get("elsewhere").is_none());
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 3, "{v}");
    assert_eq!(v["counts"]["unread"], 3, "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// An agent compiles its own change as the last step, in a project that starts no compile by
// itself and beside a backlog that nobody read.
// Mirrors docs/compiler/trace.md#compiling-the-change.
#[test]
fn an_agent_compiles_its_own_change() {
    let (dir, project, server) = manual("select-own");
    call(&server, "trace", json!({}));
    let v = call(&server, "sync", json!({}));
    assert!(v.get("unread").is_none(), "nothing changed: {v}");
    let text = ORDERS.replace("its payment", "its payment for a day");
    crate::vfs::write(dir.join("docs/orders.md"), text).unwrap();

    let v = call(&server, "sync", json!({}));
    assert_eq!(v["unread"]["sections"], json!([HOLDS]), "{v}");
    assert_eq!(v["unread"]["count"], 1, "{v}");
    let args = v["unread"]["call"]["begin_goals"].clone();
    assert_eq!(args, json!({"select": ["change"]}));

    let v = call(&server, "begin_goals", args.clone());
    assert_eq!(targets(&v), [HOLDS], "{v}");
    // The open batch comes first: the text is named with the batch to finish, and nothing
    // invites to open another one.
    let v = call(&server, "sync", json!({}));
    assert_eq!(v["unread"]["sections"], json!([HOLDS]), "{v}");
    assert!(v["unread"].get("call").is_none(), "{v}");
    let note = v["unread"]["note"].as_str().unwrap();
    assert!(note.contains("is open in this session"), "{note}");
    let sentence = "A held Order waits for its payment for a day.";
    let v = call(&server, "done", read(HOLDS, sentence, "Order"));
    assert_eq!(v["committed"], true, "{v}");
    assert!(control(&project).released.sections.is_empty());

    let v = call(&server, "sync", json!({}));
    assert!(v.get("unread").is_none(), "{v}");
    let v = call(&server, "begin_goals", args);
    assert!(v["next"].is_string() && v["error"].is_null(), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

const PAGE: &str = "docs/shop.md#/shop/page";
const SUMS: &str = "The Cart sums them up.";

// An agent that wrote one sentence into a section that nobody has read and that says some
// other things: the project, and the opening of its batch.
fn beside(tag: &str, others: usize) -> (std::path::PathBuf, McpServer, Value) {
    let (dir, _, server) = manual(tag);
    let more: String = (1..others)
        .map(|n| format!(" The Cart has rule {n}."))
        .collect();
    let shows = format!("its items.{more}");
    let write = |shows: &str| {
        let text = SHOP.replace("its items.", shows);
        crate::vfs::write(dir.join("docs/shop.md"), text).unwrap();
    };
    write(&shows);
    call(&server, "trace", json!({}));
    write(&format!("{shows} {SUMS}"));
    let v = call(&server, "begin_goals", json!({"select": ["change"]}));
    assert_eq!(targets(&v), [PAGE], "{v}");
    (dir, server, v)
}

fn one_sentence(tag: &str) -> (std::path::PathBuf, McpServer) {
    let others = crate::limits::READ_ALONG_SENTENCES + 1;
    let (dir, server, v) = beside(tag, others);
    let asked = v["instructions"].as_str().unwrap();
    assert!(asked.contains(&format!("- New: \"{SUMS}\"\n")), "{asked}");
    let part = format!("A part: {others} other sentence(s)");
    assert!(asked.contains(&part), "{asked}");
    assert!(!asked.contains("The Cart shows its items."), "{asked}");
    (dir, server)
}

// A short section is read whole, so nobody has to come back for a few sentences.
// Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
#[test]
fn a_short_section_is_read_whole() {
    let others = crate::limits::READ_ALONG_SENTENCES;
    let (dir, server, v) = beside("select-short", others);
    let asked = v["instructions"].as_str().unwrap();
    assert!(!asked.contains("A part:"), "{asked}");
    assert!(asked.contains("The Cart shows its items."), "{asked}");
    let rest: Vec<String> = (1..others)
        .map(|n| format!("The Cart has rule {n}."))
        .collect();
    let mut done = read(PAGE, SUMS, "Cart");
    let requirements = done["edits"][0]["requirements"].as_array_mut().unwrap();
    let shows = "The Cart shows its items.".to_string();
    requirements.extend(
        rest.iter().chain([&shows]).map(
            |sentence| json!({"statement": sentence, "quote": sentence, "entities": ["Cart"]}),
        ),
    );
    let v = call(&server, "done", done);
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(unread(&server), 3, "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The lines of an example are no sentences, so they do not make a section long. Neither does
// a heading. Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
#[test]
fn fenced_lines_do_not_make_a_section_long() {
    let lines: String = (0..9).map(|n| format!("item_{n}: {n}\n")).collect();
    let block = format!("{SUMS}\n\n```yaml\n{lines}```");
    let others = crate::limits::READ_ALONG_SENTENCES;
    for (doc, others, whole) in [("shop.md", others, true), ("shop.md", others + 1, false)] {
        let (dir, _, server) = manual("select-fenced");
        let more: String = (1..others)
            .map(|n| format!(" The Cart has rule {n}."))
            .collect();
        let write = |end: &str| {
            let text = SHOP.replace("its items.", &format!("its items.{more}{end}"));
            crate::vfs::write(dir.join("docs").join(doc), text).unwrap();
        };
        write("");
        call(&server, "trace", json!({}));
        write(&format!(" {block}"));
        let v = call(&server, "begin_goals", json!({"select": ["change"]}));
        let asked = v["instructions"].as_str().unwrap();
        assert_eq!(asked.contains("A part:"), !whole, "{asked}");
        assert_eq!(asked.contains("item_3: 3"), whole, "{asked}");
        crate::vfs::remove_dir_all(dir).unwrap();
    }
}

// The sections that nobody has read, on the whole board.
fn unread(server: &McpServer) -> Value {
    let v = call(server, "goals", json!({"select": []}));
    assert!(v["counts"].get("failed").is_none_or(|n| *n == 0), "{v}");
    v["counts"]["by_kind"]["reconcile-section"].clone()
}

// The agent answers for the sentence it wrote, and the rest of the section waits for a
// compile of its own. Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
#[test]
fn a_change_asks_for_its_own_sentence_of_an_unread_section() {
    let (dir, server) = one_sentence("select-part");
    let mut done = read(PAGE, SUMS, "Cart");
    done["edits"][0].as_object_mut().unwrap().remove("coverage");
    let v = call(&server, "done", done);
    assert_eq!(v["committed"], true, "{v}");
    assert!(v.get("unrecorded").is_none(), "{v}");
    let next = v["next"].as_str().unwrap();
    assert!(next.contains("holds the text you selected"), "{next}");
    // Nothing of the change is left to compile, and the section is still unread.
    assert!(call(&server, "sync", json!({})).get("unread").is_none());
    let v = call(&server, "begin_goals", json!({"select": ["change"]}));
    assert!(v["next"].is_string() && v.get("goals").is_none(), "{v}");
    assert_eq!(unread(&server), 4);
    // Whoever compiles the section reads all of it.
    let v = call(&server, "begin_goals", json!({"select": ["shop.md#page"]}));
    let asked = v["instructions"].as_str().unwrap();
    assert!(asked.contains("The Cart shows its items."), "{asked}");
    let mut done = read(PAGE, "The Cart shows its items.", "Cart");
    done["edits"][0]["note"] = json!("The rules only have a number.");
    let v = call(&server, "done", done);
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(unread(&server), 3);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A mark would say that the whole section is read.
#[test]
fn a_mark_of_a_part_is_left_out() {
    let (dir, server) = one_sentence("select-part-mark");
    let v = call(&server, "done", read(PAGE, SUMS, "Cart"));
    assert_eq!(v["committed"], true, "{v}");
    let entry = &v["staged"]["results"][0];
    assert!(entry.get("coverage").is_none(), "{v}");
    let note = &entry["notes"][0];
    assert_eq!(note["leftOut"], "coverage", "{v}");
    assert!(note["note"].as_str().unwrap().contains("6 other"), "{v}");
    assert_eq!(unread(&server), 4);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The agent decides whether its sentence states something. A sentence that no fact quotes is
// named once.
#[test]
fn a_sentence_of_the_change_without_a_fact_is_named_once() {
    let (dir, server) = one_sentence("select-part-silent");
    let edits = json!([{"section": PAGE, "justification": "It only describes the sum."}]);
    let v = call(
        &server,
        "done",
        json!({"summary": "read it", "edits": edits}),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["unrecorded"]["sentences"], json!({PAGE: [SUMS]}), "{v}");
    assert!(call(&server, "sync", json!({})).get("unread").is_none());
    let v = call(&server, "begin_goals", json!({"select": ["change"]}));
    assert!(v["next"].is_string() && v.get("goals").is_none(), "{v}");
    assert_eq!(unread(&server), 4);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Giving up on a sentence says nothing about the section.
#[test]
fn a_part_that_fails_leaves_no_failure() {
    let (dir, server) = one_sentence("select-part-failed");
    let goal = format!("g:reconcile-section:{PAGE}");
    let why = "The sentence cannot be recorded as it stands.";
    call(
        &server,
        "mark_goal_failed",
        json!({"goal": goal, "reason": why}),
    );
    call(&server, "done", json!({"summary": "left it"}));
    assert_eq!(unread(&server), 4);
    let v = call(&server, "begin_goals", json!({"select": ["shop.md#page"]}));
    assert_eq!(targets(&v), [PAGE], "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Whoever cannot compile is not told to.
#[test]
fn a_serving_without_goals_names_nothing_to_compile() {
    let (dir, project, _) = manual("select-reader");
    let flags = BridgeFlags {
        reader: true,
        ephemeral: true,
        ..Default::default()
    };
    let out = project.out.clone();
    let reader = McpServer::with_bridge(project.clone(), out, vec!["chat".into()], false, flags);
    call(&reader, "trace", json!({}));
    let text = ORDERS.replace("its payment", "its payment for a day");
    crate::vfs::write(dir.join("docs/orders.md"), text).unwrap();
    let v = call(&reader, "follow_ups", json!({}));
    assert_eq!(v["change"]["sections"], 1, "{v}");
    assert!(v.get("unread").is_none(), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_selection_is_named_as_everywhere_in_the_loop() {
    let (dir, _, server) = manual("select-names");
    let selected = |select: Value| {
        let v = call(&server, "goals", json!({"select": select}));
        v["selection"].clone()
    };
    assert_eq!(selected(json!(["shop.md"])), json!(["docs/shop.md"]));
    assert_eq!(selected(json!("shop.md")), json!(["docs/shop.md"]));
    assert_eq!(selected(json!(["docs/"])), json!(["docs"]));
    let lines = json!(["docs/shop.md:5-7"]);
    assert_eq!(selected(lines.clone()), lines);
    let both = json!(["docs/shop.md#/shop/page", "shop.md#shop"]);
    assert_eq!(selected(both), json!(["docs/shop.md#/shop"]));
    // A call without it keeps the one before it, and an empty list ends it.
    let v = call(&server, "goals", json!({}));
    assert_eq!(v["selection"], json!(["docs/shop.md#/shop"]), "{v}");
    assert_eq!(selected(json!([])), Value::Null);

    let why = |args: Value| {
        let v = refused(&server, "goals", args);
        let rule = v["error"]["rule"].as_str().unwrap().to_string();
        (rule, v["error"]["message"].as_str().unwrap().to_string())
    };
    let (rule, message) = why(json!({"select": ["shop.md#pages"]}));
    assert_eq!(rule, "unknown-selection");
    assert!(
        message.contains("docs/shop.md has no section pages"),
        "{message}"
    );
    assert!(message.contains("/shop/page"), "{message}");
    assert_eq!(why(json!({"select": ["bills.md"]})).0, "unknown-selection");
    assert_eq!(why(json!({"select": [7]})).0, "bad-argument");
    let v = refused(
        &server,
        "release_work",
        json!({"stage": "generate", "select": ["shop.md"]}),
    );
    assert_eq!(v["error"]["rule"], "bad-argument", "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// `change` stands for what this conversation wrote.
#[test]
fn the_change_is_a_selection() {
    let (dir, project, server) = manual("select-change");
    let change = json!({"select": ["change"]});
    let v = call(&server, "begin_goals", change);
    let why = |name: &str| crate::trace::TEXT.get(name);
    assert_eq!(v["next"], why("change-unknown"), "{v}");
    // The first look records what stood there before it.
    call(&server, "trace", json!({}));
    // A change of code alone is common, so it is an answer and no mistake.
    let empty = json!({"stage": "compile", "select": ["change"]});
    let nothing = why("change-empty");
    for (tool, args) in [
        ("goals", json!({"select": ["change"]})),
        ("begin_goals", json!({"select": ["change"]})),
        ("release_work", empty),
    ] {
        let v = call(&server, tool, args);
        assert_eq!(v["next"], nothing, "{tool}: {v}");
    }
    assert!(control(&project).released.sections.is_empty());
    let text = ORDERS.replace("its payment", "its payment for a day");
    crate::vfs::write(dir.join("docs/orders.md"), text).unwrap();
    let v = call(
        &server,
        "release_work",
        json!({"stage": "compile", "select": ["change"]}),
    );
    assert_eq!(v["selected"], json!([HOLDS]), "{v}");
    let v = call(&server, "begin_goals", json!({}));
    assert_eq!(targets(&v), [HOLDS], "{v}");

    // The names are read once: a later edit elsewhere stays outside.
    let text = SHOP.replace("its items", "all its items");
    crate::vfs::write(dir.join("docs/shop.md"), text).unwrap();
    let sentence = "A held Order waits for its payment for a day.";
    let v = call(&server, "done", read(HOLDS, sentence, "Order"));
    assert_eq!(v["committed"], true, "{v}");
    let v = call(&server, "goals", json!({}));
    assert_eq!(v["selection"], json!([HOLDS]), "{v}");
    assert_eq!(v["elsewhere"], 3, "{v}");
    let kept = control(&project).released.sections;
    assert!(kept.contains_key(HOLDS), "{kept:?}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A commit ends the change of a branch without an upstream, so nothing says what the
// commits of this agent are.
#[test]
fn text_that_is_committed_already_goes_by_its_name() {
    let (dir, _, server) = manual("select-committed");
    let git = |args: &[&str]| {
        let name = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        let quiet = [
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ];
        let mut git = std::process::Command::new("git");
        let done = git.arg("-C").arg(&dir).args(name).args(quiet).args(args);
        assert!(done.output().unwrap().status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "start"]);
    let change = json!({"select": ["change"]});
    let v = call(&server, "begin_goals", change.clone());
    let committed = crate::trace::TEXT.get("change-committed");
    assert_eq!(v["next"], committed, "{v}");
    let v = call(
        &server,
        "begin_goals",
        json!({"select": ["orders.md#holds"]}),
    );
    assert_eq!(targets(&v), [HOLDS], "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_selection_survives_a_restart_of_its_serving() {
    let (dir, project, server) = manual("select-restore");
    let args = json!({"stage": "compile", "select": ["orders.md#holds"]});
    call(&server, "release_work", args);
    let saved = server.checkpoint().unwrap();
    let modes = TALK.iter().map(|mode| mode.to_string()).collect();
    let flags = BridgeFlags {
        all_tools: true,
        ephemeral: true,
        ..Default::default()
    };
    let out = project.out.clone();
    let next = McpServer::with_bridge(project.clone(), out, modes, true, flags);
    next.restore(saved).unwrap();
    let v = call(&next, "goals", json!({}));
    assert_eq!(v["selection"], json!([HOLDS]), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The whole board of a large project once took nine million characters.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_whole_board_has_a_bound() {
    let sections: Vec<String> = (0..600)
        .map(|n| format!("## Part {n}\n\nThe Cart shows its item {n}.\n"))
        .collect();
    let text = format!("# Shop\n\n{}", sections.join("\n"));
    let (dir, _, server) = served("select-bound", &[("docs/shop.md", &text)], &TALK);
    let v = call(&server, "goals", json!({"full": true}));
    let shown = v["goals"].as_array().unwrap().len();
    let left = v["leftOut"]["reconcile-section"].as_u64().unwrap() as usize;
    assert_eq!(shown + left, 600, "{shown} {left}");
    let size = serde_json::to_string_pretty(&v).unwrap().len();
    assert!(size < crate::limits::BOARD_CHARS * 3 / 2, "{size}");
    let note = v["note"].as_str().unwrap();
    assert!(note.contains(&format!("{shown} of 600")), "{note}");
    // A part of it fits.
    let v = call(
        &server,
        "goals",
        json!({"full": true, "select": ["shop.md#part-7"]}),
    );
    assert_eq!(targets(&v), ["docs/shop.md#/shop/part-7"], "{v}");
    assert!(v.get("leftOut").is_none());
    crate::vfs::remove_dir_all(dir).unwrap();
}
