// A small batch of a conversation: what its goals need, said once.
// Mirrors docs/frontends/mcp.md#a-small-batch.
use super::prompt::{opening_contract, Contract, Delivered, Form, BLOCKS, SECTION};
use crate::context::{edge_text, transition_text};
use crate::goals;
use crate::limits::{SMALL_BATCH_CHARS, SMALL_BATCH_SECTIONS, SMALL_BATCH_SENTENCES};
use crate::model::{split_section_ref, Goal, Requirement, Section};
use crate::store::Store;
use std::collections::BTreeSet;

// What the goals ask for, in parts.
// Mirrors docs/compiler/goals/reconcile-section.md#a-few-new-sentences.
pub(crate) const CONTRACT: crate::payload::Fragments =
    crate::payload::Fragments(include_str!(concat!(
        env!("OUT_DIR"),
        "/payloads/goals/prompts/goals/reconcile-section-small-batch.md"
    )));

// The parts that explain a line of a goal, each with how such a line begins.
const LINES: [(&str, &[&str]); 4] = [
    ("moved-here", &["moved here from "]),
    ("moved-away", &["moved away to "]),
    ("stale", STALE),
    ("lost", &["stale ent:", "attribute "]),
];

// How the line of a requirement or a criterion begins that needs a new quote.
const STALE: &[&str] = &["stale req:", "stale crit:"];

// How much some goals hold that only read sections, or only place anchors, and together are
// small. Mirrors docs/frontends/mcp.md#a-small-batch.
#[derive(Clone, Copy)]
pub struct Size {
    reads: bool,
    sections: usize,
    sentences: usize,
    chars: usize,
}

impl Size {
    // None when they are no such goals. A build counts a whole-file input as one sentence.
    // Mirrors docs/compiler/reconciler.md#small-batches.
    pub fn of(store: &Store, goals: &[Goal], in_build: bool) -> Option<Size> {
        let sizes = goals.iter().map(|goal| crate::board::estimate(store, goal));
        let chars = sizes.sum();
        if !goals.is_empty() && goals.iter().all(|goal| goal.kind == "place-anchors") {
            let (reads, sections, sentences) = (false, 0, 0);
            return Size {
                reads,
                sections,
                sentences,
                chars,
            }
            .if_small();
        }
        let size = Size {
            reads: goals.iter().all(|goal| goal.kind == SECTION),
            sections: goals.len(),
            sentences: 0,
            chars,
        };
        let mut size = size.if_small().filter(|size| size.reads)?;
        let whole_file = |goal: &Goal| {
            split_section_ref(&goal.target)
                .is_some_and(|(doc, section)| crate::input::is_blob(store, &doc, &section))
        };
        for goal in goals {
            size.sentences += match goals::news(store, goal) {
                Some(news) => news.sentences.len(),
                None if in_build && whole_file(goal) => 1,
                None => return None,
            };
        }
        size.if_small()
    }

    // Both together, when they still are small and one batch can hold both.
    pub fn with(self, more: Size) -> Option<Size> {
        let both = Size {
            reads: self.reads,
            sections: self.sections + more.sections,
            sentences: self.sentences + more.sentences,
            chars: self.chars + more.chars,
        };
        both.if_small().filter(|_| self.reads == more.reads)
    }

    fn if_small(self) -> Option<Size> {
        let small = self.sections <= SMALL_BATCH_SECTIONS
            && self.sentences <= SMALL_BATCH_SENTENCES
            && self.chars <= SMALL_BATCH_CHARS;
        small.then_some(self)
    }
}

// Whether some goals only read sections and hold little of everything.
pub fn is_small(store: &Store, goals: &[Goal]) -> bool {
    Size::of(store, goals, false).is_some_and(|size| size.reads)
}

// The parts of the contract that some goals need.
fn parts(store: &Store, goals: &[Goal]) -> BTreeSet<&'static str> {
    let mut parts = BTreeSet::from(["start"]);
    let whole = |goal: &&Goal| goals::part_of(&goal.change).is_none();
    match goals.iter().filter(whole).count() {
        0 => parts.extend(["part", "part-example"]),
        all if all == goals.len() => parts.extend(["mark"]),
        _ => parts.extend(["part", "mark"]),
    }
    for goal in goals {
        let derived = |id: &String| store.graph.criteria[id].source.is_none();
        let shown = reworded(store, goal).into_iter();
        let mut shown = shown.chain(elsewhere(goal).into_iter().map(String::from));
        if shown.any(|id| store.criteria_of(&id).iter().any(derived)) {
            parts.insert("derived");
        }
        if goals::news(store, goal).is_some_and(|news| !news.sentences.is_empty()) {
            parts.insert("new-sentences");
        }
        for line in goals::left_behind(goal) {
            let explain = LINES
                .iter()
                .filter(|(_, begins)| begins.iter().any(|words| line.starts_with(words)));
            parts.extend(explain.map(|(part, _)| part));
        }
    }
    parts
}

