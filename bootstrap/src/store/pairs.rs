// The pair scorer over numbers. Every requirement, entity, and content word of a graph gets
// one, so a ranking walks the requirements that carry its words and compares no text.
// Mirrors docs/compiler/reconciler.md#pairs.
use super::*;
use std::collections::HashMap;
use std::sync::OnceLock;

// The pair scorer's inputs over one graph state, computed once per pass and shared by
// every requirement the pass ranks.
#[derive(Clone)]
pub struct PairScoring {
    index: Arc<PairIndex>,
}

struct PairIndex {
    // The requirement ids in order: a requirement's number is its place here, so numbers
    // compare as ids do.
    ids: Vec<String>,
    requirements: Vec<Numbered>,
    words: Vec<String>,
    // Each word to the requirements that carry it.
    carrying: Vec<Vec<u32>>,
    entities: HashMap<String, u32>,
    // Each entity's boilerplate words, in order.
    boilerplate: Vec<Vec<u32>>,
    hub: Option<u32>,
    // Each stated move of a subject to the requirements that state it.
    moving: HashMap<Move, Vec<u32>>,
    // Each requirement's neighbors, ranked at the first question about it.
    ranked: Vec<OnceLock<Vec<(usize, u32)>>>,
}

// A transition by its subject, `from`, and `to`.
type Move = [u32; 3];

struct Numbered {
    entities: Vec<u32>,
    words: Vec<u32>,
    transition: Option<Move>,
    place: Option<Place>,
}

// Where the first source of a requirement stands.
#[derive(Clone, Copy)]
struct Place {
    doc: u32,
    opening: bool,
    order: usize,
}

// Gives each text one number, in the order they come.
#[derive(Default)]
struct Numbers(HashMap<String, u32>);

impl Numbers {
    fn of(&mut self, text: &str) -> u32 {
        if let Some(number) = self.0.get(text) {
            return *number;
        }
        let number = self.0.len() as u32;
        self.0.insert(text.to_string(), number);
        number
    }
}

fn ordered(mut list: Vec<u32>) -> Vec<u32> {
    list.sort_unstable();
    list.dedup();
    list
}

impl PairScoring {
    // The neighbors of one requirement with their scores, best first.
    pub(super) fn ranked(&self, rid: &str) -> Vec<(usize, String)> {
        let index = &self.index;
        let Ok(at) = index.ids.binary_search_by(|id| id.as_str().cmp(rid)) else {
            return Vec::new();
        };
        let ranked = index.ranked[at].get_or_init(|| index.rank(at as u32));
        let named = ranked
            .iter()
            .map(|(score, id)| (*score, index.ids[*id as usize].clone()));
        named.collect()
    }

    // The boilerplate words of one entity.
    pub(super) fn boilerplate(&self, entity: &str) -> impl Iterator<Item = &String> {
        let index = &self.index;
        let words = index.entities.get(entity).into_iter();
        words
            .flat_map(|number| &index.boilerplate[*number as usize])
            .map(|word| &index.words[*word as usize])
    }

    // How many requirements it ranked so far.
    #[cfg(test)]
    pub(super) fn ranked_count(&self) -> usize {
        self.index
            .ranked
            .iter()
            .filter(|r| r.get().is_some())
            .count()
    }
}

impl PairIndex {
    fn rank(&self, subject: u32) -> Vec<(usize, u32)> {
        let mine = &self.requirements[subject as usize];
        // The words each other requirement shares with it. One that shares none pairs only
        // when it states the same move.
        let mut shares = vec![0u32; self.requirements.len()];
        let mut candidates: Vec<u32> = Vec::new();
        for word in &mine.words {
            for &other in &self.carrying[*word as usize] {
                if shares[other as usize] == 0 {
                    candidates.push(other);
                }
                shares[other as usize] += 1;
            }
        }
        if let Some(stated) = mine.transition {
            let same = self.moving[&stated].iter();
            candidates.extend(same.filter(|other| shares[**other as usize] == 0));
        }
        let mut best: Vec<(usize, u32)> = Vec::with_capacity(NEIGHBORS + 1);
        for other in candidates {
            if other == subject {
                continue;
            }
            // Nothing adds more to the shared words than every entity and both boosts.
            let words = shares[other as usize] as usize;
            let most = words + mine.entities.len() + SAME_MOVE + RESTATED_INTRO;
            if best.len() == NEIGHBORS && most < best[NEIGHBORS - 1].0 {
                continue;
            }
            let Some(score) = self.score(mine, &self.requirements[other as usize], words) else {
                continue;
            };
            let at = best.partition_point(|(s, id)| *s > score || (*s == score && *id < other));
            if at < NEIGHBORS {
                best.insert(at, (score, other));
                best.truncate(NEIGHBORS);
            }
        }
        best
    }

