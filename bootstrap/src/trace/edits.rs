// What the change did to the sentences of a section, each cut to the words around the
// difference. Mirrors docs/compiler/trace.md#trace-tool.
use super::change::sentence_hash;
use super::items::fold;
use super::links::{is_version, telling};
use super::world::{Part, World};
use crate::llm::truncate;
use serde_json::{json, Value};
use std::collections::BTreeSet;

// How many edits of one section a reply shows.
const SHOWN: usize = 3;
// How many equal words stay on each side of a difference.
const AROUND: usize = 6;
const QUOTED: usize = 200;

impl World {
    // The edits of a section, and how many more there are.
    pub fn edits(&self, doc: &str, part: &Part) -> (Vec<Value>, usize) {
        let at = (doc.to_string(), part.section.clone());
        let homes = self.homes(&at);
        let here: BTreeSet<String> = part.sentences.iter().map(|s| sentence_hash(s)).collect();
        let mut before: Vec<(&String, Option<String>)> = homes
            .iter()
            .flat_map(|(doc, section)| self.change.sentences_before(doc, section))
            .filter(|s| !here.contains(&sentence_hash(s)))
            .map(|s| (s, self.went(&at, s)))
            .collect();
        // What is gone tells more than what the reader finds elsewhere.
        before.sort_by_key(|(_, to)| to.is_some());
        let mut came = self.came(doc, part);
        // All of a new section is new.
        came.retain(|(_, from)| from.is_some() || !homes.is_empty());
        came.sort_by_key(|(_, from)| from.is_none());
        let (mut out, mut new): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());
        for (now, from) in came {
            let want = telling(now);
            let nearest = before
                .iter()
                .enumerate()
                .map(|(i, (was, _))| {
                    let have = telling(was);
                    (want.intersection(&have).count(), want.len() + have.len(), i)
                })
                .filter(|(shared, words, _)| is_version(*shared, *words))
                .max_by_key(|(shared, _, i)| (*shared, std::cmp::Reverse(*i)));
            let mut edit = json!({"now": truncate(now, QUOTED)});
            if let Some(from) = from {
                edit["from"] = json!(from);
            }
            match nearest {
                Some((_, _, i)) => {
                    let (was, to) = before.remove(i);
                    let (was, now) = windows(was, now);
                    edit["now"] = json!(now);
                    out.push(with_was(edit, &was, to));
                }
                None => new.push(edit),
            }
        }
        // The document still shows what came. What changed and what went it does not.
        out.extend(before.into_iter().map(|(was, to)| {
            let was = truncate(was, QUOTED);
            with_was(json!({}), &was, to)
        }));
        out.extend(new);
        let more = out.len().saturating_sub(SHOWN);
        out.truncate(SHOWN);
        (out, more)
    }
}

fn with_was(mut edit: Value, was: &str, to: Option<String>) -> Value {
    edit["was"] = json!(was);
    if let Some(to) = to {
        edit["to"] = json!(to);
    }
    edit
}

// The sentences an edit takes out of a text, and the ones it brings.
pub fn replaced(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
    let (was, now) = (crate::md::sentences(old), crate::md::sentences(new));
    let hashes =
        |list: &[String]| -> BTreeSet<_> { list.iter().map(|s| sentence_hash(s)).collect() };
    let (before, after) = (hashes(&was), hashes(&now));
    let mut out = (was, now);
    out.0.retain(|s| !after.contains(&sentence_hash(s)));
    out.1.retain(|s| !before.contains(&sentence_hash(s)));
    // A heading, a code block, or the space between is no sentence.
    if out.0.is_empty() && out.1.is_empty() {
        let whole = |text: &str| {
            Some(fold(text))
                .filter(|t| !t.is_empty())
                .into_iter()
                .collect()
        };
        out = (whole(old), whole(new));
    }
    out
}

// Two versions of a sentence, each cut to the words that differ and a few around them.
fn windows(was: &str, now: &str) -> (String, String) {
    let (a, b): (Vec<&str>, Vec<&str>) = (
        was.split_whitespace().collect(),
        now.split_whitespace().collect(),
    );
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let cut = |words: &[&str]| {
        let from = start.saturating_sub(AROUND);
        let to = (words.len() - end + AROUND).min(words.len());
        let mut text = words[from..to].join(" ");
        if from > 0 {
            text.insert_str(0, "\u{2026} ");
        }
        if to < words.len() {
            text.push_str(" \u{2026}");
        }
        truncate(&text, QUOTED)
    };
    (cut(&a), cut(&b))
}

#[cfg(test)]
mod tests {
    use super::windows;

    #[test]
    fn a_long_sentence_is_cut_to_what_differs() {
        let long = |n: &str| {
            format!("Session budgets hold twenty four rounds in every batch, {n} sections per document, and a flat stop for the embedded agent")
        };
        assert_eq!(
            windows(&long("40"), &long("48")),
            (
                "\u{2026} twenty four rounds in every batch, 40 sections per document, and a flat \u{2026}".to_string(),
                "\u{2026} twenty four rounds in every batch, 48 sections per document, and a flat \u{2026}".to_string(),
            )
        );
        assert_eq!(
            windows("It rings.", "It rings twice."),
            ("It rings.".to_string(), "It rings twice.".to_string())
        );
        // One version is the start of the other.
        assert_eq!(
            windows("It rings", "It rings twice"),
            ("It rings".to_string(), "It rings twice".to_string())
        );
    }
}
