// The `sync` call: record what an agent did, and answer with what is left. Each item
// stands alone: a valid one is recorded, an invalid one comes back with its repair.
// Mirrors docs/compiler/trace.md#sync.
use super::authority::{self, Filed};
use super::change::{is_under, How};
use super::files::is_test;
use super::items::{
    self, components_dir, fold, linked_below, links_dir, Anchor, Link, LinkTest, Mapping,
};
use super::links::{Holder, Intent, Status};
use super::lists::{settle_in, several, strings};
use super::older::Drifted;
use super::report::{listed, listed_to, test_label, Item, READ};
use super::resolve::{Found, Reject};
use super::world::{At, Refusal, World};
use super::TEXT;
use crate::followups::Severity;
use crate::model::hash_hex;
use crate::project::glob_match;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const KEYS: [&str; 11] = [
    "links",
    "confirm",
    "components",
    "unlink",
    "refines",
    "requirements",
    "questions",
    "suggestions",
    "authored",
    "base",
    "dryRun",
];

// How many confirmed places one reply names.
const CONFIRMED: usize = 20;
// How many components one reply names with new files, and how many files of each.
const NEW_FILES: usize = 5;

// Records requirements as one conversational graph edit of a set, each by the arguments of
// `upsert_requirement`. The serving that answers the call supplies it.
pub type RecordFacts<'a> = &'a dyn Fn(&crate::project::Project, &[Value]) -> Value;

// A link somebody confirmed, under the id it has now, and where it stands.
struct Agreed {
    id: String,
    at: String,
}

// What a call changed, each item as the project held it when the call read it.
#[derive(Default)]
struct Books {
    links: BTreeMap<(usize, String), Option<Link>>,
    mappings: BTreeMap<(usize, String), Option<Mapping>>,
    done: Map<String, Value>,
    rejected: Vec<Value>,
    created: Vec<String>,
    // What the call did that its arguments do not say.
    notes: Vec<String>,
    // The links the call confirmed, and the places they stand at.
    agreed: BTreeSet<(usize, String)>,
    confirmed: Vec<String>,
    // The links whose code somebody vouched for, by recording or confirming them.
    vouched: BTreeSet<(usize, String)>,
    // The links the call names under `confirm`.
    named: BTreeSet<(usize, String)>,
}

impl Books {
    fn count(&mut self, what: &str) {
        let n = self.done.get(what).and_then(Value::as_u64).unwrap_or(0);
        self.done.insert(what.into(), json!(n + 1));
    }

    fn settle<T>(&mut self, what: &str, item: &str, result: Result<T, Reject>) -> Option<T> {
        match result {
            Ok(value) => {
                self.count(what);
                Some(value)
            }
            Err(why) => {
                self.rejected.push(why.to_value(item));
                None
            }
        }
    }

    // Count one confirmation, and name where it stands. Several items can name one link.
    fn agree(&mut self, item: &str, set: usize, result: Result<Agreed, Reject>) {
        match result {
            Ok(Agreed { id, at }) => {
                if self.agreed.insert((set, id)) {
                    self.count("confirmed");
                }
                if !self.confirmed.contains(&at) {
                    self.confirmed.push(at);
                }
            }
            Err(why) => self.rejected.push(why.to_value(item)),
        }
    }

    fn put_link(&mut self, world: &mut World, set: usize, id: &str, link: Option<Link>) {
        let links = &mut world.sets[set].links;
        let was = links.get(id).cloned();
        self.links.entry((set, id.to_string())).or_insert(was);
        match link {
            Some(link) => links.insert(id.to_string(), link),
            None => links.remove(id),
        };
        world.forget_links();
    }

    // The links around a subsection that got a link of its own, or lost it, stand for
    // another text now. Each stays as current as it was.
    // Mirrors docs/compiler/trace.md#links.
    fn keep_around(&mut self, world: &mut World) {
        let mut next = Vec::new();
        for (set, view) in world.sets.iter().enumerate() {
            let mut before = view.links.clone();
            let mut docs: BTreeSet<&str> = BTreeSet::new();
            for ((_, id), was) in self.links.iter().filter(|((s, _), _)| *s == set) {
                let both = [was.as_ref(), view.links.get(id)];
                docs.extend(both.iter().flatten().filter_map(|l| l.doc.as_deref()));
                match was {
                    Some(link) => before.insert(id.clone(), link.clone()),
                    None => before.remove(id),
                };
            }
            for path in docs {
                let path = world.path_now(path);
                let Some(doc) = world.docs.get(path) else {
                    continue;
                };
                let stands =
                    |l: &&Link| l.doc.as_deref().is_some_and(|d| world.path_now(d) == path);
                for (id, link) in view.links.iter().filter(|(_, l)| stands(l)) {
                    let section = link.section.as_deref();
                    let linked = linked_below(before.values().filter(stands), section);
                    if link.quote.is_some()
                        || link.intent_hash.is_none()
                        || !link.agrees_with(doc, &linked)
                    {
                        continue;
                    }
                    let linked = linked_below(world.links_in(set, path), section);
                    let mut kept = link.clone();
                    if linked.is_empty() {
                        kept.intent_hash = Some(doc.hash_at(section));
                        kept.own_hash = None;
                    } else {
                        let own = Some(doc.hash_without(section, &linked));
                        if link.own_hash.as_ref().or(link.intent_hash.as_ref()) != own.as_ref() {
                            kept.own_hash = own;
                        }
                    }
                    if kept != *link {
                        next.push((set, id.clone(), kept));
                    }
                }
            }
        }
        for (set, id, link) in next {
            self.put_link(world, set, &id, Some(link));
        }
    }

    fn put_mapping(&mut self, world: &mut World, set: usize, key: &str, mapping: Option<Mapping>) {
        let mappings = &mut world.sets[set].mappings;
        let was = mappings.get(key).cloned();
        self.mappings.entry((set, key.to_string())).or_insert(was);
        match mapping {
            Some(mapping) => mappings.insert(key.to_string(), mapping),
            None => mappings.remove(key),
        };
        world.forget_links();
    }

    // Write every touched item, each set under its lock.
    fn write(&self, world: &World) -> Result<(), Refusal> {
        for (set, view) in world.sets.iter().enumerate() {
            let own = |(s, _): &&(usize, String)| *s == set;
            if !self.links.keys().any(|k| own(&k)) && !self.mappings.keys().any(|k| own(&k)) {
                continue;
            }
            let out = view.out();
            crate::store::with_store_lock(out, |store| {
                let disk = items::load_links(out).0;
                for ((_, id), was) in self.links.iter().filter(|(k, _)| own(k)) {
                    let Some(link) = view.links.get(id) else {
                        crate::store::remove_side(&links_dir(out), id)?;
                        continue;
                    };
                    let mut link = link.clone();
                    // Somebody else wrote it since this call read it.
                    if let Some(theirs) = disk.get(id).filter(|d| Some(*d) != was.as_ref()) {
                        link.absorb(theirs);
                    }
                    crate::store::write_side(&links_dir(out), id, &link)?;
                }
                let disk = items::load_mappings(out).0;
                for ((_, key), was) in self.mappings.iter().filter(|(k, _)| own(k)) {
                    let Some(mapping) = view.mappings.get(key) else {
                        crate::store::remove_side(&components_dir(out), key)?;
                        continue;
                    };
                    let mut mapping = mapping.clone();
                    if let Some(theirs) = disk.get(key).filter(|d| Some(*d) != was.as_ref()) {
                        for path in &theirs.paths {
                            if !mapping.paths.contains(path) {
                                mapping.paths.push(path.clone());
                            }
                        }
                    }
                    crate::store::write_side(&components_dir(out), key, &mapping)?;
                }
                store.remove_idle_tombstones(|s| {
                    let part = world.docs.get(&s.doc).and_then(|d| d.part(&s.section));
                    part.is_some_and(|p| crate::store::text_contains(&p.raw, &s.quote))
                })?;
                // A component view draws the code its components own.
                let drawn = store.graph.views.values().any(|v| v.kind == "component");
                if drawn && self.mappings.keys().any(|k| k.0 == set) {
                    crate::render::render_all(store, out);
                }
                Ok(())
            })
            .map_err(|m| Refusal::new("not-recorded", m))?;
        }
        Ok(())
    }
}

