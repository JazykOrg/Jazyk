// What the change did to the sentences of a section, each cut to the words around the
// difference. Mirrors docs/compiler/trace.md#trace-tool.
use super::change::sentence_hash;
use super::links::telling;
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
        let key = (doc.to_string(), part.section.clone());
        let added = self.change.sections.get(&key).into_iter().flatten();
        let mut before = self.change.sentences_before(doc, &part.section).to_vec();
        if !before.is_empty() {
            // A sentence that stands somewhere in the changed documents only moved.
            let standing: BTreeSet<String> = self
                .change
                .sections
                .keys()
                .map(|(doc, _)| doc)
                .chain([&key.0])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter_map(|doc| self.docs.get(doc))
                .flat_map(|d| d.parts.iter().flat_map(|p| &p.sentences))
                .map(|s| sentence_hash(s))
                .collect();
            before.retain(|s| !standing.contains(&sentence_hash(s)));
        }
        let mut out: Vec<Value> = Vec::new();
        for now in added {
            let want = telling(now);
            let nearest = before
                .iter()
                .enumerate()
                .map(|(i, was)| {
                    let have = telling(was);
                    (want.intersection(&have).count(), want.len() + have.len(), i)
                })
                // At least half the words of both, else it is another sentence.
                .filter(|(shared, words, _)| *shared > 0 && shared * 4 >= *words)
                .max_by_key(|(shared, _, i)| (*shared, std::cmp::Reverse(*i)));
            out.push(match nearest {
                Some((_, _, i)) => {
                    let (was, now) = windows(&before.remove(i), now);
                    json!({"was": was, "now": now})
                }
                None => json!({"now": truncate(now, QUOTED)}),
            });
        }
        out.extend(
            before
                .iter()
                .map(|was| json!({"was": truncate(was, QUOTED)})),
        );
        let more = out.len().saturating_sub(SHOWN);
        out.truncate(SHOWN);
        (out, more)
    }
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
