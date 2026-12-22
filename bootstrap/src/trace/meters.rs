// How far each part of the project is: the share of the text the graph reflects, how the
// links stand, what the compiler has left, and what waits on a person.
// Mirrors docs/compiler/follow-ups.md#background and docs/frontends/cli.md#meters.
use super::authority::RULE;
use super::links::Status;
use super::report::counts;
use super::world::{At, Refusal, SetView, World};
use super::TEXT;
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

// The leaf sections the graphs of some sets reflect, and all of them.
fn extracted<'a>(sets: impl Iterator<Item = &'a SetView>) -> (usize, usize) {
    sets.map(|view| crate::goals::extracted(&view.store))
        .fold((0, 0), |(covered, total), (c, t)| (covered + c, total + t))
}

impl World {
    // The sets whose graph reads whole. Another one would only look unread.
    fn readable(&self) -> impl Iterator<Item = &SetView> {
        self.sets.iter().filter(|v| v.store.load_errors.is_empty())
    }

    // The sets somebody compiled. The graph of another one has nothing to fall behind and
    // holds nothing to judge.
    fn compiled(&self) -> impl Iterator<Item = &SetView> {
        self.readable().filter(|view| {
            let graph = &view.store.graph;
            !graph.entities.is_empty() || !graph.requirements.is_empty()
        })
    }

    fn waiting(&self) -> Waiting {
        let mut found = Waiting::default();
        for view in self.compiled() {
            let store = &view.store;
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

    // How far the graph is behind the documents, and what waits for whom. None when
    // nothing is left, or nobody compiled the project yet.
    // Mirrors docs/compiler/follow-ups.md#background.
    pub fn background(&self) -> Option<Value> {
        let (covered, total) = extracted(self.compiled());
        let waiting = self.waiting();
        let mut v = json!({"note": TEXT.get("background-note")});
        let left = [
            ("unextracted", total - covered),
            ("outdated", self.outdated().values().map(Vec::len).sum()),
            ("judgment", waiting.judgment),
            ("restructuring", waiting.restructuring),
            ("human", waiting.ratify + waiting.answer),
        ];
        for (name, count) in left.iter().filter(|(_, count)| *count > 0) {
            v[*name] = json!(count);
        }
        left.iter().any(|(_, count)| *count > 0).then_some(v)
    }

    fn meters(&self) -> Value {
        let (covered, total) = extracted(self.readable());
        let waiting = self.waiting();
        let (mut current, mut review, mut broken, mut suggested) = (0, 0, 0, 0);
        for (status, asks) in self.standings() {
            match status {
                Status::IntentChanged => review += 1,
                Status::CodeChanged if asks => review += 1,
                // Code changes without a change of intent all the time.
                Status::Current | Status::CodeChanged => current += 1,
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

    // How every link stands, a ledger row no link says again among them, and whether the
    // change edited its code.
    fn standings(&self) -> Vec<(Status, bool)> {
        let mut out: Vec<(Status, bool)> = self
            .links()
            .filter(|(_, _, link)| link.implements())
            .map(|(set, id, link)| {
                let state = self.state(set, id, link);
                let asks = state.changed.iter().any(|f| self.is_edited(f));
                (state.status(), asks)
            })
            .collect();
        if self.sets.iter().any(|view| !view.bound.is_empty()) {
            let settled = self.linked_requirements();
            out.extend(
                self.lone_rows(&settled).map(|(_, _, row, _)| {
                    (row.status, row.files.iter().any(|f| self.is_edited(f)))
                }),
            );
        }
        out
    }
}
