// How far each part of the project is: the share of the text the graph reflects, how the
// links stand, what the compiler has left, and what waits on a person.
// Mirrors docs/compiler/follow-ups.md#background and docs/frontends/cli.md#meters.
use super::authority::RULE;
use super::links::Status;
use super::report::by_severity;
use super::world::{At, Refusal, SetView, World};
use super::TEXT;
use serde_json::{json, Value};

// The goals the compiler has left, and the ones only a person answers.
#[derive(Default)]
struct Waiting {
    judgment: usize,
    restructuring: usize,
    // How many of both are only advice.
    optional: usize,
    ratify: usize,
    answer: usize,
}

impl Waiting {
    fn human(&self) -> usize {
        self.ratify + self.answer
    }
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
        self.readable()
            .filter(|view| view.store.graph.holds_facts())
    }

    // A question can wait for a person in a set nobody compiled.
    fn waiting(&self) -> Waiting {
        let mut found = Waiting::default();
        for view in self.readable() {
            let compiled = view.store.graph.holds_facts();
            for goal in crate::board::Board::graph_goals(&view.store, &view.project) {
                match (goal.kind.as_str(), crate::goals::tier(&goal.kind)) {
                    ("ratify", _) => found.ratify += 1,
                    ("answer", _) => found.answer += 1,
                    (_, Some(0 | 1 | 4..)) => {}
                    _ if !compiled => {}
                    _ if !goal.mandatory => found.optional += 1,
                    (_, Some(_)) => found.judgment += 1,
                    (_, None) => found.restructuring += 1,
                }
            }
        }
        found
    }

    // How far the graph is behind the documents, and what waits for whom. None when
    // nothing is left.
    // Mirrors docs/compiler/follow-ups.md#background.
    pub fn background(&self) -> Option<Value> {
        let (covered, total) = extracted(self.compiled());
        let waiting = self.waiting();
        let mut v = json!({"note": TEXT.get("background-note")});
        let left = [
            ("unextracted", total - covered),
            ("outdated", self.outdated().values().map(Vec::len).sum()),
            ("judgment", waiting.judgment),
            ("human", waiting.human()),
        ];
        for (name, count) in left.iter().filter(|(_, count)| *count > 0) {
            v[*name] = json!(count);
        }
        left.iter().any(|(_, count)| *count > 0).then_some(v)
    }

    // The questions and ratifications that wait for a person.
    pub fn waits_for_person(&self) -> usize {
        self.waiting().human()
    }

    fn meters(&self) -> Value {
        let (covered, total) = extracted(self.readable());
        let waiting = self.waiting();
        let (mut current, mut review, mut broken, mut suggested) = (0, 0, 0, 0);
        for status in self.standings() {
            match status {
                Status::IntentChanged => review += 1,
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
            "backlog": {
                "judgment": waiting.judgment,
                "restructuring": waiting.restructuring,
                "optional": waiting.optional,
            },
            "person": {
                "proposals": waiting.ratify,
                "documents": documents,
                "questions": waiting.answer,
                "suggestions": suggestions,
            },
            "followUps": by_severity(all.iter()),
        })
    }

    // How every link stands, a ledger row no link says again among them.
    fn standings(&self) -> Vec<Status> {
        let mut out: Vec<Status> = self
            .links()
            .filter(|(_, _, link)| link.implements())
            .map(|(set, id, link)| self.state(set, id, link).status())
            .collect();
        if self.sets.iter().any(|view| !view.bound.is_empty()) {
            let settled = self.linked_requirements();
            out.extend(
                self.lone_rows(&settled)
                    .filter(|(set, _, row, req)| !self.is_spent(*set, row, req))
                    .map(|(_, _, row, _)| row.status),
            );
        }
        out
    }
}
