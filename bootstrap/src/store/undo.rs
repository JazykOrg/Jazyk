// The copies a conversational edit keeps of the nodes it changed, and the changeset that
// puts them back. Mirrors docs/compiler/follow-ups.md#undo.
use super::*;

// One node an edit changed: what it was, and a hash of what the edit left, so a node
// that changed again since then is told apart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UndoNode {
    pub id: String,
    // Absent when the edit created the node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<serde_json::Value>,
    // What the id redirected to before the edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
    // The placements that were pending for it and left with the edit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<DocAlignment>,
    pub after: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Undo {
    pub generation: u64,
    pub kind: String,
    pub at: String,
    // The documents the edit rewrote beside the graph. They revert through git.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docs: Vec<String>,
    pub nodes: Vec<UndoNode>,
}

// What a revert stages, and the nodes it leaves alone because they changed since.
#[derive(Debug, Default)]
pub struct Revert {
    pub ops: Vec<Op>,
    pub kept: Vec<String>,
    pub docs: Vec<String>,
}

// What putting one node back did.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Restored {
    Created,
    Replaced,
    Gone,
    Redirect,
}

// The state of every node, coverage mark, and redirect two stores disagree on, as
// `(id, before, after)`. The generation markers and the mentions an entity takes from
// its requirements are no state of their own.
struct State<'a> {
    store: &'a Store,
    referenced: BTreeMap<String, Vec<SourceRef>>,
}

impl<'a> State<'a> {
    fn of(store: &'a Store) -> State<'a> {
        State {
            store,
            referenced: reference_sources(&store.graph),
        }
    }

    fn node(&self, id: &str) -> Option<serde_json::Value> {
        let g = &self.store.graph;
        let value = if let Some((doc, section)) = split_section_ref(id) {
            let mark = self.store.docs.get(&doc)?.coverage.get(&section)?;
            serde_json::to_value(mark).ok()
        } else if let Some(e) = g.entities.get(id) {
            let mut own = e.clone();
            if let Some(refs) = self.referenced.get(id) {
                own.mentions.retain(|m| !refs.contains(m));
            }
            serde_json::to_value(own).ok()
        } else if let Some(r) = g.requirements.get(id) {
            serde_json::to_value(r).ok()
        } else if let Some(c) = g.criteria.get(id) {
            serde_json::to_value(c).ok()
        } else if let Some(v) = g.views.get(id) {
            serde_json::to_value(v).ok()
        } else if let Some(d) = g.diagnostics.get(id) {
            serde_json::to_value(d).ok()
        } else {
            None
        };
        value.map(|mut v| {
            if let Some(fields) = v.as_object_mut() {
                for marker in ["created", "updated", "claimedBy", "claimed_by"] {
                    fields.remove(marker);
                }
            }
            v
        })
    }

    fn redirect(&self, id: &str) -> Option<&String> {
        self.store.graph.redirects.get(id)
    }

    fn hash(&self, id: &str) -> String {
        crate::model::hash_hex(&format!(
            "{}\n{}",
            self.node(id).map(|v| v.to_string()).unwrap_or_default(),
            self.redirect(id).map(String::as_str).unwrap_or("-")
        ))
    }
}

// The ids of one node map whose bytes differ between two graphs.
fn differing<T: Serialize>(
    before: &BTreeMap<String, T>,
    after: &BTreeMap<String, T>,
    out: &mut BTreeSet<String>,
) {
    let text = |n: &T| serde_json::to_string(n).unwrap_or_default();
    for (id, b) in before {
        if after.get(id).is_none_or(|a| text(a) != text(b)) {
            out.insert(id.clone());
        }
    }
    out.extend(after.keys().filter(|id| !before.contains_key(*id)).cloned());
}

fn undo_files(out: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(dir) = crate::vfs::read_dir(crate::layout::undo_dir(out)) else {
        return Vec::new();
    };
    let mut files: Vec<(u64, PathBuf)> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let n = name.strip_prefix('g')?.strip_suffix(".yaml")?;
            Some((n.parse().ok()?, e.path()))
        })
        .collect();
    files.sort();
    files
}