// What the serving remembers of the parts it told.
pub(super) fn contract_keys(store: &Store, goals: &[Goal]) -> BTreeSet<String> {
    parts(store, goals).into_iter().map(key).collect()
}

fn key(part: &str) -> String {
    format!("{SECTION}+{part}")
}

// The parts the agent has not read. The full contract says what all of them say.
fn contract(parts: &BTreeSet<&str>, delivered: &Delivered) -> String {
    let whole = Form::Prose.is_told(SECTION, delivered);
    let told = |part: &str| whole || delivered.kinds.contains(&key(part));
    let new = |part: &str| parts.contains(part) && !told(part);
    let mut texts = Vec::new();
    if told("start") {
        texts.push(BLOCKS.get("small-contract-read"));
    }
    let sections = CONTRACT.sections().into_iter();
    texts.extend(
        sections
            .filter(|(part, _)| match *part {
                "left" => new("derived") || LINES.iter().any(|(part, _)| new(part)),
                part => new(part),
            })
            .map(|(_, text)| text.trim()),
    );
    let item = |text: &&str| text.starts_with("- ");
    let mut s = String::new();
    for (index, text) in texts.iter().enumerate() {
        // The items of a list stand together.
        let list = item(text) && index > 0 && item(&texts[index - 1]);
        s.push_str(if list { "\n" } else { "\n\n" });
        s.push_str(text);
    }
    s
}

// The contracts, then one block per goal.
pub(super) fn prompt(store: &Store, goals: &[Goal], delivered: &Delivered) -> String {
    let mut s = opening_contract(Contract::Reading, delivered);
    s.push_str(&format!("\n{}", BLOCKS.get("small-contract")));
    s.push_str(&contract(&parts(store, goals), delivered));
    s.push_str(&format!("\n\n{}\n", BLOCKS.get("goals")));
    let mut said = BTreeSet::new();
    for goal in goals {
        s.push_str(&block(store, goal, &mut said).unwrap_or_default());
    }
    s
}

// One goal with all it needs: the new sentences, what the edit left, the text, and the
// requirements. A line about the document stands in its first goal only.
fn block(store: &Store, goal: &Goal, said: &mut BTreeSet<String>) -> Option<String> {
    let (doc, section) = split_section_ref(&goal.target)?;
    let part = store.docs.get(&doc)?.sections.get(&section)?;
    let mut s = format!("\n{}\n\n", BLOCKS.fill("small-goal", &[("id", &goal.id)]));
    let mut line = |text: &str| s.push_str(&format!("- {text}\n"));
    // A quoted line break would end the item.
    let folded = |text: &String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let news = goals::news(store, goal)?;
    let part_only = goals::part_of(&goal.change).is_some();
    let left = goals::left_behind(goal).into_iter().map(folded);
    let left: Vec<String> = left
        .map(|line| goals::in_full(store, line, &news.sentences))
        .collect();
    let again = goals::read_again(store, goal);
    let new = |mut text: String, sentences: &[String]| {
        let ids = Vec::from_iter(partly(store, goal, sentences)).join(", ");
        if !ids.is_empty() {
            text.push_str(&BLOCKS.fill("small-new-partly", &[("ids", &ids)]));
        }
        text
    };
    if news.sentences.is_empty() {
        line(BLOCKS.get("small-new-nothing"));
    } else if news.whole {
        line(&new(BLOCKS.get("small-new-whole").into(), &news.sentences));
    } else {
        for sentence in &news.sentences {
            // A line below shows it beside the quote it stands in for.
            let shown = format!("nearest now \"{}\"", folded(sentence));
            let mut stale = (left.iter()).filter(|l| STALE.iter().any(|b| l.starts_with(b)));
            if !stale.any(|line| line.contains(&shown)) {
                let text = BLOCKS.fill("small-new", &[("sentence", sentence)]);
                line(&new(text, std::slice::from_ref(sentence)));
            }
        }
    }
    for hint in left {
        if said.insert(hint.clone()) {
            line(&hint);
        }
    }
    if !again.is_empty() {
        line(&BLOCKS.fill("small-read-again", &[("ids", &again.join(", "))]));
    }
    if part_only {
        let rest = goals::unread_sentences(store, &doc, &section).len();
        let rest = rest.saturating_sub(news.sentences.len()).to_string();
        line(&BLOCKS.fill("small-part", &[("count", &rest)]));
    }
    let title = match part.title.is_empty() {
        true => goal.target.as_str(),
        false => part.title.as_str(),
    };
    s.push('\n');
    if !part_only {
        let text = BLOCKS.fill("small-text", &[("title", title)]);
        s.push_str(&format!("{text}\n\n{}\n\n", body(part)));
    }
    let reworded = reworded(store, goal);
    let requirements = &store.graph.requirements;
    let here = requirements.iter().filter(|(_, r)| {
        let mut sources = r.sources.iter().filter(|s| s.doc == doc);
        sources.any(|s| goals::owning_section(store, &doc, &s.section) == section)
    });
    let rows: Vec<String> = here
        .map(|(id, r)| row(store, id, r, reworded.contains(id)))
        .collect();
    let list = |head: &str, rows: &[String]| format!("{}\n\n{}", BLOCKS.get(head), rows.concat());
    s.push_str(&match rows.is_empty() {
        true => format!("{}\n", BLOCKS.get("small-requirements-none")),
        false => list("small-requirements", &rows),
    });
    let elsewhere: Vec<String> = elsewhere(goal)
        .into_iter()
        .filter_map(|id| Some(row(store, id, requirements.get(id)?, true)))
        .filter(|row| said.insert(row.clone()))
        .collect();
    if !elsewhere.is_empty() {
        s.push_str(&format!(
            "\n{}",
            list("small-requirements-elsewhere", &elsewhere)
        ));
    }
    Some(s)
}

