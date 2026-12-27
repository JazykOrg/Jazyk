// Where the change put the text of a section it took away, and the sentences that went from
// one section to another. Git still has the old text, so a text that was reworded on its
// way is found as well.
// Mirrors docs/compiler/trace.md#status and docs/compiler/trace.md#trace-tool.
use super::change::{is_under, sentence_hash, Change, Place};
use super::items::{place, Link};
use super::links::{Intent, State};
use super::world::{Doc, Part, World};
use crate::align::{runs, Full};
use crate::limits::ALIGN_MOVE_SIMILARITY;
use crate::model::SourceRef;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

// What the change brought to the sections of its documents.
#[derive(Default)]
pub struct Moves {
    // The sections a run of words is new in.
    new_in: HashMap<u64, Vec<Place>>,
    // The sections a sentence is new in, by its hash.
    sentences: HashMap<String, Vec<Place>>,
    known: RefCell<HashMap<Place, Option<Place>>>,
}

// Text a section took over from ones a link stands for as a whole. The link stayed there.
#[derive(Default)]
pub(super) struct Taken {
    pub sentences: Vec<String>,
    // The places it left, and the links there.
    pub from: BTreeSet<String>,
    pub links: BTreeSet<(usize, String)>,
}

fn hashes_of(part: &Part) -> Vec<String> {
    part.sentences.iter().map(|s| sentence_hash(s)).collect()
}