pub fn sync(at: &At, args: &Value, record: RecordFacts) -> Result<Value, Refusal> {
    let mut world = World::load(at)?;
    let mut books = Books::default();
    let dry = args["dryRun"].as_bool() == Some(true);
    for key in args.as_object().into_iter().flat_map(Map::keys) {
        if !KEYS.contains(&key.as_str()) && key != "setId" {
            let why = Reject::new(TEXT.fill("no-such-argument", &[("name", key)]))
                .repair(TEXT.fill("name-one", &[("choices", &KEYS.join(", "))]));
            books.rejected.push(why.to_value(key));
        }
    }

    let asks_nothing = KEYS
        .iter()
        .filter(|k| !matches!(**k, "base" | "dryRun"))
        .all(|k| args[*k].is_null());
    if !dry && !asks_nothing && world.follow_questions()? {
        world = World::load(at)?;
    }

    // What the graph records comes first: a link can stand on a suggestion's text, and
    // the project is read again once the graph has moved.
    let mut committed = false;
    let mut filed = Vec::new();
    let mut suggested: Vec<Filed> = Vec::new();
    for (i, item) in several(&args["suggestions"]).into_iter().enumerate() {
        let result = world.suggest(item, dry);
        if let Some(one) = books.settle("suggestions", &format!("suggestions[{i}]"), result) {
            if !dry {
                committed = true;
                books.created.push(world.wire(one.set, &one.id));
            }
            filed.push(one.id.clone());
            suggested.push(one);
        }
    }
    for (i, item) in several(&args["questions"]).into_iter().enumerate() {
        let result = world.question(item, dry);
        if let Some((set, id)) = books.settle("questions", &format!("questions[{i}]"), result) {
            if !dry {
                committed = true;
                books.created.push(world.wire(set, &id));
            }
            filed.push(id);
        }
    }
    let mut facts: BTreeMap<usize, Vec<(String, Value)>> = BTreeMap::new();
    for (i, item) in several(&args["requirements"]).into_iter().enumerate() {
        let item_name = format!("requirements[{i}]");
        match requirement(&world, item) {
            Ok((set, fact)) => facts.entry(set).or_default().push((item_name, fact)),
            Err(why) => books.rejected.push(why.to_value(&item_name)),
        }
    }
    for (set, facts) in facts {
        for (item, result) in record_all(&world, set, &facts, dry, record) {
            if let Some(id) = books.settle("requirements", &item, result) {
                committed |= !dry;
                books.created.extend(id);
            }
        }
    }
    if committed {
        world = World::load(at)?;
    }

    // Files move from one link to another in one call, so what is taken away goes first.
    for (i, item) in several(&args["unlink"]).into_iter().enumerate() {
        let result = unlink(&mut world, &mut books, item);
        books.settle("unlinked", &format!("unlink[{i}]"), result);
    }
    for (i, item) in several(&args["components"]).into_iter().enumerate() {
        let result = map_component(&mut world, &mut books, item);
        books.settle("components", &format!("components[{i}]"), result);
    }
    books.named = links_named(&world, &args["confirm"]);
    for (i, item) in several(&args["links"]).into_iter().enumerate() {
        let name = format!("links[{i}]");
        let result = record_link(&mut world, &mut books, &name, item);
        books.settle("links", &name, result);
    }
    for (i, item) in several(&args["refines"]).into_iter().enumerate() {
        let result = refine(&mut world, &mut books, item);
        books.settle("refines", &format!("refines[{i}]"), result);
    }
    for (i, item) in several(&args["authored"]).into_iter().enumerate() {
        let result = author(&mut world, &mut books, item);
        books.settle("authored", &format!("authored[{i}]"), result);
    }
    confirm(&mut world, &mut books, &args["confirm"]);
    note_suggestions(&world, &mut books, &suggested, dry);

    let written = books.links.keys().chain(books.mappings.keys());
    let written: BTreeSet<String> = written.map(|(_, id)| id.clone()).collect();
    world.change.written.extend(written.iter().cloned());
    world.change.written.extend(filed);
    books.keep_around(&mut world);
    let touched = !books.links.is_empty() || !books.mappings.is_empty();
    if touched && !dry {
        books.write(&world)?;
        settle_in(&world);
        world.remember_written(written)?;
    }
    let all = world.report();
    if !dry && !asks_nothing {
        world.settle(&all)?;
    }
    let mine: Vec<&Item> = all.iter().filter(|i| i.change).collect();
    if strings(&args["confirm"])
        .iter()
        .any(|name| name == "change")
    {
        note_unconfirmed(&world, &mut books, &mine);
    }

    let mut v = json!({"change": world.change_line()});
    if !asks_nothing {
        let done = if dry { "wouldRecord" } else { "recorded" };
        v[done] = Value::Object(books.done);
    }
    if !books.confirmed.is_empty() {
        books.confirmed.truncate(CONFIRMED);
        v["confirmed"] = json!(books.confirmed);
    }
    if !books.created.is_empty() {
        v["ids"] = json!(books.created);
    }
    if !books.notes.is_empty() {
        v["notes"] = json!(books.notes);
    }
    if !books.rejected.is_empty() {
        v["rejected"] = json!(books.rejected);
    }
    let placed = new_files(&world);
    if !placed.is_empty() {
        v["newFiles"] = json!(placed);
    }
    // An edited file that also implements other text asks for nothing.
    let asking: Vec<&Item> = mine
        .iter()
        .copied()
        .filter(|i| i.f.kind != "code-changed")
        .collect();
    // What was open before the change is only counted: it came back with every reply.
    let news: Vec<&Item> = asking.iter().copied().filter(|i| !i.before).collect();
    v["followUps"] = world.digest(&news);
    v["followUps"]["counts"] = super::report::counts(&asking);
    super::lists::note_answers(&all, &mut v);
    if let Some(unread) = world.unread(at) {
        v["unread"] = unread;
    }
    let asked = world.unattributed();
    if !asked.is_empty() && !dry {
        v["authoredBy"] = world.author_question(&asked);
        world.remember_asked(&asked)?;
    }
    Ok(v)
}

// The source files the change added to components, under them.
// Mirrors docs/compiler/trace.md#sync.
fn new_files(world: &World) -> Vec<Value> {
    let mut held: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (path, how) in &world.change.files {
        if *how != How::Added || is_test(path) {
            continue;
        }
        if let Some(owner) = world.owner(path) {
            let component = world.wire(owner.set, &owner.id);
            held.entry(component).or_default().push(path);
        }
    }
    let shown = held.into_iter().take(NEW_FILES);
    shown
        .map(|(component, mut files)| {
            files.truncate(NEW_FILES);
            json!({"component": component, "files": files})
        })
        .collect()
}

