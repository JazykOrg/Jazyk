// Documents a person owns, and source files the ledger records, as an agent in a chat
// writes them. Mirrors docs/compiler/authority.md and
// docs/compiler/tools.md#conversational-repairs.
use super::graph_edits::call;
use super::*;

const PRODUCT: &str = "# Cart

The Cart shows its items. It also shows the total.

## Checkout

A person pays for the Cart once.
";
const CHECKOUT: &str = "docs/product.md#/cart/checkout";

struct Shop {
    dir: std::path::PathBuf,
    project: crate::project::Project,
    server: McpServer,
}

impl Drop for Shop {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.dir).ok();
    }
}

impl Shop {
    // People own the product, the agent owns the rest.
    fn new(tag: &str) -> Shop {
        let dir = bare_dir(tag);
        let config = "version = 1\n\n[[sets]]\nid = \"ds_main\"\nname = \"Main\"\ndocs = [\"docs/**/*.md\"]\nsource = [\"src/**\"]\n\n[[sets.authority_paths]]\npaths = [\"docs/product.md\", \"docs/people/**\"]\nauthority = \"human\"\n";
        crate::vfs::write(dir.join(".jazyk/jazyk.toml"), config).unwrap();
        crate::vfs::write(dir.join("docs/product.md"), PRODUCT).unwrap();
        crate::vfs::write(dir.join("docs/design.md"), "# Design\n\nOne module.\n").unwrap();
        crate::vfs::create_dir_all(dir.join("src")).unwrap();
        crate::vfs::write(dir.join("src/cart.py"), "ITEMS = []\n").unwrap();
        let project = crate::document_sets::Workspace::load(&dir)
            .unwrap()
            .resolve(Some("ds_main"))
            .unwrap();
        let server = workspace_chat(&dir, BridgeFlags::default());
        Shop {
            dir,
            project,
            server,
        }
    }

    fn call(&self, name: &str, arguments: Value) -> Value {
        call(&self.server, name, arguments)
    }

    fn read(&self, path: &str) -> String {
        crate::vfs::read_to_string(self.dir.join(path)).unwrap()
    }

    fn store(&self) -> Store {
        Store::load(&self.project.out)
    }

    // The requirement a person's sentence states, with its section extracted.
    fn shows_items(&self) -> String {
        self.call(
            "upsert_entity",
            json!({"name": "Cart", "mention": {"section": "docs/product.md#/cart",
                   "quote": "The Cart shows its items."}}),
        );
        let id = self.call(
            "upsert_requirement",
            json!({"statement": "The Cart shows its items.", "entities": ["ent:cart"],
                   "section": "docs/product.md#/cart", "quote": "The Cart shows its items."}),
        )["id"]
            .as_str()
            .unwrap()
            .replace("ds_main::", "");
        self.call(
            "set_coverage",
            json!({"section": "docs/product.md#/cart", "state": "covered"}),
        );
        self.call(
            "set_coverage",
            json!({"section": CHECKOUT, "state": "non-normative", "note": "later"}),
        );
        id
    }

    fn accept(&self, suggestion: &Value) -> Value {
        self.call(
            "answer_diagnostic",
            json!({"id": suggestion["id"], "option": 0}),
        )
    }

    // The sections a compile would extract.
    fn to_extract(&self) -> Vec<String> {
        crate::board::Board::compute(&self.project, &self.project.out)
            .goals
            .iter()
            .filter(|g| g.kind == "reconcile-section" && g.target.starts_with("docs/product.md"))
            .map(|g| g.target.clone())
            .collect()
    }
}