// All that an anchor stands for, by its hashes: the sentences, the code, and the headings
// below its own.
fn says(doc: &Doc, section: Option<&str>) -> HashSet<String> {
    let parts = doc.under(section);
    let text = parts.flat_map(|p| {
        let title = (section != Some(p.section.as_str())).then_some(&p.title);
        title.into_iter().chain(&p.sentences).chain(&p.code)
    });
    text.map(|text| sentence_hash(text)).collect()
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
    pub fn went_to(&self, doc: &str, section: &str) -> Option<Place> {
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
    pub fn standing(&self, s: &SourceRef) -> Place {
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
        if self.change.diff.old.is_empty() {
            return moves;
        }
        for path in self.change.diff.paths.keys() {
            let parts = self.docs.get(path).into_iter().flat_map(|d| &d.parts);
            for part in parts.filter(|p| !p.text.is_empty()) {
                let had = runs_of(self.change.sentences_before(path, &part.section));
                let at = (path.clone(), part.section.clone());
                for run in runs_of(&part.sentences).difference(&had) {
                    moves.new_in.entry(*run).or_default().push(at.clone());
                }
                let had: BTreeSet<&str> = self.change.hashes_before(path, &at.1).collect();
                for sentence in &part.sentences {
                    let hash = sentence_hash(sentence);
                    if !had.contains(hash.as_str()) {
                        moves.sentences.entry(hash).or_default().push(at.clone());
                    }
                }
            }
        }
        moves
    }

    // What a changed section is compared with: itself, or for a new one the sections that
    // are gone and whose text it took over.
    pub(super) fn homes(&self, at: &Place) -> Vec<Place> {
        if self.change.had(&at.0, &at.1) {
            return vec![at.clone()];
        }
        let taken = self.taken.get_or_init(|| {
            let mut taken: HashMap<Place, Vec<Place>> = HashMap::new();
            for gone in &self.change.dropped {
                let Some((doc, section)) = gone.split_once('#') else {
                    continue;
                };
                let now = self.docs.get(self.path_now(doc));
                if now.is_some_and(|d| d.has(section)) {
                    continue;
                }
                if let Some(to) = self.went_to(doc, section) {
                    let from = (doc.to_string(), section.to_string());
                    taken.entry(to).or_default().push(from);
                }
            }
            taken
        });
        taken.get(at).cloned().unwrap_or_default()
    }

    fn held_before(&self, at: &Place, hash: &str) -> bool {
        let mut homes = self.homes(at).into_iter();
        homes.any(|(doc, section)| {
            let mut said = self.change.hashes_before(&doc, &section);
            said.any(|h| h == hash)
        })
    }

    // The sentences a changed section did not have before, each with the place it left. A
    // new one left none.
    pub(super) fn came<'a>(&self, doc: &str, part: &'a Part) -> Vec<(&'a String, Option<String>)> {
        let at = (doc.to_string(), part.section.clone());
        if !self.change.sections.contains_key(&at) {
            return Vec::new();
        }
        let homes = self.homes(&at);
        let had: BTreeSet<&str> = homes
            .iter()
            .flat_map(|(doc, section)| self.change.hashes_before(doc, section))
            .collect();
        let mut out = Vec::new();
        for sentence in &part.sentences {
            let hash = sentence_hash(sentence);
            if had.contains(hash.as_str()) {
                continue;
            }
            let left = self.change.left.get(&hash).into_iter().flatten();
            let from = left
                .map(|(from, section)| (self.path_now(from), section))
                .min_by_key(|(from, _)| *from != doc)
                .map(|(from, section)| place(from, Some(section)));
            out.push((sentence, from));
        }
        out
    }

    // Where a sentence went that a section no longer has.
    pub(super) fn went(&self, at: &Place, sentence: &str) -> Option<String> {
        self.taker(at, &sentence_hash(sentence))
    }

    fn taker(&self, at: &Place, hash: &str) -> Option<String> {
        let moves = self.moves.get_or_init(|| self.brought());
        let places = moves.sentences.get(hash)?.iter();
        places
            .filter(|to| *to != at && !self.held_before(to, hash))
            .min_by_key(|(doc, _)| *doc != at.0)
            .map(|(doc, section)| place(doc, Some(section)))
    }

    // Where the text went that a link's section or document lost, when somebody confirmed
    // the link before and the change did nothing else there. Only git can tell.
    // Mirrors docs/compiler/trace.md#status.
    pub(super) fn gave_away(
        &self,
        set: usize,
        link: &Link,
        state: &State,
    ) -> Option<BTreeSet<String>> {
        let whole = link.requirement.is_none() && link.quote.is_none();
        let (doc, section) = state.at.as_ref()?;
        if !whole || state.intent != Intent::Changed || link.section != *section {
            return None;
        }
        let was = self.change.old(doc)?;
        let confirmed = link.intent_hash.is_some() && self.says_the_same(set, link, doc, was);
        let gave = || self.gave_to(doc, section.as_deref());
        confirmed.then(gave).flatten()
    }

    // None when the text says something new, when some of it stands nowhere any more, and
    // when none of it went.
    fn gave_to(&self, doc: &str, section: Option<&str>) -> Option<BTreeSet<String>> {
        let (was, now) = (self.change.old(doc)?, self.docs.get(doc)?);
        let still = says(now, section);
        if !still.is_subset(&says(was, section)) {
            return None;
        }
        let mut to = BTreeSet::new();
        for part in was.under(section).filter(|p| !p.text.is_empty()) {
            let here = now.part(&part.section);
            if here.is_some_and(|p| p.hash == part.hash) {
                continue;
            }
            // The section that took over one that is gone.
            let next = here.is_none().then(|| self.went_to(doc, &part.section));
            let next = next.flatten().and_then(|(doc, section)| {
                let there = self.docs.get(&doc)?.part(&section)?;
                Some((place(&doc, Some(&section)), there))
            });
            let code = here.or(next.as_ref().map(|(_, there)| *there));
            if code.map_or(&[][..], |p| &p.code) != part.code {
                return None;
            }
            let had = hashes_of(part);
            let has = here.map(hashes_of).unwrap_or_default();
            // The order of what stays says something too.
            let stays = has.iter().filter(|h| had.contains(h));
            if !stays.eq(had.iter().filter(|h| has.contains(h))) {
                return None;
            }
            let there = next.as_ref().map(|(_, there)| hashes_of(there));
            for hash in had.iter().filter(|h| !has.contains(h)) {
                let along = there.as_ref().is_some_and(|there| there.contains(hash));
                let along = next.as_ref().filter(|_| along).map(|(at, _)| at.clone());
                let at = || self.taker(&(doc.to_string(), part.section.clone()), hash);
                match along.or_else(at) {
                    Some(at) => {
                        to.insert(at);
                    }
                    // Another section under the same heading said it too.
                    None if still.contains(hash) => {}
                    None => return None,
                }
            }
        }
        (!to.is_empty()).then_some(to)
    }

    // The links that stood for a section as a whole before the change, by its name then.
    // Somebody can have confirmed one where the change put most of the text since.
    fn stood_for(&self, doc: &str, section: &str) -> Vec<(usize, String)> {
        let whole = self.links().filter_map(|(set, id, link)| {
            let part = link.requirement.is_some() || link.quote.is_some();
            let doc = link.doc.as_deref().filter(|_| !part && link.implements())?;
            Some((set, id, self.path_now(doc), link.section.as_deref()))
        });
        let whole: Vec<_> = whole.collect();
        let above = |s: Option<&str>| s.is_none_or(|s| s == section || is_under(section, s));
        let mut links = whole.clone();
        links.retain(|(_, _, d, s)| *d == doc && above(*s));
        let gone = !self.docs.get(doc).is_some_and(|d| d.has(section));
        if links.is_empty() && gone {
            if let Some((doc, section)) = self.went_to(doc, section) {
                links = whole;
                links.retain(|(_, _, d, s)| *d == doc && *s == Some(section.as_str()));
            }
        }
        let links = links.into_iter();
        links.map(|(set, id, ..)| (set, id.clone())).collect()
    }

    // The sentences a section took over from linked ones, and those links.
    pub(super) fn took_over(&self, doc: &str, part: &Part) -> Taken {
        let mut taken = Taken::default();
        let mut stood: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for (sentence, from) in self.came(doc, part) {
            let Some(from) = from else { continue };
            let links = stood.entry(from.clone()).or_insert_with(|| {
                let at = from.split_once('#');
                at.map_or(Vec::new(), |(doc, section)| self.stood_for(doc, section))
            });
            if !links.is_empty() {
                taken.sentences.push(sentence.clone());
                taken.links.extend(links.iter().cloned());
                taken.from.insert(from);
            }
        }
        taken
    }

    // The files of some links as they are named now.
    pub(super) fn files_of_links(&self, links: &BTreeSet<(usize, String)>) -> BTreeSet<String> {
        let mut files = BTreeSet::new();
        for (set, id) in links {
            let link = &self.sets[*set].links[id];
            let state = self.state(*set, id, link);
            let paths = link.paths().into_iter().map(|path| state.now(path));
            files.extend(paths.filter(|p| self.exists(p)).map(str::to_string));
        }
        files
    }

    // Whether a section said something before that no changed section says now.
    pub(super) fn lost_text(&self, doc: &str, section: &str) -> bool {
        let moves = self.moves.get_or_init(|| self.brought());
        let part = self.docs.get(self.path_now(doc));
        let part = part.and_then(|d| d.part(section)).into_iter();
        let says: BTreeSet<String> = part
            .flat_map(|p| p.sentences.iter().map(|s| sentence_hash(s)))
            .collect();
        let mut said = self.change.hashes_before(doc, section);
        said.any(|hash| !says.contains(hash) && !moves.sentences.contains_key(hash))
    }

    // The section that took over at least half of a text. One that has it only together
    // with the ones below it has to be about as much that text as the other way around,
    // or a page would stand in for whatever is scattered over it.
    fn most_of(&self, moves: &Moves, doc: &str, section: &str) -> Option<Place> {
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
    fn under_before<'a>(
        &'a self,
        doc: &'a str,
        section: &'a str,
    ) -> impl Iterator<Item = &'a String> {
        let was = self.old(doc).into_iter();
        let under = was.flat_map(move |d| d.under(Some(section)));
        under.flat_map(|p| &p.sentences)
    }
}
