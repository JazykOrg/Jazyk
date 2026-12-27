// Which of the text that somebody committed without code still waits for it.
// Mirrors docs/compiler/trace.md#waiting-text.
use super::change::{is_under, Place, Rest};
use super::items::place;
use super::links::{Holder, Status};
use super::world::World;
use crate::followups::{Dismissals, FollowUp};
use std::collections::BTreeSet;

impl World {
    // The text committed before the change that a link of the change stands on. Whoever
    // implemented it has read it. Mirrors docs/compiler/trace.md#compiling-the-change.
    pub(super) fn implemented_text(&self) -> impl Iterator<Item = (&Place, &Vec<String>)> {
        let holds = |holder: Holder| match holder {
            Holder::Link(set, id) if self.change.wrote(&id) => {
                let status = self.state(set, &id, &self.sets[set].links[&id]).status();
                matches!(status, Status::Current | Status::CodeChanged)
            }
            _ => false,
        };
        let committed = self.change.committed.iter();
        committed.filter(move |((doc, s), _)| self.holders_at(doc, s).into_iter().any(holds))
    }

    // The same project without the waiting text that is done.
    pub(super) fn without_followed_text(self) -> World {
        let Some(own) = &self.change.own else {
            return self;
        };
        let (open, accepted) = self.opened_by_text();
        let text = self.change.waiting_text();
        let waits = |(at, added): &&(Place, Vec<String>)| self.waits(at, added, &open);
        let mut sections: BTreeSet<Place> = (text.iter().filter(waits))
            .map(|(at, _)| at.clone())
            .collect();
        // The title of a new document waits with the text it introduces.
        let titles: Vec<Place> = (text.iter().map(|(at, _)| at))
            .filter(|(doc, section)| {
                let below = |(d, s): &Place| d == doc && is_under(s, section);
                self.only_introduces(doc, section) && sections.iter().any(below)
            })
            .cloned()
            .collect();
        sections.extend(titles);
        let gone = |at: &String| {
            let lost = |(doc, section)| {
                self.lost_text(doc, section) && self.went_to(doc, section).is_none()
            };
            open.contains(at) || at.split_once('#').is_some_and(lost)
        };
        let removed = self.change.waiting_dropped().any(gone);
        let rest = Rest { sections, removed };
        let all = (text.len(), own.removed) == (rest.sections.len(), rest.removed);
        if all && (removed || !text.is_empty()) {
            return self;
        }
        let mut world = self.keep_waiting(rest);
        world.accepted = accepted;
        world
    }

    // The places where the changed text opened something, and what of that somebody
    // accepted.
    fn opened_by_text(&self) -> (BTreeSet<String>, Vec<(usize, FollowUp)>) {
        let mut found = Vec::new();
        self.of_prose(&mut found);
        found.retain(|(_, f)| !self.was_broken(f));
        found.extend(self.unimplemented());
        let views = self.sets.iter();
        let dismissed: Vec<Dismissals> = views.map(|v| Dismissals::load(v.out())).collect();
        let (accepted, open): (Vec<_>, Vec<_>) =
            (found.into_iter()).partition(|(set, f): &(usize, FollowUp)| dismissed[*set].covers(f));
        let places = open.into_iter().flat_map(|(_, f)| f.about).collect();
        (places, accepted)
    }

    // Whether a section still waits for the sentences the commits added to it. There is
    // none when they only took some away.
    fn waits(&self, at: &Place, added: &[String], open: &BTreeSet<String>) -> bool {
        let (doc, section) = (at.0.as_str(), at.1.as_str());
        let asks = open.contains(&place(doc, Some(section)));
        // The change edited the section too, so its links wait for that.
        if self.change.is_own(at) {
            return asks && !self.bare_sentences(doc, section, added).is_empty();
        }
        let mut whole = false;
        for holder in self.holders_at(doc, section) {
            let status = match holder {
                Holder::Link(set, id) => {
                    let link = &self.sets[set].links[&id];
                    let part = link.requirement.is_some() || link.quote.is_some();
                    whole |= link.implements() && !part;
                    self.state(set, &id, link).status()
                }
                Holder::Row(set, n) => self.sets[set].bound[n].status,
            };
            if [Status::IntentChanged, Status::IntentGone, Status::CodeGone].contains(&status) {
                return true;
            }
        }
        let carried =
            whole || self.is_quiet(doc, section) || self.describes_component(doc, section);
        asks || added.is_empty() && !carried && self.lost_text(doc, section)
    }
}
