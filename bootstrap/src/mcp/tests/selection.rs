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

// Two documents with two sections each, in a project whose compile waits for a release.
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
fn a_release_of_a_part_approves_only_it() {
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
    let approved: Vec<&String> = released.sections.keys().collect();
    assert_eq!(approved, ["docs/orders.md", HOLDS]);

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
    assert!(next.contains("3 changed section(s) elsewhere"), "{next}");
    let v = refused(&server, "begin_goals", json!({}));
    assert_eq!(v["error"]["rule"], "selection-done", "{v}");
    assert_eq!(v["error"]["message"], next, "{v}");
    // The board offers no batch that a later call would refuse.
    let v = call(&server, "goals", json!({}));
    assert!(v.get("next").is_none(), "{v}");
    assert!(v["note"].as_str().unwrap().starts_with(next), "{v}");
    assert_eq!(v["elsewhere"], 3, "{v}");

    // An empty list reads like nothing, so it approves nothing.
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
    assert_eq!(v["counts"]["unread"], 0, "{v}");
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
    // The first look records what stood there before it.
    call(&server, "trace", json!({}));
    let why = refused(&server, "goals", json!({"select": ["change"]}));
    let message = why["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("the change touched no section"),
        "{message}"
    );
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