// Say which changed text `confirm: change` left, or it reads as confirmed too.
// Mirrors docs/compiler/trace.md#confirming.
fn note_unconfirmed(world: &World, books: &mut Books, mine: &[&Item]) {
    let waits = |i: &Item| i.f.severity == Severity::Warning && !i.before;
    let texts = mine.iter().filter(|i| i.f.kind == "intent-changed");
    let places: BTreeSet<String> = (texts.filter(|i| waits(i)))
        .map(|i| world.place_named(&i.f.target))
        .collect();
    if !places.is_empty() {
        let places = listed(&places);
        let note = TEXT.fill("confirm-change-left", &[("places", &places)]);
        books.notes.push(note);
    }
}

// Say where each suggested text goes, how code is linked to it, and which confirmed
// section says nothing about one that waits. Mirrors docs/compiler/authority.md#suggestions.
fn note_suggestions(world: &World, books: &mut Books, filed: &[Filed], dry: bool) {
    let loose = world.unlinked_suggestions();
    let is = |set: usize, id: &str, one: &Filed| one.set == set && one.id == id;
    let mut notes = Vec::new();
    for one in filed {
        // The id of a dry run is nobody's.
        let linked = dry || !loose.iter().any(|(set, id, _)| is(*set, id, one));
        notes.push(if linked {
            one.goes.clone()
        } else {
            let id = world.wire(one.set, &one.id);
            TEXT.fill("suggestion-goes-link", &[("goes", &one.goes), ("id", &id)])
        });
    }
    for (set, id, edit) in loose {
        if filed.iter().any(|one| is(set, id, one)) {
            continue;
        }
        let around = books.vouched.iter().find_map(|(s, link)| {
            let link = world.sets[*s].links.get(link)?;
            let section = link.section.as_deref();
            let holds = link.quote.is_none()
                && link.doc.as_deref() == Some(edit.doc.as_str())
                && section.is_none_or(|s| s == edit.section || is_under(&edit.section, s));
            holds.then(|| link.anchor().label())
        });
        if let Some(place) = around {
            let id = world.wire(set, id);
            notes.push(TEXT.fill("suggestion-beside", &[("place", &place), ("id", &id)]));
        }
    }
    books.notes.extend(notes);
}

// Remember that an agent wrote a whole document a person owns.
// Mirrors docs/compiler/authority.md#edits-by-hand.
pub fn wrote(at: &At, path: &str) -> Result<(), Refusal> {
    let mut world = World::load(at)?;
    let mut books = Books::default();
    author(&mut world, &mut books, &json!(path))
        .map_err(|why| Refusal::new("not-recorded", why.error))?;
    books.write(&world)?;
    settle_in(&world);
    Ok(())
}

pub(super) fn needed<'a>(item: &'a Value, key: &str) -> Result<&'a str, Reject> {
    item[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Reject::new(TEXT.fill("missing-key", &[("key", key)])))
}

// A typing slip in an item's key would silently drop what it says.
pub(super) fn only(item: &Value, keys: &[&str]) -> Result<(), Reject> {
    let Some(fields) = item.as_object() else {
        return Err(Reject::new(
            TEXT.fill("not-an-object", &[("keys", &keys.join(", "))]),
        ));
    };
    match fields.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(other) => Err(Reject::new(TEXT.fill("no-such-key", &[("name", other)]))
            .repair(TEXT.fill("name-one", &[("choices", &keys.join(", "))]))),
        None => Ok(()),
    }
}

// ---- links ----

fn record_link(
    world: &mut World,
    books: &mut Books,
    name: &str,
    item: &Value,
) -> Result<(), Reject> {
    only(item, &["intent", "quote", "files", "tests", "note"])?;
    let found = world.find_intent(needed(item, "intent")?, item["quote"].as_str())?;
    let (named, files): (Vec<String>, Vec<String>) = strings(&item["files"])
        .into_iter()
        .partition(|f| f.contains("::"));
    let files: Vec<String> = files
        .iter()
        .map(|f| world.find_file(f))
        .collect::<Result<_, _>>()?;
    let named: Vec<Value> = named.into_iter().map(Value::String).collect();
    let mut tests: Vec<LinkTest> = several(&item["tests"])
        .into_iter()
        .chain(&named)
        .map(|t| test(world, t))
        .collect::<Result<_, _>>()?;
    if files.is_empty() && tests.is_empty() {
        return Err(Reject::new(TEXT.get("link-needs-files").into()));
    }
    // What a test said that its file does not hold is worth nothing.
    for (i, t) in tests.iter_mut().enumerate() {
        if let Some(test) = t.name.clone().filter(|n| !world.contains_test(&t.path, n)) {
            let about = [("path", t.path.as_str()), ("name", test.as_str())];
            let why = Reject::new(TEXT.fill("no-such-test", &about))
                .repair(TEXT.get("no-such-test-repair").into());
            books
                .rejected
                .push(why.to_value(&format!("{name}.tests[{i}]")));
            (t.name, t.result, t.source) = (None, None, None);
        }
    }
    let set = found.set;
    let id = found.anchor.id(&world.sets[set].id);
    let mut link = match world.sets[set].links.get(&id) {
        Some(held) => {
            let state = world.state(set, &id, held);
            let others = held.files.keys().map(|path| state.now(path));
            let others: Vec<&str> = others
                .filter(|path| !state.gone.iter().any(|gone| gone == path))
                .filter(|path| !files.iter().any(|f| f == path) && !world.is_edited(path))
                .collect();
            let covered = books.named.contains(&(set, id.clone()));
            if state.intent == Intent::Changed && !others.is_empty() && !covered {
                let place = found.anchor.label();
                let about = [("place", place.as_str()), ("files", &listed(&others))];
                books.notes.push(TEXT.fill("vouches-for", &about));
            }
            // New files stand in for the ones that are gone.
            let mut link = held.clone();
            link.files.retain(|path, _| !state.gone.contains(path));
            link.tests.retain(|t| !state.gone.contains(&t.path));
            let asked = |path: &str| state.intent == Intent::Changed && others.contains(&path);
            let kept: Vec<String> = link
                .files
                .keys()
                .filter(|path| !files.contains(path) && !asked(path))
                .cloned()
                .chain(
                    link.tests
                        .iter()
                        .filter(|t| !files.contains(&t.path) && !tests.iter().any(|n| names(n, t)))
                        .map(|t| test_label(&t.path, t.name.as_deref().unwrap_or_default())),
                )
                .collect();
            if !kept.is_empty() && !covered {
                let place = found.anchor.label();
                let about = [("place", place.as_str()), ("kept", &listed_to(READ, &kept))];
                books.notes.push(TEXT.fill("adds-to", &about));
            }
            link
        }
        None => Link::at(&found.anchor),
    };
    for path in files {
        let hash = world.hash_of(&path).unwrap_or_default();
        if !is_test(&path) {
            link.files.insert(path, hash);
        } else if !tests.iter().any(|t| t.path == path) {
            // The file changed, so it may hold a test the link does not name yet.
            let kept: Vec<&str> = link
                .tests
                .iter()
                .filter(|t| t.path == path && t.hash != hash)
                .filter_map(|t| t.name.as_deref())
                .collect();
            if !kept.is_empty() {
                let place = found.anchor.label();
                let tests = kept.join(", ");
                let about = [
                    ("place", place.as_str()),
                    ("path", &path),
                    ("tests", &tests),
                ];
                books.notes.push(TEXT.fill("keeps-named-tests", &about));
            }
            link.put_test(LinkTest {
                path,
                hash,
                ..Default::default()
            });
        }
    }
    // The named ones first: beside them their file adds nothing.
    tests.sort_by_key(|t| t.name.is_none());
    for t in tests {
        link.put_test(t);
    }
    if let Some(note) = item["note"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        link.note = Some(note.into());
    }
    if let Some(from) = found.suggestion {
        link.suggestion = Some(from.id);
        link.intent_hash = from.intent_hash;
    }
    books.put_link(world, set, &id, Some(link));
    confirm_link(world, books, set, &id).map(|_| ())
}

