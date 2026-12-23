// Conversational edits that apply with consequences, and the loop tools as a client
// calls them. Mirrors docs/compiler/follow-ups.md and docs/compiler/tools.md#loop-tools.
use super::graph_edits::{call, cart, fixture, requirement};
use super::*;

fn ids(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            f["id"]
                .as_str()
                .or(f.as_str())
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

pub(super) fn refused(server: &McpServer, name: &str, arguments: Value) -> Value {
    let reply = server
        .handle("tools/call", &json!({"name": name, "arguments": arguments}))
        .unwrap();
    assert_eq!(reply["isError"], true, "{reply}");
    serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn delete_cart(server: &McpServer) -> Value {
    call(
        server,
        "delete_entity",
        json!({"id": "ent:cart", "reason": "the basket replaced it"}),
    )
}

// Every reader of a graph goes through references that may name nothing.
fn read_everything(project: &crate::project::Project) {
    let mut store = Store::load(&project.out);
    assert!(store.load_errors.is_empty(), "{:?}", store.load_errors);
    crate::derive::recompute_relationships(&mut store);
    crate::derive::recompute_state_machines(&mut store);
    crate::board::Board::compute(project, &project.out);
    crate::reconcile::checks(&store, project);
    for (id, view) in &store.graph.views {
        crate::render::emit(&store, id, view);
    }
    let gs = crate::gen::GenSettings::resolve(project);
    crate::viewer::render(&store, &gs);
    crate::docsgen::write_all(&store, &gs);
}

#[test]
fn a_deletion_with_dependents_applies_and_names_what_it_broke() {
    let (dir, project, server) = fixture("follow-delete");
    cart(&server);
    let rid = requirement(&server);
    let view = call(
        &server,
        "upsert_view",
        json!({"kind": "class", "title": "Cart details", "members": ["ent:cart"],
               "reasoning": "One place for the cart."}),
    )["id"]
        .clone();
    let v = delete_cart(&server);
    assert_eq!(v["committed"], true, "{v}");
    let opened = ids(&v["followUps"]["opened"]);
    let broken = format!("f:dangling-reference:{rid}");
    assert!(opened.contains(&broken), "{v}");
    assert!(
        opened.contains(&format!("f:dangling-reference:{}", view.as_str().unwrap())),
        "{v}"
    );
    assert_eq!(v["followUps"]["counts"]["openInGraph"]["error"], 2, "{v}");
    let first = &v["followUps"]["opened"][0];
    let note = first["note"].as_str().unwrap();
    assert!(
        note.contains("ent:cart")
            && note.contains("Cart")
            && note.contains("the basket replaced it"),
        "{note}"
    );
    assert!(first["do"].as_str().unwrap().contains("update_"), "{first}");
    read_everything(&project);
    let next = v["followUps"]["background"].as_str().unwrap();
    assert!(
        next.starts_with("the next compile has") && next.contains("retrace"),
        "{next}"
    );
    // The next compile has a goal for it too.
    let board = crate::board::Board::compute(&project, &project.out);
    assert!(
        board
            .goals
            .iter()
            .any(|g| g.kind == "retrace" && g.target == rid),
        "{:?}",
        board.goals.iter().map(|g| &g.id).collect::<Vec<_>>()
    );

    // Created again, the entity takes its old id and what named it is whole.
    let v = call(
        &server,
        "upsert_entity",
        json!({"name": "Cart", "mention": {"section": "docs/domain.md#/domain",
               "quote": "A Cart holds items."}}),
    );
    assert_eq!(v["id"], "ent:cart", "{v}");
    assert_eq!(v["revived"], json!(["ent:cart"]), "{v}");
    assert!(ids(&v["followUps"]["resolved"]).contains(&broken), "{v}");
    assert_eq!(v["followUps"]["counts"]["openInGraph"]["error"], 0, "{v}");
    assert!(Store::load(&project.out).tombstones.is_empty());
    crate::vfs::remove_dir_all(dir).unwrap();
}

// What stands on the graph from outside is broken by the same edit.
#[test]
fn a_deletion_names_the_links_and_mappings_it_left_behind() {
    let (dir, _, server) = fixture("follow-orphans");
    cart(&server);
    let rid = requirement(&server);
    crate::vfs::create_dir_all(dir.join("src/cart")).unwrap();
    crate::vfs::write(dir.join("src/cart/cart.py"), "ITEMS = []\n").unwrap();
    let v = call(
        &server,
        "sync",
        json!({
            "links": [{"intent": rid, "files": ["src/cart/cart.py"]}],
            "components": [{"component": "ent:cart", "paths": ["src/cart"]}],
        }),
    );
    assert!(v["rejected"].is_null(), "{v}");
    let v = delete_cart(&server);
    let lost = "f:dangling-reference:ent:cart".to_string();
    assert!(ids(&v["followUps"]["opened"]).contains(&lost), "{v}");
    let v = call(
        &server,
        "delete_requirement",
        json!({"id": rid, "reason": "nobody asked for it"}),
    );
    let opened = ids(&v["followUps"]["opened"]);
    let gone = opened
        .iter()
        .find(|id| id.starts_with("f:intent-gone:lnk:"))
        .unwrap_or_else(|| panic!("{v}"));
    // The project's list has both under the same ids.
    let v = call(&server, "follow_ups", json!({"scope": "project"}));
    let open = ids(&v["items"]);
    assert!(open.contains(gone) && open.contains(&lost), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The mark a deletion leaves goes with the last link or mapping that named the node.
#[test]
fn a_sync_that_drops_the_last_reference_drops_the_tombstone() {
    let (dir, project, server) = fixture("follow-mark");
    cart(&server);
    crate::vfs::create_dir_all(dir.join("src/cart")).unwrap();
    crate::vfs::write(dir.join("src/cart/cart.py"), "ITEMS = []\n").unwrap();
    call(
        &server,
        "sync",
        json!({"components": [{"component": "ent:cart", "paths": ["src/cart"]}]}),
    );
    delete_cart(&server);
    crate::vfs::write(
        dir.join("docs/domain.md"),
        "# Domain\n\nA Basket holds items.\n",
    )
    .unwrap();
    let marks = || Store::load(&project.out).tombstones.len();
    assert_eq!(marks(), 1);
    let v = call(&server, "sync", json!({"unlink": ["ent:cart"]}));
    assert_eq!(v["recorded"], json!({"unlinked": 1}), "{v}");
    assert_eq!(marks(), 0);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A requirement lends its sentence to the entities it names, for as long as it does.
#[test]
fn an_entity_taken_off_a_requirement_keeps_only_a_sentence_that_names_it() {
    let (dir, project, server) = fixture("follow-mention");
    cart(&server);
    let rid = requirement(&server);
    let v = call(
        &server,
        "upsert_entity",
        json!({"name": "Shelf", "provenance": {"derived": {"from": ["ent:cart"],
               "reasoning": "Items come from somewhere."}}}),
    );
    assert!(v["swept"].is_null(), "{v}");
    let shelf = v["id"].as_str().unwrap().to_string();
    let quotes = |id: &str| -> Vec<String> {
        let store = Store::load(&project.out);
        let mentions = &store.graph.entities[id].mentions;
        mentions.iter().map(|m| m.quote.clone()).collect()
    };
    let name = |entities: Value| {
        call(
            &server,
            "update_requirement",
            json!({"id": rid, "entities": entities}),
        )
    };
    let sentence = Store::load(&project.out).graph.requirements[&rid].sources[0]
        .quote
        .clone();
    name(json!(["ent:cart", shelf]));
    assert_eq!(quotes(&shelf), [sentence.as_str()]);
    name(json!(["ent:cart"]));
    assert_eq!(quotes(&shelf), Vec::<String>::new());
    name(json!([shelf]));
    assert!(quotes("ent:cart").contains(&sentence));
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A requirement that comes to quote its whole sentence leaves no second, shorter quote on
// the entities it names, so their files stay as they are.
#[test]
fn a_quote_that_grows_takes_the_shorter_one_along() {
    let (dir, project, server) = fixture("follow-grown");
    cart(&server);
    let v = call(
        &server,
        "upsert_requirement",
        json!({"statement": "The Cart shows its items.", "entities": ["ent:cart"],
               "section": "docs/reader.md#/reader", "quote": "Cart shows its items"}),
    );
    let rid = v["id"].as_str().unwrap().to_string();
    let state = || {
        let store = Store::load(&project.out);
        let mentions = store.graph.entities["ent:cart"].mentions.iter();
        let quotes: Vec<String> = mentions.map(|m| m.quote.clone()).collect();
        let file = project.out.join("graph/entities/ent~cart.yaml");
        (quotes, crate::vfs::read_to_string(file).unwrap())
    };
    let (quotes, file) = state();
    assert!(quotes.contains(&"Cart shows its items".to_string()));
    let quote = |quote: &str| {
        call(
            &server,
            "update_requirement",
            json!({"id": rid, "section": "docs/reader.md#/reader", "quote": quote}),
        )
    };
    quote("The Cart shows its items.");
    let (grown, after) = state();
    assert!(grown.contains(&"The Cart shows its items.".to_string()));
    assert_eq!(grown.len(), quotes.len(), "{grown:?}");
    assert_eq!(after, file);
    // A shorter quote says less, and the sentence stays with the entity it names.
    quote("shows its items");
    let (shrunk, _) = state();
    assert!(
        shrunk.contains(&"The Cart shows its items.".to_string()),
        "{shrunk:?}"
    );
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_reference_can_be_repaired_by_naming_another_entity() {
    let (dir, project, server) = fixture("follow-repair");
    cart(&server);
    let rid = requirement(&server);
    delete_cart(&server);
    let v = call(
        &server,
        "upsert_entity",
        json!({"name": "Basket", "mention": {"section": "docs/reader.md#/reader",
               "quote": "The Cart shows its items."}}),
    );
    let v = call(
        &server,
        "update_requirement",
        json!({"id": rid, "entities": [v["id"]]}),
    );
    assert_eq!(v["followUps"]["counts"]["openInGraph"]["error"], 0, "{v}");
    // Nothing names the old entity any more, and its document still states it.
    let v = call(
        &server,
        "follow_ups",
        json!({"scope": "project", "kinds": ["doc-graph-drift"]}),
    );
    assert_eq!(ids(&v["items"]), ["f:doc-graph-drift:ent:cart"], "{v}");
    let store = Store::load(&project.out);
    assert_eq!(store.tombstones.keys().collect::<Vec<_>>(), ["ent:cart"]);
    // Once the sentence is gone, so is the last trace of it.
    crate::vfs::write(
        dir.join("docs/domain.md"),
        "# Domain\n\nA Basket holds items.\n",
    )
    .unwrap();
    let v = call(
        &server,
        "follow_ups",
        json!({"scope": "project", "kinds": ["doc-graph-drift"]}),
    );
    assert_eq!(v["items"], json!([]), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_quote_its_section_lacks_leaves_a_derived_fact() {
    let (dir, project, server) = fixture("follow-quote");
    cart(&server);
    let v = call(
        &server,
        "upsert_requirement",
        json!({"statement": "The Cart shows the price of every item.", "entities": ["ent:cart"],
               "section": "docs/reader.md#/reader", "quote": "The Cart shows its items and prices."}),
    );
    let rid = v["id"].as_str().unwrap().to_string();
    let item = &v["followUps"]["opened"][0];
    assert_eq!(item["id"], format!("f:unquoted-fact:{rid}"), "{v}");
    // The repair quotes the sentence the section does have.
    assert!(
        item["do"]
            .as_str()
            .unwrap()
            .contains("The Cart shows its items."),
        "{item}"
    );
    let store = Store::load(&project.out);
    let r = &store.graph.requirements[&rid];
    assert!(r.sources.is_empty());
    assert!(
        matches!(r.provenance, Some(crate::model::Provenance::Derived { .. })),
        "{r:?}"
    );
    read_everything(&project);
    // An existing fact keeps the source it has, and the rest of the edit applies.
    let rid = requirement(&server);
    let v = call(
        &server,
        "update_requirement",
        json!({"id": rid, "statement": "The Cart lists its items.",
               "section": "docs/reader.md#/reader", "quote": "No such sentence."}),
    );
    assert!(
        v["advice"].to_string().contains("keeps the provenance"),
        "{v}"
    );
    let r = Store::load(&project.out).graph.requirements[&rid].clone();
    assert_eq!(r.statement, "The Cart lists its items.");
    assert_eq!(r.sources[0].quote, "The Cart shows its items.");
    // With nothing else to apply the call is refused.
    refusal(server.handle(
        "tools/call",
        &json!({"name": "update_requirement", "arguments": {"id": rid,
            "section": "docs/reader.md#/reader", "quote": "No such sentence."}}),
    ));
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_edit_may_name_what_nobody_created_yet() {
    let (dir, project, server) = fixture("follow-unborn");
    let rid = requirement(&server);
    let store = Store::load(&project.out);
    assert_eq!(store.graph.requirements[&rid].entities, ["ent:cart"]);
    let v = call(&server, "follow_ups", json!({"scope": "project"}));
    assert_eq!(
        ids(&v["items"]),
        [format!("f:dangling-reference:{rid}")],
        "{v}"
    );
    read_everything(&project);
    cart(&server);
    let v = call(&server, "follow_ups", json!({"scope": "project"}));
    assert_eq!(v["items"], json!([]), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn dissolving_an_entity_a_document_states_applies() {
    let (dir, project, server) = fixture("follow-dissolve");
    cart(&server);
    let rid = requirement(&server);
    let v = call(
        &server,
        "dissolve_entity",
        json!({"id": "ent:cart", "reason": "the shop owns the items"}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let open = call(&server, "follow_ups", json!({"scope": "project"}));
    let open = ids(&open["items"]);
    assert!(
        open.contains(&format!("f:dangling-reference:{rid}")),
        "{open:?}"
    );
    assert!(
        open.contains(&"f:doc-graph-drift:ent:cart".to_string()),
        "{open:?}"
    );
    read_everything(&project);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_revert_restores_what_nobody_changed_since() {
    let (dir, project, server) = fixture("follow-revert");
    cart(&server);
    let rid = requirement(&server);
    let whole = Store::load(&project.out).graph;
    let deleted = delete_cart(&server);
    let v = call(
        &server,
        "revert",
        json!({"generation": deleted["generation"]}),
    );
    assert_eq!(v["reverted"], deleted["generation"], "{v}");
    assert_eq!(
        ids(&v["followUps"]["resolved"]),
        [
            format!("f:dangling-reference:{rid}"),
            "f:doc-graph-drift:ent:cart".into()
        ],
        "{v}"
    );
    let back = Store::load(&project.out).graph;
    assert_eq!(
        back.entities["ent:cart"].name,
        whole.entities["ent:cart"].name
    );
    assert_eq!(back.requirements.keys().collect::<Vec<_>>(), [&rid]);
    assert!(back.redirects.is_empty(), "{:?}", back.redirects);
    // A revert is an edit, so it can be reverted.
    let v = call(&server, "revert", json!({"generation": v["generation"]}));
    assert!(
        !Store::load(&project.out)
            .graph
            .entities
            .contains_key("ent:cart"),
        "{v}"
    );

    // What changed again since stays as it is.
    let v = call(&server, "revert", json!({"generation": v["generation"]}));
    assert!(
        Store::load(&project.out)
            .graph
            .entities
            .contains_key("ent:cart"),
        "{v}"
    );
    let first = call(
        &server,
        "update_entity",
        json!({"id": "ent:cart", "definition": "Holds items."}),
    );
    call(
        &server,
        "update_entity",
        json!({"id": "ent:cart", "definition": "Keeps items."}),
    );
    let v = call(
        &server,
        "revert",
        json!({"generation": first["generation"]}),
    );
    assert_eq!(v["kept"], json!(["ent:cart"]), "{v}");
    assert_eq!(v["applied"], 0, "{v}");
    assert_eq!(
        Store::load(&project.out).graph.entities["ent:cart"]
            .definition
            .as_deref(),
        Some("Keeps items.")
    );
    let v = refused(&server, "revert", json!({"generation": 9999}));
    assert_eq!(v["error"]["rule"], "nothing-to-revert", "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The document drops the section a requirement quotes, and two others say something like
// it: a placement nobody decided yet.
fn move_the_sentence(dir: &std::path::Path) {
    let text = "\
# Overview

The page opens on the shelf.

## Details

The Cart shows its items in order.

## Summary

The Cart shows all its items.
";
    crate::vfs::write(dir.join("docs/reader.md"), text).unwrap();
}

fn placements(project: &crate::project::Project) -> Vec<String> {
    let store = Store::load(&project.out);
    let anchors = store.pending_placements().map(|p| p.anchor.clone());
    anchors.collect()
}

// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
#[test]
fn a_deletion_takes_its_placement_along_and_a_revert_brings_it_back() {
    let (dir, project, server) = fixture("follow-placement");
    cart(&server);
    let rid = requirement(&server);
    move_the_sentence(&dir);
    let v = call(
        &server,
        "delete_requirement",
        json!({"id": rid, "reason": "nobody needs it"}),
    );
    assert_eq!(placements(&project), Vec::<String>::new(), "{v}");
    let board = crate::board::Board::compute(&project, &project.out);
    assert!(board.goals.iter().all(|g| g.kind != "place-anchors"));
    // No entity quotes the sentence that left.
    let quotes = |id: &str| -> Vec<String> {
        let store = Store::load(&project.out);
        let mentions = store.graph.entities[id].mentions.iter();
        mentions.map(|m| m.quote.clone()).collect()
    };
    assert_eq!(quotes("ent:cart"), ["A Cart holds items."]);

    let v = call(&server, "revert", json!({"generation": v["generation"]}));
    assert!(v["swept"].is_null(), "{v}");
    assert_eq!(placements(&project), [rid.as_str()]);
    let sources = |id: &str| {
        Store::load(&project.out).graph.requirements[id]
            .sources
            .clone()
    };
    assert_eq!(sources(&rid)[0].section, "/reader");

    // A conversation decides it with the tools a batch has.
    let v = call(
        &server,
        "place_anchor",
        json!({"id": rid, "section": "docs/reader.md#/overview/details",
               "quote": "The Cart shows its items in order.", "reevaluate": false}),
    );
    assert_eq!(v["placed"], true, "{v}");
    assert_eq!(placements(&project), Vec::<String>::new());
    assert_eq!(sources(&rid).len(), 1);
    assert_eq!(sources(&rid)[0].section, "/overview/details");
    let v = refused(&server, "orphan_anchor", json!({"id": rid}));
    assert_eq!(v["error"]["rule"], "unknown-anchor", "{v}");
    let message = v["error"]["message"].as_str().unwrap();
    assert!(message.contains("delete_requirement"), "{message}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

// A batch works on the graph it opened with, and replays on the one it finds.
#[test]
fn a_batch_places_an_anchor_that_a_conversation_deleted_meanwhile() {
    let (dir, project, server) = fixture("follow-placement-batch");
    cart(&server);
    let rid = requirement(&server);
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    move_the_sentence(&dir);
    let goal = "g:place-anchors:docs/reader.md";
    let v = call(&server, "begin_goals", json!({"goals": [goal]}));
    // The instructions hold the proposal, and the row does not repeat it.
    // Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
    let row =
        json!({"id": goal, "kind": "place-anchors", "target": "docs/reader.md", "mandatory": true});
    assert_eq!(v["goals"], json!([row]));
    let said = v["instructions"].as_str().unwrap();
    assert!(said.contains(&format!("\"anchor\": \"{rid}\"")), "{said}");
    // Another edit of the conversation deletes the requirement while the batch is open.
    let v = call(
        &server,
        "edit_graph",
        json!({"edits": [{"tool": "delete_requirement",
                          "arguments": {"id": rid, "reason": "nobody needs it"}}]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let v = call(&server, "orphan_anchor", json!({"id": rid}));
    assert_eq!(v["conflictNotices"][0]["targets"], json!([rid]), "{v}");
    let v = call(
        &server,
        "done",
        json!({"summary": "the requirement is gone",
               "goals": [{"goal": goal, "justification": "No section states the sentence."}]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let store = Store::load(&project.out);
    assert!(store.graph.requirements.is_empty() && store.status.alignment.is_empty());
    crate::vfs::remove_dir_all(dir).unwrap();
}

// The facts of a deleted section go without a mutation of the batch.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
#[test]
fn a_batch_names_what_its_sweep_deleted() {
    let (dir, project, server) = fixture("follow-swept");
    let write = |text: &str| crate::vfs::write(dir.join("docs/reader.md"), text).unwrap();
    let reader = "# Reader\n\nThe Cart shows its items.\n";
    cart(&server);
    write(&format!(
        "{reader}\n## Help\n\nA Guide explains the Cart.\n"
    ));
    let (help, quote) = ("docs/reader.md#/reader/help", "A Guide explains the Cart.");
    call(
        &server,
        "upsert_entity",
        json!({"name": "Guide", "mention": {"section": help, "quote": quote}}),
    );
    let v = call(
        &server,
        "upsert_requirement",
        json!({"statement": quote, "entities": ["ent:guide"], "section": help, "quote": quote}),
    );
    let rid = v["id"].as_str().unwrap().to_string();
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    write(reader);
    let section = "docs/reader.md#/reader";
    let goal = format!("g:reconcile-section:{section}");
    call(&server, "begin_goals", json!({"goals": [goal]}));
    let v = call(
        &server,
        "done",
        json!({"summary": "read the page", "edits": [{
            "section": section, "coverage": "covered",
            "requirements": [{"statement": "The Cart shows its items.",
                "quote": "The Cart shows its items.", "entities": ["ent:cart"]}],
            "justification": "The one sentence is a requirement."}]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let swept: Vec<&str> = v["swept"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|l| l.as_str())
        .collect();
    assert_eq!(swept.len(), 2, "{v}");
    assert!(swept[0].starts_with(&format!("deleted {rid}")), "{v}");
    assert!(swept[1].starts_with("deleted ent:guide"), "{v}");
    assert!(v.get("moreSwept").is_none(), "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_accepted_follow_up_stays_away_until_it_is_about_something_else() {
    let (dir, project, server) = fixture("follow-dismiss");
    cart(&server);
    let rid = requirement(&server);
    delete_cart(&server);
    let id = format!("f:dangling-reference:{rid}");
    call(
        &server,
        "dismiss",
        json!({"id": id, "reason": "the entity comes back next week"}),
    );
    let list = |scope: &str| ids(&call(&server, "follow_ups", json!({"scope": scope}))["items"]);
    assert!(!list("project").contains(&id));
    let kept = project.out.join("graph/decisions/dismissed");
    assert_eq!(crate::vfs::read_dir(&kept).unwrap().len(), 1);
    // The same requirement names another entity that is not there.
    call(
        &server,
        "update_requirement",
        json!({"id": rid, "entities": ["ent:basket"]}),
    );
    assert!(list("project").contains(&id));
    let v = refused(
        &server,
        "dismiss",
        json!({"id": "f:code-gone:lnk:nothing", "reason": "x"}),
    );
    assert_eq!(v["error"]["rule"], "unknown-follow-up", "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_goal_batch_still_refuses_what_a_conversation_may_do() {
    let (dir, project, server) = fixture("follow-gated");
    cart(&server);
    requirement(&server);
    let mut control = crate::control::Control::load(&project, &project.out);
    control.compile = "auto".into();
    control.save(&project.out);
    call(&server, "begin_goals", json!({}));
    let message = refusal(server.handle(
        "tools/call",
        &json!({"name": "delete_entity",
                "arguments": {"id": "ent:cart", "reason": "the basket replaced it"}}),
    ));
    assert!(message.contains("ent:cart"), "{message}");
    assert!(Store::load(&project.out)
        .graph
        .entities
        .contains_key("ent:cart"));
    // The loop tools answer beside the batch, and say when it has to rebase.
    let v = call(&server, "trace", json!({"paths": ["docs/domain.md"]}));
    assert!(v.get("batchRebases").is_none(), "{v}");
    let v = call(
        &server,
        "sync",
        json!({"requirements": [{"intent": "domain.md#domain", "quote": "A Cart holds items.",
            "statement": "A Cart holds items.", "entities": ["ent:cart"]}]}),
    );
    assert_eq!(v["recorded"], json!({"requirements": 1}), "{v}");
    assert_eq!(v["batchRebases"], true, "{v}");
    assert!(server.open.lock().unwrap().is_some());
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_store_nobody_compiled_takes_links_and_decisions() {
    let (dir, project, server) = fixture("follow-empty");
    crate::vfs::create_dir_all(dir.join("src/cart")).unwrap();
    crate::vfs::write(dir.join("src/cart/list.py"), "def show(): ...\n").unwrap();
    let v = call(
        &server,
        "sync",
        json!({"links": [{"intent": "reader.md#reader", "files": ["src/cart/list.py"]}]}),
    );
    assert_eq!(v["recorded"], json!({"links": 1}), "{v}");
    let status = crate::vfs::read_to_string(project.out.join("store.yaml")).unwrap();
    assert!(status.contains("version: 7"), "{status}");
    assert!(Store::load(&project.out).graph.entities.is_empty());
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn each_serving_lists_the_loop_tools_it_may_answer() {
    let (dir, project, _) = fixture("loop-listing");
    let serve = |mode: &str, write: bool, flags: BridgeFlags| {
        McpServer::with_bridge(
            project.clone(),
            project.out.clone(),
            vec![mode.into()],
            write,
            flags,
        )
    };
    let quiet = || BridgeFlags {
        ephemeral: true,
        ..Default::default()
    };
    let listed = |s: &McpServer| -> Vec<String> {
        let all = ["trace", "sync", "follow_ups", "dismiss", "revert"];
        tool_names(s)
            .into_iter()
            .filter(|n| all.contains(&n.as_str()))
            .collect()
    };
    let every = ["trace", "sync", "follow_ups", "dismiss", "revert"];
    let reads = ["trace", "follow_ups"];
    assert_eq!(listed(&serve("chat", false, quiet())), every);
    assert_eq!(listed(&serve("graph", true, quiet())), every);
    assert_eq!(listed(&serve("graph", false, quiet())), reads);
    let reader = BridgeFlags {
        reader: true,
        ..quiet()
    };
    assert_eq!(listed(&serve("chat", false, reader)), reads);
    // One that is not listed is not answered either.
    let graph = serve("graph", false, quiet());
    refusal(graph.handle("tools/call", &json!({"name": "sync", "arguments": {}})));
    // The root serving of a project lists each once.
    let root = workspace_chat(&dir, quiet());
    assert_eq!(listed(&root), every);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// docs/compiler/tools.schema.yaml specifies every loop tool's request, down to the fields
// of its items.
#[test]
fn the_loop_tools_match_their_documented_requests() {
    let text = include_str!("../../../../docs/compiler/tools.schema.yaml");
    let schema: Value = serde_norway::from_str(text).unwrap();
    let defs = &schema["definitions"];
    // The fields and the required ones of a shape, items and references followed.
    fn shape(v: &Value, defs: &Value, at: &str, out: &mut std::collections::BTreeSet<String>) {
        if let Some(name) = v["$ref"].as_str() {
            return shape(&defs[name.rsplit('/').next().unwrap()], defs, at, out);
        }
        for (name, field) in v["properties"].as_object().into_iter().flatten() {
            let needed = v["required"]
                .as_array()
                .is_some_and(|r| r.contains(&json!(name)));
            let at = format!("{at}.{name}{}", if needed { "!" } else { "" });
            shape(field, defs, &at, out);
            out.insert(at);
        }
        if v["items"].is_object() {
            shape(&v["items"], defs, at, out);
        }
    }
    let (dir, _, server) = fixture("loop-schema");
    let list = server.handle("tools/list", &json!({})).unwrap();
    for (tool, def) in [
        ("trace", "traceRequest"),
        ("sync", "syncRequest"),
        ("follow_ups", "followUpsRequest"),
        ("dismiss", "dismissRequest"),
        ("revert", "revertRequest"),
    ] {
        let served = list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap();
        let (mut want, mut have) = Default::default();
        shape(&served["inputSchema"], defs, "", &mut want);
        shape(&defs[def], defs, "", &mut have);
        assert_eq!(want, have, "{tool}");
        assert!(!want.is_empty());
    }
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_argument_nobody_knows_is_named() {
    let (dir, _, server) = fixture("loop-arguments");
    let v = refused(&server, "follow_ups", json!({"scop": "project"}));
    assert_eq!(v["error"]["rule"], "unknown-argument", "{v}");
    assert!(
        v["error"]["message"].as_str().unwrap().contains("scope"),
        "{v}"
    );
    let v = call(&server, "sync", json!({"link": []}));
    assert_eq!(v["rejected"][0]["item"], "link", "{v}");
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_undo_names_its_set_when_a_project_has_several() {
    let dir = bare_dir("loop-sets");
    crate::vfs::write(
        dir.join("docs/domain.md"),
        "# Domain\n\nA Cart holds items.\n",
    )
    .unwrap();
    crate::vfs::create_dir_all(dir.join("other")).unwrap();
    crate::vfs::write(
        dir.join("other/shelf.md"),
        "# Shelf\n\nA Shelf holds books.\n",
    )
    .unwrap();
    let config = dir.join(".jazyk/jazyk.toml");
    let text = crate::vfs::read_to_string(&config).unwrap();
    crate::vfs::write(
        &config,
        format!("{text}\n[[sets]]\nid = \"ds_other\"\nname = \"Other\"\ndocs = [\"other/**/*.md\"]\nsource = []\n"),
    )
    .unwrap();
    let server = workspace_chat(
        &dir,
        BridgeFlags {
            ephemeral: true,
            ..Default::default()
        },
    );
    let v = call(
        &server,
        "upsert_entity",
        json!({"setId": "ds_other", "name": "Shelf",
               "mention": {"section": "other/shelf.md#/shelf", "quote": "A Shelf holds books."}}),
    );
    let v = call(
        &server,
        "delete_entity",
        json!({"setId": "ds_other", "id": v["id"], "reason": "sold"}),
    );
    // One list covers both sets, and an id says whose it is.
    let all = call(&server, "follow_ups", json!({"scope": "project"}));
    assert_eq!(
        ids(&all["items"]),
        ["f:doc-graph-drift:ent:ds_other::shelf"],
        "{all}"
    );
    assert_eq!(all["items"][0]["setId"], "ds_other");
    let narrow = call(
        &server,
        "follow_ups",
        json!({"scope": "project", "setId": "ds_main"}),
    );
    assert_eq!(narrow["items"], json!([]), "{narrow}");
    let generation = v["generation"].clone();
    refused(&server, "revert", json!({"generation": generation}));
    let v = call(
        &server,
        "revert",
        json!({"generation": generation, "setId": "ds_other"}),
    );
    assert_eq!(v["applied"], 1, "{v}");
    let all = call(&server, "follow_ups", json!({"scope": "project"}));
    assert_eq!(all["items"], json!([]), "{all}");
    crate::vfs::remove_dir_all(dir).unwrap();
}