    // The score of two requirements that share `words` words, when they qualify as a pair.
    fn score(&self, mine: &Numbered, other: &Numbered, words: usize) -> Option<usize> {
        let both = |entity: &&u32| mine.entities.binary_search(entity).is_ok();
        let entities: Vec<u32> = other.entities.iter().filter(both).copied().collect();
        if entities.is_empty() {
            return None;
        }
        // Two transitions of one subject with different ends are siblings of one machine,
        // distinct by construction: the state machine checks judge their conflicts
        // (nondeterministic-transition), never a pair. Six transition bullets once opened
        // twenty-eight pairs, every one consistent.
        let same_move = mine.transition.is_some() && mine.transition == other.transition;
        let siblings = match (mine.transition, other.transition) {
            (Some(a), Some(b)) => a[0] == b[0] && !same_move,
            _ => false,
        };
        if siblings {
            return None;
        }
        // The shared entities' boilerplate leaves the pool: "supports" and "operation" on
        // every operation bullet of one page say nothing about any two of them.
        let boilerplate: Vec<&Vec<u32>> = entities
            .iter()
            .map(|entity| &self.boilerplate[*entity as usize])
            .filter(|words| !words.is_empty())
            .collect();
        let words = match boilerplate.is_empty() {
            true => words,
            false => {
                let said = |word: &&u32| {
                    other.words.binary_search(word).is_ok()
                        && !boilerplate.iter().any(|b| b.binary_search(word).is_ok())
                };
                mine.words.iter().filter(said).count()
            }
        };
        // The hub never counts as a shared entity: sharing it says little (a hub-sharing
        // flood once derived forty-nine pair goals with one real pair among them, and the
        // hub plus one entity paired every statement of a shop with no word in common). A
        // pair sharing only the hub needs three words.
        let hub_shared = self.hub.is_some_and(|hub| entities.contains(&hub));
        let entities = entities.len() - usize::from(hub_shared);
        let word_bar = match hub_shared && entities == 0 {
            true => 3,
            false => 2,
        };
        // An intro-versus-steps restatement: one sourced in the document's opening section,
        // the other in a later section of the same document.
        let restated_intro = match (mine.place, other.place) {
            (Some(a), Some(b)) if a.doc == b.doc => {
                (a.opening && b.order > a.order) || (b.opening && a.order > b.order)
            }
            _ => false,
        };
        // Two shared words qualify, and so do two shared entities with one word: a
        // restatement built from the same entities shares few other words, since the shared
        // names leave the word pool, but two entities alone are what every statement of one
        // page shares, and a same-entity restatement with no word in common is
        // review-entity's catch. A restated transition qualifies on its own.
        let qualifies = words >= word_bar
            || (entities >= 2 && words >= 1)
            || same_move
            || (restated_intro && words >= 1);
        let boost =
            usize::from(same_move) * SAME_MOVE + usize::from(restated_intro) * RESTATED_INTRO;
        qualifies.then_some(words + entities + boost)
    }
}

// The neighbors one requirement keeps, and what a restated transition and a restated
// opening add to a score.
const NEIGHBORS: usize = 6;
const SAME_MOVE: usize = 2;
const RESTATED_INTRO: usize = 1;

