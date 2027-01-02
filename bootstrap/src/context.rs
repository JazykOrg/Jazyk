// The context engine: the loaded set, an explicit working set of graph nodes,
// bounded by a budget, with a rendered status the model reads on every round.
// Owned by a session. Mirrors docs/compiler/context.md.
use crate::model::{split_section_ref, ReqEdge, Transition};
use crate::session::BLOCKS;
use crate::store::Store;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

// ---- the loaded set ----

// The axis names are a closed set; a handle without an axis names a stub's whole
// neighborhood. Mirrors docs/compiler/context.md#expansion-handles.
pub const AXES: [&str; 8] = [
    "parents",
    "mentions",
    "requirements",
    "related",
    "members",
    "children",
    "body",
    "edges",
];

// `h:<target>:<axis>[:<start>]`, parsed from the right (targets carry colons of
// their own). Returns (target, axis, start); axis is empty for a bare stub handle.
pub fn parse_handle(handle: &str) -> Result<(String, String, usize), String> {
    let body = handle
        .strip_prefix("h:")
        .ok_or_else(|| format!("bad handle `{}`; handles start with h:", handle))?;
    let mut parts: Vec<&str> = body.split(':').collect();
    if parts.is_empty() || parts[0].is_empty() {
        return Err(format!(
            "bad handle `{}`; expected h:<target>:<axis>[:<start>]",
            handle
        ));
    }
    let mut start = 0usize;
    if parts.len() >= 3 {
        if let Ok(n) = parts[parts.len() - 1].parse::<usize>() {
            if AXES.contains(&parts[parts.len() - 2]) {
                start = n;
                parts.pop();
            }
        }
    }
    let axis = if parts.len() >= 2 && AXES.contains(&parts[parts.len() - 1]) {
        parts.pop().unwrap().to_string()
    } else {
        String::new()
    };
    Ok((parts.join(":"), axis, start))
}

// The budget's unit: characters, never bytes. Mirrors docs/compiler/context.md#policy.
pub(crate) fn chars(s: &str) -> usize {
    s.chars().count()
}

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
pub struct Handle {
    pub handle: String,
    pub description: String,
    pub size: usize,
}

// One item of the loaded set: a node loaded in full, a stub, or a section body.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LoadedItem {
    pub target: String,
    // "full" | "stub" | "section body", with counts appended at render time.
    pub what: String,
    pub summary: String,
    pub chars: usize,
    pub handles: Vec<Handle>,
}

// The session's working set. Mirrors docs/compiler/context.md#the-loaded-set.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct LoadedSet {
    pub items: Vec<LoadedItem>,
    pub budget: usize,
    // The character threshold past which load and expand refuse.
    pub high_water: usize,
    // The round each target was last named in a tool call's arguments.
    pub last_referenced: BTreeMap<String, u32>,
    pub round: u32,
    // The rendered text of the initially loaded items, in load order: what the
    // session prompt carries under the status block, so the set is read, not only
    // listed. Mirrors docs/compiler/sessions.md#the-prompt.
    pub initial_pack: Vec<String>,
    // Supporting items the opening set left out for budget, named on the status so the
    // model loads them by id. Mirrors docs/compiler/context.md#the-loaded-set.
    pub deferred: Vec<String>,
    // The stored section bodies before this session's sync, for the dirty-section diff. A
    // document is read from disk when first asked for, and stays empty when it has none.
    prev_docs: Option<BTreeMap<String, BTreeMap<String, String>>>,
}

impl LoadedSet {
    // The set for a session on another snapshot, which reads the source history afresh.
    pub fn for_next_snapshot(&self) -> LoadedSet {
        LoadedSet {
            prev_docs: None,
            ..self.clone()
        }
    }
}

pub(crate) fn fmt_k(n: usize) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

// The refusal for a target the graph does not hold. The instructions' own placeholders
// (`doc.md`, `doc.md#/ref`, `ent:...`) are named as such, since a small model once
// loaded `doc.md` verbatim, and the documents the project holds are listed so the
// next call can name one (docs/compiler/context.md#the-loaded-set).
pub(crate) fn unknown_target(store: &Store, id: &str) -> String {
    if let Some(doc) = id
        .strip_prefix("alignment:")
        .filter(|doc| store.docs.contains_key(*doc))
    {
        let pending = store
            .status
            .alignment
            .iter()
            .map(|block| block.doc.as_str())
            .collect::<Vec<_>>();
        return format!(
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/context/no-pending-alignment.md"
            )),
            doc,
            if pending.is_empty() {
                "(none)".to_string()
            } else {
                pending.join(", ")
            }
        );
    }
    let placeholder = matches!(
        id.trim_end_matches("#/ref"),
        "doc.md" | "ent:..." | "req:..." | "crit:..." | "view:..." | "diag:..." | "scope:<scope>"
    );
    let mut docs: Vec<&String> = store.docs.keys().collect();
    docs.sort();
    let shown: Vec<String> = docs.iter().take(8).map(|d| format!("`{}`", d)).collect();
    let listing = if shown.is_empty() {
        "this project has no documents yet".to_string()
    } else if docs.len() > shown.len() {
        format!(
            "the documents here include {} and {} more",
            shown.join(", "),
            docs.len() - shown.len()
        )
    } else {
        format!("the documents here are {}", shown.join(", "))
    };
    format!(
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/context/unknown-target-use-a-node-id-ent-fc4d5.md"
        )),
        id,
        if placeholder {
            " (that is the placeholder from the instructions, not a target in this project)"
        } else {
            ""
        },
        listing
    )
}

