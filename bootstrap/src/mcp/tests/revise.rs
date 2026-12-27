// A sentence and the requirement it states, revised and removed in a conversation.
// Mirrors docs/compiler/tools.md#chat-tools and docs/frontends/acp.md#dual-write-tools.
use super::graph_edits::{call, fixture};
use super::*;

const CHECKOUT: &str = "\
# Checkout

The Customer pays the total with one card or with a Gift Card, and the
Receipt says how the Customer paid. The Receipt also lists the Coupon.
";
const PAID: &str = "The Customer pays the total with one card or with a Gift Card, and the Receipt says how the Customer paid.";

struct Desk {
    dir: std::path::PathBuf,
    project: crate::project::Project,
    server: McpServer,
    paid: String,
}

impl Drop for Desk {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.dir).ok();
    }
}

impl Desk {
    // A requirement about three entities, one of which leaves the documents.
    fn new(tag: &str) -> Desk {
        let (dir, project, server) = fixture(tag);
        crate::vfs::write(dir.join("docs/checkout.md"), CHECKOUT).unwrap();
        let mut desk = Desk {
            dir,
            project,
            server,
            paid: String::new(),
        };
        for name in ["Customer", "Gift Card", "Receipt"] {
            desk.call(
                "upsert_entity",
                json!({"name": name, "mention": {"section": "docs/checkout.md#/checkout",
                       "quote": PAID}}),
            );
        }
        let recorded = desk.call(
            "upsert_requirement",
            json!({"statement": "The Customer pays the total with one card or with a Gift Card.",
                   "entities": ["ent:customer", "ent:gift-card", "ent:receipt"],
                   "edges": [{"a": "ent:customer", "b": "ent:gift-card"},
                             {"a": "ent:customer", "b": "ent:receipt"}],
                   "section": "docs/checkout.md#/checkout", "quote": PAID}),
        );
        desk.paid = recorded["id"].as_str().unwrap().to_string();
        desk
    }

    fn call(&self, name: &str, arguments: Value) -> Value {
        call(&self.server, name, arguments)
    }

    fn document(&self) -> String {
        crate::vfs::read_to_string(self.dir.join("docs/checkout.md")).unwrap()
    }

    fn requirement(&self, id: &str) -> crate::model::Requirement {
        Store::load(&self.project.out).graph.requirements[id].clone()
    }

    fn ends(&self) -> Vec<(String, String)> {
        let edges = self.requirement(&self.paid).edges;
        edges.into_iter().map(|e| (e.a, e.b)).collect()
    }
}

#[test]
fn a_revised_sentence_says_which_entities_it_no_longer_names() {
    let desk = Desk::new("revise-unnamed");
    let v = desk.call(
        "revise_requirement",
        json!({"id": desk.paid,
               "new_text": "The Customer pays the total with one card, and the Receipt says which card the Customer paid with.",
               "statement": "The Customer pays the total with one card."}),
    );
    assert_eq!(
        v["unnamed"],
        json!([{"id": "ent:gift-card", "name": "Gift Card"}])
    );
    assert!(v["unnamedNote"]
        .as_str()
        .unwrap()
        .contains("update_requirement"));
    // One message about the compiler: this sentence is done, and other goals can wait.
    let note = v["note"].as_str().unwrap();
    assert!(note.contains("nothing has to extract"), "{note}");
    // The new sentence wraps at the width of its document.
    assert_eq!(
        desk.document(),
        "\
# Checkout

The Customer pays the total with one card, and the Receipt says which
card the Customer paid with. The Receipt also lists the Coupon.
"
    );
    // The entity that is not listed any more takes its edge along.
    let v = desk.call(
        "update_requirement",
        json!({"id": desk.paid, "entities": ["ent:customer", "ent:receipt"]}),
    );
    assert!(v["advice"].is_null(), "{v}");
    assert_eq!(
        desk.ends(),
        [("ent:customer".to_string(), "ent:receipt".to_string())]
    );
    let gone: Vec<&Value> = v["effects"]["graph"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["op"] == "removed")
        .collect();
    // Nothing names it now, so it went too. What went is one line each.
    let kinds: Vec<&Value> = gone.iter().map(|g| &g["kind"]).collect();
    assert_eq!(kinds, ["entity", "relationship"], "{v}");
    assert!(gone.iter().all(|g| g["node"].is_null()), "{v}");
}

