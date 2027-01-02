// What the reviews of an entity have read, and what makes the entity due for the next one.
// Mirrors docs/compiler/goals/review-entity.md#created-when.
use super::v5::statement_hash;
use super::*;

// Who wrote a commit. A person confirmed the own facts of an entity, and a judgment set
// them after reading the statements behind them: neither needs another review.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Author {
    Person,
    Judgment,
    Anybody,
}

impl Author {
    pub(super) fn of(commit: &Commit, confirmed: bool) -> Author {
        let mut goals = commit.resolved.iter().map(|r| r.goal.as_str()).peekable();
        let judged = |id: &str| {
            crate::goals::parse_goal_id(id)
                .is_some_and(|(kind, _)| !crate::goals::is_extraction(kind))
        };
        if confirmed {
            Author::Person
        } else if goals.peek().is_some() && goals.all(judged) {
            Author::Judgment
        } else {
            Author::Anybody
        }
    }
}

impl Store {
    // The statements on an entity that no review of it has read as they stand, by id.
    pub(crate) fn unread_statements(&self, entity: &str) -> Vec<String> {
        self.unread_since(entity, self.decisions.reviews.get(entity))
    }

    fn unread_since(&self, entity: &str, last: Option<&ReviewDecision>) -> Vec<String> {
        let read = last.map(|review| &review.read);
        let mut out = self.requirements_referencing(entity);
        out.sort();
        out.retain(|id| {
            let then = read.and_then(|read| read.get(id));
            then.is_none() || then != self.statement_hash_of(id).as_ref()
        });
        out
    }

    // Whether a review of one of its entities has yet to read a statement as it is.
    pub(super) fn is_unread(&self, id: &str) -> bool {
        let Some(requirement) = self.graph.requirements.get(id) else {
            return false;
        };
        let now = self.statement_hash_of(id);
        let named = requirement.entities.iter().map(|e| self.resolve_id(e));
        let mut named = named.filter(|entity| self.graph.entities.contains_key(*entity));
        named.any(|entity| {
            let review = self.decisions.reviews.get(entity);
            review.and_then(|review| review.read.get(id)) != now.as_ref()
        })
    }

    pub(super) fn statement_hash_of(&self, id: &str) -> Option<String> {
        if let Some(index) = ScopeIndex::of(self) {
            return index.statement_hashes(self).get(id).cloned();
        }
        let requirement = self.graph.requirements.get(id)?;
        Some(statement_hash(&requirement.statement))
    }

    // The hash of what an entity says about itself, without its statements. A move to
    // another parent changes what the parents hold, and nothing the entity says.
    pub(crate) fn own_facts(&self, entity: &str) -> String {
        let Some(e) = self.graph.entities.get(entity) else {
            return String::new();
        };
        let mut aliases = e.aliases.clone();
        aliases.sort();
        let stated = self.requirements_referencing(entity);
        let edges = stated
            .iter()
            .flat_map(|id| &self.graph.requirements[id].edges);
        let compositions: BTreeSet<String> = edges
            .filter(|edge| edge.rel_type.as_deref() == Some("composition"))
            .filter(|edge| edge.a == entity || edge.b == entity)
            .map(|edge| format!("{}>{}", edge.a, edge.b))
            .collect();
        let facts = serde_json::json!({
            "name": e.name,
            "aliases": aliases,
            "definition": e.definition,
            "stereotype": e.stereotype,
            "attributes": e.attributes,
            "compositions": compositions,
        });
        hash_hex(&facts.to_string())
    }

    // The review of an entity as it stands, with every statement read.
    pub(super) fn reviewed_as_it_is(&self, entity: &str) -> ReviewDecision {
        let statements = self.requirements_referencing(entity);
        let hashed = |id: String| self.statement_hash_of(&id).map(|hash| (id, hash));
        ReviewDecision {
            facts: self.own_facts(entity),
            read: statements.into_iter().filter_map(hashed).collect(),
            older: false,
        }
    }