impl Store {
    pub(super) fn build_pair_scoring(
        &self,
        opening_sections: &BTreeMap<String, String>,
    ) -> PairScoring {
        #[cfg(test)]
        super::neighbors::PAIR_SCORINGS.with(|n| n.set(n.get() + 1));
        let (mut entities, mut words) = (Numbers::default(), Numbers::default());
        let (mut docs, mut states) = (Numbers::default(), Numbers::default());
        // Each entity's own name words, which leave the pool of the statements naming it.
        let mut name_words: Vec<Option<Vec<u32>>> = Vec::new();
        let mut requirements: Vec<Numbered> = Vec::with_capacity(self.graph.requirements.len());
        let norm = crate::derive::normalize_state;
        for r in self.graph.requirements.values() {
            let named = r.entities.iter().map(|e| self.resolve_id(e));
            let named = ordered(named.map(|id| entities.of(id)).collect());
            name_words.resize(entities.0.len(), None);
            for (id, number) in r.entities.iter().map(|e| {
                let id = self.resolve_id(e);
                (id, entities.0[id] as usize)
            }) {
                if name_words[number].is_none() {
                    let known = self.graph.entities.get(id).into_iter();
                    let stems = known.flat_map(|e| name_stems(e, content_stem));
                    name_words[number] = Some(ordered(stems.map(|stem| words.of(&stem)).collect()));
                }
            }
            let own_name = |word: &u32| {
                let mut names = named
                    .iter()
                    .filter_map(|e| name_words[*e as usize].as_ref());
                names.any(|name| name.binary_search(word).is_ok())
            };
            let said = content_words(&r.statement, content_stem);
            let said: Vec<u32> = said.map(|(stem, _)| words.of(&stem)).collect();
            let said = ordered(said.into_iter().filter(|word| !own_name(word)).collect());
            let transition = r.transition.as_ref().map(|t| {
                [
                    entities.of(self.resolve_id(&t.subject)),
                    states.of(&norm(&t.from)),
                    states.of(&norm(&t.to)),
                ]
            });
            let place = r.sources.first().and_then(|s| {
                let opening = opening_sections.get(&s.doc)?;
                let order = self.docs.get(&s.doc)?.sections.get(&s.section)?.order;
                Some(Place {
                    doc: docs.of(&s.doc),
                    opening: &s.section == opening,
                    order,
                })
            });
            requirements.push(Numbered {
                entities: named,
                words: said,
                transition,
                place,
            });
        }
        let mut carrying: Vec<Vec<u32>> = vec![Vec::new(); words.0.len()];
        let mut moving: HashMap<Move, Vec<u32>> = HashMap::new();
        for (number, r) in requirements.iter().enumerate() {
            for word in &r.words {
                carrying[*word as usize].push(number as u32);
            }
            if let Some(stated) = r.transition {
                moving.entry(stated).or_default().push(number as u32);
            }
        }
        let mut texts = vec![String::new(); words.0.len()];
        for (text, number) in words.0 {
            texts[number as usize] = text;
        }
        let hub = self.hub_entity();
        PairScoring {
            index: Arc::new(PairIndex {
                ids: self.graph.requirements.keys().cloned().collect(),
                boilerplate: boilerplate(&requirements, entities.0.len()),
                ranked: requirements.iter().map(|_| OnceLock::new()).collect(),
                hub: hub.and_then(|hub| entities.0.get(&hub).copied()),
                requirements,
                words: texts,
                carrying,
                entities: entities.0,
                moving,
            }),
        }
    }
}

// An entity's boilerplate: the content words carried by at least four of the statements
// naming it and by at least half of them, the wording every statement of that entity shares.
// Mirrors docs/compiler/reconciler.md#pairs.
fn boilerplate(requirements: &[Numbered], entities: usize) -> Vec<Vec<u32>> {
    let mut naming = vec![0usize; entities];
    let mut said: Vec<(u32, u32)> = Vec::new();
    for r in requirements {
        for entity in &r.entities {
            naming[*entity as usize] += 1;
            said.extend(r.words.iter().map(|word| (*entity, *word)));
        }
    }
    said.sort_unstable();
    let mut out = vec![Vec::new(); entities];
    for run in said.chunk_by(|a, b| a == b) {
        let (entity, word) = run[0];
        if run.len() >= BOILERPLATE_MIN && run.len() * 2 >= naming[entity as usize] {
            out[entity as usize].push(word);
        }
    }
    out
}
