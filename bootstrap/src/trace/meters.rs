// How far each part of the project is: the share of the text the graph reflects, how the
// links stand, what the compiler has left, and what waits on a person.
// Mirrors docs/compiler/follow-ups.md#background and docs/frontends/cli.md#meters.
use super::authority::RULE;
use super::links::Status;
use super::report::counts;
use super::world::{At, Refusal, SetView, World};
use serde_json::{json, Value};

// The goals the compiler has left, and the ones only a person answers.
#[derive(Default)]
struct Waiting {
    judgment: usize,
    restructuring: usize,
    ratify: usize,
    answer: usize,
}

// Mirrors docs/frontends/cli.md#meters.
pub fn meters(at: &At) -> Result<Value, Refusal> {
    Ok(World::load(at)?.meters())
}

impl World {
    // The sets whose graph reads whole. Another one would only look unread.
    fn readable(&self) -> impl Iterator<Item = &SetView> {
        self.sets.iter().filter(|v| v.store.load_errors.is_empty())
    }

    fn extracted(&self) -> (usize, usize) {
        self.readable()
            .map(|view| crate::goals::extracted(&view.store))
            .fold((0, 0), |(covered, total), (c, t)| (covered + c, total + t))
    }

    fn waiting(&self) -> Waiting {
        let mut found = Waiting::default();
        for view in self.readable() {
            let store = &view.store;
            // Nobody compiled the set yet, so its graph holds nothing to judge.
            if store.graph.entities.is_empty() && store.graph.requirements.is_empty() {
                continue;
            }
            let control = crate::control::Control::load(&view.project, view.out());
            let board = crate::board::Board::derive_without_ledger(store, &view.project, &control);
            for goal in &board.goals {
                match (goal.kind.as_str(), crate::goals::tier(&goal.kind)) {
                    ("ratify", _) => found.ratify += 1,
                    ("answer", _) => found.answer += 1,
                    (_, Some(2 | 3)) => found.judgment += 1,
                    (_, Some(_)) => {}
                    (_, None) => found.restructuring += 1,
                }
            }
        }
        found
    }

    // How far the graph is behind the documents, and what waits for whom.
    // Mirrors docs/compiler/follow-ups.md#background.
    pub fn background(&self) -> Value {
        let (covered, total) = self.extracted();
        let waiting = self.waiting();
        json!({
            "unextracted": total - covered,
            "judgment": waiting.judgment,
            "restructuring": waiting.restructuring,
            "human": waiting.ratify + waiting.answer,
        })
    }

    fn meters(&self) -> Value {
        let (covered, total) = self.extracted();
        let waiting = self.waiting();
        let (mut current, mut review, mut broken, mut suggested) = (0, 0, 0, 0);
        for status in self.standings() {
            match status {
                Status::Current => current += 1,
                Status::IntentChanged | Status::CodeChanged => review += 1,
                Status::IntentGone | Status::CodeGone => broken += 1,
                Status::Suggested => suggested += 1,
            }
        }
        let (mut documents, mut suggestions) = (0, 0);
        for view in self.readable() {
            let queue = crate::ratify::queue(&view.store);
            documents += queue.iter().filter(|(doc, _)| doc.is_some()).count();
            let open = view.store.graph.diagnostics.values();
            suggestions += open
                .filter(|d| d.rule == RULE && d.lifecycle == "open")
                .count();
        }
        let all = self.report();
        json!({
            "extraction": {
                "percent": (covered * 100).checked_div(total).unwrap_or(100),
                "covered": covered,
                "total": total,
            },
            "links": {
                "current": current, "review": review, "broken": broken, "suggested": suggested,
            },
            "backlog": {"judgment": waiting.judgment, "restructuring": waiting.restructuring},
            "person": {
                "proposals": waiting.ratify,
                "documents": documents,
                "questions": waiting.answer,
                "suggestions": suggestions,
            },
            "followUps": counts(&all.iter().collect::<Vec<_>>()),
        })
    }

    // How every link stands, a ledger row no link says again among them.
    fn standings(&self) -> Vec<Status> {
        let links = self.links();
        let mut out: Vec<Status> = links
            .map(|(set, id, link)| self.state(set, id, link).status())
            .collect();
        if self.sets.iter().any(|view| !view.bound.is_empty()) {
            let linked = self.linked_requirements();
            for (set, view) in self.sets.iter().enumerate() {
                let alone = view.bound.iter().filter(|row| {
                    let id = view.store.resolve_id(&row.requirement).to_string();
                    !linked.contains_key(&(set, id))
                });
                out.extend(alone.map(|row| row.status));
            }
        }
        out
    }
}