#[test]
fn a_revision_carries_the_other_fields() {
    let desk = Desk::new("revise-fields");
    desk.call("read_jazyk_skill", json!({"name": "edit-documentation"}));
    let listed = desk.server.handle("tools/list", &json!({})).unwrap();
    let mut tools = listed["tools"].as_array().unwrap().iter();
    let revise = tools.find(|t| t["name"] == "revise_requirement").unwrap();
    for field in crate::model::FACT_FIELDS {
        let given = &revise["inputSchema"]["properties"][field];
        assert!(given.is_object(), "{field}: {revise}");
    }
    let v = desk.call(
        "revise_requirement",
        json!({"id": desk.paid, "new_text": "The Customer pays the total with one card.",
               "statement": "The Customer pays the total with one card.",
               "entities": ["ent:customer", "ent:receipt"],
               "edges": [{"a": "ent:receipt", "b": "ent:customer", "type": "association"}],
               "transition": {"subject": "ent:receipt", "from": "empty", "to": "paid"}}),
    );
    assert!(v["unnamed"].is_null(), "{v}");
    let stored = desk.requirement(&desk.paid);
    assert_eq!(stored.entities, ["ent:customer", "ent:receipt"]);
    assert_eq!(
        desk.ends(),
        [("ent:receipt".to_string(), "ent:customer".to_string())]
    );
    assert_eq!(stored.transition.unwrap().to, "paid");
    assert_eq!(
        stored.statement,
        "The Customer pays the total with one card."
    );
    // A statement that repeats its sentence follows the next sentence.
    desk.call(
        "revise_requirement",
        json!({"id": desk.paid, "new_text": "The Customer pays the total at the desk."}),
    );
    let stored = desk.requirement(&desk.paid);
    assert_eq!(stored.statement, "The Customer pays the total at the desk.");
    // The entity whose states the transition describes cannot leave before it does.
    let v = desk.call(
        "update_requirement",
        json!({"id": desk.paid, "entities": ["ent:customer"]}),
    );
    assert_eq!(v["advice"][0]["rule"], "transition-subject", "{v}");
    let stored = desk.requirement(&desk.paid);
    assert_eq!(stored.entities, ["ent:customer", "ent:receipt"]);
    // It can once the transition comes off.
    let v = desk.call(
        "update_requirement",
        json!({"id": desk.paid, "entities": ["ent:customer"], "remove_transition": true}),
    );
    assert!(v["advice"].is_null(), "{v}");
    let stored = desk.requirement(&desk.paid);
    assert_eq!(stored.entities, ["ent:customer"]);
    assert!(stored.transition.is_none());
}