#[test]
fn a_write_to_a_persons_document_becomes_suggestions() {
    let shop = Shop::new("suggest-write");
    let sets = shop.call("list_document_sets", json!({}));
    assert_eq!(sets["sets"][0]["authority"], "agent", "{sets}");
    assert_eq!(
        sets["sets"][0]["authorityPaths"],
        json!({"authority": "human", "paths": ["docs/product.md", "docs/people/**"]})
    );
    // What the agent owns, it writes.
    let read = shop.call("read_document", json!({"path": "docs/design.md"}));
    let v = shop.call(
        "write_document",
        json!({"path": "docs/design.md", "text": "# Design\n\nTwo modules.\n",
               "baseHash": read["hash"]}),
    );
    assert!(v["suggestions"].is_null(), "{v}");
    assert_eq!(shop.read("docs/design.md"), "# Design\n\nTwo modules.\n");

    shop.shows_items();
    assert_eq!(shop.to_extract(), Vec::<String>::new());
    // A stale version is refused as for a write.
    let stale = refusal(shop.server.handle(
        "tools/call",
        &json!({"name": "write_document", "arguments": {
            "path": "docs/product.md", "text": "x", "baseHash": "00000000"}}),
    ));
    assert!(stale.contains("stale-document"), "{stale}");
    shop.call("read_document", json!({"path": "docs/product.md"}));
    let v = shop.call(
        "write_document",
        json!({"path": "docs/product.md", "old_text": "pays for the Cart once",
               "text": "pays for the Cart once, by card", "reason": "the design needs it"}),
    );
    assert_eq!(v["written"], false, "{v}");
    assert_eq!(v["suggestions"][0]["section"], CHECKOUT, "{v}");
    assert_eq!(shop.read("docs/product.md"), PRODUCT);
    let store = shop.store();
    let id = v["suggestions"][0]["id"].as_str().unwrap();
    let message = &store.graph.diagnostics[id].message;
    assert!(
        message.contains("A person pays for the Cart once, by card.")
            && message.contains("the design needs it"),
        "{message}"
    );
    // Nothing changed, so there is nothing to ask.
    let read = shop.call("read_document", json!({"path": "docs/product.md"}));
    let same = shop.call(
        "write_document",
        json!({"path": "docs/product.md", "text": PRODUCT, "baseHash": read["hash"]}),
    );
    assert_eq!(same["suggestions"], json!([]), "{same}");

    // Accepted, the text stands and its section is owed extraction.
    let v = shop.accept(&v["suggestions"][0]);
    assert_eq!(v["status"], "applied", "{v}");
    assert!(shop
        .read("docs/product.md")
        .contains("A person pays for the Cart once, by card.\n"));
    assert_eq!(shop.to_extract(), [CHECKOUT]);
}