// The text under a heading.
fn body(part: &Section) -> &str {
    let rest = part.raw.split_once('\n').map_or("", |(_, rest)| rest);
    match part.kind.as_str() {
        "heading" => rest.trim(),
        _ => part.raw.trim(),
    }
}

// The facts that say only a part of some sentences.
fn partly(store: &Store, goal: &Goal, sentences: &[String]) -> BTreeSet<String> {
    let again = goals::read_again(store, goal);
    let ids = sentences.iter();
    let ids = ids.flat_map(|s| goals::quoted_in_part(store, &goal.target, s));
    ids.filter(|id| !again.contains(id)).collect()
}

// The requirements whose statement can change with the goal: the ones it asks to read again,
// and the ones that say a part of a new sentence.
fn reworded(store: &Store, goal: &Goal) -> BTreeSet<String> {
    let stale = goal.change["staleAnchors"].as_array().into_iter().flatten();
    let moved = &goal.change["dirty"]["movedHere"];
    let moved = moved.as_array().into_iter().flatten();
    let asked = stale.chain(moved.map(|m| &m["anchor"]));
    let asked = asked.filter_map(|id| id.as_str().map(String::from));
    let news = goals::news(store, goal);
    let partly = news.map(|news| partly(store, goal, &news.sentences));
    let criteria = &store.graph.criteria;
    let owner = |id: String| match criteria.get(&id) {
        Some(criterion) => criterion.requirement.clone(),
        None => id,
    };
    asked
        .chain(partly.into_iter().flatten().map(owner))
        .collect()
}

// The requirements of another section that a line begins with.
fn elsewhere(goal: &Goal) -> Vec<&str> {
    let lines = goals::left_behind(goal).into_iter();
    let first = lines.filter_map(|line| line.split(' ').next());
    first.filter(|id| id.starts_with("req:")).collect()
}

// One requirement. What hangs on its statement follows when the statement can change.
fn row(store: &Store, id: &str, r: &Requirement, whole: bool) -> String {
    let mut s = format!("- {id} ({}): {}\n", r.entities.join(", "), r.statement);
    if !whole {
        return s;
    }
    let mut line = |text: String| s.push_str(&format!("  - {text}\n"));
    if !r.edges.is_empty() {
        let edges: Vec<String> = r.edges.iter().map(edge_text).collect();
        line(format!("edges: {}", edges.join("; ")));
    }
    if let Some(transition) = &r.transition {
        line(format!("transition: {}", transition_text(transition)));
    }
    for id in store.criteria_of(id) {
        let criterion = &store.graph.criteria[&id];
        // It was written for the statement. The others stand on a sentence of their own.
        let mark = if criterion.source.is_none() {
            " (derived)"
        } else {
            ""
        };
        line(format!("{id}{mark}: {}", criterion.statement));
    }
    s
}
