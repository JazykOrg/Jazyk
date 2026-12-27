// Tombstones: what a deleted node was, kept while something still names it or a document
// still states it. They let a reply say what a dangling reference used to be, and let the
// node come back under its id. Mirrors docs/compiler/graph.md#tombstones.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tombstone {
    // entity | requirement | criterion | view.
    pub kind: String,
    // The entity's name, the requirement's or criterion's statement, the view's title.
    pub name: String,
    // The rest of the natural key: an entity's scope and parent, a view's kind, a
    // criterion's requirement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(rename = "viewKind", default, skip_serializing_if = "Option::is_none")]
    pub view_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    // The sentences the node was quoted from, for a conversational edit only: what the
    // compiler deleted is a judgment about the text, not a drift from it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceRef>,
}

// One reference that names no live node: the list or field it sits in, and the id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeadReference {
    pub field: &'static str,
    pub id: String,
}

// The nodes of `before` that are gone from `after`, as tombstones without their sources
// and reason, each with the sentences it was quoted from.
fn deleted_nodes(before: &Graph, after: &Graph) -> Vec<(String, Tombstone, Vec<SourceRef>)> {
    let default_scope = Entity::default().scope;
    let mut out = Vec::new();
    for (id, e) in &before.entities {
        if !after.entities.contains_key(id) {
            out.push((
                id.clone(),
                Tombstone {
                    kind: "entity".into(),
                    name: e.name.clone(),
                    scope: (e.scope != default_scope).then(|| e.scope.clone()),
                    parent: e.parent.clone(),
                    ..Default::default()
                },
                e.mentions.clone(),
            ));
        }
    }
    for (id, r) in &before.requirements {
        if !after.requirements.contains_key(id) {
            out.push((
                id.clone(),
                Tombstone {
                    kind: "requirement".into(),
                    name: r.statement.clone(),
                    ..Default::default()
                },
                r.sources.clone(),
            ));
        }
    }
    for (id, c) in &before.criteria {
        if !after.criteria.contains_key(id) {
            out.push((
                id.clone(),
                Tombstone {
                    kind: "criterion".into(),
                    name: c.statement.clone(),
                    requirement: Some(c.requirement.clone()),
                    ..Default::default()
                },
                c.source.iter().cloned().collect(),
            ));
        }
    }
    for (id, v) in before.views.iter().filter(|(_, v)| !v.default) {
        if !after.views.contains_key(id) {
            out.push((
                id.clone(),
                Tombstone {
                    kind: "view".into(),
                    name: v.title.clone(),
                    view_kind: Some(v.kind.clone()),
                    ..Default::default()
                },
                Vec::new(),
            ));
        }
    }
    out
}

impl Store {
    // Whether the authored graph holds this very id, redirects not followed.
    pub fn holds_node(&self, id: &str) -> bool {
        self.graph.entities.contains_key(id)
            || self.graph.requirements.contains_key(id)
            || self.graph.criteria.contains_key(id)
            || self.graph.views.contains_key(id)
    }

    // Whether an id names a live node, merge redirects followed.
    pub fn node_alive(&self, id: &str) -> bool {
        id.starts_with(SCOPE_ROOT_PREFIX) || self.holds_node(self.resolve_id(id))
    }