// Whether two entries of a link name the same test.
fn names(a: &LinkTest, b: &LinkTest) -> bool {
    a.path == b.path && a.name == b.name
}

// One test of a link: its file, its name in it, and how it last ran.
fn test(world: &World, item: &Value) -> Result<LinkTest, Reject> {
    let (path, name, result) = match item {
        Value::String(text) => match text.split_once("::") {
            Some((path, name)) => (path.to_string(), Some(name.to_string()), None),
            None => (text.clone(), None, None),
        },
        _ => {
            only(item, &["path", "name", "result"])?;
            let result = match &item["result"] {
                Value::Null => None,
                Value::Bool(passed) => Some(if *passed { "pass" } else { "fail" }),
                Value::String(s) => match s.to_lowercase().as_str() {
                    "pass" | "passed" | "ok" => Some("pass"),
                    "fail" | "failed" => Some("fail"),
                    _ => return Err(bad_result(s)),
                },
                other => return Err(bad_result(&other.to_string())),
            };
            (
                needed(item, "path")?.to_string(),
                item["name"].as_str().map(str::to_string),
                result,
            )
        }
    };
    let path = world.find_file(&path)?;
    Ok(LinkTest {
        hash: world.hash_of(&path).unwrap_or_default(),
        path,
        name: name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()),
        source: result.map(|_| "agent".into()),
        result: result.map(str::to_string),
    })
}

fn bad_result(name: &str) -> Reject {
    Reject::new(TEXT.fill("bad-result", &[("name", name)]))
}

fn sentence_gone(place: &str) -> Reject {
    Reject::new(TEXT.fill("confirm-quote-gone", &[("place", place)]))
        .repair(TEXT.get("quote-changed-do").into())
}

// Say that a link's code implements its text as both stand now. The answer is where it
// stands. Mirrors docs/compiler/trace.md#confirming.
fn confirm_link(
    world: &mut World,
    books: &mut Books,
    set: usize,
    id: &str,
) -> Result<Agreed, Reject> {
    let link = world.sets[set].links[id].clone();
    let state = world.state(set, id, &link);
    if !state.gone.is_empty() {
        return Err(Reject::new(
            TEXT.fill("confirm-code-gone", &[("files", &state.gone.join(", "))]),
        )
        .repair(TEXT.get("code-gone-do").into()));
    }
    let mut next = link.clone();
    let now = |path: &String| state.moved.get(path).unwrap_or(path).clone();
    next.files = link
        .files
        .iter()
        .map(|(path, hash)| {
            let path = now(path);
            let hash = world.hash_of(&path).unwrap_or_else(|| hash.clone());
            (path, hash)
        })
        .collect();
    next.tests = link
        .tests
        .iter()
        .map(|t| {
            let path = now(&t.path);
            // Nobody can confirm a test that is gone.
            let hash = if state.lacks(t) {
                None
            } else {
                world.hash_of(&path)
            };
            let hash = hash.unwrap_or_else(|| t.hash.clone());
            LinkTest {
                hash,
                path,
                ..t.clone()
            }
        })
        .collect();
    match state.intent {
        Intent::Gone => {
            return Err(Reject::new(
                TEXT.fill("confirm-intent-gone", &[("place", &link.anchor().label())]),
            )
            .repair(TEXT.get("intent-gone-do").into()))
        }
        Intent::Rejected => {
            return Err(Reject::new(TEXT.get("confirm-rejected").into())
                .repair(TEXT.get("rejected-do").into()))
        }
        // The text waits for a person: only the code is confirmed.
        Intent::Suggested => {
            books.put_link(world, set, id, Some(next));
            return Ok(Agreed {
                id: id.to_string(),
                at: state.place().unwrap_or_else(|| link.anchor().label()),
            });
        }
        Intent::Same | Intent::Changed => {}
    }
    if let Some(req) = link
        .requirement
        .as_ref()
        .filter(|r| !world.is_stated(set, r))
    {
        // The documents moved on and the graph did not, so the link goes with the text.
        let (doc, section, sentence) = world
            .reworded(set, req)
            .ok_or_else(|| sentence_gone(&state.place().unwrap_or_default()))?;
        next.requirement = None;
        next.intent_hash = None;
        next.doc = Some(doc);
        next.section = Some(section);
        next.quote = Some(fold(&sentence));
    } else if let Some(req) = &link.requirement {
        let store = &world.sets[set].store;
        let req = store.resolve_id(req).to_string();
        next.intent_hash = store
            .graph
            .requirements
            .get(&req)
            .map(|r| hash_hex(&fold(&r.statement)));
        next.requirement = Some(req);
    } else if let Some((doc, section)) = state.at.clone() {
        if let Some(quote) = &link.quote {
            if state.intent == Intent::Changed {
                let near = world
                    .nearest_sentence(&doc, section.as_deref(), quote)
                    .ok_or_else(|| sentence_gone(&state.place().unwrap_or_default()))?;
                let flat = fold(&near);
                next.section = world.docs[&doc]
                    .under(section.as_deref())
                    .chain(&world.docs[&doc].parts)
                    .find(|p| p.flat.contains(&flat))
                    .map(|p| p.section.clone());
                next.quote = Some(flat);
            } else {
                next.section = section;
            }
        } else {
            next.intent_hash = world.docs.get(&doc).map(|d| d.hash_at(section.as_deref()));
            next.own_hash = None;
            next.section = section;
        }
        next.doc = Some(doc);
        // The document says it now, whoever landed it.
        next.suggestion = None;
    }
    let at = match &next.requirement {
        Some(req) => {
            let places = world.places_of(set, req);
            places
                .into_iter()
                .next()
                .unwrap_or_else(|| world.wire(set, req))
        }
        None => next.anchor().label(),
    };
    // The id follows the anchor.
    let to = next.anchor().id(&world.sets[set].id);
    books.vouched.insert((set, to.clone()));
    if to != id {
        if let Some(held) = world.sets[set].links.get(&to) {
            next.absorb(held);
        }
        books.put_link(world, set, id, None);
    }
    books.put_link(world, set, &to, Some(next));
    Ok(Agreed { id: to, at })
}

