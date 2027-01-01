// What commits take in while other changes wait.
// Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
use super::follow_ups::refused;
use super::graph_edits::call;
use super::lifecycle::{served, TALK};
use super::*;

const SHOP: &str = "# Shop\n\nA Cart holds items.\n\n## Page\n\nThe Cart shows its items.\n";
const ORDERS: &str =
    "# Orders\n\nAn Order names its Cart.\n\n## Holds\n\nA held Order waits for its payment.\n";
const BILLS: &str =
    "# Bills\n\nA Bill lists one Order.\n\n## Refunds\n\nA refunded Bill stays visible.\n";
const PAGE: &str = "docs/shop.md#/shop/page";
const HOLDS: &str = "docs/orders.md#/orders/holds";
const HELD: &str = "A held Order waits for its payment.";

// Three pages whose graph reflects all they say.
struct Site {
    dir: std::path::PathBuf,
    project: crate::project::Project,
    server: McpServer,
}

impl Site {
    fn compiled(tag: &str) -> Site {
        let pages = [
            ("docs/shop.md", SHOP),
            ("docs/orders.md", ORDERS),
            ("docs/bills.md", BILLS),
        ];
        let (dir, project, server) = served(tag, &pages, &TALK);
        let site = Site {
            dir,
            project,
            server,
        };
        // A first compile reads one page per batch.
        for page in 1..=3 {
            let v = site.call("begin_goals", json!({}));
            let goals = v["goals"].as_array().unwrap().iter();
            let sections = goals.map(|goal| goal["target"].as_str().unwrap());
            let edits: Vec<Value> = sections.map(says).collect();
            assert_eq!(edits.len(), 2, "{v}");
            let v = site.call("done", json!({"summary": "read it", "edits": edits}));
            assert_eq!(v["verdict"].is_string(), page == 3, "{v}");
        }
        site
    }

    fn call(&self, name: &str, args: Value) -> Value {
        call(&self.server, name, args)
    }

    fn write(&self, doc: &str, text: &str) {
        crate::vfs::write(self.dir.join(doc), text).unwrap();
    }

    fn store(&self) -> Store {
        Store::load(&self.project.out)
    }

    // The files a commit of the project holds.
    fn files(&self) -> BTreeMap<String, String> {
        let out = &self.project.out;
        let names = crate::document_sets::files_under(out).into_iter();
        let kept = names.filter(|f| !f.starts_with("local/") && !f.starts_with("derived/"));
        kept.map(|f| (f.clone(), crate::vfs::read_to_string(out.join(&f)).unwrap()))
            .collect()
    }

    // The ones that are not as they were.
    fn changed(&self, before: &BTreeMap<String, String>) -> Vec<String> {
        let now = self.files();
        let names: BTreeSet<&String> = before.keys().chain(now.keys()).collect();
        let names = names.into_iter().filter(|f| before.get(*f) != now.get(*f));
        names.cloned().collect()
    }

    // The text the store holds of a section.
    fn text(&self, section: &str) -> Option<String> {
        let (doc, section) = section.split_once('#').unwrap();
        let store = self.store();
        let section = store.docs.get(doc)?.sections.get(section)?;
        Some(section.raw.clone())
    }

    // Where a requirement stands, and what its source says there.
    fn place(&self, id: &str) -> (String, String) {
        let store = self.store();
        let source = &store.graph.requirements[id].sources[0];
        let at = format!("{}#{}", source.doc, source.section);
        (at, source.quote.clone())
    }

    // Another agent on the same project.
    fn beside(&self) -> McpServer {
        McpServer::with_bridge(
            self.project.clone(),
            self.project.out.clone(),
            TALK.iter().map(|mode| mode.to_string()).collect(),
            true,
            BridgeFlags {
                all_tools: true,
                ephemeral: true,
                ..Default::default()
            },
        )
    }

    // A serving for the compiler alone.
    fn worker(&self) -> McpServer {
        McpServer::with_bridge(
            self.project.clone(),
            self.project.out.clone(),
            vec!["compile".to_string()],
            false,
            BridgeFlags {
                ephemeral: true,
                ..Default::default()
            },
        )
    }

    // The requirement somebody recorded from a sentence.
    fn stated(&self, sentence: &str) -> String {
        let store = self.store();
        let mut all = store.graph.requirements.iter();
        let found = all.find(|(_, r)| r.statement == sentence);
        found.unwrap().0.clone()
    }
}

// The files that hold a requirement and a document.
fn file_of(id: &str) -> String {
    format!("graph/requirements/{}.yaml", id.replace(':', "~"))
}

fn record_of(doc: &str) -> String {
    format!("sources/{doc}.yaml")
}

// A requirement that takes the sentence as its section says it now, in one call of `done`.
fn revised(id: &str, section: &str, sentence: &str) -> Value {
    json!({"summary": "read it", "edits": [
        {"tool": "update_requirement", "arguments":
            {"id": id, "section": section, "quote": sentence, "statement": sentence}},
        {"section": section, "coverage": "covered", "justification": "It says the new sentence."}
    ]})
}

impl Drop for Site {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.dir).ok();
    }
}

// The first text of a section, read.
fn says(section: &str) -> Value {
    let (sentence, entity) = match section {
        "docs/shop.md#/shop" => ("A Cart holds items.", "Cart"),
        PAGE => ("The Cart shows its items.", "Cart"),
        "docs/orders.md#/orders" => ("An Order names its Cart.", "Order"),
        HOLDS => (HELD, "Order"),
        "docs/bills.md#/bills" => ("A Bill lists one Order.", "Bill"),
        _ => ("A refunded Bill stays visible.", "Bill"),
    };
    states(section, sentence, entity)
}

