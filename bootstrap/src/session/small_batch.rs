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

// Whether some goals only read sections and hold little of everything.
pub fn is_small(store: &Store, goals: &[Goal]) -> bool {
    goals.len() <= SMALL_BATCH_SECTIONS
        && goals.iter().all(|goal| goal.kind == SECTION)
        && is_short(store, goals)
        && goals::new_sentences(store, goals).is_some_and(|n| n <= SMALL_BATCH_SENTENCES)
}

// Whether a conversation takes some goals in one batch, whatever documents they are about.
// Mirrors docs/frontends/mcp.md#one-batch-for-an-edit.
pub fn joins(store: &Store, goals: &[Goal]) -> bool {
    match goals.iter().all(|goal| goal.kind == "place-anchors") {
        true => is_short(store, goals),
        false => is_small(store, goals),
    }
}

fn is_short(store: &Store, goals: &[Goal]) -> bool {
    let sizes = goals.iter().map(|goal| crate::board::estimate(store, goal));
    sizes.sum::<usize>() <= SMALL_BATCH_CHARS
}

// The parts of the contract that some goals need.
fn parts(store: &Store, goals: &[Goal]) -> BTreeSet<&'static str> {
    let mut parts = BTreeSet::from(["start", "mark"]);
    for goal in goals {
        if goals::news(store, &goal.target).is_some_and(|news| !news.sentences.is_empty()) {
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
                "left" => LINES.iter().any(|(part, _)| new(part)),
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
    let left: Vec<String> = goals::left_behind(goal).into_iter().map(folded).collect();
    let news = goals::news(store, &goal.target)?;
    let again = goals::read_again(store, goal);
    // The facts that say only a part of some sentences.
    let partly = |sentences: &[String]| -> BTreeSet<String> {
        let ids = sentences.iter();
        let ids = ids.flat_map(|s| goals::quoted_in_part(store, &goal.target, s));
        ids.filter(|id| !again.contains(id)).collect()
    };
    let new = |mut text: String, sentences: &[String]| {
        let ids = Vec::from_iter(partly(sentences)).join(", ");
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
    let title = match part.title.is_empty() {
        true => goal.target.as_str(),
        false => part.title.as_str(),
    };
    s.push_str(&format!(
        "\n{}\n\n",
        BLOCKS.fill("small-text", &[("title", title)])
    ));
    s.push_str(&format!("{}\n\n", body(part)));
    let partly = partly(&news.sentences);
    let criteria = &store.graph.criteria;
    let mut named = named(goal);
    named.extend(partly.iter().map(|id| match criteria.get(id) {
        Some(criterion) => criterion.requirement.as_str(),
        None => id.as_str(),
    }));
    let requirements = &store.graph.requirements;
    let here = requirements.iter().filter(|(_, r)| {
        let mut sources = r.sources.iter().filter(|s| s.doc == doc);
        sources.any(|s| goals::owning_section(store, &doc, &s.section) == section)
    });
    let rows: Vec<String> = here
        .map(|(id, r)| row(store, id, r, named.contains(id.as_str())))
        .collect();
    let list = |head: &str, rows: &[String]| format!("{}\n\n{}", BLOCKS.get(head), rows.concat());
    s.push_str(&match rows.is_empty() {
        true => format!("{}\n", BLOCKS.get("small-requirements-none")),
        false => list("small-requirements", &rows),
    });
    // A line that begins with a requirement is about one that stands in another section.
    let lines = goals::left_behind(goal).into_iter();
    let elsewhere: Vec<String> = lines
        .filter_map(|line| {
            let id = line.split(' ').next().filter(|id| id.starts_with("req:"))?;
            Some(row(store, id, requirements.get(id)?, true))
        })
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

// The requirements whose statement the goal asks to read again.
fn named(goal: &Goal) -> BTreeSet<&str> {
    let stale = goal.change["staleAnchors"].as_array().into_iter().flatten();
    let moved = &goal.change["dirty"]["movedHere"];
    let moved = moved.as_array().into_iter().flatten();
    stale
        .chain(moved.map(|m| &m["anchor"]))
        .filter_map(|id| id.as_str())
        .collect()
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
        line(format!("{id}: {}", store.graph.criteria[&id].statement));
    }
    s
}