// Say the same of a requirement only the ledger binds: a link beside its row names the
// row's files and tests. Mirrors docs/compiler/trace.md#existing-bindings.
fn confirm_row(
    world: &mut World,
    books: &mut Books,
    set: usize,
    n: usize,
) -> Result<Agreed, Reject> {
    let row = world.sets[set].bound[n].clone();
    let req = world.sets[set]
        .store
        .resolve_id(&row.requirement)
        .to_string();
    let held = world.sets[set].store.graph.requirements.contains_key(&req);
    match row.status {
        Status::IntentGone if held => {
            let place = world.places_of(set, &req).into_iter().next();
            let about = [("place", place.as_deref().unwrap_or(&req))];
            return Err(Reject::new(TEXT.fill("confirm-quote-gone", &about))
                .repair(TEXT.get("bound-gone-do").into()));
        }
        Status::IntentGone => {
            let at = world.wire(set, &req);
            return Err(
                Reject::new(TEXT.fill("confirm-intent-gone", &[("place", &at)]))
                    .repair(TEXT.get("row-not-link-repair").into()),
            );
        }
        Status::CodeGone => {
            let tests = row.tests.iter().map(|t| &t.path);
            let mut gone: Vec<&str> = row
                .files
                .iter()
                .chain(tests)
                .filter(|p| !world.exists(p))
                .map(String::as_str)
                .collect();
            gone.dedup();
            return Err(Reject::new(
                TEXT.fill("confirm-code-gone", &[("files", &gone.join(", "))]),
            )
            .repair(TEXT.get("bound-code-gone-do").into()));
        }
        _ => {}
    }
    let anchor = match world.reads_now(set, &req) {
        // What the requirement quotes is gone, so the link stands on what reads there now.
        Some((doc, section, sentence)) => Anchor::Text {
            doc,
            section: Some(section),
            quote: Some(fold(&sentence)),
        },
        None => Anchor::Requirement(req),
    };
    let id = anchor.id(&world.sets[set].id);
    let held = world.sets[set].links.get(&id).cloned();
    let mut link = held.unwrap_or_else(|| Link::at(&anchor));
    for path in &row.files {
        let hash = world.hash_of(path).unwrap_or_default();
        link.files.insert(path.clone(), hash);
    }
    for test in &row.tests {
        let path = &test.path;
        let known = |n: &String| !n.is_empty() && world.contains_test(path, n);
        link.put_test(LinkTest {
            path: path.clone(),
            name: Some(test.name.clone()).filter(known),
            hash: world.hash_of(path).unwrap_or_default(),
            ..Default::default()
        });
    }
    books.put_link(world, set, &id, Some(link));
    confirm_link(world, books, set, &id)
}

// Name the older edits a confirmation covers, and the command that shows them.
// Mirrors docs/compiler/trace.md#confirming.
fn note_older(world: &World, books: &mut Books, older: &[Drifted]) {
    let places: BTreeSet<&str> = older.iter().map(|d| d.at.as_str()).collect();
    let read = world.to_read(older);
    books.notes.push(TEXT.fill(
        "confirmed-older-edits",
        &[
            ("places", &listed(&places)),
            ("files", &read.files),
            ("said", &read.said),
            ("commits", &read.commits),
            ("paths", &read.paths),
        ],
    ));
}

// What one entry of `confirm` stands for.
fn holders_of(world: &World, name: &str) -> Result<Vec<Holder>, Reject> {
    match name {
        "change" => Ok(worked_on(world)),
        _ => holders_named(world, name),
    }
}

// The links a call is about to confirm.
fn links_named(world: &World, what: &Value) -> BTreeSet<(usize, String)> {
    let names = strings(what);
    let holders = names.iter().filter_map(|name| holders_of(world, name).ok());
    holders
        .flatten()
        .filter_map(|holder| match holder {
            Holder::Link(set, id) => Some((set, id)),
            Holder::Row(..) => None,
        })
        .collect()
}

fn confirm(world: &mut World, books: &mut Books, what: &Value) {
    let names = strings(what);
    let mut drifted: Vec<Drifted> = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let item = format!("confirm[{i}]");
        match holders_of(world, name) {
            Ok(holders) => {
                for holder in holders {
                    match holder {
                        // An earlier item of the call may have moved it.
                        Holder::Link(set, id) if !world.sets[set].links.contains_key(&id) => {}
                        Holder::Link(set, id) => {
                            let mut before = world.drifted(set, &id);
                            let result = confirm_link(world, books, set, &id);
                            if let Ok(Agreed { at, .. }) = &result {
                                before.at.clone_from(at);
                                drifted.push(before);
                            }
                            books.agree(if name == "change" { &id } else { &item }, set, result);
                        }
                        Holder::Row(set, n) => {
                            let result = confirm_row(world, books, set, n);
                            let req = world.sets[set].bound[n].requirement.clone();
                            books.agree(if name == "change" { &req } else { &item }, set, result);
                        }
                    }
                }
            }
            Err(why) => books.rejected.push(why.to_value(&item)),
        }
    }
    let older = world.older_edits(drifted);
    if !older.is_empty() {
        note_older(world, books, &older);
    }
    if !names.is_empty() && !books.done.contains_key("confirmed") {
        books.done.insert("confirmed".into(), json!(0));
    }
}

// The links whose text and code the change both edited, the ones whose text or files only
// moved, and the ones whose text only gave some away. Nobody has to vouch for a link whose
// code alone changed.
fn worked_on(world: &World) -> Vec<Holder> {
    let rows = world.rows_worked_on();
    world
        .links()
        .filter(|(set, id, link)| {
            let state = world.state(*set, id, link);
            if !state.gone.is_empty() {
                return false;
            }
            match state.intent {
                Intent::Changed => {
                    world.edited_both(*set, link, &state)
                        || world.gave_away(*set, link, &state).is_some()
                }
                Intent::Same => {
                    !state.moved.is_empty()
                        || (link.requirement.is_none()
                            && state.place().is_some_and(|at| at != link.anchor().label()))
                }
                _ => false,
            }
        })
        .map(|(set, id, _)| Holder::Link(set, id.clone()))
        .chain(rows.into_iter().map(|(set, n)| Holder::Row(set, n)))
        .collect()
}

// What a name asks to confirm: links, and requirements only the ledger binds. A file
// stands for every link that names it. Mirrors docs/compiler/trace.md#confirming.
fn holders_named(world: &World, name: &str) -> Result<Vec<Holder>, Reject> {
    let bare = target_of(name);
    // The follow-up of a section's rows means these rows and no link beside them.
    if name.starts_with("f:intent-changed:") && bare.contains('#') {
        let rows = world.rows_changed_at(bare);
        if rows.is_empty() {
            return Err(Reject::new(TEXT.fill("no-such-follow-up", &[("id", name)])));
        }
        return Ok(rows
            .into_iter()
            .map(|(set, n)| Holder::Row(set, n))
            .collect());
    }
    let owes = |holder: &Holder| match holder {
        Holder::Link(..) => true,
        Holder::Row(set, n) => world.sets[*set].bound[*n].status != Status::Current,
    };
    let path = super::resolve::relative(&world.root, bare).unwrap_or_default();
    if !path.is_empty() && !bare.contains(['#', ':']) && !world.docs.contains_key(&path) {
        let holders = world.holders_of_file(&path);
        if !holders.is_empty() {
            return Ok(holders.into_iter().filter(owes).collect());
        }
        if world.files.contains(&path) {
            return Err(Reject::new(
                TEXT.fill("nothing-linked", &[("place", &path)]),
            ));
        }
    }
    if let (Some(set), id) = world.local(bare) {
        if id.starts_with("req:") {
            let store = &world.sets[set].store;
            let req = store.resolve_id(&id);
            let row = world.sets[set]
                .bound
                .iter()
                .position(|b| store.resolve_id(&b.requirement) == req);
            if let Some(n) = row.filter(|_| !world.has_link(set, req)) {
                return Ok(vec![Holder::Row(set, n)]);
            }
        }
    }
    let rows = rows_named(world, bare);
    let links = match named_links(world, name) {
        Err(_) if !rows.is_empty() => Vec::new(),
        found => found?,
    };
    let links = links.into_iter().map(|(set, id)| Holder::Link(set, id));
    Ok(links.chain(rows.into_iter().filter(owes)).collect())
}