fn states(section: &str, sentence: &str, entity: &str) -> Value {
    json!({"section": section, "coverage": "covered", "justification": "The sentence is recorded.",
        "entities": [{"name": entity, "quote": sentence}],
        "requirements": [{"statement": sentence, "quote": sentence, "entities": [entity]}]})
}

const PAID: &str = "A held Order waits a day for its payment.";

#[test]
fn a_commit_writes_what_its_batch_is_about() {
    let site = Site::compiled("intake-part");
    let before = site.files();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let kept = BILLS.split("## Refunds").next().unwrap();
    site.write("docs/bills.md", kept);

    site.call("begin_goals", json!({"select": ["orders.md"]}));
    assert!(
        site.changed(&before).is_empty(),
        "an opening writes nothing"
    );
    let id = site.stated(HELD);
    let v = site.call("done", revised(&id, HOLDS, PAID));
    assert_eq!(v["committed"], true, "{v}");
    assert!(
        v.get("verdict").is_none() && v.get("tookIn").is_none(),
        "{v}"
    );
    assert_eq!(
        site.changed(&before),
        [file_of(&id), record_of("docs/orders.md")]
    );
    // The others keep their text and their facts, and a reader sees the text on disk.
    assert!(site.text(PAGE).unwrap().contains("shows"));
    assert!(site.text("docs/bills.md#/bills/refunds").is_some());
    let refunded = site.stated("A refunded Bill stays visible.");
    let v = site.call("load", json!({"target": PAGE}));
    let pack = v["pack"].as_str().unwrap();
    assert!(pack.contains("+ The Cart lists its items."), "{pack}");

    // The commit that leaves nothing to read takes in the rest and says how all of it is.
    site.call("begin_goals", json!({"select": []}));
    let id = site.stated("The Cart shows its items.");
    let v = site.call("done", revised(&id, PAGE, "The Cart lists its items."));
    assert_eq!(v["tookIn"], json!(["docs/bills.md"]), "{v}");
    assert!(v["verdict"].is_string(), "{v}");
    assert!(v["swept"].to_string().contains(&refunded), "{v}");
    assert!(site.text("docs/bills.md#/bills/refunds").is_none());
    assert!(!site.store().graph.requirements.contains_key(&refunded));
}

#[test]
fn a_graph_edit_takes_in_what_it_quotes() {
    let site = Site::compiled("intake-edit");
    let before = site.files();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let id = site.stated(HELD);
    let v = site.call(
        "update_requirement",
        json!({"id": id, "section": HOLDS, "quote": PAID, "statement": PAID}),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(
        site.changed(&before),
        [file_of(&id), record_of("docs/orders.md")]
    );
    // It read nothing, so both sections still wait.
    let v = site.call("goals", json!({}));
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 2, "{v}");
}

// A serving for the compiler alone keeps to a part as well. It once left the argument out of
// its answer and opened text that the agent had not asked for, and its opening took every
// changed document in.
// Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
#[test]
fn a_compile_serving_keeps_to_a_part() {
    let site = Site::compiled("intake-worker");
    let worker = site.worker();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let held = site.stated(HELD);

    let before = site.files();
    let v = refused(&worker, "begin_goals", json!({"select": ["nowhere.md"]}));
    assert_eq!(v["error"]["rule"], "unknown-selection", "{v}");
    let v = call(&worker, "begin_goals", json!({"select": ["orders.md"]}));
    let goals = v["goals"].as_array().unwrap();
    assert_eq!(goals.len(), 1, "{v}");
    assert_eq!(goals[0]["target"], HOLDS, "{v}");
    assert_eq!(site.files(), before);
    let v = call(&worker, "done", revised(&held, HOLDS, PAID));
    assert_eq!(v["committed"], true, "{v}");
    assert!(site.text(PAGE).unwrap().contains("shows"));
    let written = site.changed(&before);
    let own = |file: &String| !file.contains(&record_of("docs/shop.md"));
    assert!(written.iter().all(own), "{written:?}");
    assert!(v.get("verdict").is_none(), "{v}");
    let next = v["next"]["note"].as_str().unwrap();
    assert!(next.contains("1 section(s) elsewhere"), "{v}");
    let v = call(&worker, "begin_goals", json!({"select": ["orders.md"]}));
    assert!(v.get("batch").is_none() && v["next"].is_string(), "{v}");
    let v = call(&worker, "begin_goals", json!({"select": []}));
    assert_eq!(v["goals"][0]["target"], PAGE, "{v}");
}

// Who names a goal wants to read that text, also in a serving that compiles everything.
// Mirrors docs/frontends/mcp.md#what-a-commit-writes.
#[test]
fn a_named_goal_leaves_the_other_text_alone() {
    let site = Site::compiled("intake-named");
    let worker = site.worker();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let before = site.files();
    let goal = format!("g:reconcile-section:{HOLDS}");
    let v = call(&worker, "begin_goals", json!({"goals": [goal]}));
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(site.files(), before);
    let held = site.stated(HELD);
    let v = call(&worker, "done", revised(&held, HOLDS, PAID));
    assert!(v["committed"] == true && v.get("verdict").is_none(), "{v}");
    assert_eq!(
        site.changed(&before),
        [file_of(&held), record_of("docs/orders.md")]
    );
    // Without a name the serving goes on with everything.
    let v = call(&worker, "begin_goals", json!({}));
    assert_eq!(v["goals"][0]["target"], PAGE, "{v}");
    assert!(site.text(PAGE).unwrap().contains("lists"));
}

