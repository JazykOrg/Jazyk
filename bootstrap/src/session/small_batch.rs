// A small batch of a conversation: what its goals need, said once.
// Mirrors docs/frontends/mcp.md#a-small-batch.
use super::prompt::{opening_contract, Contract, Delivered, Form, BLOCKS, NOTHING_NEW, SECTION};
use crate::context::{edge_text, transition_text};
use crate::goals;
use crate::limits::{SMALL_BATCH_CHARS, SMALL_BATCH_SECTIONS, SMALL_BATCH_SENTENCES};
use crate::model::{split_section_ref, Goal, Requirement, Section};
use crate::store::Store;
use std::collections::BTreeSet;

// How to record a few new sentences.
// Mirrors docs/compiler/goals/reconcile-section.md#a-few-new-sentences.
const FEW_SENTENCES: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/payloads/goals/prompts/goals/reconcile-section-few-sentences.md"
));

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

// The contracts, then one block per goal.
pub(super) fn prompt(store: &Store, goals: &[Goal], delivered: &Delivered) -> String {
    let mut s = opening_contract(Contract::Reading, delivered);
    let form = Form::of_small(store, goals);
    s.push_str(&format!("\n{}\n\n", BLOCKS.get("small-contract")));
    if form.is_told(SECTION, delivered) {
        s.push_str(&BLOCKS.fill("goal-contract-delivered", &[("kind", SECTION)]));
    } else {
        let contract = match form {
            Form::NothingNew => NOTHING_NEW,
            _ => FEW_SENTENCES,
        };
        // Its headings stand below the one above.
        s.push_str(&contract.trim().replace("\n## ", "\n### "));
    }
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
    let news = goals::news(store, &goal.target)?;
    if news.sentences.is_empty() {
        line(BLOCKS.get("small-new-nothing"));
    } else if news.whole {
        line(BLOCKS.get("small-new-whole"));
    } else {
        for sentence in &news.sentences {
            line(&BLOCKS.fill("small-new", &[("sentence", sentence)]));
        }
    }
    for hint in goals::left_behind(goal) {
        // A quoted line break would end the item.
        let hint = hint.split_whitespace().collect::<Vec<_>>().join(" ");
        if said.insert(hint.clone()) {
            line(&hint);
        }
    }
    let again = goals::read_again(store, goal);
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
    let named = named(goal);
    let here = store.graph.requirements.iter().filter(|(_, r)| {
        let mut sources = r.sources.iter().filter(|s| s.doc == doc);
        sources.any(|s| goals::owning_section(store, &doc, &s.section) == section)
    });
    let rows: Vec<String> = here
        .map(|(id, r)| row(store, id, r, named.contains(id.as_str())))
        .collect();
    match rows.is_empty() {
        true => s.push_str(&format!("{}\n", BLOCKS.get("small-requirements-none"))),
        false => s.push_str(&format!(
            "{}\n\n{}",
            BLOCKS.get("small-requirements"),
            rows.concat()
        )),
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