// The requirements only the ledger binds at a section or below it.
fn rows_named(world: &World, name: &str) -> Vec<Holder> {
    let by_id = ["lnk:", "req:", "ent:", "diag:"];
    let by_id = by_id.iter().any(|k| name.starts_with(k));
    let found = match world.find_intent(name, None) {
        Ok(found) if !by_id => found.anchor,
        _ => return Vec::new(),
    };
    let Anchor::Text { doc, section, .. } = found else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let parts = world.docs.get(&doc).into_iter();
    for part in parts.flat_map(|d| d.under(section.as_deref())) {
        for holder in world.holders_at(&doc, &part.section) {
            if matches!(holder, Holder::Row(..)) && !out.contains(&holder) {
                out.push(holder);
            }
        }
    }
    out
}

// What a follow-up's id is about, or the name itself.
fn target_of(name: &str) -> &str {
    match name.strip_prefix("f:").and_then(|n| n.split_once(':')) {
        Some((_, target)) => target,
        None => name,
    }
}

// The links an id, a follow-up, or an anchor names.
fn named_links(world: &World, name: &str) -> Result<Vec<(usize, String)>, Reject> {
    if let Some(at) = name.find("lnk:") {
        let id = &name[at..];
        return match world.find_link(id) {
            Some((set, _)) => Ok(vec![(set, id.to_string())]),
            None => Err(world.no_link(id)),
        };
    }
    let name = target_of(name);
    // The links that stand on a suggestion, whatever became of it.
    if name.starts_with("diag:") {
        let (named, id) = world.local(name);
        let on: Vec<(usize, String)> = world
            .links()
            .filter(|(set, _, l)| {
                l.suggestion.as_ref() == Some(&id) && named.is_none_or(|n| n == *set)
            })
            .map(|(set, id, _)| (set, id.clone()))
            .collect();
        let nothing = || Reject::new(TEXT.fill("nothing-linked", &[("place", name)]));
        return (!on.is_empty()).then_some(on).ok_or_else(nothing);
    }
    // What the stored anchor says still names a link whose text is gone.
    let mut out: Vec<(usize, String)> = world
        .links()
        .filter(|(_, _, l)| l.anchor().label() == name)
        .map(|(set, id, _)| (set, id.clone()))
        .collect();
    if !out.is_empty() {
        return Ok(out);
    }
    let found = match world.find_intent(name, None) {
        Ok(found) => found,
        Err(why) => {
            let stranded = links_at_gone(world, name);
            return if stranded.is_empty() {
                Err(why)
            } else {
                Ok(stranded)
            };
        }
    };
    match &found.anchor {
        Anchor::Requirement(req) => {
            out.extend(
                world
                    .links()
                    .filter(|(set, _, l)| {
                        *set == found.set
                            && l.requirement
                                .as_deref()
                                .is_some_and(|r| world.sets[*set].store.resolve_id(r) == req)
                    })
                    .map(|(set, id, _)| (set, id.clone())),
            );
            if out.is_empty()
                && world.sets[found.set]
                    .bound
                    .iter()
                    .any(|b| b.requirement == *req)
            {
                return Err(Reject::new(TEXT.fill("row-not-link", &[("name", name)]))
                    .repair(TEXT.get("row-not-link-repair").into()));
            }
        }
        Anchor::Text { doc, section, .. } => {
            let d = &world.docs[doc];
            for part in d.under(section.as_deref()) {
                for holder in world.holders_at(doc, &part.section) {
                    if let Holder::Link(set, id) = holder {
                        let link = &world.sets[set].links[&id];
                        let at = world.state(set, &id, link).at.clone();
                        // A link of a section above stands for more than was named.
                        let own = link.requirement.is_some()
                            || at.is_some_and(|(_, s)| {
                                section.as_deref().is_none_or(|want| {
                                    s.as_deref().is_some_and(|s| {
                                        s == want || super::change::is_under(s, want)
                                    })
                                })
                            });
                        if own && !out.contains(&(set, id.clone())) {
                            out.push((set, id));
                        }
                    }
                }
            }
        }
    }
    if out.is_empty() {
        if !rows_named(world, name).is_empty() {
            return Err(Reject::new(TEXT.fill("row-not-link", &[("name", name)]))
                .repair(TEXT.get("row-not-link-repair").into()));
        }
        return Err(Reject::new(TEXT.fill("nothing-linked", &[("place", name)])));
    }
    Ok(out)
}

// The links of a document or a section that is gone, named as the text was: by its path
// and its reference, or by the end of either.
fn links_at_gone(world: &World, name: &str) -> Vec<(usize, String)> {
    let (doc, fragment) = match name.split_once('#') {
        Some((doc, fragment)) => (doc, fragment.trim()),
        None => (name, ""),
    };
    let doc = super::resolve::relative(&world.root, doc).unwrap_or_default();
    let tail = super::resolve::slugged(fragment);
    if doc.is_empty() {
        return Vec::new();
    }
    let ends = |whole: &str, end: &str| whole == end || whole.ends_with(&format!("/{end}"));
    world
        .links()
        .filter(|(set, id, link)| {
            let there = link.doc.as_deref().is_some_and(|d| ends(d, &doc));
            let named = tail.is_empty()
                || link
                    .section
                    .as_deref()
                    .is_some_and(|s| ends(s.trim_start_matches('/'), &tail));
            there && named && world.state(*set, id, link).intent == Intent::Gone
        })
        .map(|(set, id, _)| (set, id.clone()))
        .collect()
}