// The next batch of a part opens like the first one.
// Mirrors docs/frontends/mcp.md#what-a-commit-writes.
#[test]
fn the_next_batch_of_a_part_writes_nothing_either() {
    let site = Site::compiled("intake-worker-next");
    let worker = site.worker();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    site.write("docs/bills.md", &BILLS.replace("one Order.", "each Order."));
    let v = call(
        &worker,
        "begin_goals",
        json!({"select": ["orders.md", "bills.md"]}),
    );
    let first = v["goals"][0]["target"].as_str().unwrap().to_string();
    let read = |target: &str| match target {
        HOLDS => revised(&site.stated(HELD), HOLDS, PAID),
        _ => {
            let bill = "A Bill lists each Order.";
            revised(&site.stated("A Bill lists one Order."), target, bill)
        }
    };
    let mut last = read(&first);
    last["beginNext"] = json!(true);
    let v = call(&worker, "done", last);
    let second = v["began"]["goals"][0]["target"].as_str().unwrap();
    assert_ne!(second, first, "{v}");
    let text = |at: &str| site.text(at).unwrap();
    assert!(text(PAGE).contains("shows"));
    let unread = text(second);
    let v = call(&worker, "done", read(second));
    assert_eq!(v["committed"], true, "{v}");
    assert_ne!(text(second), unread);
    assert!(text(PAGE).contains("shows"));
}

// A sentence that moved belongs to both pages, so they go together.
#[test]
fn pages_that_exchanged_a_sentence_commit_together() {
    let site = Site::compiled("intake-exchange");
    let id = site.stated(HELD);
    let monday = "Parcels leave on Mondays.";
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, monday));
    let moved = BILLS.replace("one Order.", &format!("one Order.\n\n{HELD}"));
    site.write("docs/bills.md", &moved);
    let v = site.call("begin_goals", json!({"select": ["orders.md#holds"]}));
    let asked = v["instructions"].as_str().unwrap();
    assert!(
        asked.contains("moved away to docs/bills.md#/bills"),
        "{asked}"
    );
    let read = states(HOLDS, monday, "Parcel");
    let v = site.call("done", json!({"summary": "read it", "edits": [read]}));
    assert_eq!(v["tookIn"], json!(["docs/bills.md"]), "{v}");
    assert_eq!(
        site.place(&id),
        ("docs/bills.md#/bills".to_string(), HELD.to_string())
    );
    assert!(site.text(PAGE).unwrap().contains("shows"));
    // Nobody read the other page yet.
    let v = site.call("goals", json!({"select": []}));
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 2, "{v}");
}

// The section still says something like the sentence, so somebody has to say where the fact
// belongs before the section can be read. The question is part of the selection, and of its
// approval, although it stands on the other page.
// Mirrors docs/compiler/compilation.md#selected-builds.
#[test]
fn a_question_about_a_selected_fact_comes_first() {
    let site = Site::compiled("intake-question");
    let id = site.stated(HELD);
    let mut control = crate::control::Control::load(&site.project, &site.project.out);
    control.compile = "manual".into();
    control.save(&site.project.out);
    let shipped = "Nobody ships a held Order.";
    site.write("docs/orders.md", &ORDERS.replace(HELD, shipped));
    let moved = BILLS.replace("one Order.", &format!("one Order.\n\n{HELD}"));
    site.write("docs/bills.md", &moved);
    let part = json!({"stage": "compile", "select": ["orders.md#holds"]});
    site.call("release_work", part);
    // The section itself cannot open yet, and the refusal says what it waits for.
    let goal = format!("g:reconcile-section:{HOLDS}");
    let v = refused(&site.server, "begin_goals", json!({"goals": [goal]}));
    assert_eq!(v["error"]["rule"], "named-goals-unavailable", "{v}");
    let unavailable = &v["error"]["unavailableGoals"][0];
    assert_eq!(unavailable["id"], goal.as_str(), "{v}");
    let waits = unavailable["blockedBy"].as_str().unwrap();
    assert!(waits.contains("anchors first"), "{waits}");
    let v = site.call("begin_goals", json!({}));
    assert_eq!(v["goals"][0]["id"], "g:place-anchors:docs/bills.md", "{v}");
    let place = json!({"tool": "place_anchor", "arguments":
        {"anchor": id, "section": "docs/bills.md#/bills", "reevaluate": false}});
    let v = site.call(
        "done",
        json!({"summary": "placed", "edits": [place], "goals": [
            {"goal": "g:place-anchors:docs/bills.md", "justification": "The page of bills says it now."}
        ]}),
    );
    assert_eq!(v["next"]["goals"][0]["target"], HOLDS, "{v}");
    assert_eq!(
        site.place(&id),
        ("docs/bills.md#/bills".to_string(), HELD.to_string())
    );
    site.call("begin_goals", json!({}));
    let read = states(HOLDS, shipped, "Order");
    let v = site.call("done", json!({"summary": "read it", "edits": [read]}));
    let next = v["next"].as_str().unwrap();
    assert!(next.contains("1 section(s) elsewhere"), "{next}");
}

// A change that only took text away leaves nothing to read, so the call that opens a batch
// takes it in. Mirrors docs/frontends/mcp.md#what-a-commit-writes.
#[test]
fn a_change_without_new_text_needs_no_batch() {
    let site = Site::compiled("intake-removed");
    let id = site.stated(HELD);
    let kept = ORDERS.split("## Holds").next().unwrap();
    site.write("docs/orders.md", kept);
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    let v = site.call("begin_goals", json!({"select": ["orders.md"]}));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["tookIn"], json!(["docs/orders.md"]), "{v}");
    assert!(v["swept"].to_string().contains(&id), "{v}");
    let next = v["next"].as_str().unwrap();
    assert!(next.contains("1 section(s) elsewhere"), "{next}");
    assert!(!site.store().graph.requirements.contains_key(&id));
    assert!(site.text(PAGE).unwrap().contains("shows"));

    // Without a selection it waits for the sections that somebody has to read.
    let kept = BILLS.split("## Refunds").next().unwrap();
    site.write("docs/bills.md", kept);
    let v = site.call("begin_goals", json!({"select": []}));
    assert_eq!(v["goals"][0]["target"], PAGE, "{v}");
    site.call("abandon_goals", json!({"reason": "test"}));
    site.write("docs/shop.md", SHOP);
    let v = site.call("begin_goals", json!({}));
    assert_eq!(v["tookIn"], json!(["docs/bills.md"]), "{v}");
    assert!(site.text("docs/bills.md#/bills/refunds").is_none());
}

