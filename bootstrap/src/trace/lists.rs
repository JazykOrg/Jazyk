// The two calls about follow-ups alone: listing them, and accepting one as it is.
// Mirrors docs/compiler/follow-ups.md#reading-follow-ups and #dismissing.
use super::items::place;
use super::report::{counts, Item};
use super::resolve::relative;
use super::world::{At, Refusal, World};
use super::TEXT;
use crate::followups::{self, Dismissals, Severity};
use serde_json::{json, Value};
use std::collections::BTreeSet;

// Every kind of the catalog, in its order. A diagnostic is listed under its own rule.
pub const KINDS: [&str; 23] = [
    "dangling-reference",
    "unquoted-fact",
    "unattached-requirement",
    "doc-graph-drift",
    "unexplained-non-normative",
    "intent-changed",
    "code-changed",
    "intent-gone",
    "code-gone",
    "test-gone",
    "unlinked-change",
    "unimplemented",
    "untested",
    "failing-test",
    "broken-link",
    "unmapped-code",
    "unmapped-component",
    "stated-path-missing",
    "unallocated-intent",
    "dependency-rule",
    "review-intent",
    "pending-suggestion",
    "rejected-intent",
];

// One value or a list of them: a call names one thing without a list.
pub fn several(v: &Value) -> Vec<&Value> {
    match v {
        Value::Null => Vec::new(),
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    }
}

