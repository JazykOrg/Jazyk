// How open work is kept beside a large project, and who may go on with it.
// Mirrors docs/compiler/jazyk-folder.md#open-changeset-records and
// docs/frontends/mcp.md#recoverable-changesets.
use super::*;
use crate::open_work as work;

const NOTE: &str = "Navigation index.";
// A word of the text that no open batch is about.
const ELSEWHERE: &str = "cartographer";

struct Fixture {
    dir: std::path::PathBuf,
    project: crate::project::Project,
}

impl Fixture {
    // One section to read beside a long document that somebody read before.
    fn new(tag: &str) -> Fixture {
        let dir = bare_dir(tag);
        let long = format!(
            "# Long\n\n{}\n",
            format!("The {ELSEWHERE} draws. ").repeat(4000)
        );
        crate::vfs::write(dir.join("docs/long.md"), long).unwrap();
        let workspace = crate::document_sets::Workspace::load(&dir).unwrap();
        let project = workspace.resolve(Some("ds_main")).unwrap();
        crate::board::tests::control_auto().save(&project.out);
        let mut store = Store::load(&project.out);
        store.sync_docs(&crate::reconcile::parse_all(&project).0);
        store.docs.get_mut("docs/long.md").unwrap().coverage.insert(
            "/long".into(),
            crate::model::Coverage {
                state: "non-normative".into(),
                note: None,
                claimed_by: None,
            },
        );
        store.save_for_test();
        crate::vfs::write(dir.join("docs/a.md"), format!("# A\n\n{NOTE}\n")).unwrap();
        Fixture { dir, project }
    }

    fn server(&self) -> McpServer {
        let out = self.project.out.clone();
        McpServer::new(self.project.clone(), out, vec!["compile".into()], true)
    }

    fn file(&self, id: &str, name: &str) -> std::path::PathBuf {
        self.project.out.join("local/open").join(id).join(name)
    }

    // The latest record, rewritten as if its owner had gone quiet.
    fn expire(&self, id: &str) -> work::Record {
        let mut record = work::read(&self.project.out, id).unwrap();
        let sequence = record.sequence;
        record.expires_at = 0;
        work::save(&self.project.out, &mut record, Some(sequence)).unwrap();
        record
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.dir).ok();
    }
}