fn unlink(world: &mut World, books: &mut Books, item: &Value) -> Result<(), Reject> {
    let (name, quote, mut files, mut tests) = match item {
        Value::String(name) => (name.trim().to_string(), None, Vec::new(), Vec::new()),
        _ => {
            only(item, &["intent", "quote", "files", "tests"])?;
            (
                needed(item, "intent")?.to_string(),
                item["quote"].as_str().map(fold),
                strings(&item["files"]),
                strings(&item["tests"]),
            )
        }
    };
    let (named, plain) = files.into_iter().partition(|f: &String| f.contains("::"));
    files = plain;
    tests.extend::<Vec<String>>(named);
    let whole = files.is_empty() && tests.is_empty();
    let mut links = match named_links(world, &name) {
        Ok(links) => links,
        Err(why) => {
            // A mapping goes by its component.
            if let Some((set, key)) = mapping_named(world, &name) {
                return unmap(world, books, set, &key, &files);
            }
            return Err(why);
        }
    };
    if let Some(quote) = &quote {
        links.retain(|(set, id)| {
            world.sets[*set].links[id]
                .quote
                .as_deref()
                .is_some_and(|q| fold(q).contains(quote))
        });
    } else if !name.contains("lnk:") {
        // A section names the link that stands for it, not the ones on its sentences.
        let exact: Vec<(usize, String)> = links
            .iter()
            .filter(|(set, id)| {
                let link = &world.sets[*set].links[id];
                link.quote.is_none()
                    && world.state(*set, id, link).place().unwrap_or_default()
                        == world.scope_of(&name)
                    || link.anchor().label() == name && link.quote.is_none()
            })
            .cloned()
            .collect();
        if !exact.is_empty() {
            links = exact;
        }
    }
    // Nothing of what stood on text that is gone is worth telling apart.
    let gone = |(set, id): &(usize, String)| {
        world.state(*set, id, &world.sets[*set].links[id]).intent == Intent::Gone
    };
    if links.len() > 1 && whole && links.iter().all(gone) {
        for (set, id) in links {
            books.put_link(world, set, &id, None);
        }
        return Ok(());
    }
    match links.as_slice() {
        [] => Err(Reject::new(
            TEXT.fill("nothing-linked", &[("place", &name)]),
        )),
        [(set, id)] => {
            let (set, id) = (*set, id.clone());
            if whole {
                books.put_link(world, set, &id, None);
                return Ok(());
            }
            let mut link = world.sets[set].links[&id].clone();
            for file in &files {
                let path = super::resolve::relative(&world.root, file).unwrap_or_default();
                let before = link.paths().len();
                link.files.remove(&path);
                link.tests.retain(|t| t.path != path);
                if link.paths().len() == before {
                    return Err(Reject::new(
                        TEXT.fill("link-lacks-file", &[("id", &id), ("file", file)]),
                    ));
                }
            }
            let state = world.state(set, &id, &link);
            for test in &tests {
                let before = link.tests.len();
                link.tests.retain(|t| {
                    let name = t.name.as_deref().unwrap_or_default();
                    let same = (!name.is_empty() && test == name)
                        || *test == test_label(&t.path, name)
                        || *test == test_label(state.now(&t.path), name);
                    !same
                });
                if link.tests.len() == before {
                    return Err(Reject::new(
                        TEXT.fill("link-lacks-test", &[("id", &id), ("test", test)]),
                    ));
                }
            }
            let left = (!link.is_empty()).then_some(link);
            books.put_link(world, set, &id, left);
            Ok(())
        }
        several => Err(
            Reject::new(TEXT.fill("several-links", &[("place", &name)])).repair(
                TEXT.fill(
                    "name-one",
                    &[(
                        "choices",
                        &several
                            .iter()
                            .map(|(_, id)| id.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    )],
                ),
            ),
        ),
    }
}

// ---- components ----

fn mapping_named(world: &World, name: &str) -> Option<(usize, String)> {
    let (set, id) = world.local(name);
    if let Some(set) = set.filter(|s| world.sets[*s].mappings.contains_key(&id)) {
        return Some((set, id));
    }
    let (set, key) = world.find_component(name).ok()?;
    world.sets[set]
        .mappings
        .contains_key(&key)
        .then_some((set, key))
}

fn unmap(
    world: &mut World,
    books: &mut Books,
    set: usize,
    key: &str,
    paths: &[String],
) -> Result<(), Reject> {
    let mut mapping = world.sets[set].mappings[key].clone();
    if paths.is_empty() {
        books.put_mapping(world, set, key, None);
        return Ok(());
    }
    for path in paths {
        let pattern = world.find_pattern(path)?;
        let before = mapping.paths.len();
        mapping.paths.retain(|p| *p != pattern && p != path);
        if mapping.paths.len() == before {
            return Err(Reject::new(
                TEXT.fill("link-lacks-file", &[("id", key), ("file", path)]),
            ));
        }
    }
    let left = (!mapping.paths.is_empty()).then_some(mapping);
    books.put_mapping(world, set, key, left);
    Ok(())
}

fn map_component(world: &mut World, books: &mut Books, item: &Value) -> Result<(), Reject> {
    only(item, &["component", "paths"])?;
    let (set, key) = world.find_component(needed(item, "component")?)?;
    let paths: Vec<String> = strings(&item["paths"])
        .iter()
        .map(|p| world.find_pattern(p))
        .collect::<Result<_, _>>()?;
    if paths.is_empty() {
        return Err(Reject::new(TEXT.get("component-needs-paths").into()));
    }
    let mut mapping = world.sets[set]
        .mappings
        .get(&key)
        .cloned()
        .unwrap_or_default();
    mapping.name = Some(world.name_of(set, &key));
    // Paths that name nothing any more give way to what stands in for them.
    let held = |p: &String| world.files.iter().any(|f| glob_match(p, f));
    let (kept, dead): (Vec<String>, Vec<String>) = mapping
        .paths
        .drain(..)
        .partition(|p| paths.contains(p) || held(p));
    mapping.paths = kept;
    if !dead.is_empty() {
        let component = world.wire(set, &key);
        let about = [("component", component.as_str()), ("paths", &listed(&dead))];
        books.notes.push(TEXT.fill("paths-gave-way", &about));
    }
    for path in paths {
        if !mapping.paths.contains(&path) {
            mapping.paths.push(path);
        }
    }
    mapping.paths.sort();
    books.put_mapping(world, set, &key, Some(mapping));
    Ok(())
}

// ---- relations between documents ----

fn refine(world: &mut World, books: &mut Books, item: &Value) -> Result<(), Reject> {
    only(item, &["from", "to"])?;
    let from = world.find_intent(needed(item, "from")?, None)?;
    let to = world.find_intent(needed(item, "to")?, None)?;
    let id = from.anchor.id(&world.sets[from.set].id);
    let mut link = held_or_new(world, &from, &id);
    let label = to.anchor.label();
    if !link.refines.contains(&label) {
        link.refines.push(label);
    }
    books.put_link(world, from.set, &id, Some(link));
    Ok(())
}

// The link at an anchor, or a new one confirmed with the text as it stands.
fn held_or_new(world: &World, found: &Found, id: &str) -> Link {
    if let Some(link) = world.sets[found.set].links.get(id) {
        return link.clone();
    }
    let mut link = Link::at(&found.anchor);
    match &found.anchor {
        Anchor::Text {
            doc,
            section,
            quote: None,
        } => {
            link.intent_hash = world.docs.get(doc).map(|d| d.hash_at(section.as_deref()));
        }
        Anchor::Requirement(req) => {
            link.intent_hash = world.sets[found.set]
                .store
                .graph
                .requirements
                .get(req)
                .map(|r| hash_hex(&fold(&r.statement)));
        }
        _ => {}
    }
    link
}

// Mirrors docs/compiler/authority.md#edits-by-hand.
fn author(world: &mut World, books: &mut Books, item: &Value) -> Result<(), Reject> {
    let name = item
        .as_str()
        .or_else(|| item["intent"].as_str())
        .unwrap_or_default();
    let found = world.find_intent(name, None)?;
    let Anchor::Text { doc, .. } = &found.anchor else {
        return Err(Reject::new(
            TEXT.fill("authored-needs-section", &[("name", name)]),
        ));
    };
    if !world.is_human(doc) {
        return Err(Reject::new(TEXT.fill("authored-own", &[("document", doc)])));
    }
    let id = found.anchor.id(&world.sets[found.set].id);
    let mut link = held_or_new(world, &found, &id);
    link.authored = world.authored_mark(&found.anchor);
    books.put_link(world, found.set, &id, Some(link));
    Ok(())
}

// ---- the graph ----

// One fact the agent already knows, as the set it goes to and the arguments
// `upsert_requirement` takes. Mirrors docs/compiler/trace.md#requirements-in-sync.
fn requirement(world: &World, item: &Value) -> Result<(usize, Value), Reject> {
    let intent = needed(item, "intent")?;
    needed(item, "statement")?;
    let quote = needed(item, "quote")?;
    // A quote the document lacks is still a fact: the edit records it as derived.
    let found = world
        .find_intent(intent, Some(quote))
        .or_else(|_| world.find_intent(intent, None))?;
    let Anchor::Text { doc, section, .. } = &found.anchor else {
        return Err(Reject::new(
            TEXT.fill("authored-needs-section", &[("name", intent)]),
        ));
    };
    let mut args = item.clone();
    if let Some(fields) = args.as_object_mut() {
        fields.remove("intent");
    }
    args["section"] = json!(items::place(doc, Some(section.as_deref().unwrap_or("/"))));
    if let Some(list) = args["entities"].as_array_mut() {
        for e in list {
            if let Some(id) = e.as_str() {
                *e = json!(world.local(id).1);
            }
        }
    }
    Ok((found.set, args))
}

type Recorded = Result<Option<String>, Reject>;

// Record the facts of one set in one commit. When one of them is refused, each goes
// alone, so a wrong one holds up none of the others.
fn record_all(
    world: &World,
    set: usize,
    facts: &[(String, Value)],
    dry: bool,
    record: RecordFacts,
) -> Vec<(String, Recorded)> {
    let label = |i: usize| facts[i].0.clone();
    if dry {
        return (0..facts.len()).map(|i| (label(i), Ok(None))).collect();
    }
    let write = |facts: &[(String, Value)]| -> Result<Vec<Option<String>>, Reject> {
        let args: Vec<Value> = facts.iter().map(|(_, args)| args.clone()).collect();
        let reply = record(&world.sets[set].project, &args);
        if let Some(error) = reply.get("error").filter(|e| !e.is_null()) {
            let message = error["message"].as_str().unwrap_or_default();
            return Err(Reject::new(message.trim_end().to_string()));
        }
        Ok((0..facts.len())
            .map(|i| {
                reply["results"][i]["id"]
                    .as_str()
                    .map(|id| world.wire(set, id))
            })
            .collect())
    };
    match write(facts) {
        Ok(ids) => ids
            .into_iter()
            .enumerate()
            .map(|(i, id)| (label(i), Ok(id)))
            .collect(),
        Err(why) if facts.len() == 1 => vec![(label(0), Err(why))],
        Err(_) => (0..facts.len())
            .map(|i| {
                let one = write(&facts[i..=i]).map(|mut ids| ids.pop().flatten());
                (label(i), one)
            })
            .collect(),
    }
}

impl World {
    // What a component's mapping remembers it as, for the day its id names nothing.
    fn name_of(&self, set: usize, key: &str) -> String {
        let named = match key.split_once('#') {
            Some((doc, section)) => self
                .docs
                .get(doc)
                .and_then(|d| d.part(section))
                .map(|p| p.title.clone()),
            None => self.sets[set]
                .store
                .graph
                .entities
                .get(key)
                .map(|e| e.name.clone()),
        };
        named.unwrap_or_else(|| key.to_string())
    }

    // What a writing `sync` leaves behind: decisions nothing asks for any more, marks
    // that did their job, and without git the baseline the next change starts from.
    fn settle(&mut self, all: &[Item]) -> Result<(), Refusal> {
        let failed = |m: String| Refusal::new("not-recorded", m);
        for (set, view) in self.sets.iter().enumerate() {
            let out = view.out();
            let done: Vec<&String> = view
                .links
                .iter()
                .filter(|(id, link)| authority::is_settled(self, set, id, link))
                .map(|(id, _)| id)
                .collect();
            if !done.is_empty() {
                crate::store::with_store_lock(out, |_| {
                    for id in &done {
                        crate::store::remove_side(&links_dir(out), id)?;
                    }
                    Ok(())
                })
                .map_err(failed)?;
            }
            if crate::followups::Dismissals::load(out).0.is_empty() {
                continue;
            }
            let open = self.open_ids(set);
            crate::store::with_store_lock(out, |_| crate::followups::prune_dismissals(out, &open))
                .map_err(failed)?;
        }
        if self.change.diff.git {
            return Ok(());
        }
        self.move_baseline(all).map_err(failed)
    }

    // Without git a section or a file leaves the change once no follow-up of the change
    // names it. Mirrors docs/compiler/trace.md#without-git.
    fn move_baseline(&mut self, all: &[Item]) -> Result<(), String> {
        let now = self.baseline_now();
        let Some(mut kept) = self.baseline.clone() else {
            return Ok(());
        };
        let open = |what: &str| {
            all.iter()
                .filter(|i| i.change)
                .any(|i| World::concerns(&i.f, what))
        };
        for (doc, section) in self.change.sections.keys() {
            if !open(&items::place(doc, Some(section))) {
                if let Some(said) = now.docs.get(doc).and_then(|d| d.get(section)) {
                    kept.docs
                        .entry(doc.clone())
                        .or_default()
                        .insert(section.clone(), said.clone());
                }
            }
        }
        for (doc, said) in &mut kept.docs {
            let there = now.docs.get(doc);
            said.retain(|section, _| {
                there.is_some_and(|d| d.contains_key(section))
                    || open(&items::place(doc, Some(section)))
            });
        }
        kept.docs.retain(|_, said| !said.is_empty());
        for path in self.change.files.keys() {
            if open(path) {
                continue;
            }
            match now.files.get(path) {
                Some(hash) => kept.files.insert(path.clone(), hash.clone()),
                None => kept.files.remove(path),
            };
        }
        // Documents and files that are as they were belong to the baseline too.
        for (doc, said) in now.docs {
            if !self.change.diff.paths.contains_key(&doc) {
                kept.docs.insert(doc, said);
            }
        }
        kept.unread = self.unread_text();
        kept.save(&self.local_dir())?;
        self.baseline = Some(kept);
        Ok(())
    }

    // Keep the links that a call wrote where git does not hold them, so that a later call of the
    // same change knows them. Mirrors docs/compiler/trace.md#compiling-the-change.
    fn remember_written(&mut self, written: BTreeSet<String>) -> Result<(), Refusal> {
        let (None, Some(base)) = (&self.change.records, &self.change.diff.commit) else {
            return Ok(());
        };
        let mut baseline = self.baseline.clone().unwrap_or_default();
        baseline.wrote.retain(|commit, _| commit == base);
        let known = baseline.wrote.entry(base.clone()).or_default();
        known.extend(written);
        baseline
            .save(&self.local_dir())
            .map_err(|m| Refusal::new("not-recorded", m))?;
        self.baseline = Some(baseline);
        Ok(())
    }

    fn remember_asked(&mut self, asked: &[(String, String)]) -> Result<(), Refusal> {
        let mut baseline = self.baseline.clone().unwrap_or_default();
        baseline.asked.extend(asked.iter().cloned());
        // A section whose text moved on is asked about again under its new hash.
        let live: Vec<String> = self
            .docs
            .iter()
            .flat_map(|(doc, d)| {
                d.parts
                    .iter()
                    .map(move |p| items::place(doc, Some(&p.section)))
            })
            .collect();
        baseline.asked.retain(|at, _| live.contains(at));
        baseline
            .save(&self.local_dir())
            .map_err(|m| Refusal::new("not-recorded", m))?;
        settle_in(self);
        self.baseline = Some(baseline);
        Ok(())
    }
}
