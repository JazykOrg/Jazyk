// What the reviews of a batch read: the unread statements on their entities and the read
// ones closest to them, similar ones next to each other.
// Mirrors docs/compiler/goals/review-entity.md#what-a-review-reads.
use super::*;
use crate::limits::{REVIEW_CLOSEST, REVIEW_LIST_CHARS, REVIEW_UNREAD_CHARS};
use crate::store::Closeness;

// The unread statements that the next review of an entity shows, and how many of them it
// leaves to later ones.
#[derive(Default)]
pub struct UnreadPart {
    pub shown: BTreeSet<String>,
    pub later: usize,
}

pub struct ListedStatement {
    pub id: String,
    pub unread: bool,
    // The entities of the batch that it is on.
    pub on: Vec<String>,
}

// The list of a batch, in the order the session reads it.
pub struct ReviewList {
    pub statements: Vec<ListedStatement>,
    // All statements on the entities, and the unread ones that later reviews show.
    pub all: usize,
    pub later: usize,
}

// A statement as the list shows it, without its mark.
pub(crate) fn listed_line(store: &Store, id: &str, on: &[String]) -> String {
    let requirement = &store.graph.requirements[id];
    let on = match on {
        [] => String::new(),
        names => format!(" ({})", names.join(", ")),
    };
    let moves = (requirement.transition.as_ref())
        .map(|t| format!(" [{}]", crate::context::transition_text(t)))
        .unwrap_or_default();
    format!("{id}{on}: {}{moves}", requirement.statement)
}

// What a statement takes of the list: its line, its mark, and the line break.
fn room_of(store: &Store, id: &str) -> usize {
    crate::context::chars(&listed_line(store, id, &[])) + 3
}

// What the list of a review takes, without choosing the read statements it shows.
pub(crate) fn review_room(store: &Store, entity: &str) -> usize {
    let statements = store.requirements_referencing(entity);
    let all: usize = statements.iter().map(|id| room_of(store, id)).sum();
    let unread = store.unread_statements(entity);
    let fresh: usize = unread.iter().map(|id| room_of(store, id)).sum();
    let beside = (unread.len().max(1) * REVIEW_CLOSEST).min(statements.len() - unread.len());
    let average = all / statements.len().max(1);
    (fresh + beside * average).min(all).min(REVIEW_LIST_CHARS)
}

fn closeness<'a>(store: &'a Store, ids: impl Iterator<Item = &'a String>) -> Closeness {
    Closeness::of(ids.map(|id| store.graph.requirements[id].statement.as_str()))
}

// More unread statements than a list has room for are split along the near order.
pub fn unread_part(store: &Store, entity: &str) -> std::rc::Rc<UnreadPart> {
    let compute = || {
        let unread = store.unread_statements(entity);
        let all: usize = unread.iter().map(|id| room_of(store, id)).sum();
        let mut part = UnreadPart::default();
        if all <= REVIEW_UNREAD_CHARS {
            part.shown.extend(unread);
            return part;
        }
        let mut room = REVIEW_UNREAD_CHARS;
        for at in closeness(store, unread.iter()).chain() {
            let Some(rest) = room.checked_sub(room_of(store, &unread[at])) else {
                break;
            };
            room = rest;
            part.shown.insert(unread[at].clone());
        }
        part.later = unread.len() - part.shown.len();
        part
    };
    match store::ScopeIndex::of(store) {
        Some(index) => index.unread_part(entity, compute),
        None => std::rc::Rc::new(compute()),
    }
}

// The read statements a review of an entity shows beside its unread ones. Every unread
// statement brings its closest one first, then its second closest, while there is room.
// With nothing unread, the name and the definition bring theirs.
fn read_beside(store: &Store, entity: &str, part: &UnreadPart) -> BTreeSet<String> {
    let statements = store.requirements_referencing(entity);
    let unread: BTreeSet<String> = store.unread_statements(entity).into_iter().collect();
    if statements.len() == unread.len() {
        return BTreeSet::new();
    }
    let e = &store.graph.entities[entity];
    let about = format!("{}: {}", e.name, e.definition.as_deref().unwrap_or(""));
    let texts = statements
        .iter()
        .map(|id| &store.graph.requirements[id].statement);
    let near = Closeness::of(texts.chain(std::iter::once(&about)).map(String::as_str));
    let from: Vec<usize> = match part.shown.is_empty() {
        true => vec![statements.len()],
        false => (0..statements.len())
            .filter(|at| part.shown.contains(&statements[*at]))
            .collect(),
    };
    let closest = |at: usize| -> Vec<usize> {
        let others = near.beside(at).into_iter();
        let read = others.filter(|o| *o < statements.len() && !unread.contains(&statements[*o]));
        read.take(REVIEW_CLOSEST).collect()
    };
    let sides: Vec<Vec<usize>> = from.into_iter().map(closest).collect();
    let shown: usize = part.shown.iter().map(|id| room_of(store, id)).sum();
    let mut room = REVIEW_LIST_CHARS.saturating_sub(shown);
    let mut out = BTreeSet::new();
    for rank in 0..REVIEW_CLOSEST {
        for at in sides.iter().filter_map(|side| side.get(rank)) {
            let id = &statements[*at];
            if out.contains(id) {
                continue;
            }
            let Some(rest) = room.checked_sub(room_of(store, id)) else {
                return out;
            };
            room = rest;
            out.insert(id.clone());
        }
    }
    out
}

pub fn review_list(store: &Store, entities: &[String]) -> ReviewList {
    let mut all = BTreeSet::new();
    let mut later = 0;
    // Each statement shown, and whether an entity of the batch has it unread.
    let mut shown: BTreeMap<String, bool> = BTreeMap::new();
    for entity in entities {
        let part = unread_part(store, entity);
        for id in read_beside(store, entity, &part) {
            shown.entry(id).or_default();
        }
        shown.extend(part.shown.iter().map(|id| (id.clone(), true)));
        later += part.later;
        all.extend(store.requirements_referencing(entity));
    }
    let ids: Vec<&String> = shown.keys().collect();
    let order = closeness(store, ids.iter().copied()).chain();
    let on = |id: &str| -> Vec<String> {
        let named = &store.graph.requirements[id].entities;
        let named: BTreeSet<&str> = named.iter().map(|e| store.resolve_id(e)).collect();
        let on = entities.iter().filter(|e| named.contains(e.as_str()));
        on.cloned().collect()
    };
    let statements = order.into_iter().map(|at| ListedStatement {
        id: ids[at].clone(),
        unread: shown[ids[at]],
        on: on(ids[at]),
    });
    ReviewList {
        statements: statements.collect(),
        all: all.len(),
        later,
    }
}