    // Every entity counts as reviewed the way it stands, in a fixture that a build left.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_as_reviewed(&mut self) {
        let entities = self.graph.entities.keys();
        let reviewed = entities.map(|id| (id.clone(), self.reviewed_as_it_is(id)));
        self.decisions.reviews = reviewed.collect();
        let read = [CHANGE_ENTITY, CHANGE_REQ_CREATED, CHANGE_REQ_REVISED];
        let changes = &mut self.status.changes;
        changes.retain(|record| !read.contains(&record.kind.as_str()));
    }

    // What makes an entity due for a review since the last one, if anything does.
    pub(super) fn review_news(
        &self,
        entity: &str,
        last: Option<&ReviewDecision>,
    ) -> Option<&'static str> {
        let Some(last) = last else {
            return Some("decision");
        };
        if !self.unread_since(entity, Some(last)).is_empty() {
            return Some("entities");
        }
        if last.facts != self.own_facts(entity) {
            return Some("fields");
        }
        let gone = |id: &String| {
            let requirement = self.graph.requirements.get(id);
            requirement.is_none_or(|r| !r.entities.iter().any(|e| self.resolve_id(e) == entity))
        };
        last.read.keys().any(gone).then_some("requirements")
    }

    // Of the entities a commit touched, only the ones that are due keep their record.
    pub(super) fn keep_due_reviews(&self, batch: &mut RecordBatch, author: Author) {
        let scope = ReadScope::within(self);
        batch.records.retain(|record| {
            if record.kind != CHANGE_ENTITY {
                return true;
            }
            match author {
                Author::Anybody => {
                    let last = self.decisions.reviews.get(&record.subject);
                    self.review_news(&record.subject, last).is_some()
                }
                // The part of a new composition may need its parent set.
                Author::Judgment if record.via == "edges" => true,
                _ => !self.unread_statements(&record.subject).is_empty(),
            }
        });
        drop(scope);
    }

    // What the reviews of a commit saw counts as read: the unread statements that the list
    // of their batch showed, unless another commit changed them since, and what the session
    // wrote itself. Mirrors docs/compiler/goals/review-entity.md#the-record-of-a-review.
    pub(super) fn mark_reviews_read(
        &mut self,
        resolved: &[Resolved],
        opened: &Store,
        before: &Store,
        wrote: impl Fn(&str) -> bool,
    ) {
        let targets: Vec<&str> = resolved
            .iter()
            .filter_map(|r| r.goal.strip_prefix("g:review-entity:"))
            .collect();
        if targets.is_empty() {
            return;
        }
        let mut shown: BTreeSet<String> = BTreeSet::new();
        for target in &targets {
            let part = crate::goals::unread_part(opened, opened.resolve_id(target));
            shown.extend(part.shown.iter().cloned());
        }
        let was_shown = |id: &String, hash: &String| {
            shown.contains(id) && opened.statement_hash_of(id).as_ref() == Some(hash)
        };
        let mut done: Vec<(String, ReviewDecision)> = Vec::new();
        let scope = ReadScope::within(self);
        for target in targets {
            let id = self.resolve_id(target);
            // An entity that the session merged away leaves its statements to the survivor.
            if id != opened.resolve_id(target) || !self.graph.entities.contains_key(id) {
                continue;
            }
            let now = self.reviewed_as_it_is(id);
            let last = self.decisions.reviews.get(id).cloned().unwrap_or_default();
            let read = now.read.iter().filter(|(rid, hash)| {
                last.read.get(*rid) == Some(*hash) || wrote(rid) || was_shown(rid, hash)
            });
            // Own facts that another commit changed since are due for a review of their own.
            let facts = match opened.own_facts(id) == before.own_facts(id) {
                true => now.facts.clone(),
                false => last.facts,
            };
            let read = read
                .map(|(rid, hash)| (rid.clone(), hash.clone()))
                .collect();
            let older = false;
            done.push((id.to_string(), ReviewDecision { facts, read, older }));
        }
        drop(scope);
        self.decisions.reviews.extend(done);
    }

    // An entity that a commit made out of others takes over what was read of its statements,
    // from the entity whose reviews read the most of them.
    // Mirrors docs/compiler/goals/review-entity.md#the-record-of-a-review.
    pub(super) fn hand_over_reading(&mut self, before: &Store) {
        let scope = ReadScope::within(self);
        let mut taken: Vec<(String, ReviewDecision)> = Vec::new();
        for id in self.graph.entities.keys() {
            if before.graph.entities.contains_key(id) || self.decisions.reviews.contains_key(id) {
                continue;
            }
            let now = self.reviewed_as_it_is(id).read;
            let read_by = |review: &ReviewDecision| -> BTreeMap<String, String> {
                let same = now
                    .iter()
                    .filter(|(rid, hash)| review.read.get(*rid) == Some(*hash));
                same.map(|(rid, hash)| (rid.clone(), hash.clone()))
                    .collect()
            };
            let read = self.decisions.reviews.values().map(read_by);
            let read = read.max_by_key(BTreeMap::len).unwrap_or_default();
            if !read.is_empty() {
                // Nobody has reviewed what the entity says about itself.
                let (facts, older) = (String::new(), false);
                taken.push((id.clone(), ReviewDecision { facts, read, older }));
            }
        }
        drop(scope);
        self.decisions.reviews.extend(taken);
    }

    // Who read one of two merged statements has read the survivor.
    pub(super) fn carry_reading(&mut self, absorbed: (&str, &str), kept: (&str, &str)) {
        let hash = statement_hash(absorbed.1);
        for review in self.decisions.reviews.values_mut() {
            if review.read.remove(absorbed.0).as_ref() == Some(&hash) {
                let survivor = statement_hash(kept.1);
                review.read.insert(kept.0.to_string(), survivor);
            }
        }
    }

    // Whether the record of an entity outlives the review that was done: a statement is
    // still unread, because the list had no room for it or because it is newer.
    pub(super) fn review_goes_on(&self, record: &ChangeRecord) -> bool {
        record.kind == CHANGE_ENTITY
            && self.graph.entities.contains_key(&record.subject)
            && !self.unread_statements(&record.subject).is_empty()
    }
}
