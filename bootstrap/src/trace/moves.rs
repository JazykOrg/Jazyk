// Where the change put the text of a section it took away. Git still has the old text, so
// a text that was reworded on its way is found as well.
// Mirrors docs/compiler/trace.md#status.
use super::change::{is_under, Change};
use super::world::World;
use crate::align::{runs, Full};
use crate::limits::ALIGN_MOVE_SIMILARITY;
use crate::model::SourceRef;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type At = (String, String);

// What the change brought to the sections of its documents.
#[derive(Default)]
pub struct Moves {
    // The sections a run of words is new in.
    new_in: HashMap<u64, Vec<At>>,
    known: RefCell<HashMap<At, Option<At>>>,
}

fn runs_of<'a>(sentences: impl IntoIterator<Item = &'a String>) -> BTreeSet<u64> {
    let text: Vec<&str> = sentences.into_iter().map(String::as_str).collect();
    runs(&text.join(" "))
}

// A section and the ones it stands under.
fn and_above(section: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(section), |s| {
        s.rsplit_once('/').map(|(above, _)| above)
    })
    .filter(|s| !s.is_empty())
}

impl World {
    // The section that took over the text of one that is gone: the same text, or at least
    // half of it.
    pub fn went_to(&self, doc: &str, section: &str) -> Option<At> {
        let moves = self.moves.get_or_init(|| self.brought());
        let at = (doc.to_string(), section.to_string());
        if let Some(known) = moves.known.borrow().get(&at) {
            return known.clone();
        }
        let same = || {
            let hash = self.change.text_before(doc, section)?;
            let (doc, section) = self.moved_text(doc, hash)?;
            Some((doc, section?))
        };
        let found = same().or_else(|| self.most_of(moves, doc, section));
        moves.known.borrow_mut().insert(at, found.clone());
        found
    }

    // Where the graph saw a sentence, or where the change took the text around it.
    pub fn standing(&self, s: &SourceRef) -> At {
        let doc = self.path_now(&s.doc);
        let gone = !self.docs.get(doc).is_some_and(|d| d.has(&s.section));
        let went = gone.then(|| self.went_to(doc, &s.section)).flatten();
        went.unwrap_or_else(|| (doc.to_string(), s.section.clone()))
    }

    // Where a section went that the documents no longer have. None while it stands.
    pub fn moved_section(&self, doc: &str, section: &str) -> Option<Full> {
        let now = self.path_now(doc);
        if self.docs.get(now).is_some_and(|d| d.has(section)) {
            return (now != doc).then(|| Full::new(now, section));
        }
        let (doc, section) = self.went_to(now, section)?;
        Some(Full::new(&doc, &section))
    }

    fn brought(&self) -> Moves {
        let mut moves = Moves::default();
        if self.change.diff.was.is_empty() {
            return moves;
        }
        for path in self.change.diff.paths.keys() {
            let parts = self.docs.get(path).into_iter().flat_map(|d| &d.parts);
            for part in parts.filter(|p| !p.text.is_empty()) {
                let had = runs_of(self.change.sentences_before(path, &part.section));
                for run in runs_of(&part.sentences).difference(&had) {
                    let held = moves.new_in.entry(*run).or_default();
                    held.push((path.clone(), part.section.clone()));
                }
            }
        }
        moves
    }

    // The section that took over at least half of a text. One that has it only together
    // with the ones below it has to be about as much that text as the other way around,
    // or a page would stand in for whatever is scattered over it.
    fn most_of(&self, moves: &Moves, doc: &str, section: &str) -> Option<At> {
        let was = runs_of(self.change.under_before(doc, section));
        // How many runs each place holds itself, and with the ones below it.
        let mut held: BTreeMap<(&str, &str), (usize, usize)> = BTreeMap::new();
        for run in &was {
            let mut above: BTreeSet<(&str, &str)> = BTreeSet::new();
            for (doc, section) in moves.new_in.get(run).into_iter().flatten() {
                held.entry((doc, section)).or_default().0 += 1;
                above.extend(and_above(section).map(|s| (doc.as_str(), s)));
            }
            for place in above {
                held.entry(place).or_default().1 += 1;
            }
        }
        let half = |part: f64| part >= ALIGN_MOVE_SIMILARITY;
        let last = section.rsplit('/').next();
        held.into_iter()
            .filter(|(_, (_, with))| half(*with as f64 / was.len() as f64))
            .filter_map(|((doc, section), (own, with))| {
                let now = self.docs.get(doc).filter(|d| d.has(section))?;
                let now = runs_of(now.under(Some(section)).flat_map(|p| &p.sentences));
                let alike = 2.0 * with as f64 / (was.len() + now.len()) as f64;
                let holds = half(own as f64 / was.len() as f64) || half(alike);
                holds.then_some((alike, doc, section))
            })
            .max_by(|(a, _, one), (b, _, other)| {
                let named = |s: &str| s.rsplit('/').next() == last;
                a.total_cmp(b)
                    .then(named(one).cmp(&named(other)))
                    .then(one.len().cmp(&other.len()))
            })
            .map(|(_, doc, section)| (doc.to_string(), section.to_string()))
    }
}

impl Change {
    // The sentences a section had before the change, with the ones under its heading.
    fn under_before(&self, doc: &str, section: &str) -> impl Iterator<Item = &String> {
        let was = self.diff.was.get(self.before(doc));
        let section = section.to_string();
        let under = was.into_iter().flatten();
        under
            .filter(move |(s, _)| **s == section || is_under(s, &section))
            .flat_map(|(_, sentences)| sentences)
    }
}