#[test]
fn two_batches_commit_their_own_pages() {
    let site = Site::compiled("intake-two");
    let before = site.files();
    let listed = "The Cart lists its items.";
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let (held, shown) = (site.stated(HELD), site.stated("The Cart shows its items."));
    let other = site.beside();
    site.call("begin_goals", json!({"select": ["orders.md"]}));
    call(&other, "begin_goals", json!({"select": ["shop.md"]}));
    let v = site.call("done", revised(&held, HOLDS, PAID));
    assert!(v.get("verdict").is_none(), "{v}");
    assert_eq!(
        site.changed(&before),
        [file_of(&held), record_of("docs/orders.md")]
    );
    // The second one saw the first page behind the graph, and finds it done.
    let v = call(&other, "done", revised(&shown, PAGE, listed));
    assert_eq!(v["committed"], true, "{v}");
    assert!(v.get("overwrites").is_none(), "{v}");
    let store = site.store();
    assert_eq!(store.graph.requirements[&held].statement, PAID);
    assert_eq!(store.graph.requirements[&shown].statement, listed);
    let v = site.call("goals", json!({"select": []}));
    assert!(
        v["counts"]["by_kind"].get("reconcile-section").is_none(),
        "{v}"
    );
}

// Another writer can take the section of an open batch in first.
#[test]
fn a_section_can_come_in_before_its_batch_commits() {
    let site = Site::compiled("intake-first");
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let held = site.stated(HELD);
    site.call("begin_goals", json!({"select": ["orders.md"]}));
    let day = "Nobody pays a held Order after a day.";
    let v = call(
        &site.beside(),
        "upsert_requirement",
        json!({"statement": day, "entities": ["ent:order"], "section": HOLDS, "quote": PAID}),
    );
    assert_eq!(v["committed"], true, "{v}");
    let another = v["id"].as_str().unwrap().to_string();
    assert!(site.text(HOLDS).unwrap().contains(PAID));
    let v = site.call("done", revised(&held, HOLDS, PAID));
    assert_eq!(v["committed"], true, "{v}");
    assert!(v.get("changedSince").is_none(), "{v}");
    let store = site.store();
    assert_eq!(store.graph.requirements[&held].statement, PAID);
    assert_eq!(store.graph.requirements[&another].statement, day);
    assert!(store.docs["docs/orders.md"]
        .coverage
        .contains_key("/orders/holds"));
    assert!(site.text(PAGE).unwrap().contains("shows"));
}

// A batch derives its goals from change records it made up in memory. The failure belongs to
// the text all the same, so the board shows it and does not open the goal again.
#[test]
fn a_failed_goal_stays_failed() {
    let site = Site::compiled("intake-failed");
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    let v = site.call("begin_goals", json!({"select": ["orders.md"]}));
    let goal = v["goals"][0]["id"].clone();
    let why = "The page does not say who pays, so nobody can write this down honestly.";
    site.call("mark_goal_failed", json!({"goal": goal, "reason": why}));
    let v = site.call("done", json!({"summary": "not possible"}));
    assert_eq!(v["failed"], json!([goal]), "{v}");
    let failed = site.store().status.failed;
    assert_eq!(failed.len(), 1, "{failed:?}");
    let v = site.call("goals", json!({"select": []}));
    assert_eq!(v["counts"]["failed"], 1, "{v}");
    assert!(site.text(PAGE).unwrap().contains("shows"));
}

// The page moves on with the edit that takes it in. A revert takes back the edit alone.
#[test]
fn a_revert_leaves_a_renamed_heading() {
    let site = Site::compiled("intake-revert");
    site.write("docs/orders.md", &ORDERS.replace("## Holds", "## Waiting"));
    let held = site.stated(HELD);
    let v = site.call(
        "update_requirement",
        json!({"id": held, "statement": "A held Order waits until somebody pays."}),
    );
    let at = |site: &Site| {
        let r = site.store().graph.requirements[&held].clone();
        (r.statement, r.sources[0].section.clone())
    };
    let waiting = "/orders/waiting".to_string();
    let changed = "A held Order waits until somebody pays.".to_string();
    assert_eq!(at(&site), (changed, waiting.clone()), "{v}");
    let v = site.call("revert", json!({"generation": v["generation"]}));
    assert_eq!(at(&site), (HELD.to_string(), waiting), "{v}");
}

// A question about one page is answered by a person while others wait.
#[test]
fn an_answer_takes_in_its_page() {
    let site = Site::compiled("intake-answer");
    let edit = json!({"doc": "docs/orders.md", "section": "/orders/holds",
        "old_text": HELD, "new_text": PAID});
    let v = site.call(
        "report_diagnostic",
        json!({"rule": "ambiguity", "severity": "warning", "subjects": [HOLDS],
            "message": "The page does not say how long a held Order waits.",
            "prompt": {"question": "How long does a held Order wait?",
                "options": [{"label": "A day", "edit": edit}]}}),
    );
    let id = v["id"].as_str().unwrap().to_string();
    let before = site.files();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    let project = &site.project;
    let reply = crate::answer::Reply::Choice(0);
    crate::answer::answer(project, &project.out, &id, reply, None).unwrap();
    assert!(site.text(HOLDS).unwrap().contains(PAID));
    assert!(site.text(PAGE).unwrap().contains("shows"));
    let changed = site.changed(&before);
    assert!(!changed.contains(&record_of("docs/shop.md")), "{changed:?}");
    // The release of generation approves the graph as it stands.
    let before = site.files();
    site.call("release_work", json!({"stage": "generate"}));
    assert!(site.changed(&before).is_empty());
}