pub fn strings(v: &Value) -> Vec<String> {
    several(v)
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

impl World {
    // What a caller means by a scope or a traced path, as follow-ups write it: an id, a
    // section, a document, a file, or a folder. A path that is gone stays as it is.
    pub fn scope_of(&self, name: &str) -> String {
        let name = name.trim();
        if name.contains(':') && !name.contains('/') || name.starts_with("lnk:") {
            return self.local(name).1;
        }
        if let Some((doc, fragment)) = name.split_once('#') {
            if let Ok(doc) = self.find_doc(doc) {
                return match self.find_section(&doc, fragment) {
                    Ok(section) => place(&doc, Some(&section)),
                    Err(_) => place(&doc, Some(fragment)),
                };
            }
            return name.to_string();
        }
        let path = relative(&self.root, name).unwrap_or_else(|| name.to_string());
        if self.docs.contains_key(&path) || self.exists(&path) {
            return path;
        }
        self.find_doc(name).unwrap_or(path)
    }
}

// Mirrors docs/compiler/follow-ups.md#reading-follow-ups.
// Whether something can be listed under a name: a kind of the catalog, or the rule of a
// finding, also when none is open.
fn is_kind(name: &str) -> bool {
    use crate::store::{CHECK_RULES, JUDGED_RULES};
    KINDS.contains(&name)
        || CHECK_RULES.contains(&name)
        || JUDGED_RULES.contains(&name)
        || name == super::questions::RULE
}

pub fn follow_ups(at: &At, args: &Value) -> Result<Value, Refusal> {
    list(at, args, true)
}

// The whole list in one reply, for a terminal and for the strict check.
pub fn all_follow_ups(at: &At, args: &Value) -> Result<Value, Refusal> {
    list(at, args, false)
}

fn list(at: &At, args: &Value, paged: bool) -> Result<Value, Refusal> {
    let severity = match args["severity"].as_str().filter(|s| !s.is_empty()) {
        Some(name) => Some(Severity::parse(name).ok_or_else(|| {
            Refusal::new("bad-severity", TEXT.fill("bad-severity", &[("name", name)]))
        })?),
        None => None,
    };
    let world = World::load(at)?;
    let all = world.report();
    let kinds = strings(&args["kinds"]);
    for kind in &kinds {
        if !is_kind(kind) && !all.iter().any(|i| i.f.kind == *kind) {
            return Err(Refusal::new(
                "unknown-kind",
                TEXT.fill(
                    "unknown-kind",
                    &[("name", kind), ("kinds", &KINDS.join(", "))],
                ),
            ));
        }
    }
    let scope = args["scope"].as_str().unwrap_or("change").trim();
    let named = match scope {
        "" | "change" | "project" => None,
        path => Some(world.scope_of(path)),
    };
    let asked = |i: &&Item| kinds.is_empty() || kinds.contains(&i.f.kind);
    let items: Vec<&Item> = all
        .iter()
        .filter(|i| match &named {
            Some(path) => World::concerns(&i.f, path),
            None => scope == "project" || i.change,
        })
        .filter(asked)
        .collect();
    let (items, milder): (Vec<&Item>, Vec<&Item>) = items
        .into_iter()
        .partition(|i| severity.is_none_or(|s| i.f.severity <= s));
    let (shown, next) = if paged {
        followups::page(
            &items,
            |i| world.wire_id(i),
            args["cursor"].as_str(),
            args["limit"].as_u64().map(|n| n as usize),
        )
    } else {
        (&items[..], None)
    };
    let mut v = json!({
        "change": world.change_line(),
        "counts": counts(&items),
        "items": shown.iter().map(|i| world.show(i)).collect::<Vec<_>>(),
    });
    if !milder.is_empty() {
        v["milder"] = json!(milder.len());
    }
    if let Some(left) = world.background() {
        v["background"] = left;
    }
    if let Some(next) = next {
        v["cursor"] = json!(next);
    }
    // Nothing in the change is not nothing at all.
    if scope == "change" || scope.is_empty() {
        // An answer waits for the next agent, whatever it works on.
        let waits = |i: &&Item| {
            i.f.answer.is_some() && asked(i) && severity.is_none_or(|s| i.f.severity <= s)
        };
        let (answers, rest): (Vec<&Item>, Vec<&Item>) =
            all.iter().filter(|i| !i.change).partition(waits);
        let top = answers.len().min(crate::limits::FOLLOW_UPS_IN_REPLY);
        if top > 0 && args["cursor"].is_null() {
            let shown = answers[..top].iter().map(|i| world.show(i));
            v["answers"] = shown.collect::<Vec<_>>().into();
        }
        let rest = rest.len() + answers.len() - top;
        if rest > 0 {
            v["elsewhere"] = json!(rest);
        }
        if let Some(unread) = world.unread(at) {
            v["unread"] = unread;
        }
    }
    Ok(v)
}

// The answers outside the change that wait for an agent.
// Mirrors docs/compiler/trace.md#questions-in-sync.
pub fn note_answers(all: &[Item], v: &mut Value) {
    let answered = |i: &&Item| !i.change && i.f.answer.is_some();
    let count = all.iter().filter(answered).count();
    if count > 0 {
        v["answered"] = json!(count);
    }
}

// Mirrors docs/compiler/follow-ups.md#dismissing.
pub fn dismiss(at: &At, args: &Value) -> Result<Value, Refusal> {
    let id = args["id"].as_str().unwrap_or_default().trim();
    let undo = args["undo"].as_bool() == Some(true);
    let reason = args["reason"].as_str().unwrap_or_default().trim();
    if id.is_empty() {
        return Err(Refusal::new(
            "missing-argument",
            TEXT.get("dismiss-needs-id").into(),
        ));
    }
    if reason.is_empty() && !undo {
        return Err(Refusal::new(
            "missing-argument",
            TEXT.get("dismiss-needs-reason").into(),
        ));
    }
    let world = World::load(at)?;
    let all = world.report();
    // Every reply's id will do, with the name of its set or without.
    let spelled = spellings(&world, id);
    let named = |i: &&Item| {
        let mut own = spelled.iter().filter(|(set, _)| *set == i.set);
        own.any(|(_, local)| *local == i.f.id)
    };
    if undo {
        return withdraw(&world, id);
    }
    let found: Vec<&Item> = all.iter().filter(named).collect();
    let item = match found.as_slice() {
        [one] => *one,
        [] => return not_open(&world, &all, id),
        several => {
            return Err(Refusal::new(
                "ambiguous-id",
                TEXT.fill(
                    "several-follow-ups",
                    &[(
                        "ids",
                        &several
                            .iter()
                            .map(|i| world.wire_id(i))
                            .collect::<Vec<_>>()
                            .join(", "),
                    )],
                ),
            ))
        }
    };
    let out = world.sets[item.set].out().to_path_buf();
    if item.f.answer.is_some() {
        crate::answer::acted_on(&out, &item.f.id, reason)
            .map_err(|m| Refusal::new("not-dismissed", m))?;
    } else if item.f.id.starts_with("diag:") {
        crate::webapi::inbox::triage_value(&out, &item.f.id, &json!({"triage": "suppressed"}))
            .map_err(|(_, m)| Refusal::new("not-dismissed", m))?;
    } else {
        crate::store::with_store_lock(&out, |_| followups::dismiss(&out, &item.f, reason))
            .map_err(|m| Refusal::new("not-dismissed", m))?;
        settle_in(&world);
    }
    let left: Vec<&Item> = all
        .iter()
        .filter(|i| i.change && !std::ptr::eq(*i, item))
        .collect();
    Ok(json!({
        "dismissed": world.wire_id(item),
        "reason": reason,
        "followUps": {"counts": counts(&left)},
    }))
}

// What a first write needs beside it: the local files stay out of the repository, and
// git merges the committed ones by field.
pub fn settle_in(world: &World) {
    if world
        .sets
        .iter()
        .any(|s| s.out().starts_with(world.root.join(".jazyk")))
    {
        crate::document_sets::ensure_ignore(&world.root).ok();
        crate::document_sets::register_merge_driver(&world.root);
    }
}

// The set-local spelling of an id, and the sets it can be about.
fn spellings(world: &World, id: &str) -> Vec<(usize, String)> {
    (0..world.sets.len())
        .map(|set| {
            let own = &world.sets[set].id;
            (set, id.replace(&format!(":{own}::"), ":"))
        })
        .filter(|(_, local)| !local.contains("::"))
        .collect()
}

fn withdraw(world: &World, id: &str) -> Result<Value, Refusal> {
    for (set, local) in spellings(world, id) {
        let out = world.sets[set].out().to_path_buf();
        let failed = |m: String| Refusal::new("not-withdrawn", m);
        if local.starts_with("diag:") {
            let store = &world.sets[set].store;
            let held = store
                .graph
                .diagnostics
                .get(store.resolve_id(&local))
                .is_some_and(|d| d.triage.is_some());
            if held {
                crate::webapi::inbox::triage_value(&out, &local, &json!({"triage": null}))
                    .map_err(|(_, m)| failed(m))?;
                return Ok(json!({"withdrawn": id}));
            }
            continue;
        }
        if Dismissals::load(&out).0.contains_key(&local) {
            crate::store::with_store_lock(&out, |_| followups::withdraw(&out, &local))
                .map_err(failed)?;
            return Ok(json!({"withdrawn": id}));
        }
    }
    Err(Refusal::new(
        "unknown-follow-up",
        TEXT.fill("nothing-dismissed", &[("id", id)]),
    ))
}

// A follow-up nobody has open: it was accepted before, it closed, or the id is wrong.
fn not_open(world: &World, all: &[Item], id: &str) -> Result<Value, Refusal> {
    let before = spellings(world, id).into_iter().any(|(set, local)| {
        Dismissals::load(world.sets[set].out())
            .0
            .contains_key(&local)
    });
    if before {
        return Ok(json!({"dismissed": id, "note": TEXT.get("already-dismissed")}));
    }
    if id.starts_with("g:") {
        return Err(Refusal::new(
            "unknown-follow-up",
            TEXT.get("goal-as-follow-up").into(),
        ));
    }
    // The same target or the same kind is what the caller most likely means.
    let tail = id.trim_start_matches("f:");
    let (kind, target) = tail.split_once(':').unwrap_or(("", tail));
    let near: BTreeSet<String> = all
        .iter()
        .filter(|i| {
            let theirs = i.f.id.trim_start_matches("f:");
            let (k, t) = theirs.split_once(':').unwrap_or(("", theirs));
            t == target || k == kind || i.f.id.ends_with(tail)
        })
        .take(5)
        .map(|i| world.wire_id(i))
        .collect();
    let message = if near.is_empty() {
        TEXT.fill("no-such-follow-up", &[("id", id)])
    } else {
        TEXT.fill(
            "no-such-follow-up-near",
            &[
                ("id", id),
                ("near", &near.into_iter().collect::<Vec<_>>().join(", ")),
            ],
        )
    };
    Err(Refusal::new("unknown-follow-up", message))
}