fn unknown_section(store: &Store, doc: &str, section: &str) -> String {
    let available = store
        .docs
        .get(doc)
        .map(|record| {
            record
                .sections
                .keys()
                .take(12)
                .map(|section| format!("{doc}#{section}"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let target = format!("{doc}#{section}");
    format!(
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/context/missing-section.md"
        )),
        target,
        available.join(", ")
    )
}

// Pending alignment is evidence, not a graph node. Keep it loadable and budgeted.
fn alignment_text(store: &Store, target: &str) -> Option<String> {
    let doc = target.strip_prefix("alignment:")?;
    let block = store
        .status
        .alignment
        .iter()
        .find(|block| block.doc == doc)?;
    let mut value = serde_json::to_value(block).ok()?;
    for proposal in value["proposals"].as_array_mut()? {
        let id = proposal["anchor"].as_str()?.to_string();
        if let Some(requirement) = store.graph.requirements.get(&id) {
            proposal["statement"] = serde_json::json!(requirement.statement);
        } else if let Some(entity) = store.graph.entities.get(&id) {
            proposal["name"] = serde_json::json!(entity.name);
        }
    }
    serde_json::to_string_pretty(&value).ok()
}

// An optional part of a line, in its brackets.
fn part(text: &Option<String>, open: &str, close: &str) -> String {
    let text = text.as_ref();
    text.map_or(String::new(), |t| format!(" {open}{t}{close}"))
}

pub(crate) fn edge_text(e: &ReqEdge) -> String {
    let (kind, count) = (part(&e.rel_type, "(", ")"), part(&e.cardinality, "", ""));
    format!("{} → {}{kind}{count}", e.a, e.b)
}

pub(crate) fn transition_text(t: &Transition) -> String {
    let (trigger, guard) = (part(&t.trigger, "(", ")"), part(&t.guard, "[", "]"));
    format!("{} {} → {}{trigger}{guard}", t.subject, t.from, t.to)
}

fn first_line(s: &str) -> String {
    crate::llm::truncate(s.lines().next().unwrap_or(""), 160)
}

impl LoadedSet {
    pub fn new(budget: usize) -> LoadedSet {
        let budget = budget.max(400);
        LoadedSet {
            items: Vec::new(),
            budget,
            high_water: (budget as f64 * crate::limits::LOADED_HIGH_WATER) as usize,
            last_referenced: BTreeMap::new(),
            round: 0,
            initial_pack: Vec::new(),
            deferred: Vec::new(),
            prev_docs: None,
        }
    }

    pub fn used(&self) -> usize {
        self.items.iter().map(|i| i.chars).sum()
    }

    // Whether the set (plus the chars the caller already spent on skills) is past the
    // high-water mark, where load and expand refuse until something unloads.
    pub fn over_high_water(&self, extra_chars: usize) -> bool {
        self.used() + extra_chars > self.high_water
    }

    pub fn contains(&self, target: &str) -> bool {
        self.items.iter().any(|i| i.target == target)
    }

    pub fn next_round(&mut self) {
        self.round += 1;
    }

    pub fn note_reference(&mut self, target: &str) {
        let round = self.round;
        self.last_referenced.insert(target.to_string(), round);
    }

    pub fn open_handles(&self) -> Vec<String> {
        self.items
            .iter()
            .flat_map(|i| i.handles.iter().map(|h| h.handle.clone()))
            .collect()
    }

    // The unload candidates: least recently referenced first, skipping targets an
    // open goal names. Mirrors docs/compiler/context.md#policy.
    pub fn unload_candidates(&self, pinned: &BTreeSet<String>) -> Vec<String> {
        let mut c: Vec<(&LoadedItem, u32)> = self
            .items
            .iter()
            .filter(|i| !pinned.contains(&i.target))
            .map(|i| (i, self.last_referenced.get(&i.target).copied().unwrap_or(0)))
            .filter(|(_, last)| self.round.saturating_sub(*last) >= 6)
            .collect();
        c.sort_by_key(|(i, last)| (*last, i.target.clone()));
        c.into_iter().map(|(i, _)| i.target.clone()).collect()
    }

    // Drop an item; its handles close and its budget frees.
    pub fn unload(&mut self, target: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.target != target);
        self.items.len() != before
    }

    fn resolved(&self, store: &Store, target: &str) -> String {
        store.resolve_id(target).to_string()
    }

    // Load a target at a depth: the target in full, its edges, each neighbor as a
    // stub, neighbors' neighbors as counts. depth 2 loads the neighbors in full too.
    // Mirrors docs/compiler/context.md#policy.
    pub fn load(&mut self, store: &Store, target: &str, depth: u32) -> Result<String, String> {
        let id = self.resolved(store, target);
        let remaining = self.budget.saturating_sub(self.used()).max(400);
        let (text, item) = self.render_full(store, &id, remaining)?;
        self.items.retain(|i| i.target != item.target);
        self.items.push(item);
        self.note_reference(&id);
        let mut out = text;
        if depth >= 2 {
            let neighbors = self.neighbor_ids(store, &id);
            for n in neighbors {
                if self.contains(&n) || self.used() >= self.high_water {
                    continue;
                }
                let remaining = self.budget.saturating_sub(self.used()).max(400);
                if let Ok((t, item)) = self.render_full(store, &n, remaining) {
                    self.items.push(item);
                    out.push('\n');
                    out.push_str(&t);
                }
            }
        }
        Ok(out)
    }

    // A read's subject joins the set as a stub.
    pub fn load_stub(&mut self, store: &Store, target: &str) {
        let id = self.resolved(store, target);
        if self.contains(&id) {
            return;
        }
        let Some(line) = self.stub_line(store, &id) else {
            return;
        };
        let chars = chars(&line);
        self.items.push(LoadedItem {
            target: id.clone(),
            what: "stub".into(),
            summary: line,
            chars,
            handles: vec![Handle {
                handle: format!("h:{}", id),
                description: "the stub's whole neighborhood".into(),
                size: 400,
            }],
        });
    }

    // Load the frontier behind a handle. A closed or unknown handle errors naming the
    // open ones. Mirrors docs/compiler/context.md#expansion-handles.
    pub fn expand(&mut self, store: &Store, handle: &str) -> Result<String, String> {
        let (target, axis, start) = parse_handle(handle)?;
        // A stub's handle is its node id: any node a pack named as a stub is
        // loadable, registered or not. Mirrors docs/compiler/context.md#the-loaded-set.
        let stub_of_node = axis.is_empty()
            && (store.graph.entities.contains_key(&target)
                || store.graph.requirements.contains_key(&target)
                || store.graph.criteria.contains_key(&target)
                || store.graph.views.contains_key(&target));
        // An axis handle is open only while its item still carries it: an expansion
        // replaces its handle with the continuation, so a consumed handle is closed
        // and never charges the budget twice. Mirrors docs/compiler/context.md#expansion-handles.
        let parsed = (target.clone(), axis.clone(), start);
        let open = |i: &LoadedItem| {
            i.handles.iter().any(|h| {
                h.handle == handle || parse_handle(&h.handle).ok().as_ref() == Some(&parsed)
            })
        };
        let known = if axis.is_empty() {
            stub_of_node || self.items.iter().any(|i| i.target == target || open(i))
        } else {
            self.items.iter().any(open)
        };
        if !known {
            let open = self.open_handles();
            return Err(format!(
                "unknown or closed handle `{}`; open handles: {}",
                handle,
                if open.is_empty() {
                    "(none)".to_string()
                } else {
                    open.join(", ")
                }
            ));
        }
        if axis.is_empty() {
            // A stub's whole neighborhood: promote the stub to a full load.
            let text = self.load(store, &target, 1)?;
            return Ok(text);
        }
        self.note_reference(&target);
        // In a full set an item makes room for its own next part.
        // Mirrors docs/compiler/context.md#policy.
        if self.over_high_water(0) {
            if let Some(item) = self.items.iter_mut().find(|i| i.target == target) {
                item.chars = 0;
            }
        }
        let remaining = self.budget.saturating_sub(self.used()).max(400);
        if axis == "body" {
            let raw = if let Some(text) = alignment_text(store, &target) {
                text
            } else {
                let (doc, sec) = split_section_ref(&target)
                    .ok_or_else(|| format!("bad body handle `{}`", handle))?;
                let raw = store
                    .docs
                    .get(&doc)
                    .and_then(|d| d.sections.get(&sec))
                    .map(|s| s.raw.clone())
                    .ok_or_else(|| format!("unknown section {}", target))?;
                raw
            };
            let chunk: String = raw
                .chars()
                .skip(start)
                .take(remaining.saturating_sub(200))
                .collect();
            let total = chars(&raw);
            let consumed = (start + chars(&chunk)).min(total);
            let mut out = format!("## Expansion of {} (body)\n{}", target, chunk);
            let mut handles = Vec::new();
            if consumed < total {
                handles.push(Handle {
                    handle: format!("h:{}:body:{}", target, consumed),
                    description: format!("{} more chars", total - consumed),
                    size: total - consumed,
                });
                out.push_str(&format!("\n[h:{}:body:{}]", target, consumed));
            }
            self.absorb_expansion(&target, chars(&chunk), &axis, handles);
            return Ok(out);
        }
        let items = self.axis_items(store, &target, &axis)?;
        let mut out = format!("## Expansion of {} ({})\n", target, axis);
        let mut used = chars(&out);
        let mut cut: Option<(usize, usize)> = None;
        for (i, line) in items.iter().enumerate().skip(start) {
            if used + chars(line) + 1 > remaining {
                let size: usize = items[i..].iter().map(|s| chars(s) + 1).sum();
                cut = Some((i, size));
                break;
            }
            out.push_str(line);
            out.push('\n');
            used += chars(line) + 1;
        }
        let mut handles = Vec::new();
        if let Some((i, size)) = cut {
            let h = format!("h:{}:{}:{}", target, axis, i);
            out.push_str(&format!("[{} more: {}]", items.len() - i, h));
            handles.push(Handle {
                handle: h,
                description: format!("{} more {}", items.len() - i, axis),
                size,
            });
        }
        self.absorb_expansion(&target, chars(&out), &axis, handles);
        Ok(out)
    }

    // Record what an expansion added: the chars count against the item, the axis
    // handle is replaced by the continuation (or closed).
    fn absorb_expansion(&mut self, target: &str, chars: usize, axis: &str, handles: Vec<Handle>) {
        if let Some(item) = self.items.iter_mut().find(|i| i.target == target) {
            item.chars += chars;
            item.handles.retain(|h| {
                parse_handle(&h.handle)
                    .map(|(_, a, _)| a != axis)
                    .unwrap_or(true)
            });
            item.handles.extend(handles);
        }
    }

    fn neighbor_ids(&self, store: &Store, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(scope) = crate::board::scope_target(id) {
            return crate::board::scope_root(store, scope);
        }
        if let Some(c) = store.graph.criteria.get(id) {
            out.push(c.requirement.clone());
            out.extend(c.entities.iter().cloned());
        }
        if let Some(e) = store.graph.entities.get(id) {
            if let Some(p) = &e.parent {
                out.push(p.clone());
            }
            for rid in store.requirements_referencing(id) {
                if let Some(r) = store.graph.requirements.get(&rid) {
                    for other in &r.entities {
                        let other = store.resolve_id(other).to_string();
                        if other != id && !out.contains(&other) {
                            out.push(other);
                        }
                    }
                }
            }
        }
        if let Some(r) = store.graph.requirements.get(id) {
            for e in &r.entities {
                let e = store.resolve_id(e).to_string();
                if !out.contains(&e) {
                    out.push(e);
                }
            }
        }
        out
    }

    // The list an axis names, one rendered line per item.
    fn axis_items(&self, store: &Store, target: &str, axis: &str) -> Result<Vec<String>, String> {
        if let Some(scope) = crate::board::scope_target(target) {
            return Ok(match axis {
                "children" => crate::board::scope_root(store, scope)
                    .iter()
                    .filter_map(|id| self.stub_line(store, id))
                    .collect(),
                _ => return Err(format!("axis `{}` does not apply to a scope root", axis)),
            });
        }
        if let Some((doc, sec)) = split_section_ref(target) {
            return Ok(match axis {
                "children" => store
                    .docs
                    .get(&doc)
                    .map(|rec| {
                        rec.sections
                            .iter()
                            .filter(|(_, c)| c.parent.as_deref() == Some(sec.as_str()))
                            .map(|(r, c)| format!("- {}#{} ({})", doc, r, c.title))
                            .collect()
                    })
                    .unwrap_or_default(),
                "mentions" => store
                    .graph
                    .entities
                    .iter()
                    .filter(|(_, e)| e.mentions.iter().any(|m| m.doc == doc && m.section == sec))
                    .filter_map(|(id, _)| self.stub_line(store, id))
                    .collect(),
                "requirements" => store
                    .graph
                    .requirements
                    .iter()
                    .filter(|(_, r)| r.anchored_at(&doc, &sec))
                    .map(|(rid, r)| format!("- {}: {}", rid, r.statement))
                    .collect(),
                "parents" => {
                    let mut chain = Vec::new();
                    let mut cur = store
                        .docs
                        .get(&doc)
                        .and_then(|rec| rec.sections.get(&sec))
                        .and_then(|s| s.parent.clone());
                    while let Some(p) = cur {
                        let title = store
                            .docs
                            .get(&doc)
                            .and_then(|rec| rec.sections.get(&p))
                            .map(|s| s.title.clone())
                            .unwrap_or_default();
                        chain.push(format!("- {}#{} ({})", doc, p, title));
                        cur = store
                            .docs
                            .get(&doc)
                            .and_then(|rec| rec.sections.get(&p))
                            .and_then(|s| s.parent.clone());
                    }
                    chain
                }
                _ => return Err(format!("axis `{}` does not apply to a section", axis)),
            });
        }
        if let Some(e) = store.graph.entities.get(target) {
            return Ok(match axis {
                "parents" => {
                    let mut chain = Vec::new();
                    let mut cur = e.parent.clone();
                    while let Some(p) = cur {
                        chain.push(
                            self.stub_line(store, &p)
                                .unwrap_or_else(|| format!("- {}", p)),
                        );
                        cur = store.graph.entities.get(&p).and_then(|x| x.parent.clone());
                    }
                    chain
                }
                "children" => store
                    .graph
                    .entities
                    .iter()
                    .filter(|(_, c)| c.parent.as_deref() == Some(target))
                    .filter_map(|(id, _)| self.stub_line(store, id))
                    .collect(),
                "mentions" => mention_lines(e),
                "requirements" => {
                    let mut v = store.requirements_referencing(target);
                    v.sort();
                    v.iter()
                        .filter_map(|rid| {
                            store
                                .graph
                                .requirements
                                .get(rid)
                                .map(|r| format!("- {}: {}", rid, r.statement))
                        })
                        .collect()
                }
                "related" => related_lines(store, target),
                "members" => store
                    .graph
                    .views
                    .iter()
                    .filter(|(_, v)| v.members.iter().any(|m| store.resolve_id(m) == target))
                    .map(|(vid, v)| format!("- {} ({})", vid, v.title))
                    .collect(),
                _ => return Err(format!("axis `{}` does not apply to an entity", axis)),
            });
        }
        if let Some(r) = store.graph.requirements.get(target) {
            return Ok(match axis {
                "requirements" | "related" => r
                    .entities
                    .iter()
                    .filter_map(|e| self.stub_line(store, store.resolve_id(e)))
                    .collect(),
                "members" => store
                    .graph
                    .views
                    .iter()
                    .filter(|(_, v)| v.members.iter().any(|m| m == target))
                    .map(|(vid, v)| format!("- {} ({})", vid, v.title))
                    .collect(),
                _ => return Err(format!("axis `{}` does not apply to a requirement", axis)),
            });
        }
        if let Some(v) = store.graph.views.get(target) {
            return Ok(match axis {
                "members" => v
                    .members
                    .iter()
                    .filter_map(|m| self.stub_line(store, store.resolve_id(m)))
                    .collect(),
                "edges" => view_edge_lines(store, v),
                _ => return Err(format!("axis `{}` does not apply to a view", axis)),
            });
        }
        Err(format!("unknown target `{}`", target))
    }

    // One line per policy: name, one definition line, the stereotype, its own edge
    // count. Mirrors docs/compiler/context.md#policy.
    pub fn stub_line(&self, store: &Store, id: &str) -> Option<String> {
        if let Some(doc) = id.strip_prefix("alignment:") {
            let block = store
                .status
                .alignment
                .iter()
                .find(|block| block.doc == doc)?;
            return Some(format!(
                "- {} ({} proposals, {} section changes)",
                id,
                block.proposals.len(),
                block.changes.len()
            ));
        }
        if let Some(scope) = crate::board::scope_target(id) {
            let n = crate::board::scope_root(store, scope).len();
            if n == 0 {
                return None;
            }
            return Some(format!(
                "- {} (top level of scope {}, {} entities) [h:{}]",
                id, scope, n, id
            ));
        }
        if let Some(e) = store.graph.entities.get(id) {
            let edges = store
                .graph
                .relationships
                .values()
                .filter(|r| r.members.contains(&id.to_string()))
                .count();
            let st = e
                .stereotype
                .as_ref()
                .map(|s| format!(" «{}»", s))
                .unwrap_or_default();
            return Some(format!(
                "- {} ({}){} {} ({} edges) [h:{}]",
                id,
                e.name,
                st,
                first_line(e.definition.as_deref().unwrap_or("(no definition yet)")),
                edges,
                id
            ));
        }
        if let Some(r) = store.graph.requirements.get(id) {
            return Some(format!(
                "- {}: {} ({})",
                id,
                crate::llm::truncate(&r.statement, 160),
                r.entities.join(", ")
            ));
        }
        if let Some(c) = store.graph.criteria.get(id) {
            return Some(format!(
                "- {}: {} (criterion for {})",
                id,
                crate::llm::truncate(&c.statement, 160),
                c.requirement
            ));
        }
        if let Some(v) = store.graph.views.get(id) {
            return Some(format!(
                "- {} ({}, {}, {} members)",
                id,
                v.title,
                v.kind,
                v.members.len()
            ));
        }
        if let Some((doc, sec)) = split_section_ref(id) {
            let rec = store.docs.get(&doc)?;
            let s = rec.sections.get(&sec)?;
            let cov = rec
                .coverage
                .get(&sec)
                .map(|c| c.state.clone())
                .unwrap_or_else(|| "unprocessed".into());
            return Some(format!("- {} ({}) [coverage: {}]", id, s.title, cov));
        }
        if let Some(d) = store.graph.diagnostics.get(id) {
            return Some(format!(
                "- {} [{}] {}: {}",
                id,
                d.severity,
                d.rule,
                crate::llm::truncate(&d.message, 120)
            ));
        }
        None
    }

    // Render one target in full under a character budget, with the handles for what was cut.
    fn render_full(
        &mut self,
        store: &Store,
        id: &str,
        budget: usize,
    ) -> Result<(String, LoadedItem), String> {
        let mut b = Builder::new(budget);
        let (what, summary) = if let Some(raw) = alignment_text(store, id) {
            b.push(&format!("## {}", id));
            let room = b.budget.saturating_sub(b.used + 150);
            // Emit the raw prefix, not a display truncation marker, so body
            // expansion resumes at the exact character boundary.
            let total = chars(&raw);
            let consumed = total.min(room);
            let prefix: String = raw.chars().take(consumed).collect();
            b.push(&prefix);
            if consumed < total {
                let handle = format!("h:{}:body:{}", id, consumed);
                b.push(&format!("[remaining alignment evidence: {}]", handle));
                b.handles.push(Handle {
                    handle,
                    description: "remaining alignment evidence".into(),
                    size: total - consumed,
                });
            }
            (
                "full".into(),
                self.stub_line(store, id)
                    .unwrap_or_default()
                    .trim_start_matches("- ")
                    .to_string(),
            )
        } else if let Some(scope) = crate::board::scope_target(id) {
            let n = self.render_scope_root(store, scope, &mut b)?;
            (
                "full".to_string(),
                format!("top level: {} entities as stubs", n),
            )
        } else if let Some(e) = store.graph.entities.get(id) {
            self.render_entity(store, id, e, &mut b);
            let reqs = store.requirements_referencing(id).len();
            let parent = e
                .parent
                .as_ref()
                .map(|p| format!(", parent {}", p))
                .unwrap_or_default();
            (
                "full".to_string(),
                format!("full: {} requirements{}", reqs, parent),
            )
        } else if let Some(r) = store.graph.requirements.get(id) {
            self.render_requirement(store, id, r, &mut b);
            let src = match r.sources.first() {
                Some(s) => format!("source {}#{}", s.doc, s.section),
                None => "derived".to_string(),
            };
            (
                "full".to_string(),
                // The statement rides the condensed line: a requirement is one
                // sentence by construction, and a metadata-only line defeats the
                // point of keeping it loaded.
                format!(
                    "full: \"{}\" ({})",
                    crate::llm::truncate(&r.statement, 100),
                    src
                ),
            )
        } else if let Some(c) = store.graph.criteria.get(id) {
            b.push(&format!("## Criterion {}", id));
            b.push(&serde_json::to_string_pretty(c).unwrap_or_default());
            if let Some(line) = self.stub_line(store, &c.requirement) {
                b.push(&line);
            }
            for entity in &c.entities {
                if let Some(line) = self.stub_line(store, entity) {
                    b.push(&line);
                }
            }
            (
                "full".to_string(),
                format!("criterion for {}", c.requirement),
            )
        } else if let Some(v) = store.graph.views.get(id) {
            let shown = self.render_view(store, id, v, &mut b);
            (
                "full".to_string(),
                format!(
                    "{} of {} members shown ({})",
                    shown,
                    v.members.len(),
                    v.kind
                ),
            )
        } else if let Some(d) = store.graph.diagnostics.get(id) {
            b.push(&format!(
                "## Diagnostic {} ({}, {})",
                id, d.rule, d.severity
            ));
            b.push(&format!("message: {}", d.message));
            for s in &d.subjects {
                if let Some(line) = self.stub_line(store, s) {
                    b.push(&line);
                }
            }
            ("full".to_string(), format!("full: {}", d.rule))
        } else if let Some((doc, sec)) = split_section_ref(id) {
            self.render_section(store, &doc, &sec, &mut b)?;
            ("section body".to_string(), "section body".to_string())
        } else if store.docs.contains_key(id) {
            let root = store
                .docs
                .get(id)
                .and_then(|d| {
                    d.sections
                        .iter()
                        .find(|(_, s)| s.kind == "root")
                        .or_else(|| d.sections.get_key_value("/"))
                        .map(|(r, _)| r.clone())
                })
                .ok_or_else(|| format!("document {} has no root section", id))?;
            self.render_section(store, id, &root, &mut b)?;
            ("section body".to_string(), "document root".to_string())
        } else {
            return Err(unknown_target(store, id));
        };
        let pack = b.finish();
        let chars = chars(&pack.pack);
        Ok((
            pack.pack,
            LoadedItem {
                target: id.to_string(),
                what,
                summary,
                chars,
                handles: pack.handles,
            },
        ))
    }

    // The top level of a scope: its parentless entities as stubs, then the level's
    // views. Returns the level's size. Mirrors docs/compiler/concepts/levels.md#the-scope-root.
    fn render_scope_root(
        &self,
        store: &Store,
        scope: &str,
        b: &mut Builder,
    ) -> Result<usize, String> {
        let target = format!("{}{}", crate::board::SCOPE_TARGET_PREFIX, scope);
        let members = crate::board::scope_root(store, scope);
        if members.is_empty() {
            return Err(format!(
                "unknown scope `{}`; scope:<scope> names the parentless entities of a scope",
                scope
            ));
        }
        b.push(&format!(
            "## {} (top level of scope {})  full",
            target, scope
        ));
        b.push(&format!("members ({}):", members.len()));
        // Each member with the document it is mentioned in most, and the
        // relationships among the members, so a fan-out over the level needs no
        // per-member reads. Mirrors docs/compiler/context.md#rendering.
        let lines: Vec<String> = members
            .iter()
            .filter_map(|id| {
                let line = self.stub_line(store, id)?;
                Some(match crate::goals::dominant_document(store, id) {
                    Some(doc) => format!("{} [doc {}]", line, doc),
                    None => line,
                })
            })
            .collect();
        b.push_items(&target, "children", &lines);
        let edges = edge_lines_among(store, &members);
        if !edges.is_empty() {
            b.push(&format!("relationships among members ({}):", edges.len()));
            b.push_items(&target, "edges", &edges);
        }
        let views: Vec<String> = store
            .graph
            .views
            .keys()
            .filter(|vid| vid.ends_with(&format!("/{}", scope)))
            .cloned()
            .collect();
        if !views.is_empty() {
            b.push(&format!("views: {}", views.join(", ")));
        }
        Ok(members.len())
    }

    fn render_entity(&self, store: &Store, id: &str, e: &crate::model::Entity, b: &mut Builder) {
        let available = crate::diagrams::references(store, id);
        b.push(&format!(
            "diagrams ({}): {}",
            available.len(),
            serde_json::to_string(&available.iter().take(8).collect::<Vec<_>>())
                .unwrap_or_default()
        ));
        if available.len() > 8 {
            b.push(&format!(
                "More diagram references: list_views entity={} offset=8",
                id
            ));
        }
        self.render_head(store, id, e, "full", b);
        let mentions = mention_lines(e);
        if !mentions.is_empty() {
            b.push("mentions:");
            b.push_items(id, "mentions", &mentions);
        }
        let mut rids = store.requirements_referencing(id);
        rids.sort();
        if !rids.is_empty() {
            b.push(&format!("requirements ({}):", rids.len()));
            let lines: Vec<String> = rids
                .iter()
                .filter_map(|rid| {
                    store.graph.requirements.get(rid).map(|r| {
                        let mut s = format!("- {}: {}", rid, r.statement);
                        if let Some(t) = &r.transition {
                            s.push_str(&format!(
                                "\n  transition: {} → {}{}",
                                t.from,
                                t.to,
                                t.trigger
                                    .as_ref()
                                    .map(|x| format!(" ({})", x))
                                    .unwrap_or_default()
                            ));
                        }

                        s
                    })
                })
                .collect();
            b.push_items(id, "requirements", &lines);
        }
        let related = related_lines(store, id);
        if !related.is_empty() {
            b.push("related:");
            b.push_items(id, "related", &related);
        }
        let views: Vec<String> = store
            .graph
            .views
            .iter()
            .filter(|(_, v)| v.members.iter().any(|m| store.resolve_id(m) == id))
            .map(|(vid, _)| vid.clone())
            .collect();
        if !views.is_empty() {
            b.push(&format!("views: {}", views.join(", ")));
        }
        let slug = crate::ids::entity_slug(id);
        if let Some(sm) = store.graph.state_machines.get(&format!("sm:{}", slug)) {
            b.push(&format!(
                "state machine sm:{}: {} states, {} transitions",
                slug,
                sm.states.len(),
                sm.transitions.len()
            ));
        }
        // Neighbors as stubs; their own neighborhoods sit behind their handles.
        let neighbors = self.neighbor_ids(store, id);
        if !neighbors.is_empty() {
            b.push("\nneighbors:");
            let lines: Vec<String> = neighbors
                .iter()
                .filter(|n| !self.contains(n))
                .filter_map(|n| self.stub_line(store, n))
                .collect();
            b.push_items(id, "children", &lines);
        }
    }

    // What an entity says about itself: its name, place, definition, and attributes.
    fn render_head(
        &self,
        store: &Store,
        id: &str,
        e: &crate::model::Entity,
        what: &str,
        b: &mut Builder,
    ) {
        let st = e
            .stereotype
            .as_ref()
            .map(|s| format!("  «{}»", s))
            .unwrap_or_default();
        b.push(&format!("## {} ({}){}  {}", id, e.name, st, what));
        let mut head = Vec::new();
        if e.scope != "public" {
            head.push(format!("scope: {}", e.scope));
        }
        if let Some(p) = &e.parent {
            let pname = store
                .graph
                .entities
                .get(p)
                .map(|x| x.name.clone())
                .unwrap_or_default();
            head.push(format!("parent: {} ({})", p, pname));
        }
        if !head.is_empty() {
            b.push(&head.join("   "));
        }
        if let Some(d) = &e.definition {
            b.push(&format!("definition: {}", d));
        }
        if !e.aliases.is_empty() {
            b.push(&format!("aliases: {}", e.aliases.join(", ")));
        }
        if !e.attributes.is_empty() {
            b.push(&format!(
                "attributes: {}",
                e.attributes
                    .iter()
                    .map(|a| {
                        let mut s = a.name.clone();
                        if let Some(t) = &a.r#type {
                            s.push_str(&format!(": {}", t));
                        }
                        if let Some(v) = &a.value {
                            s.push_str(&format!(" = {}", v));
                        }
                        s
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !e.limits.is_empty() {
            b.push(&format!(
                "limits: {}",
                e.limits
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, v.value))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }

    // An entity as a review sees it: what it says about itself, and handles for the rest.
    // Its statements stand in the list of the batch.
    fn render_card(&self, store: &Store, id: &str, e: &crate::model::Entity) -> ContextPack {
        let mut b = Builder::new(self.budget.saturating_sub(self.used()));
        self.render_head(store, id, e, "card", &mut b);
        for (axis, most) in [
            ("children", crate::limits::CARD_CHILDREN),
            ("mentions", crate::limits::CARD_MENTIONS),
            ("related", 0),
        ] {
            let lines = self.axis_items(store, id, axis).unwrap_or_default();
            if !lines.is_empty() {
                b.push(&format!("{} ({}):", axis, lines.len()));
                b.push_first(id, axis, &lines, axis, most);
            }
        }
        b.finish()
    }

    // The entities that a batch reviews: a card each, and the one list of their statements.
    // The list is the work itself and takes nothing of the budget.
    // Mirrors docs/compiler/goals/review-entity.md#what-the-model-sees.
    pub(crate) fn load_reviews(&mut self, store: &Store, entities: &[String]) {
        for id in entities {
            let Some(e) = store.graph.entities.get(id) else {
                continue;
            };
            let card = self.render_card(store, id, e);
            let parent = (e.parent.as_ref())
                .map(|p| format!(", parent {}", p))
                .unwrap_or_default();
            let statements = store.requirements_referencing(id).len();
            self.items.retain(|i| i.target != *id);
            self.items.push(LoadedItem {
                target: id.clone(),
                what: "card".into(),
                summary: format!("card, {} statements{}", statements, parent),
                chars: chars(&card.pack),
                handles: card.handles,
            });
            self.note_reference(id);
            self.initial_pack.push(card.pack);
        }
        let list = crate::goals::review_list(store, entities);
        if list.statements.is_empty() {
            return;
        }
        let several = entities.len() > 1;
        let on = match entities {
            [one] => one.clone(),
            _ => BLOCKS.fill(
                "statements-entities",
                &[("count", &entities.len().to_string())],
            ),
        };
        let mut notes = String::new();
        if several {
            notes.push_str(BLOCKS.get("statements-several"));
        }
        if list.later > 0 {
            let count = list.later.to_string();
            notes.push_str(&BLOCKS.fill("statements-later", &[("count", &count)]));
        }
        let (shown, all) = (list.statements.len().to_string(), list.all.to_string());
        let mut text = BLOCKS.fill(
            "statements",
            &[
                ("shown", &shown),
                ("all", &all),
                ("entities", &on),
                ("notes", &notes),
            ],
        );
        for s in &list.statements {
            let on: &[String] = if several { &s.on } else { &[] };
            let mark = if s.unread { '*' } else { '-' };
            text.push_str(&format!(
                "\n{} {}",
                mark,
                crate::goals::listed_line(store, &s.id, on)
            ));
        }
        self.items.push(LoadedItem {
            target: "statements".into(),
            what: "list".into(),
            summary: BLOCKS.fill(
                "statements-item",
                &[
                    ("shown", &shown),
                    ("all", &all),
                    ("entities", &on),
                    ("chars", &fmt_k(chars(&text))),
                ],
            ),
            chars: 0,
            handles: Vec::new(),
        });
        self.initial_pack.push(text);
    }

    fn render_requirement(
        &self,
        store: &Store,
        id: &str,
        r: &crate::model::Requirement,
        b: &mut Builder,
    ) {
        b.push(&format!("## {}  full", id));
        b.push(&format!("statement: {}", r.statement));
        for src in &r.sources {
            b.push(&format!(
                "source: {}#{} \"{}\"",
                src.doc,
                src.section,
                crate::llm::truncate(&src.quote, 200)
            ));
        }
        if r.sources.is_empty() {
            b.push(&format!(
                "provenance: {}",
                crate::session::provenance_line(r)
            ));
        }
        if let Some(t) = &r.transition {
            b.push(&format!("transition: {}", transition_text(t)));
        }
        // The requirement's criteria, one line each (docs/compiler/model/criterion.md).
        let crits = store.criteria_of(id);
        if !crits.is_empty() {
            for cid in &crits {
                if let Some(c) = store.graph.criteria.get(cid) {
                    let where_ = match &c.source {
                        Some(s) => format!("{}#{}", s.doc, s.section),
                        None => "proposed".to_string(),
                    };
                    b.push(&format!(
                        "criterion {} [{}] {} ({})",
                        cid,
                        c.kind,
                        crate::llm::truncate(&c.statement, 160),
                        where_
                    ));
                }
            }
        }

        if !r.edges.is_empty() {
            let edges: Vec<String> = r.edges.iter().map(edge_text).collect();
            b.push(&format!("edges: {}", edges.join("; ")));
        }
        let lines: Vec<String> = r
            .entities
            .iter()
            .filter_map(|e| self.stub_line(store, store.resolve_id(e)))
            .collect();
        if !lines.is_empty() {
            b.push("entities:");
            b.push_items(id, "requirements", &lines);
        }
        let views: Vec<String> = store
            .graph
            .views
            .iter()
            .filter(|(_, v)| v.members.iter().any(|m| m == id))
            .map(|(vid, _)| vid.clone())
            .collect();
        if !views.is_empty() {
            b.push(&format!("views: {}", views.join(", ")));
        }
    }

    // Renders the view; returns how many members were shown.
    fn render_view(
        &self,
        store: &Store,
        id: &str,
        v: &crate::model::View,
        b: &mut Builder,
    ) -> usize {
        b.push(&format!("## {} ({}, {})  full", id, v.title, v.kind));
        let mut shown = 0usize;
        let lines: Vec<String> = v
            .members
            .iter()
            .filter_map(|m| self.stub_line(store, store.resolve_id(m)))
            .collect();
        if !lines.is_empty() {
            b.push(&format!("members ({}):", v.members.len()));
            shown = b.push_items_counted(id, "members", &lines, "members unloaded");
        }
        if !v.excluded.is_empty() {
            b.push(&format!(
                "excluded: {}",
                v.excluded
                    .iter()
                    .map(|x| format!("{} ({})", x.id, x.note))
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
        if !v.collapse.is_empty() {
            b.push(&format!("collapse: {}", v.collapse.join(", ")));
        }
        if let Some(q) = &v.query {
            b.push(&format!(
                "query: scope {:?}, parent {:?}, stereotype {:?}",
                q.scope, q.parent, q.stereotype
            ));
        }
        let edges = view_edge_lines(store, v);
        if !edges.is_empty() {
            b.push(&format!("relationships among members ({}):", edges.len()));
            b.push_items(id, "edges", &edges);
        }
        shown
    }

    fn render_section(
        &mut self,
        store: &Store,
        doc: &str,
        sec: &str,
        b: &mut Builder,
    ) -> Result<(), String> {
        let rec = store
            .docs
            .get(doc)
            .ok_or_else(|| unknown_target(store, doc))?;
        let s = rec
            .sections
            .get(sec)
            .ok_or_else(|| unknown_section(store, doc, sec))?;
        let target = format!("{}#{}", doc, sec);
        b.push(&format!("## Section {} ({})", target, s.title));
        let cov = rec
            .coverage
            .get(sec)
            .map(|c| c.state.clone())
            .unwrap_or_else(|| "unprocessed".to_string());
        b.push(&format!("coverage: {}", cov));
        let children: Vec<String> = rec
            .sections
            .iter()
            .filter(|(_, c)| c.parent.as_deref() == Some(sec))
            .map(|(r, c)| format!("- {}#{} ({})", doc, r, c.title))
            .collect();
        if !children.is_empty() {
            b.push("children:");
            b.push_items(&target, "children", &children);
        }
        // A dirty section renders with the diff against its last reconciled body
        // marked. Mirrors docs/compiler/context.md#policy.
        let dirty = crate::goals::section_dirty_detail(store, doc, sec);
        let recorded = dirty.as_ref().and_then(crate::goals::dirty_detail_lines);
        let body = if let Some((added, removed)) = recorded {
            mark_recorded_diff(&s.raw, &added, &removed)
        } else if dirty.is_some() {
            match self.previous_body(store, doc, sec) {
                Some(prev) if prev != s.raw => mark_diff(&prev, &s.raw),
                Some(_) => s.raw.clone(),
                None => format!("(changed; previous body unavailable)\n{}", s.raw),
            }
        } else {
            s.raw.clone()
        };
        if !b.push(&body) {
            b.handles.push(Handle {
                handle: format!("h:{}:body:0", target),
                description: "full section body".to_string(),
                size: chars(&body),
            });
        }
        let reqs: Vec<String> = store
            .graph
            .requirements
            .iter()
            .filter(|(_, r)| r.anchored_at(doc, sec))
            .map(|(rid, r)| format!("- {}: {}", rid, r.statement))
            .collect();
        if !reqs.is_empty() {
            b.push("requirements sourced here:");
            b.push_items(&target, "requirements", &reqs);
        }
        let ents: Vec<String> = store
            .graph
            .entities
            .iter()
            .filter(|(_, e)| e.mentions.iter().any(|m| m.doc == doc && m.section == sec))
            .filter_map(|(id, _)| self.stub_line(store, id))
            .collect();
        if !ents.is_empty() {
            b.push("entities mentioned here:");
            b.push_items(&target, "mentions", &ents);
        }
        Ok(())
    }

    // The stored body before this session's sync, read once from disk.
    fn previous_body(&mut self, store: &Store, doc: &str, sec: &str) -> Option<String> {
        let read = self.prev_docs.get_or_insert_default();
        if !read.contains_key(doc) {
            let stored = match store.out.as_os_str().is_empty() {
                true => None,
                false => crate::store::stored_doc(&store.out, doc),
            };
            let sections = stored.map(|rec| rec.sections).unwrap_or_default();
            let bodies = sections.into_iter().map(|(r, s)| (r, s.raw)).collect();
            read.insert(doc.to_string(), bodies);
        }
        read.get(doc).and_then(|d| d.get(sec)).cloned()
    }

    // The status block. Mirrors docs/compiler/context.md#rendering.
    pub fn render_status(
        &self,
        skill_line: &str,
        skill_chars: usize,
        pinned: &BTreeSet<String>,
    ) -> String {
        let mut s = self.loaded_header(skill_chars);
        for i in &self.items {
            let handles: String = i
                .handles
                .iter()
                .map(|h| format!("  [{}: {}]", h.description, h.handle))
                .collect();
            s.push_str(&format!("- {}   {}{}\n", i.target, i.summary, handles));
        }
        self.push_deferred(&mut s);
        if !skill_line.is_empty() {
            s.push_str(skill_line);
            s.push('\n');
        }
        let candidates = self.unload_candidates(pinned);
        if !candidates.is_empty() {
            let c = &candidates[0];
            let last = self.last_referenced.get(c).copied().unwrap_or(0);
            s.push_str(&BLOCKS.fill(
                "loaded-unload",
                &[
                    ("target", c),
                    ("rounds", &self.round.saturating_sub(last).to_string()),
                ],
            ));
            s.push('\n');
        }
        s
    }

    // The condensed form: the header and the item lines alone.
    pub fn render_condensed(&self, skill_chars: usize) -> String {
        let mut s = self.loaded_header(skill_chars);
        for i in &self.items {
            s.push_str(&format!("- {}   {}\n", i.target, i.summary));
        }
        self.push_deferred(&mut s);
        s
    }

    fn push_deferred(&self, s: &mut String) {
        let left: Vec<&String> = self.deferred.iter().filter(|d| !self.contains(d)).collect();
        if !left.is_empty() {
            let ids = left
                .iter()
                .map(|d| d.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            s.push_str(&BLOCKS.fill("loaded-deferred", &[("ids", &ids)]));
            s.push('\n');
        }
    }

    // The status block's first line: what the loaded set uses of its budget.
    fn loaded_header(&self, skill_chars: usize) -> String {
        let skills = if skill_chars > 0 {
            BLOCKS.fill("loaded-skills", &[("chars", &fmt_k(skill_chars))])
        } else {
            String::new()
        };
        BLOCKS.fill(
            "loaded-header",
            &[
                ("used", &fmt_k(self.used())),
                ("budget", &fmt_k(self.budget)),
                ("skills", &skills),
            ],
        ) + "\n"
    }
}

// The sections that mention an entity, each with its quote.
fn mention_lines(e: &crate::model::Entity) -> Vec<String> {
    let line = |m: &crate::model::SourceRef| {
        let quote = crate::llm::truncate(&m.quote, 160);
        format!("- {}#{} \"{}\"", m.doc, m.section, quote)
    };
    e.mentions.iter().map(line).collect()
}

// The relationship lines of an entity: every contribution group, with the entity on
// the other end. Mirrors docs/compiler/context.md#axes.
fn related_lines(store: &Store, id: &str) -> Vec<String> {
    let mut out = Vec::new();
    for rel in store.graph.relationships.values() {
        if !rel.members.contains(&id.to_string()) {
            continue;
        }
        let other = rel
            .members
            .iter()
            .find(|m| m.as_str() != id)
            .cloned()
            .unwrap_or_else(|| id.to_string());
        let name = store
            .graph
            .entities
            .get(&other)
            .map(|e| e.name.clone())
            .unwrap_or_default();
        for c in &rel.contributions {
            out.push(format!(
                "- {} ({}): {}{} ({} requirement(s))",
                other,
                name,
                c.r#type,
                c.cardinality
                    .as_ref()
                    .map(|x| format!(" {}", x))
                    .unwrap_or_default(),
                c.requirements.len()
            ));
        }
    }
    out.sort();
    out.dedup();
    out
}

// The arrows among a view's members, one line per contribution group.
fn view_edge_lines(store: &Store, v: &crate::model::View) -> Vec<String> {
    edge_lines_among(store, &v.members)
}

// One line per relationship contribution whose both ends are among the ids: the
// relationships a level's members have with each other.
fn edge_lines_among(store: &Store, ids: &[String]) -> Vec<String> {
    let members: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for rel in store.graph.relationships.values() {
        if !rel.members.iter().all(|m| members.contains(m.as_str())) {
            continue;
        }
        for c in &rel.contributions {
            out.push(format!(
                "- {} → {} ({}, {})",
                c.a,
                c.b,
                c.r#type,
                c.requirements.len()
            ));
        }
    }
    out.sort();
    out.dedup();
    out
}

// The body with the diff its records carry marked: each added line prefixed `+ `, the
// removed lines listed under it. Mirrors docs/compiler/context.md#policy.
fn mark_recorded_diff(cur: &str, added: &[String], removed: &[String]) -> String {
    let added: BTreeSet<&str> = added.iter().map(String::as_str).collect();
    let mut out = String::new();
    for l in cur.lines() {
        if added.contains(l.trim()) {
            out.push_str("+ ");
        }
        out.push_str(l);
        out.push('\n');
    }
    if !removed.is_empty() {
        out.push_str("removed since last reconcile:\n");
        for l in removed {
            out.push_str("- ");
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

// A crude line diff for a dirty section: lines the previous body lacked are marked
// `+`, lines it lost are listed under a `removed:` trailer.
fn mark_diff(prev: &str, cur: &str) -> String {
    let prev_lines: BTreeSet<&str> = prev.lines().collect();
    let cur_lines: BTreeSet<&str> = cur.lines().collect();
    let mut out = String::new();
    for l in cur.lines() {
        if prev_lines.contains(l) {
            out.push_str(l);
        } else {
            out.push_str("+ ");
            out.push_str(l);
        }
        out.push('\n');
    }
    let removed: Vec<&str> = prev
        .lines()
        .filter(|l| !l.trim().is_empty() && !cur_lines.contains(*l))
        .collect();
    if !removed.is_empty() {
        out.push_str("removed since last reconcile:\n");
        for l in removed {
            out.push_str("- ");
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

// `jazyk context <target>`: exactly what `load` renders, then the status block, with
// `--expand` following named handles first. Mirrors docs/frontends/cli.md#jazyk-context.
pub fn cli_context(
    store: &Store,
    target: &str,
    depth: u32,
    expands: &[String],
) -> Result<String, String> {
    let mut set = LoadedSet::new(crate::limits::CONTEXT_BUDGET);
    let mut out = if target.starts_with("h:") {
        // A handle needs its item loaded first.
        let (t, _, _) = parse_handle(target)?;
        set.load(store, &t, depth)?;
        set.expand(store, target)?
    } else {
        set.load(store, target, depth)?
    };
    for h in expands {
        out.push('\n');
        out.push_str(&set.expand(store, h)?);
    }
    out.push('\n');
    out.push_str(&set.render_status("", 0, &BTreeSet::new()));
    Ok(out)
}

// The context of one ledger package (bind, generate, verify): the target rendered
// through the loaded set, closed by the status block with its open handles.
// Mirrors docs/consumers/bind.md#the-bind-goal and docs/consumers/gen.md.
pub fn ledger_context(store: &Store, target: &str) -> String {
    let mut set = LoadedSet::new(crate::limits::CONTEXT_BUDGET);
    match set.load(store, target, 1) {
        Ok(text) => format!("{}\n{}", text, set.render_status("", 0, &BTreeSet::new())),
        Err(_) => String::new(),
    }
}

#[derive(Debug, Serialize)]
pub struct ContextPack {
    pub pack: String,
    pub handles: Vec<Handle>,
}

// Accumulates lines under a character budget; whatever does not fit becomes a handle.
struct Builder {
    budget: usize,
    text: String,
    // The characters in `text`, kept beside it so a fit check never recounts.
    used: usize,
    handles: Vec<Handle>,
}

impl Builder {
    fn new(budget: usize) -> Builder {
        Builder {
            budget: budget.max(400),
            text: String::new(),
            used: 0,
            handles: Vec::new(),
        }
    }
    fn fits(&self, s: &str) -> bool {
        self.used + chars(s) <= self.budget
    }
    fn push(&mut self, s: &str) -> bool {
        if !self.fits(s) {
            return false;
        }
        self.text.push_str(s);
        self.text.push('\n');
        self.used += chars(s) + 1;
        true
    }
    // Push a list of items under one axis; on overflow, emit a handle for the rest.
    fn push_items(&mut self, target: &str, axis: &str, items: &[String]) {
        self.push_items_counted(target, axis, items, axis);
    }
    // Same, reporting how many items landed and naming the cut in `what`'s words.
    fn push_items_counted(
        &mut self,
        target: &str,
        axis: &str,
        items: &[String],
        what: &str,
    ) -> usize {
        self.push_first(target, axis, items, what, usize::MAX)
    }
    // Same, for at most so many of them.
    fn push_first(
        &mut self,
        target: &str,
        axis: &str,
        items: &[String],
        what: &str,
        most: usize,
    ) -> usize {
        for (i, item) in items.iter().enumerate() {
            if i == most || !self.push(item) {
                let remaining = items.len() - i;
                let size: usize = items[i..].iter().map(|s| chars(s) + 1).sum();
                let handle = if i == 0 {
                    format!("h:{}:{}", target, axis)
                } else {
                    format!("h:{}:{}:{}", target, axis, i)
                };
                let note = format!("({} {} [{}])\n", remaining, what, handle);
                self.used += chars(&note);
                self.text.push_str(&note);
                self.handles.push(Handle {
                    handle,
                    description: format!("{} more {}", remaining, what),
                    size,
                });
                return i;
            }
        }
        items.len()
    }
    fn finish(self) -> ContextPack {
        ContextPack {
            pack: self.text,
            handles: self.handles,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use std::collections::BTreeMap;

    fn fixture() -> Store {
        let mut s = Store::default();
        let text = "# Shop\nintro\n\n## Cart\nThe Shopping Cart holds items.\n";
        s.docs.insert(
            "shop.md".into(),
            DocRecord {
                content_hash: hash_hex(text),
                sections: crate::md::parse_sections(text),
                coverage: BTreeMap::new(),
            },
        );
        s.graph.entities.insert(
            "ent:shopping-cart".into(),
            Entity {
                name: "Shopping Cart".into(),
                definition: Some("holds items a customer intends to buy".into()),
                mentions: vec![SourceRef {
                    doc: "shop.md".into(),
                    section: "/shop/cart".into(),
                    quote: "The Shopping Cart holds items.".into(),
                }],
                ..Default::default()
            },
        );
        s.graph.entities.insert(
            "ent:customer".into(),
            Entity {
                name: "Customer".into(),
                definition: Some("a person who buys".into()),
                ..Default::default()
            },
        );
        for i in 0..6 {
            s.graph.requirements.insert(
                format!("req:shop-{}", i + 1),
                Requirement {
                    statement: format!(
                        "When event {} happens, the system shall update the Shopping Cart.",
                        i + 1
                    ),
                    entities: vec!["ent:shopping-cart".into(), "ent:customer".into()],
                    edges: vec![],
                    sources: vec![SourceRef {
                        doc: "shop.md".into(),
                        section: "/shop/cart".into(),
                        quote: "holds items".into(),
                    }],
                    ..Default::default()
                },
            );
        }
        s
    }

    // The handle grammar parses from the right: axis names are a closed set, targets
    // carry colons of their own. Mirrors docs/compiler/context.md#expansion-handles.
    #[test]
    fn criterion_load_and_stub_handle_include_evidence_and_requirement() {
        let mut store = fixture();
        store.graph.criteria.insert(
            "crit:footer-3".into(),
            crate::model::Criterion {
                requirement: "req:footer".into(),
                statement: "The footer links to Smotana.".into(),
                given: Some("A visitor opens the landing page.".into()),
                then: Some("Smotana navigates to https://smotana.com.".into()),
                ..Default::default()
            },
        );
        store.graph.requirements.insert(
            "req:footer".into(),
            crate::model::Requirement {
                statement: "The footer shows the project credit.".into(),
                ..Default::default()
            },
        );
        let mut set = LoadedSet::new(24_000);
        assert!(set
            .stub_line(&store, "crit:footer-3")
            .unwrap()
            .contains("Smotana"));
        let text = set.load(&store, "crit:footer-3", 2).unwrap();
        assert!(text.contains("https://smotana.com"));
        assert!(text.contains("A visitor opens the landing page."));
        assert!(set.contains("req:footer"));
        set.unload("crit:footer-3");
        assert!(set
            .expand(&store, "h:crit:footer-3")
            .unwrap()
            .contains("Smotana"));
    }

    #[test]
    fn document_loading_and_errors_offer_real_sections_and_alignment_state() {
        let mut store = fixture();
        store.docs.insert(
            "guide.md".into(),
            crate::model::DocRecord {
                sections: crate::md::parse_sections(
                    "# Intro\n\nRead this article.\n\n## Setup\n\nInstall it.\n",
                ),
                ..Default::default()
            },
        );
        let mut set = LoadedSet::new(24_000);
        let error = set.load(&store, "guide.md#/", 1).unwrap_err();
        assert!(error.contains("guide.md#/intro"));
        assert!(error.contains("guide.md#/intro/setup"));
        assert!(set
            .load(&store, "guide.md", 1)
            .unwrap()
            .contains("Read this article."));
        let error = set.load(&store, "alignment:guide.md", 1).unwrap_err();
        assert!(error.contains("exists but has no pending alignment proposals"));
        store.docs.insert(
            "plain.md".into(),
            crate::model::DocRecord {
                sections: crate::md::parse_sections("Prose without a heading."),
                ..Default::default()
            },
        );
        assert!(set
            .load(&store, "plain.md", 1)
            .unwrap()
            .contains("Prose without a heading."));
        store
            .docs
            .get_mut("plain.md")
            .unwrap()
            .sections
            .get_mut("/")
            .unwrap()
            .kind = "blob".into();
        assert!(set.load(&store, "plain.md", 1).is_ok());
    }

    #[test]
    fn handle_grammar_parses_from_the_right() {
        assert_eq!(
            parse_handle("h:ent:shopping-cart:requirements").unwrap(),
            ("ent:shopping-cart".into(), "requirements".into(), 0)
        );
        assert_eq!(
            parse_handle("h:ent:shopping-cart:requirements:4").unwrap(),
            ("ent:shopping-cart".into(), "requirements".into(), 4)
        );
        assert_eq!(
            parse_handle("h:view:class/commerce:members").unwrap(),
            ("view:class/commerce".into(), "members".into(), 0)
        );
        assert_eq!(
            parse_handle("h:ent:customer").unwrap(),
            ("ent:customer".into(), "".into(), 0)
        );
        assert_eq!(
            parse_handle("h:shop.md#/shop/cart:body:120").unwrap(),
            ("shop.md#/shop/cart".into(), "body".into(), 120)
        );
        assert!(parse_handle("x:nope").is_err());
    }

    // A stub's handle is its node id: a neighbor named as a stub expands into a full
    // load whether or not the pack registered it. Mirrors docs/compiler/context.md#the-loaded-set.
    #[test]
    fn a_stub_handle_expands_any_node_the_pack_named() {
        let s = fixture();
        let mut set = LoadedSet::new(24_000);
        let text = set.load(&s, "ent:shopping-cart", 1).unwrap();
        assert!(text.contains("[h:ent:customer]"), "{}", text);
        let expansion = set.expand(&s, "h:ent:customer").unwrap();
        assert!(expansion.contains("## ent:customer"), "{}", expansion);
        let err = set.expand(&s, "h:ent:nobody").unwrap_err();
        assert!(err.contains("unknown or closed handle"), "{}", err);
    }

    // A load that exceeds the budget emits handles; expand pulls the frontier and the
    // continuation handle picks up where the slice ended; unload frees the budget.
    #[test]
    fn loaded_set_budget_handles_expand_and_unload() {
        let s = fixture();
        let mut set = LoadedSet::new(520);
        let text = set.load(&s, "ent:shopping-cart", 1).unwrap();
        assert!(text.contains("ent:shopping-cart"));
        let handles = set.open_handles();
        assert!(
            handles.iter().any(|h| h.contains("requirements")),
            "cut requirements into a handle: {:?}",
            handles
        );
        let h = handles
            .iter()
            .find(|h| h.contains("requirements"))
            .unwrap()
            .clone();
        // Short of the high-water mark nothing makes room.
        set.high_water = usize::MAX;
        let before = set.used();
        let expansion = set.expand(&s, &h).unwrap();
        assert!(expansion.contains("req:shop-"));
        assert!(
            set.used() > before,
            "an expansion counts against the budget"
        );
        assert!(set.unload("ent:shopping-cart"));
        assert_eq!(set.used(), 0, "unload frees the budget");
        assert!(set.open_handles().is_empty(), "handles close with the item");
        let err = set.expand(&s, &h).unwrap_err();
        assert!(err.contains("unknown or closed handle"), "{}", err);
    }

    // A consumed axis handle is closed: expanding it again errors and charges
    // nothing. Mirrors docs/compiler/context.md#expansion-handles.
    #[test]
    fn a_consumed_handle_is_closed_and_never_charges_twice() {
        let s = fixture();
        let mut set = LoadedSet::new(520);
        set.load(&s, "ent:shopping-cart", 1).unwrap();
        let h = set
            .open_handles()
            .into_iter()
            .find(|h| h.contains("requirements"))
            .unwrap();
        set.expand(&s, &h).unwrap();
        assert!(
            !set.open_handles().contains(&h),
            "the expansion closed its handle"
        );
        let used = set.used();
        let err = set.expand(&s, &h).unwrap_err();
        assert!(err.contains("unknown or closed handle"), "{}", err);
        assert_eq!(set.used(), used, "a refused expansion charges nothing");
    }

    // The budget counts characters, never bytes, for loads and body expansions alike.
    // Mirrors docs/compiler/context.md#policy.
    #[test]
    fn the_budget_counts_characters_not_bytes() {
        let mut s = fixture();
        let body = "\u{fc}".repeat(3000);
        let text = format!("# Shop\nintro\n\n## Cart\n{}\n", body);
        s.docs.get_mut("shop.md").unwrap().sections = crate::md::parse_sections(&text);
        let raw = s.docs["shop.md"].sections["/shop/cart"].raw.clone();
        let mut set = LoadedSet::new(1200);
        let loaded = set.load(&s, "shop.md#/shop/cart", 1).unwrap();
        assert_eq!(set.used(), chars(&loaded), "a load charges its characters");
        let h = set
            .open_handles()
            .into_iter()
            .find(|h| h.contains(":body:"))
            .expect("a long body leaves a body handle");
        let before = set.used();
        let expansion = set.expand(&s, &h).unwrap();
        let chunk = expansion.split_once('\n').unwrap().1;
        let chunk = chunk.split("\n[h:").next().unwrap();
        assert_eq!(
            set.used() - before,
            chars(chunk),
            "an expansion charges its characters"
        );
        let (_, _, start) = parse_handle(&h).unwrap();
        let next = set
            .items
            .iter()
            .flat_map(|i| &i.handles)
            .find(|x| x.handle.contains(":body:"))
            .expect("the body continues");
        let (_, _, resume) = parse_handle(&next.handle).unwrap();
        assert_eq!(resume, start + chars(chunk));
        assert_eq!(
            next.size,
            chars(&raw) - resume,
            "a handle's size is in characters"
        );
    }

    // `scope:<scope>` loads the scope's parentless entities as stubs, its children
    // handle expands to the same, and an unknown scope errors.
    // Mirrors docs/compiler/concepts/levels.md#the-scope-root.
    // Mirrors docs/compiler/context.md#the-loaded-set: the scope root pack names each
    // member's document and the relationships among the members, so a fan-out over
    // the level needs no per-member reads.
    #[test]
    fn the_scope_root_pack_carries_documents_and_relationships_among_members() {
        let mut s = Store::default();
        for (id, name) in [("ent:cart", "Cart"), ("ent:coupon", "Coupon")] {
            s.graph.entities.insert(
                id.into(),
                Entity {
                    name: name.into(),
                    mentions: vec![crate::model::SourceRef {
                        doc: "docs/checkout.md".into(),
                        section: "/checkout".into(),
                        quote: name.into(),
                    }],
                    ..Default::default()
                },
            );
        }
        s.graph.relationships.insert(
            "rel:cart~coupon".into(),
            crate::model::Relationship {
                members: vec!["ent:cart".into(), "ent:coupon".into()],
                contributions: vec![crate::model::Contribution {
                    a: "ent:coupon".into(),
                    b: "ent:cart".into(),
                    r#type: "dependency".into(),
                    cardinality: None,
                    requirements: vec!["req:checkout-3".into()],
                }],
            },
        );
        let mut set = LoadedSet::new(20_000);
        let text = set.load(&s, "scope:public", 1).unwrap();
        assert!(text.contains("[doc docs/checkout.md]"), "{}", text);
        assert!(
            text.contains("relationships among members (1):")
                && text.contains("- ent:coupon → ent:cart (dependency, 1)"),
            "{}",
            text
        );
    }

    #[test]
    fn loading_a_scope_root_renders_its_top_level_as_stubs() {
        let mut s = fixture();
        s.graph.entities.insert(
            "ent:line".into(),
            Entity {
                name: "Line".into(),
                parent: Some("ent:shopping-cart".into()),
                ..Default::default()
            },
        );
        s.graph.entities.insert(
            "ent:ledger".into(),
            Entity {
                name: "Ledger".into(),
                scope: "finance".into(),
                ..Default::default()
            },
        );
        let mut set = LoadedSet::new(20_000);
        let text = set.load(&s, "scope:public", 1).unwrap();
        assert!(
            text.starts_with("## scope:public (top level of scope public)  full"),
            "{}",
            text
        );
        assert!(text.contains("members (2):"), "{}", text);
        assert!(
            text.contains("- ent:shopping-cart (Shopping Cart)"),
            "{}",
            text
        );
        assert!(text.contains("- ent:customer (Customer)"), "{}", text);
        assert!(
            !text.contains("ent:line"),
            "a child is not top level: {}",
            text
        );
        assert!(
            !text.contains("ent:ledger"),
            "another scope stays out: {}",
            text
        );
        assert!(set.contains("scope:public"));
        let status = set.render_status("", 0, &BTreeSet::new());
        assert!(
            status.contains("- scope:public   top level: 2 entities as stubs"),
            "{}",
            status
        );
        let stub = set.stub_line(&s, "scope:finance").unwrap();
        assert!(stub.contains("1 entities) [h:scope:finance]"), "{stub}");
        let mut stubs = LoadedSet::new(crate::limits::CONTEXT_BUDGET);
        stubs.load_stub(&s, "scope:finance");
        let level = stubs.expand(&s, "h:scope:finance").unwrap();
        assert!(level.contains("ent:ledger"), "{level}");
        assert!(set.stub_line(&s, "scope:nope").is_none());
        let err = set.load(&s, "scope:nope", 1).unwrap_err();
        assert!(err.contains("unknown scope"), "{}", err);
        // A tight budget cuts the members into a children handle that expands.
        for i in 0..8 {
            s.graph.entities.insert(
                format!("ent:top-{}", i),
                Entity {
                    name: format!("Top {}", i),
                    definition: Some(
                        "a parentless entity with a definition long enough to cost budget".into(),
                    ),
                    ..Default::default()
                },
            );
        }
        let mut tight = LoadedSet::new(400);
        let text = tight.load(&s, "scope:public", 1).unwrap();
        assert!(text.contains("[h:scope:public:children"), "{}", text);
        let h = tight
            .open_handles()
            .iter()
            .find(|h| h.contains("children"))
            .unwrap()
            .clone();
        let more = tight.expand(&s, &h).unwrap();
        assert!(more.contains("ent:top-"), "{}", more);
        assert!(tight.expand(&s, "h:scope:public:members").is_err());
    }

    #[test]
    fn dirty_section_marks_the_diff_or_says_unavailable() {
        let mut s = fixture();
        s.status.changes.push(ChangeRecord::new(
            1,
            1,
            0,
            "section-dirty",
            "shop.md#/shop/cart",
            "section",
        ));
        let mut set = LoadedSet::new(20_000);
        let text = set.load(&s, "shop.md#/shop/cart", 1).unwrap();
        assert!(
            text.contains("previous body unavailable") || text.contains("+ "),
            "{}",
            text
        );
    }
}