fn finding_of(id: &str) -> String {
    format!("graph/diagnostics/{}.yaml", id.replace(':', "~"))
}

// What is about no page leaves the pages as the store has them, also the text that is gone.
// A question once deleted the facts of two other pages.
#[test]
fn a_write_about_no_page_takes_none_in() {
    let site = Site::compiled("intake-none");
    let refunded = site.stated("A refunded Bill stays visible.");
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    let kept = BILLS.split("## Refunds").next().unwrap();
    site.write("docs/bills.md", kept);
    let (project, out) = (&site.project, &site.project.out);
    let before = site.files();
    let asks = json!({"questions": {"intent": PAGE, "question": "In which order?"}});
    let v = site.call("sync", asks);
    let question = v["ids"][0].as_str().unwrap().to_string();
    assert_eq!(site.changed(&before), [finding_of(&question)]);

    let before = site.files();
    let triage = json!({"triage": "acknowledged"});
    crate::webapi::inbox::triage_value(out, &question, &triage).unwrap();
    assert_eq!(site.changed(&before), [finding_of(&question)]);
    let reply = crate::answer::Reply::Text("The newest one first.".into());
    crate::answer::answer(project, out, &question, reply, None).unwrap();
    assert_eq!(site.changed(&before), [finding_of(&question)]);

    let before = site.files();
    let limit = "requirements-per-entity";
    let bump = json!({"id": "ent:bill", "limit": limit, "value": 90});
    site.call("bump_limit", bump);
    let raised = json!({"field": format!("limits.{limit}"), "value": 80});
    crate::webapi::facts::edit_fact_core(project, out, "ent:order", &raised).unwrap();
    let raised = ["bill", "order"].map(|name| format!("graph/entities/ent~{name}.yaml"));
    assert_eq!(site.changed(&before), raised);
    let said = json!({"field": "definition", "value": "What a Cart becomes."});
    crate::webapi::facts::edit_fact_core(project, out, "ent:order", &said).unwrap();
    let changed = site.changed(&before);
    let pages = changed.iter().filter(|file| file.starts_with("sources/"));
    assert_eq!(pages.count(), 0, "{changed:?}");
    assert!(site.store().graph.requirements.contains_key(&refunded));
    assert!(site.text(PAGE).unwrap().contains("shows"));
}

// Somebody who looks writes nothing.
#[test]
fn a_preview_in_an_editor_writes_nothing() {
    let site = Site::compiled("intake-look");
    let held = site.stated(HELD);
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    let (project, out) = (&site.project, &site.project.out);
    let (before, generation) = (site.files(), site.store().status.generation);
    let v = crate::webapi::board::preview_value(project, out, PAGE);
    assert!(v.to_string().contains("The Cart lists its items."), "{v}");
    crate::webapi::board::explain_value(project, out, &held).unwrap();
    crate::acp::commands::preview_text(project, out, PAGE);
    crate::acp::commands::explain_text(project, out, &held);
    assert!(site.changed(&before).is_empty());
    assert_eq!(site.store().status.generation, generation);
}