    // Every reference of the authored graph that names no live node, by the node that
    // holds it. One entry per holder, each id once, in reading order.
    pub fn dead_references(&self) -> BTreeMap<String, Vec<DeadReference>> {
        let mut out: BTreeMap<String, Vec<DeadReference>> = BTreeMap::new();
        let mut note = |holder: &str, field: &'static str, id: &str| {
            if id.is_empty() || self.node_alive(id) {
                return;
            }
            let list = out.entry(holder.to_string()).or_default();
            if !list.iter().any(|d| d.id == id) {
                list.push(DeadReference {
                    field,
                    id: id.to_string(),
                });
            }
        };
        fn derived(p: Option<&Provenance>) -> &[String] {
            match p {
                Some(Provenance::Derived { from, .. }) => from,
                _ => &[],
            }
        }
        for (id, r) in &self.graph.requirements {
            for e in &r.entities {
                note(id, "entities", e);
            }
            for edge in &r.edges {
                note(id, "edges", &edge.a);
                note(id, "edges", &edge.b);
            }
            if let Some(t) = &r.transition {
                note(id, "transition", &t.subject);
            }
            for f in derived(r.provenance.as_ref()) {
                note(id, "from", f);
            }
        }
        for (id, c) in &self.graph.criteria {
            note(id, "requirement", &c.requirement);
            for e in &c.entities {
                note(id, "entities", e);
            }
            for f in derived(c.provenance.as_ref()) {
                note(id, "from", f);
            }
        }
        for (id, v) in self.graph.views.iter().filter(|(_, v)| !v.default) {
            for m in &v.members {
                note(id, "members", m);
            }
            for m in &v.collapse {
                note(id, "collapse", m);
            }
            for x in &v.excluded {
                note(id, "excluded", &x.id);
            }
            if let Some(p) = v.query.as_ref().and_then(|q| q.parent.as_ref()) {
                note(id, "query", p);
            }
            for reference in crate::diagrams::authored_references(v) {
                if split_section_ref(&reference).is_none() {
                    note(id, "authored", &reference);
                }
            }
            for f in derived(v.provenance.as_ref()) {
                note(id, "from", f);
            }
        }
        for (id, e) in &self.graph.entities {
            for f in derived(e.provenance.as_ref()) {
                note(id, "from", f);
            }
            for a in &e.attributes {
                for f in derived(Some(&a.provenance)) {
                    note(id, "from", f);
                }
            }
        }
        out
    }

    // The ids something names that name no live node: a node of the graph, a link, or a
    // component mapping.
    fn dead_ids(&self) -> BTreeSet<String> {
        let outside = crate::trace::named_nodes(&self.out);
        self.dead_references()
            .into_values()
            .flatten()
            .map(|d| d.id)
            .chain(outside.into_iter().filter(|id| !self.node_alive(id)))
            .collect()
    }

    // Whether a live fact quotes this sentence, so the graph still says it. An entity's
    // mention counts for a deleted entity only: a deleted requirement leaves its quote
    // behind as a mention of the entities it named.
    fn quoted_by_live_fact(&self, source: &SourceRef, mentions: bool) -> bool {
        let same = |other: &SourceRef| {
            other.doc == source.doc
                && other.section == source.section
                && (text_contains(&other.quote, &source.quote)
                    || text_contains(&source.quote, &other.quote))
        };
        self.graph
            .requirements
            .values()
            .any(|r| r.sources.iter().any(same))
            || self
                .graph
                .criteria
                .values()
                .any(|c| c.source.as_ref().is_some_and(same))
            || (mentions
                && self
                    .graph
                    .entities
                    .values()
                    .any(|e| e.mentions.iter().any(same)))
    }

    // The sentences of a deleted node a document still states and no live fact quotes.
    pub fn standing_sources<'t>(&self, tombstone: &'t Tombstone) -> Vec<&'t SourceRef> {
        tombstone
            .sources
            .iter()
            .filter(|s| {
                self.quote_locates(&s.doc, &s.section, &s.quote)
                    && !self.quoted_by_live_fact(s, tombstone.kind == "entity")
            })
            .collect()
    }

    // Write a tombstone for every node this commit deleted that something still names,
    // or, after a conversational edit, that a document still states.
    pub(super) fn bury(
        &mut self,
        before: &Graph,
        reasons: &BTreeMap<String, String>,
        policy: EditPolicy,
    ) {
        let deleted = deleted_nodes(before, &self.graph);
        if deleted.is_empty() {
            return;
        }
        let named = self.dead_ids();
        for (id, mut tombstone, quoted) in deleted {
            if policy.open() {
                tombstone.sources = quoted;
                tombstone.sources = self
                    .standing_sources(&tombstone)
                    .into_iter()
                    .cloned()
                    .collect();
            }
            if named.contains(&id) || !tombstone.sources.is_empty() {
                tombstone.reason = reasons.get(&id).cloned().unwrap_or_default();
                self.tombstones.insert(id, tombstone);
            }
        }
    }

    // The tombstones of nodes that are back, and those nothing names and no document
    // states any more.
    fn idle_tombstones(&self, stated: impl Fn(&SourceRef) -> bool) -> Vec<String> {
        if self.tombstones.is_empty() {
            return Vec::new();
        }
        let named = self.dead_ids();
        self.tombstones
            .iter()
            .filter(|(id, t)| {
                self.holds_node(id)
                    || (!named.contains(*id) && !self.standing_sources(t).into_iter().any(&stated))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    // Drop them. Every write of the graph runs it.
    pub(super) fn prune_tombstones(&mut self) {
        for id in self.idle_tombstones(|_| true) {
            self.tombstones.remove(&id);
        }
    }

    // Drop their files after a write beside the graph, which can take away the last link
    // or mapping that named a node. The documents on disk say what is still stated.
    pub(crate) fn remove_idle_tombstones(
        &self,
        stated: impl Fn(&SourceRef) -> bool,
    ) -> Result<(), String> {
        let dir = crate::layout::graph_dir(&self.out).join("tombstones");
        for id in self.idle_tombstones(stated) {
            remove_side(&dir, &id)?;
        }
        Ok(())
    }

    // The deleted entity a create under this natural key brings back: the same name in
    // the same scope, under the same parent when the caller names one. Several matches
    // revive none. Mirrors docs/compiler/graph.md#mutations.
    pub fn revivable_entity(
        &self,
        name: &str,
        scope: &str,
        parent: Option<&str>,
    ) -> Option<String> {
        let default_scope = Entity::default().scope;
        let want = normalize(name);
        let parent = parent.map(|p| self.resolve_id(p).to_string());
        let mut hits = self.tombstones.iter().filter(|(id, t)| {
            t.kind == "entity"
                && !self.holds_node(id)
                && normalize(&t.name) == want
                && t.scope.as_deref().unwrap_or(&default_scope) == scope
                && parent
                    .as_deref()
                    .is_none_or(|p| t.parent.as_deref().map(|q| self.resolve_id(q)) == Some(p))
        });
        if let Some((id, _)) = hits.next() {
            return hits.next().is_none().then(|| id.clone());
        }
        // Without a tombstone the plain id is taken only by the redirect a deleted entity
        // leaves. When something names it again, the entity it names is this one.
        let plain = format!("ent:{}", crate::ids::slug(name));
        (self
            .graph
            .redirects
            .get(&plain)
            .is_some_and(String::is_empty)
            && !self.holds_node(&plain)
            && !self.tombstones.contains_key(&plain)
            && self.dead_ids().contains(&plain))
        .then_some(plain)
    }

    // The deleted requirement a create with this statement brings back.
    pub fn revivable_requirement(&self, statement: &str) -> Option<String> {
        let want = normalize_statement(statement);
        let mut hits = self.tombstones.iter().filter(|(id, t)| {
            t.kind == "requirement" && !self.holds_node(id) && normalize_statement(&t.name) == want
        });
        let found = hits.next().map(|(id, _)| id.clone());
        hits.next().is_none().then_some(found).flatten()
    }

    // What a reference to a dead node used to name, for a reader: the node's name and
    // why it went, when a tombstone remembers them.
    pub fn epitaph(&self, id: &str) -> Option<&Tombstone> {
        self.tombstones.get(id)
    }
}