// An entity that leaves a requirement leaves its mention there too, although the call gives
// the sentence again with other line breaks. No entity it keeps gets a mention of its own.
// Mirrors docs/compiler/graph.md#derived-data.
#[test]
fn an_entity_that_leaves_takes_its_mention_along_when_the_quote_wraps_elsewhere() {
    let desk = Desk::new("revise-wrapped");
    let entity = |id: &str| Store::load(&desk.project.out).graph.entities[id].clone();
    desk.call(
        "upsert_entity",
        json!({"name": "Coupon", "mention": {"section": "docs/checkout.md#/checkout",
               "quote": "The Receipt also lists the Coupon."}}),
    );
    let named = ["ent:customer", "ent:gift-card", "ent:receipt"];
    let wider: Vec<&str> = named.into_iter().chain(["ent:coupon"]).collect();
    desk.call(
        "update_requirement",
        json!({"id": desk.paid, "entities": wider}),
    );
    assert_eq!(entity("ent:coupon").mentions.len(), 2);
    let wrapped = PAID.replace("with a Gift Card, and", "with a Gift Card,\nand");
    desk.call(
        "update_requirement",
        json!({"id": desk.paid, "entities": named,
               "section": "docs/checkout.md#/checkout", "quote": wrapped}),
    );
    let left: Vec<String> = (entity("ent:coupon").mentions.into_iter())
        .map(|m| m.quote)
        .collect();
    assert_eq!(left, ["The Receipt also lists the Coupon."]);
    assert_eq!(desk.requirement(&desk.paid).sources[0].quote, PAID);
    for id in named {
        let file = desk.project.out.join("graph/entities");
        let file = file.join(format!("{}.yaml", id.replace(':', "~")));
        let text = crate::vfs::read_to_string(file).unwrap();
        assert!(!text.contains("pays the total"), "{text}");
    }
}

// The empty fields of a revision that a model filled in are absent. An empty edge list on
// its own takes the edges off, in every tool that sets them.
// Mirrors docs/compiler/tools.md#validation-and-errors.
#[test]
fn an_empty_edge_list_on_its_own_takes_the_edges_off() {
    let desk = Desk::new("revise-blanks");
    let text = "The Customer pays the total with one card, and the Receipt says so.";
    let v = desk.call(
        "revise_requirement",
        json!({"id": desk.paid, "new_text": text,
               "statement": "The Customer pays with one card.", "entities": [], "edges": [],
               "transition": {"subject": "", "from": "", "to": ""}, "section": "", "quote": "",
               "reason": ""}),
    );
    assert_eq!(v["unnamed"][0]["id"], "ent:gift-card", "{v}");
    assert_eq!(desk.ends().len(), 2);
    let text = "The Customer pays the total with one card, and the Receipt says when.";
    desk.call(
        "revise_requirement",
        json!({"id": desk.paid, "new_text": text, "edges": []}),
    );
    assert_eq!(desk.ends(), []);
    let tie = json!([{"a": "ent:customer", "b": "ent:receipt"}]);
    for set in [
        ("update_requirement", json!({"id": desk.paid, "edges": []})),
        (
            "edit_fact",
            json!({"id": desk.paid, "field": "edges", "value": [], "decision": "No arrows here."}),
        ),
    ] {
        desk.call("update_requirement", json!({"id": desk.paid, "edges": tie}));
        assert_eq!(desk.ends().len(), 1);
        desk.call(set.0, set.1);
        assert_eq!(desk.ends(), [], "{}", set.0);
    }
}

#[test]
fn a_retracted_sentence_leaves_no_trace_in_the_text() {
    let desk = Desk::new("revise-retract");
    let coupon = desk.call(
        "upsert_requirement",
        json!({"statement": "The Receipt lists the Coupon.", "entities": ["ent:receipt"],
               "section": "docs/checkout.md#/checkout",
               "quote": "The Receipt also lists the Coupon."}),
    );
    let v = desk.call(
        "retract_requirement",
        json!({"id": coupon["id"], "reason": "coupons are gone"}),
    );
    assert_eq!(
        desk.document(),
        CHECKOUT.replace(" The Receipt also lists the Coupon.", "")
    );
    // What went is one line: its title, and the sentence it was.
    let gone = &v["effects"]["graph"][0];
    assert_eq!(gone["op"], "removed", "{v}");
    assert_eq!(gone["title"], "The Receipt lists the Coupon.");
    let node = gone["node"].as_object().unwrap();
    assert_eq!(node.keys().collect::<Vec<_>>(), ["sources"]);
    desk.call(
        "retract_requirement",
        json!({"id": desk.paid, "reason": "nobody pays"}),
    );
    assert_eq!(desk.document(), "# Checkout\n");
}