// A fact that gets a second source does not change, so its own page stays out. An agent once
// recorded the same fact twice rather than touch another page.
#[test]
fn a_second_source_leaves_the_page_of_its_fact_out() {
    let site = Site::compiled("intake-source");
    let shown = "The Cart shows its items.";
    let (id, held) = (site.stated(shown), site.stated(HELD));
    site.write("docs/shop.md", &SHOP.replace("holds", "keeps"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, shown));
    let before = site.files();
    site.call("begin_goals", json!({"select": ["orders.md"]}));
    let source = json!({"id": id, "section": HOLDS, "quote": shown});
    let gone = json!({"id": held, "reason": "The page does not say it any more."});
    let v = site.call(
        "done",
        json!({"summary": "read it", "edits": [
            {"tool": "add_requirement_source", "arguments": source},
            {"tool": "delete_requirement", "arguments": gone},
            {"section": HOLDS, "coverage": "covered", "justification": "The Cart says it."}
        ]}),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert!(v.get("tookIn").is_none(), "{v}");
    let mut wrote = [file_of(&held), file_of(&id), record_of("docs/orders.md")];
    wrote.sort();
    assert_eq!(site.changed(&before), wrote);
    assert_eq!(site.store().graph.requirements[&id].sources.len(), 2);
}

// Whoever reads the diff of a commit finds a reason for each file.
// Mirrors docs/frontends/mcp.md#what-a-commit-writes.
#[test]
fn a_commit_says_what_it_wrote_beside_the_edits() {
    let site = Site::compiled("intake-beside");
    let held = site.stated(HELD);
    let follows = json!({"derived": {"from": [held], "reasoning": "Nobody pays for it yet."}});
    let v = site.call(
        "upsert_criterion",
        json!({"requirement": held, "statement": "An unpaid held Order does not ship.",
            "kind": "negative", "provenance": follows}),
    );
    let criterion = v["id"].as_str().unwrap().to_string();
    let refunded = "A refunded Bill stays visible.";
    let id = site.stated(refunded);
    // Findings of an earlier version. One requirement has its criterion by now, and nothing
    // asks for the other, because this set binds nothing.
    let mut store = site.store();
    for (finding, about) in [("diag:one", &held), ("diag:two", &id)] {
        let missing = json!({"rule": "criterion-missing", "severity": "warning",
            "subjects": [about], "message": "no criterion", "lifecycle": "open"});
        let missing = serde_json::from_value(missing).unwrap();
        store.graph.diagnostics.insert(finding.into(), missing);
    }
    store.save_for_test();
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    // The sentence moves beside the one that says something else now.
    site.write(
        "docs/orders.md",
        &ORDERS.replace(HELD, &format!("{PAID} {refunded}")),
    );
    site.write(
        "docs/bills.md",
        &BILLS.replace(refunded, "Nobody refunds a Bill."),
    );
    site.call("begin_goals", json!({"select": ["orders.md"]}));
    let v = site.call("done", revised(&held, HOLDS, PAID));
    assert_eq!(
        v["alsoWrote"],
        json!([
            format!("facts that followed their text to a new place or wording: {id}"),
            format!(
                "criteria written for the earlier statement: {criterion}. update_criterion brings \
                 each in line, or confirms it with the words it has"
            ),
            format!("findings that no longer hold: criterion-missing on {held}"),
            format!(
                "requirements that wait for no criterion any more, because a link names their \
                 code or the set binds none: {id}"
            ),
        ]),
        "{v}"
    );
    assert_eq!(v["tookIn"], json!(["docs/bills.md"]), "{v}");
}

// A question that is on file goes when the text leaves one place for the fact, and the
// commit that takes the text in says so.
#[test]
fn a_commit_names_the_questions_the_text_answers() {
    let site = Site::compiled("intake-answered");
    let held = site.stated(HELD);
    let reads = |text: &str| site.write("docs/orders.md", &ORDERS.replace(HELD, text));
    reads("Nobody ships a held Order.");
    let moved = BILLS.replace("one Order.", &format!("one Order.\n\n{HELD}"));
    site.write("docs/bills.md", &moved);
    let waits = json!({"id": held, "statement": "A held Order waits until somebody pays."});
    site.call("update_requirement", waits);
    assert_eq!(site.store().status.alignment.len(), 1);
    // The question itself is no section that waits to be read.
    let v = site.call("goals", json!({"select": ["shop.md"]}));
    assert_eq!(v["elsewhere"], 2, "{v}");

    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    let monday = "Parcels leave on Mondays.";
    reads(monday);
    site.call("begin_goals", json!({"select": ["orders.md"]}));
    let read = states(HOLDS, monday, "Parcel");
    let v = site.call("done", json!({"summary": "read it", "edits": [read]}));
    assert!(site.store().status.alignment.is_empty());
    assert_eq!(
        v["alsoWrote"],
        json!([
            format!("facts that followed their text to a new place or wording: {held}"),
            "placement questions that need no answer any more: docs/bills.md (1)",
        ]),
        "{v}"
    );
}

// The checks after a commit look at the whole graph, and speak of what the commit wrote.
#[test]
fn a_part_files_only_its_own_findings() {
    let site = Site::compiled("intake-checks");
    let named = |name: &str, section: &str, quote: &str| json!({"name": name, "mention": {"section": section, "quote": quote}});
    let refunds = "docs/bills.md#/bills/refunds";
    let refund = named("Refund", refunds, "A refunded Bill stays visible.");
    site.call("upsert_entity", refund);
    let found = |site: &Site| {
        let store = site.store();
        let mut all: Vec<String> = Vec::new();
        for d in store
            .graph
            .diagnostics
            .values()
            .filter(|d| d.lifecycle == "open")
        {
            all.push(format!("{} {}", d.rule, d.subjects.join(" ")));
        }
        all.sort();
        all
    };
    assert_eq!(found(&site), Vec::<String>::new());
    site.write("docs/shop.md", &SHOP.replace("shows", "lists"));
    site.write("docs/orders.md", &ORDERS.replace(HELD, PAID));
    site.call("begin_goals", json!({"select": ["orders.md"]}));
    let payment = json!({"tool": "upsert_entity", "arguments": named("Payment", HOLDS, PAID)});
    let mut read = revised(&site.stated(HELD), HOLDS, PAID);
    read["edits"].as_array_mut().unwrap().push(payment);
    let v = site.call("done", read);
    assert_eq!(v["openDiagnostics"], json!({"unused-entity": 1}), "{v}");
    let filed = |id: &str| json!([format!("new findings: unused-entity on {id}")]);
    assert_eq!(v["alsoWrote"], filed("ent:payment"), "{v}");
    let unused = "unused-entity ent:payment";
    assert_eq!(found(&site), [unused]);
    // The commit that leaves nothing to read speaks of the whole graph.
    site.call("begin_goals", json!({"select": []}));
    let id = site.stated("The Cart shows its items.");
    let v = site.call("done", revised(&id, PAGE, "The Cart lists its items."));
    assert_eq!(v["openDiagnostics"], json!({"unused-entity": 2}), "{v}");
    assert_eq!(v["alsoWrote"], filed("ent:refund"), "{v}");
    assert_eq!(found(&site), [unused, "unused-entity ent:refund"]);
    // One that is settled is told too.
    site.write(
        "docs/orders.md",
        &ORDERS.replace(HELD, &format!("{PAID} A Payment is final.")),
    );
    site.call("begin_goals", json!({}));
    let last = states(HOLDS, "A Payment is final.", "Payment");
    let v = site.call("done", json!({"summary": "read it", "edits": [last]}));
    let settled = json!(["findings that no longer hold: unused-entity on ent:payment"]);
    assert_eq!(v["alsoWrote"], settled, "{v}");
}

// Somebody else changed the same page, took a section away, and wrote new ones. A commit once
// took the whole page in, and its agent could not tell its own files from the others.
// Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
#[test]
fn a_commit_leaves_the_rest_of_its_page() {
    let site = Site::compiled("intake-rest");
    let waiting = "## Returns\n\nA returned Order goes back to the Cart.\n";
    site.write("docs/orders.md", &format!("{ORDERS}\n{waiting}"));
    let v = site.call("begin_goals", json!({}));
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    let returns = "docs/orders.md#/orders/returns";
    let back = "A returned Order goes back to the Cart.";
    let read = states(returns, back, "Order");
    site.call("done", json!({"summary": "read it", "edits": [read]}));
    let (named, returned) = (site.stated("An Order names its Cart."), site.stated(back));
    let before = site.files();

    let page = ORDERS.replace("names its Cart", "shows its Cart");
    let page = page.replace(HELD, PAID);
    let page = format!(
        "## Late\n\nA late Order is free.\n\n{}",
        "## Later\n\nIt is.\n"
    )
    .replace("## Late\n", &format!("{page}\n## Late\n"));
    site.write("docs/orders.md", &page);
    site.call("begin_goals", json!({"select": ["orders.md#holds"]}));
    let id = site.stated(HELD);
    let v = site.call("done", revised(&id, HOLDS, PAID));
    assert_eq!(v["committed"], true, "{v}");
    for quiet in ["tookIn", "swept", "alsoWrote", "openDiagnostics", "verdict"] {
        assert!(v.get(quiet).is_none(), "{quiet}: {v}");
    }
    let record = record_of("docs/orders.md");
    assert_eq!(site.changed(&before), [file_of(&id), record.clone()]);
    // The record has the new text of the section, and the old text and marks of the others.
    let now = site.files();
    let lines = |files: &BTreeMap<String, String>| -> Vec<String> {
        files[&record].lines().map(str::to_string).collect()
    };
    let (was, is) = (lines(&before), lines(&now));
    let new: Vec<&String> = is.iter().filter(|line| !was.contains(line)).collect();
    let kept = |line: &&&String| !line.contains("hash:") && !line.contains("claimedBy:");
    let text = new.iter().filter(kept);
    let text: Vec<&str> = text.map(|line| line.trim()).collect();
    assert_eq!(text, [PAID]);
    assert_eq!(was.len(), is.len());
    assert!(site.store().graph.requirements.contains_key(&returned));
    assert_eq!(site.place(&named).1, "An Order names its Cart.");

    // The others wait, and a reader sees what changed in them.
    let v = site.call("goals", json!({"select": []}));
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 3, "{v}");
    let v = site.call("load", json!({"target": "docs/orders.md#/orders"}));
    let pack = v["pack"].as_str().unwrap();
    assert!(pack.contains("- An Order names its Cart."), "{pack}");
}