// The generations that can be reverted, the latest first.
pub fn revertable(out: &Path) -> Vec<u64> {
    undo_files(out).into_iter().rev().map(|(g, _)| g).collect()
}

impl Store {
    // Keep a copy of every node the edit changed, for the latest edits only. `pending` is
    // the alignment the edit found, which can be newer than `before`.
    pub(super) fn keep_undo(
        &self,
        before: &Store,
        pending: &[DocAlignment],
        generation: u64,
        commit: &Commit,
        applied: &[Op],
    ) {
        let (b, a) = (&before.graph, &self.graph);
        let mut ids = BTreeSet::new();
        differing(&b.entities, &a.entities, &mut ids);
        differing(&b.requirements, &a.requirements, &mut ids);
        differing(&b.criteria, &a.criteria, &mut ids);
        differing(&b.views, &a.views, &mut ids);
        differing(&b.diagnostics, &a.diagnostics, &mut ids);
        differing(&b.redirects, &a.redirects, &mut ids);
        for op in applied {
            if let Op::SetCoverage { doc, section, .. } = op {
                ids.insert(format!("{doc}#{section}"));
            }
            if let Op::RestoreNode { id, .. } = op {
                ids.insert(id.clone());
            }
        }
        let (was, is) = (State::of(before), State::of(self));
        let nodes: Vec<UndoNode> = ids
            .into_iter()
            .filter_map(|id| {
                let node = was.node(&id);
                let redirect = was.redirect(&id).cloned();
                if node == is.node(&id) && redirect.as_ref() == is.redirect(&id) {
                    return None;
                }
                Some(UndoNode {
                    after: is.hash(&id),
                    before: node,
                    redirect,
                    placements: self.placements_gone(pending, &id),
                    id,
                })
            })
            .collect();
        if nodes.is_empty() {
            return;
        }
        let mut docs: Vec<String> = applied
            .iter()
            .filter_map(|op| match op {
                Op::EditDocProse { doc, .. } => Some(doc.clone()),
                _ => None,
            })
            .collect();
        docs.dedup();
        let undo = Undo {
            generation,
            kind: commit.kind.clone(),
            at: crate::verify::now_iso(),
            docs,
            nodes,
        };
        let path = crate::layout::undo_file(&self.out, generation);
        if let Err(e) = write_local_yaml(&path, &undo) {
            eprintln!("[jazyk] error: cannot keep {}: {}", path.display(), e);
            return;
        }
        let files = undo_files(&self.out);
        let excess = files.len().saturating_sub(crate::limits::UNDO_COMMITS);
        for (_, old) in files.into_iter().take(excess) {
            crate::vfs::remove_file(&old).ok();
        }
    }

    // The changeset that undoes one conversational edit against the graph as it stands.
    // A node that changed again since then stays as it is, under `kept`. An unknown
    // generation answers with the ones that can be reverted.
    pub fn plan_revert(&self, generation: u64) -> Result<Revert, Vec<u64>> {
        let known = || revertable(&self.out);
        let undo: Undo = yaml_to(&crate::layout::undo_file(&self.out, generation))
            .filter(|u: &Undo| u.generation == generation)
            .ok_or_else(known)?;
        let is = State::of(self);
        let mut plan = Revert {
            docs: undo.docs,
            ..Default::default()
        };
        for n in undo.nodes {
            if is.hash(&n.id) != n.after {
                plan.kept.push(n.id);
                continue;
            }
            plan.ops.push(Op::RestoreNode {
                id: n.id,
                node: n.before,
                redirect: n.redirect,
                placements: n.placements,
            });
        }
        Ok(plan)
    }