fn call(server: &McpServer, name: &str, args: Value) -> Value {
    let params = json!({"name": name, "arguments": args});
    let reply = server.handle("tools/call", &params).unwrap();
    serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn cover(server: &McpServer, note: &str) -> Value {
    let args = json!({"section": "docs/a.md#/a", "state": "non-normative", "note": note});
    call(server, "set_coverage", args)
}

fn finish(server: &McpServer) -> Value {
    let goals = server.open.lock().unwrap().as_ref().unwrap().goals.clone();
    let claims = goals
        .iter()
        .map(|goal| json!({"goal": goal.id, "justification": "The section is an index of pages."}));
    let claims: Vec<Value> = claims.collect();
    call(
        server,
        "done",
        json!({"summary": "Read the index.", "goals": claims}),
    )
}

fn held(server: &McpServer) -> (usize, usize) {
    let open = server.open.lock().unwrap().iter().count();
    (open, server.parked.lock().unwrap().len())
}

#[test]
fn a_staged_call_writes_the_batch_and_not_the_project() {
    let f = Fixture::new("open-work-small-events");
    let server = f.server();
    let opened = call(&server, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    let opening = crate::vfs::read_to_string(f.file(id, "opening.json")).unwrap();
    assert!(opening.contains(ELSEWHERE));
    for note in ["First note.", "Second note.", NOTE] {
        let staged = cover(&server, note);
        assert!(staged["error"].is_null(), "{staged}");
    }
    let events = crate::vfs::read_to_string(f.file(id, "events.jsonl")).unwrap();
    assert_eq!(events.lines().count(), 4);
    assert!(!events.contains(ELSEWHERE));
    assert!(events.len() < opening.len() / 2, "{}", events.len());
    let still = crate::vfs::read_to_string(f.file(id, "opening.json")).unwrap();
    assert_eq!(still, opening);

    // Another serving reads the same batch back from the two files.
    let before = serde_json::to_value(server.open.lock().unwrap().as_ref().unwrap()).unwrap();
    server.eof_finish();
    let second = f.server();
    let receipt = json!({"workId": id, "ownerToken": opened["ownerToken"]});
    let resumed = call(&second, "begin_goals", receipt);
    assert_eq!(resumed["resumed"], true, "{resumed}");
    let after = serde_json::to_value(second.open.lock().unwrap().as_ref().unwrap()).unwrap();
    for part in ["id", "goals", "records", "knownOpen", "unread", "opening"] {
        assert_eq!(after[part], before[part], "{part}");
    }
    for part in ["snapshot", "staged", "loaded", "scope"] {
        assert_eq!(after["session"][part], before["session"][part], "{part}");
    }
    let done = finish(&second);
    assert_eq!(done["committed"], true, "{done}");
    assert!(!crate::vfs::exists(&f.file(id, "opening.json")));
    let closed = work::read(&f.project.out, id).unwrap();
    assert!(closed.opening.is_none() && closed.payload.is_null());
}

#[test]
fn work_of_an_earlier_version_gets_an_opening_file_with_its_next_event() {
    let f = Fixture::new("open-work-earlier-version");
    let first = f.server();
    let opened = call(&first, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    cover(&first, NOTE);
    let whole = serde_json::to_value(first.open.lock().unwrap().as_ref().unwrap()).unwrap();
    first.eof_finish();
    // The event as the earlier version wrote it: the whole batch, and nothing beside it.
    let mut old = serde_json::to_value(work::read(&f.project.out, id).unwrap()).unwrap();
    old["payload"] = whole;
    old.as_object_mut().unwrap().remove("opening");
    old.as_object_mut().unwrap().remove("footprints");
    crate::vfs::write(f.file(id, "events.jsonl"), format!("{old}\n")).unwrap();
    crate::vfs::remove_file(f.file(id, "opening.json")).unwrap();

    let second = f.server();
    let receipt = json!({"workId": id, "ownerToken": opened["ownerToken"]});
    let resumed = call(&second, "begin_goals", receipt);
    assert_eq!(resumed["resumed"], true, "{resumed}");
    let record = work::read(&f.project.out, id).unwrap();
    assert!(record.opening.is_some());
    assert_eq!(record.footprints.len(), record.mutations.len());
    assert!(!record.payload.to_string().contains(ELSEWHERE));
    let opening = crate::vfs::read_to_string(f.file(id, "opening.json")).unwrap();
    assert!(opening.contains(ELSEWHERE));
    let done = finish(&second);
    assert_eq!(done["committed"], true, "{done}");
}

#[test]
fn the_owner_goes_on_after_its_lease_ran_out() {
    let f = Fixture::new("open-work-owner-goes-on");
    let server = f.server();
    let opened = call(&server, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    assert!(!f.expire(id).active());
    let staged = cover(&server, NOTE);
    assert!(staged["error"].is_null(), "{staged}");
    assert!(work::read(&f.project.out, id).unwrap().active());
    f.expire(id);
    let done = finish(&server);
    assert_eq!(done["committed"], true, "{done}");
}

#[test]
fn a_serving_forgets_work_that_another_session_took() {
    let f = Fixture::new("open-work-taken");
    let (one, two) = (f.server(), f.server());
    let opened = call(&one, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    let record = f.expire(id);
    let adoption = json!({"id": id, "expectedEpoch": record.receipt.epoch, "reason": "Go on."});
    let adopted = call(&two, "adopt_open_work", adoption);
    assert_eq!(adopted["resumed"], true, "{adopted}");
    let late = cover(&one, NOTE);
    assert_eq!(late["error"]["rule"], "open-work-owner", "{late}");
    assert_eq!(held(&one), (0, 0));
    // One refusal says it. What comes next meets a serving with nothing open.
    let again = cover(&one, NOTE);
    assert_eq!(again["error"]["rule"], "no-open-batch", "{again}");
    assert!(cover(&two, NOTE)["error"].is_null());
    let done = finish(&two);
    assert_eq!(done["committed"], true, "{done}");
}

#[test]
fn an_opening_goes_on_without_work_that_somebody_closed() {
    let f = Fixture::new("open-work-closed");
    let (one, two) = (f.server(), f.server());
    let opened = call(&one, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    let record = f.expire(id);
    let discard = json!({"id": id, "expectedEpoch": record.receipt.epoch, "reason": "Stale."});
    let discarded = call(&two, "discard_open_work", discard);
    assert_eq!(discarded["discarded"], id, "{discarded}");
    let next = call(&one, "begin_goals", json!({}));
    assert!(next["error"].is_null(), "{next}");
    assert_ne!(next["workId"], opened["workId"]);
    assert_eq!(held(&one), (1, 0));
}

#[test]
fn one_piece_of_work_is_never_open_twice_in_a_serving() {
    let f = Fixture::new("open-work-once");
    let server = f.server();
    let out = &f.project.out;
    let opened = call(&server, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    cover(&server, NOTE);
    let receipt = json!({"workId": id, "ownerToken": opened["ownerToken"]});
    let resumed = call(&server, "begin_goals", receipt);
    assert_eq!(resumed["resumed"], true, "{resumed}");
    assert_eq!(held(&server), (1, 0));
    assert_eq!(crate::control::leases(out).len(), 1);
    assert!(cover(&server, NOTE)["error"].is_null());
    let record = work::read(out, id).unwrap();
    let own = json!({"id": id, "expectedEpoch": record.receipt.epoch,
        "ownerToken": opened["ownerToken"], "reason": "Start over."});
    let discarded = call(&server, "discard_open_work", own);
    assert_eq!(discarded["discarded"], id, "{discarded}");
    assert_eq!(held(&server), (0, 0));
    assert!(crate::control::leases(out).is_empty());
    let next = call(&server, "begin_goals", json!({}));
    assert!(next["error"].is_null(), "{next}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_long_event_log_keeps_its_last_event_alone() {
    let dir = bare_dir("open-work-long-log");
    let mut record = lifecycle::raw_work(&dir, "owner", json!({"body": "first"}));
    let events = dir
        .join("local/open")
        .join(&record.receipt.id)
        .join("events.jsonl");
    let mut save = |body: String| {
        let sequence = record.sequence;
        record.payload = json!({"body": body});
        work::save(&dir, &mut record, Some(sequence)).unwrap();
        crate::vfs::read_to_string(&events).unwrap().lines().count()
    };
    assert_eq!(save("second".into()), 2);
    let long = "x".repeat(crate::limits::OPEN_WORK_LOG_BYTES as usize);
    assert_eq!(save(long), 3);
    assert_eq!(save("fourth".into()), 1);
    assert_eq!(save("fifth".into()), 2);
    let latest = work::read(&dir, &record.receipt.id).unwrap();
    assert_eq!(latest.payload["body"], "fifth");
    assert_eq!(latest.sequence, 4);
    crate::vfs::remove_dir_all(dir).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_search_for_active_work_opens_no_log_that_nobody_can_hold() {
    let dir = bare_dir("open-work-old-log");
    let live = lifecycle::raw_work(&dir, "owner", json!({}));
    let old = dir.join("local/open/w-old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("events.jsonl"), b"invalid event\n").unwrap();
    assert!(work::active(&dir).is_err());
    let age = |name: &str, seconds: u64| {
        let file = std::fs::File::options().write(true).open(old.join(name));
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(seconds);
        file.unwrap().set_modified(then).unwrap();
    };
    age("events.jsonl", 2 * crate::limits::OPEN_WORK_TTL_SECS);
    let ids = || -> Vec<String> {
        let active = work::active(&dir).unwrap();
        active.into_iter().map(|record| record.receipt.id).collect()
    };
    assert_eq!(ids(), std::slice::from_ref(&live.receipt.id));
    // A heartbeat is newer than the log it renews.
    std::fs::write(old.join("lease.json"), b"{}").unwrap();
    assert!(work::active(&dir).is_err());
    age("lease.json", 2 * crate::limits::OPEN_WORK_TTL_SECS);
    assert_eq!(ids(), [live.receipt.id]);
    crate::vfs::remove_dir_all(dir).unwrap();
}

// Mirrors docs/frontends/mcp.md#recoverable-changesets.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_damaged_record_is_named_and_can_be_removed() {
    let f = Fixture::new("open-work-damaged");
    let server = f.server();
    let opened = call(&server, "begin_goals", json!({}));
    let id = opened["workId"].as_str().unwrap();
    for name in ["w-empty", "w-no-log"] {
        std::fs::create_dir_all(f.file(name, "")).unwrap();
    }
    std::fs::write(f.file("w-empty", "events.jsonl"), "").unwrap();
    let listed = call(&f.server(), "open_work", json!({"state": "all"}));
    assert_eq!(listed["work"][0]["workId"], id, "{listed}");
    for (at, name) in ["w-empty", "w-no-log"].into_iter().enumerate() {
        let damaged = &listed["damaged"][at];
        assert_eq!(damaged["workId"], name);
        let why = damaged["error"].as_str().unwrap();
        assert!(
            why.contains("no complete event") && why.contains(name),
            "{why}"
        );
        let args = json!({"id": name, "expectedEpoch": 1, "reason": "It never got an event."});
        assert_eq!(
            call(&f.server(), "discard_open_work", args)["discarded"],
            name
        );
        assert!(!f.file(name, "").exists());
    }
    let listed = call(&f.server(), "open_work", json!({}));
    assert!(listed["damaged"].is_null(), "{listed}");
    // Nothing else can be removed without its epoch and its owner.
    for (name, why) in [(id, "active foreign work"), ("w-none", "unknown open work")] {
        let args = json!({"id": name, "expectedEpoch": 1, "reason": "No longer needed."});
        let refused = call(&f.server(), "discard_open_work", args);
        let said = refused["error"]["message"].as_str().unwrap();
        assert!(said.contains(why), "{refused}");
    }
    cover(&server, NOTE);
    assert_eq!(finish(&server)["committed"], true);
}

#[test]
fn a_delete_touches_every_node_that_names_what_goes() {
    let named = |statement: &str, entities: &[&str]| crate::model::Requirement {
        statement: statement.into(),
        entities: entities.iter().map(|id| id.to_string()).collect(),
        ..Default::default()
    };
    let mut graph = crate::model::Graph::default();
    let requirements = [
        ("req:one", named("The cart holds items.", &["ent:cart"])),
        ("req:two", named("It says \"ent:cart\" in its text.", &[])),
        (
            "req:other",
            named("The cart page loads.", &["ent:cart-page"]),
        ),
    ];
    graph
        .requirements
        .extend(requirements.map(|(id, requirement)| (id.to_string(), requirement)));
    let dir = bare_dir("open-work-footprint");
    let delete = json!({"op": "delete_entity", "id": "ent:cart"});
    let cover = json!({"op": "set_coverage", "doc": "docs/a.md", "section": "/a"});
    let payload = json!({"session": {"staged": [delete, cover]}});
    let mut record = lifecycle::raw_work(&dir, "owner", payload);
    work::update_targets(&mut record, &graph);
    // The first save saw no graph, and a mutation keeps the footprint it was staged with.
    assert_eq!(record.footprints[0].len(), 1);
    record.footprints.clear();
    record.mutation_ids.clear();
    work::update_targets(&mut record, &graph);
    let touched: Vec<&str> = record.footprints[0].iter().map(String::as_str).collect();
    assert_eq!(touched, ["ent:cart", "req:one"]);
    let touched: Vec<&str> = record.footprints[1].iter().map(String::as_str).collect();
    assert_eq!(touched, ["docs/a.md#/a"]);
    crate::vfs::remove_dir_all(dir).unwrap();
}