// Two agents compile their own sections of one page at the same time, and the last one leaves
// the store as a single commit of the whole page would.
#[test]
fn two_batches_commit_their_own_sections_of_a_page() {
    let (first, second) = ("An Order shows its Cart.", "An Order names its Cart.");
    let page = ORDERS.replace(HELD, PAID).replace(second, first);
    let whole = Site::compiled("intake-page");
    whole.write("docs/orders.md", &page);
    whole.call("begin_goals", json!({}));
    let mut read = revised(&whole.stated(HELD), HOLDS, PAID);
    let other = revised(&whole.stated(second), "docs/orders.md#/orders", first);
    let more = other["edits"].as_array().unwrap().clone();
    read["edits"].as_array_mut().unwrap().extend(more);
    let v = whole.call("done", read);
    assert!(v["verdict"].is_string(), "{v}");

    let site = Site::compiled("intake-halves");
    site.write("docs/orders.md", &page);
    let (held, named) = (site.stated(HELD), site.stated(second));
    let other = site.beside();
    let v = site.call("begin_goals", json!({"select": ["orders.md#holds"]}));
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    let top = crate::selection::Item::alone("docs/orders.md", "/orders");
    *other.selection.lock().unwrap() = Some(vec![top]);
    let v = call(&other, "begin_goals", json!({}));
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    let v = site.call("done", revised(&held, HOLDS, PAID));
    assert!(v.get("verdict").is_none(), "{v}");
    assert!(site
        .text("docs/orders.md#/orders")
        .unwrap()
        .contains(second));
    let v = call(
        &other,
        "done",
        revised(&named, "docs/orders.md#/orders", first),
    );
    assert_eq!(v["committed"], true, "{v}");
    assert!(v.get("overwrites").is_none(), "{v}");
    assert!(v["verdict"].is_string(), "{v}");
    let record = |site: &Site| -> Vec<String> {
        let record = site.files()[&record_of("docs/orders.md")].clone();
        let lines = record.lines().filter(|line| !line.contains("claimedBy:"));
        lines.map(str::to_string).collect()
    };
    assert_eq!(record(&site), record(&whole));
    let hash = |site: &Site| site.store().docs["docs/orders.md"].content_hash.clone();
    assert_eq!(hash(&site), hash(&whole));
}

// A heading that got another name takes along what stands under it, and nothing else.
#[test]
fn a_renamed_heading_brings_what_is_under_it() {
    let site = Site::compiled("intake-heading");
    let text = |holds: &str, fees: &str| {
        let short = "A short Hold is free.";
        format!("{ORDERS}\n### Fees\n\n{fees}\n\n## Late\n\n{short}\n").replace("## Holds", holds)
    };
    let (fee, free) = ("A Hold costs a fee.", "A short Hold is free.");
    site.write("docs/orders.md", &text("## Holds", fee));
    site.call("begin_goals", json!({}));
    let reads = [
        states("docs/orders.md#/orders/holds/fees", fee, "Hold"),
        states("docs/orders.md#/orders/late", free, "Hold"),
    ];
    let v = site.call("done", json!({"summary": "read it", "edits": reads}));
    assert!(v["verdict"].is_string(), "{v}");
    let (held, cost) = (site.stated(HELD), site.stated(fee));

    let page = text("## Waiting", fee).replace(free, "A late Hold is free.");
    site.write("docs/orders.md", &page);
    let v = site.call("begin_goals", json!({"select": ["orders.md#waiting"]}));
    assert_eq!(v["goals"].as_array().unwrap().len(), 1, "{v}");
    let waiting = "docs/orders.md#/orders/waiting";
    let read = json!({"section": waiting, "coverage": "covered",
        "justification": "Only the heading has another name."});
    let v = site.call("done", json!({"summary": "read it", "edits": [read]}));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(site.place(&held).0, waiting);
    assert_eq!(site.place(&cost).0, format!("{waiting}/fees"));
    let sections = site.store().docs["docs/orders.md"].sections.clone();
    let names: Vec<&String> = sections.keys().collect();
    let under = [
        "/orders",
        "/orders/late",
        "/orders/waiting",
        "/orders/waiting/fees",
    ];
    assert_eq!(names, under);
    assert!(sections["/orders/late"].raw.contains(free));
    let order = |at: &str| sections[at].order;
    assert_eq!((order("/orders/waiting"), order("/orders/late")), (0, 1));
    assert_eq!(sections["/orders/late"].lines[0], 12);
}