    // Put one node back as `node`, or take it away when there was none, and point its id
    // where it pointed.
    pub(super) fn restore_node(
        &mut self,
        id: &str,
        node: Option<&serde_json::Value>,
        redirect: Option<&str>,
        build: &str,
    ) -> Result<Restored, String> {
        if let Some((doc, section)) = split_section_ref(id) {
            let rec = self
                .docs
                .get_mut(&doc)
                .filter(|d| d.sections.contains_key(&section))
                .ok_or("the section is gone")?;
            match node {
                Some(v) => {
                    let mut mark: Coverage =
                        serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                    mark.claimed_by = Some(build.to_string());
                    rec.coverage.insert(section, mark);
                }
                None => {
                    rec.coverage.remove(&section);
                }
            }
            return Ok(Restored::Redirect);
        }
        let there = self.holds_node(id) || self.graph.diagnostics.contains_key(id);
        let kind = id_kind(id);
        macro_rules! put {
            ($map:ident, $t:ty) => {{
                match node {
                    Some(v) => {
                        let mut n: $t =
                            serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                        n.updated = Some(build.to_string());
                        self.graph.$map.insert(id.to_string(), n);
                    }
                    None => {
                        self.graph.$map.remove(id);
                    }
                }
            }};
        }
        match kind {
            "entity" => put!(entities, Entity),
            "requirement" => put!(requirements, Requirement),
            "criterion" => put!(criteria, Criterion),
            "view" => put!(views, View),
            "diagnostic" => put!(diagnostics, Diagnostic),
            _ => return Err("no node of this kind can be restored".into()),
        }
        match redirect {
            Some(to) => {
                self.graph.redirects.insert(id.to_string(), to.to_string());
            }
            // An entity that goes leaves the redirect every deleted entity leaves.
            None if node.is_none() && there && kind == "entity" => {
                self.graph.redirects.insert(id.to_string(), String::new());
            }
            None => {
                self.graph.redirects.remove(id);
            }
        }
        Ok(match (node.is_some(), there) {
            (true, true) => Restored::Replaced,
            (true, false) => Restored::Created,
            (false, true) => Restored::Gone,
            (false, false) => Restored::Redirect,
        })
    }

    // The containment tree after a restore: a parent that is gone, or one that closes a
    // cycle through moves made since, is left out.
    pub(super) fn settle_parents(&mut self) {
        let ids: Vec<String> = self.graph.entities.keys().cloned().collect();
        for id in ids {
            let Some(parent) = self.graph.entities[&id].parent.clone() else {
                continue;
            };
            let live = self.resolve_id(&parent).to_string();
            let ok = live != id
                && self.graph.entities.contains_key(&live)
                && !self.is_ancestor(&id, &live);
            if !ok || live != parent {
                self.graph.entities.get_mut(&id).unwrap().parent = ok.then_some(live);
            }
        }
    }

    // A requirement that named `from` names `to` instead: in its entities, the ends of
    // its edges, and its transition. An edge that would tie `to` to itself goes.
    pub(super) fn repoint_requirement(&mut self, rid: &str, from: &str, to: &str, build: &str) {
        let Some(mut r) = self.graph.requirements.get(rid).cloned() else {
            return;
        };
        let hit = |id: &str| id == from || self.resolve_id(id) == from;
        r.entities.retain(|e| !hit(e));
        if !r.entities.iter().any(|e| self.resolve_id(e) == to) {
            r.entities.push(to.to_string());
        }
        for edge in &mut r.edges {
            for end in [&mut edge.a, &mut edge.b] {
                if hit(end) {
                    *end = to.to_string();
                }
            }
        }
        r.edges.retain(|e| e.a != e.b);
        if let Some(t) = r.transition.as_mut() {
            if hit(&t.subject) {
                t.subject = to.to_string();
            }
        }
        r.updated = Some(build.to_string());
        self.graph.requirements.insert(rid.to_string(), r);
    }
}