#[test]
fn a_whole_new_version_is_suggested_section_by_section() {
    let shop = Shop::new("suggest-version");
    let read = shop.call("read_document", json!({"path": "docs/product.md"}));
    let text = PRODUCT.replace("the total", "the total with tax")
        + "\n## Refunds\n\nA refund returns the paid sum.\n";
    let v = shop.call(
        "write_document",
        json!({"path": "docs/product.md", "text": text, "baseHash": read["hash"]}),
    );
    let sections: Vec<&str> = v["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["section"].as_str().unwrap())
        .collect();
    assert_eq!(
        sections,
        ["docs/product.md#/cart", "docs/product.md#/cart/refunds"],
        "{v}"
    );
    assert_eq!(shop.read("docs/product.md"), PRODUCT);
    // Accepted in either order, both land.
    shop.accept(&v["suggestions"][1]);
    shop.accept(&v["suggestions"][0]);
    assert_eq!(shop.read("docs/product.md"), text);
}

#[test]
fn a_requirement_revised_for_a_person_lands_with_the_answer() {
    let shop = Shop::new("suggest-revise");
    let rid = shop.shows_items();
    let before = shop.store();
    let v = shop.call(
        "revise_requirement",
        json!({"id": rid, "new_text": "The Cart lists its items.",
               "statement": "The Cart lists its items by name.", "reason": "clearer"}),
    );
    assert_eq!(v["written"], false, "{v}");
    let added = shop.call(
        "add_requirement",
        json!({"doc": "docs/product.md", "section": "/cart/checkout",
               "text": "A person sees a receipt.", "statement": "A person sees a receipt.",
               "entities": ["ent:cart"]}),
    );
    assert_eq!(added["suggestions"][0]["section"], CHECKOUT, "{added}");
    assert_eq!(shop.read("docs/product.md"), PRODUCT);
    let store = shop.store();
    assert_eq!(
        store.graph.requirements.keys().collect::<Vec<_>>(),
        before.graph.requirements.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        store.graph.requirements[&rid].statement,
        "The Cart shows its items."
    );

    // The statement and its sentence move together, and nothing is owed for them.
    shop.accept(&v["suggestions"][0]);
    assert_eq!(
        shop.read("docs/product.md"),
        PRODUCT.replace("The Cart shows its items.", "The Cart lists its items.")
    );
    let revised = &shop.store().graph.requirements[&rid];
    assert_eq!(revised.statement, "The Cart lists its items by name.");
    assert_eq!(revised.sources[0].quote, "The Cart lists its items.");
    assert_eq!(shop.to_extract(), Vec::<String>::new());
    // An added sentence is extracted once it stands.
    shop.accept(&added["suggestions"][0]);
    assert!(shop
        .read("docs/product.md")
        .ends_with("once.\n\nA person sees a receipt.\n"));
    assert_eq!(shop.to_extract(), [CHECKOUT]);

    let gone = shop.call(
        "retract_requirement",
        json!({"id": rid, "reason": "nobody lists items"}),
    );
    let id = gone["suggestions"][0]["id"]
        .as_str()
        .unwrap()
        .replace("ds_main::", "");
    let store = shop.store();
    assert!(store.graph.diagnostics[&id]
        .message
        .contains("nobody lists items"));
    assert!(store.graph.requirements.contains_key(&rid));
    shop.accept(&gone["suggestions"][0]);
    assert!(!shop.read("docs/product.md").contains("lists its items"));
}

// Everything a revision sets travels with the suggestion, the edges it drops included.
#[test]
fn a_suggested_revision_carries_every_field() {
    let shop = Shop::new("suggest-fields");
    let rid = shop.shows_items();
    for name in ["Item", "Total"] {
        shop.call(
            "upsert_entity",
            json!({"name": name, "provenance": {"derived": {"from": ["ent:cart"],
                   "reasoning": "The Cart shows it."}}}),
        );
    }
    shop.call(
        "update_requirement",
        json!({"id": rid, "entities": ["ent:cart", "ent:item"],
               "edges": [{"a": "ent:cart", "b": "ent:item"}]}),
    );
    let v = shop.call(
        "revise_requirement",
        json!({"id": rid, "new_text": "The Cart shows its total.",
               "entities": ["ent:cart", "ent:total"]}),
    );
    assert_eq!(v["written"], false, "{v}");
    let stored = shop.store().graph.requirements[&rid].clone();
    assert_eq!(stored.entities, ["ent:cart", "ent:item"]);
    shop.accept(&v["suggestions"][0]);
    let stored = shop.store().graph.requirements[&rid].clone();
    assert_eq!(stored.statement, "The Cart shows its total.");
    assert_eq!(stored.entities, ["ent:cart", "ent:total"]);
    assert!(stored.edges.is_empty(), "{:?}", stored.edges);
}

#[test]
fn a_document_that_did_not_exist_is_written_and_reviewed() {
    let shop = Shop::new("suggest-new");
    let v = shop.call(
        "write_document",
        json!({"path": "docs/people/roles.md", "text": "# Roles\n\nAn owner pays.\n"}),
    );
    assert!(v["note"].as_str().unwrap().contains("review"), "{v}");
    assert_eq!(
        shop.read("docs/people/roles.md"),
        "# Roles\n\nAn owner pays.\n"
    );
    let review = |shop: &Shop| -> Vec<String> {
        shop.call(
            "follow_ups",
            json!({"scope": "project", "kinds": ["review-intent"]}),
        )["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(review(&shop), ["f:review-intent:docs/people/roles.md"]);
    // A person who edits it has read it.
    crate::vfs::write(
        shop.dir.join("docs/people/roles.md"),
        "# Roles\n\nAn owner pays once.\n",
    )
    .unwrap();
    assert_eq!(review(&shop), Vec::<String>::new());
}

// Mirrors docs/consumers/gen.md#file-ownership-and-conventions.
#[test]
fn a_chat_writes_a_recorded_file_and_learns_its_owner() {
    let shop = Shop::new("owned-file");
    shop.shows_items();
    let mut ledger = crate::gen::Ledger::load(&shop.project.out);
    ledger.entities.insert(
        "cart".into(),
        crate::gen::EntityGen {
            fact_hash: String::new(),
            requirements: Vec::new(),
            files: vec!["src/cart.py".into()],
            tasks: Vec::new(),
            unattached: None,
            recorded_at: None,
            record_sequence: 0,
        },
    );
    ledger.save(&shop.project.out).unwrap();
    let v = shop.call("read_text_file", json!({"path": "src/cart.py"}));
    assert_eq!(v["owner"], "ent:ds_main::cart", "{v}");
    assert_eq!(v["requires_generation"], false, "{v}");
    assert!(v["begin_generation"].is_null(), "{v}");
    let v = shop.call(
        "write_text_file",
        json!({"path": "src/cart.py", "old_text": "ITEMS", "content": "LINES"}),
    );
    assert_eq!(v["owner"], "ent:ds_main::cart", "{v}");
    assert!(v["note"].as_str().unwrap().contains("sync"), "{v}");
    assert_eq!(shop.read("src/cart.py"), "LINES = []\n");
    // A generation session keeps the claim.
    let worker = McpServer::with_bridge(
        shop.project.clone(),
        shop.project.out.clone(),
        vec!["generate".into()],
        false,
        BridgeFlags {
            serve_files: true,
            ..Default::default()
        },
    );
    let refused = refusal(worker.handle(
        "tools/call",
        &json!({"name": "write_text_file", "arguments": {
            "path": "src/cart.py", "content": "x"}}),
    ));
    assert!(refused.contains("file-owned"), "{refused}");
}