// The first text of a page that the graph does not know brings its headings along.
#[test]
fn a_new_page_comes_in_section_by_section() {
    let site = Site::compiled("intake-new");
    let fee = "A Fee is paid once.";
    let page = format!(
        "# Fees\n\nThis page is new.\n\n## Kinds\n\nThere are two kinds.\n\n### Single\n\n{fee}\n\n\
         ```\nonce\n```\n\n### Double\n\nA Fee is paid twice.\n\n## Limits\n\nNo Fee is negative.\n"
    );
    site.write("docs/fees.md", &page);
    let before = site.files();
    site.call("begin_goals", json!({"select": ["fees.md#single"]}));
    let single = "docs/fees.md#/fees/kinds/single";
    let read = states(single, fee, "Fee");
    let v = site.call("done", json!({"summary": "read it", "edits": [read]}));
    assert_eq!(v["committed"], true, "{v}");
    let changed = site.changed(&before);
    let pages = changed.iter().filter(|file| file.starts_with("sources/"));
    assert_eq!(pages.collect::<Vec<_>>(), [&record_of("docs/fees.md")]);
    let store = site.store();
    let rec = &store.docs["docs/fees.md"];
    let names: Vec<&String> = rec.sections.keys().collect();
    let block = "/fees/kinds/single/code-block-1";
    assert_eq!(names, ["/fees", "/fees/kinds", "/fees/kinds/single", block]);
    assert_eq!(
        rec.coverage.keys().collect::<Vec<_>>(),
        ["/fees/kinds/single"]
    );
    // Every other section waits, the two headings as well.
    let v = site.call("goals", json!({"select": []}));
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 4, "{v}");
}

// A change that only took a section away leaves the other ones of its page to their readers.
#[test]
fn a_removed_section_goes_alone() {
    let site = Site::compiled("intake-gone");
    let id = site.stated(HELD);
    let named = "An Order shows its Cart.";
    let kept = ORDERS.split("## Holds").next().unwrap();
    let kept = kept.replace("An Order names its Cart.", named);
    site.write("docs/orders.md", &kept);
    let gone = crate::selection::Item::alone("docs/orders.md", "/orders/holds");
    *site.server.selection.lock().unwrap() = Some(vec![gone]);
    let v = site.call("begin_goals", json!({}));
    assert_eq!(v["committed"], true, "{v}");
    assert_eq!(v["tookIn"], json!(["docs/orders.md"]), "{v}");
    assert!(v["swept"].to_string().contains(&id), "{v}");
    assert!(site.text(HOLDS).is_none());
    let top = site.text("docs/orders.md#/orders").unwrap();
    assert!(top.contains("An Order names its Cart."), "{top}");
    // It is done, and the other one still has a reader.
    let v = site.call("begin_goals", json!({}));
    assert!(v.get("committed").is_none(), "{v}");
    let v = site.call("goals", json!({"select": []}));
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 1, "{v}");
}

// The sentence went to another section of the same page. Both come in, the third one waits.
#[test]
fn a_sentence_that_moved_brings_its_old_place() {
    let site = Site::compiled("intake-within");
    let id = site.stated(HELD);
    let monday = "Parcels leave on Mondays.";
    let page = ORDERS.replace("its Cart.", &format!("its Cart.\n\n{HELD}"));
    let page = page.replace(
        &format!("## Holds\n\n{HELD}"),
        &format!("## Holds\n\n{monday}"),
    );
    site.write(
        "docs/orders.md",
        &format!("{page}\n## Late\n\nA late Order is free.\n"),
    );
    site.call("begin_goals", json!({"select": ["orders.md#holds"]}));
    let read = states(HOLDS, monday, "Parcel");
    let v = site.call("done", json!({"summary": "read it", "edits": [read]}));
    assert!(v.get("tookIn").is_none(), "{v}");
    assert_eq!(site.place(&id).0, "docs/orders.md#/orders");
    let sections = site.store().docs["docs/orders.md"].sections.clone();
    assert_eq!(
        sections.keys().collect::<Vec<_>>(),
        ["/orders", "/orders/holds"]
    );
    let v = site.call("goals", json!({"select": []}));
    assert_eq!(v["counts"]["by_kind"]["reconcile-section"], 2, "{v}");
}

#[test]
fn a_reply_names_a_few_pages() {
    let pages: Vec<String> = (0..12).map(|n| format!("docs/p{n:02}.md")).collect();
    let named = json!(super::beside::first_names(pages.iter().cloned()));
    let named = named.as_array().unwrap();
    assert_eq!(named.len(), crate::limits::TOOK_IN_NAMES + 1);
    assert_eq!(named.last().unwrap(), "2 more");
    let two = super::beside::first_names(pages[..2].iter().cloned());
    assert_eq!(two, &pages[..2]);
}
