// A topic somebody looks for: the sections that say its words, best first, each with the
// sentence that says most of them and the files behind it. Words count, not meaning.
// Mirrors docs/compiler/trace.md#topics.
use super::items::place;
use super::links::Holder;
use super::world::{Part, World};
use crate::limits::TRACE_REQUIREMENTS;
use crate::llm::truncate;
use crate::store::CONTENT_STOP;
use serde_json::{json, Value};
use std::collections::BTreeSet;

// How many sentences show why a section matches, and how much of each.
const SAYS: usize = 3;
const QUOTED: usize = 200;
// How many equal words stay before the first one a long sentence is shown for.
const BEFORE: usize = 6;
// How many files one section names.
const FILES: usize = 8;
// What is longer than this many words holds some of them by chance.
const LONG_SENTENCE: f64 = 12.0;
const LONG_SECTION: f64 = 150.0;

// The words of a query, each with what it says about a text that holds it.
#[derive(Default)]
pub(super) struct Topic {
    words: Vec<(String, f64)>,
    // Words nothing in the documents or the graph says.
    pub(super) absent: Vec<String>,
}

// One section that says a topic.
pub(super) struct Hit {
    pub(super) doc: String,
    pub(super) section: String,
    pub(super) says: Vec<String>,
}

fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

// Whether two words are forms of one, e.g. `entity` and `entities`: one beginning, and an
// ending of at most three letters. A short word only takes a plural, so `log` is in `logs`
// and not in `logic`.
fn kin(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if short == long {
        return true;
    }
    let same = short.chars().zip(long.chars()).take_while(|(x, y)| x == y);
    let same = same.count();
    let (short_len, long_len) = (short.chars().count(), long.chars().count());
    if short_len < 4 {
        return same == short_len && long.ends_with('s') && long_len == short_len + 1;
    }
    same >= 4 && same + 1 >= short_len && long_len - same <= 3
}

impl Topic {
    // The words of a query that say something, weighed by how few texts hold them.
    fn of(query: &str, texts: &[Vec<String>]) -> Topic {
        let mut words = words_of(query);
        words.retain(|w| w.chars().count() > 1);
        words.sort();
        words.dedup();
        if words.iter().any(|w| !CONTENT_STOP.contains(&w.as_str())) {
            words.retain(|w| !CONTENT_STOP.contains(&w.as_str()));
        }
        let mut topic = Topic::default();
        for word in words {
            let holds = |text: &&Vec<String>| text.iter().any(|t| kin(t, &word));
            match texts.iter().filter(holds).count() {
                0 => topic.absent.push(word),
                n => {
                    let weight = (1.0 + texts.len() as f64 / n as f64).ln();
                    topic.words.push((word, weight));
                }
            }
        }
        topic
    }

    fn total(&self) -> f64 {
        self.words.iter().map(|(_, weight)| weight).sum()
    }

    // Which of the words a text says.
    fn held(&self, text: &[String]) -> Vec<bool> {
        let words = self.words.iter();
        words
            .map(|(word, _)| text.iter().any(|t| kin(t, word)))
            .collect()
    }

    fn weigh(&self, held: &[bool]) -> f64 {
        let held = self.words.iter().zip(held).filter(|(_, held)| **held);
        held.map(|((_, weight), _)| weight).sum()
    }

    // What a text says of the topic, or nothing when it says less than half.
    fn in_text(&self, text: &str) -> Option<f64> {
        let said = self.weigh(&self.held(&words_of(text)));
        self.is_enough(said).then_some(said)
    }

    fn is_enough(&self, said: f64) -> bool {
        said * 2.0 > self.total()
    }

    // The sentences of a section that say the topic between them, then the others that say
    // it, in the order of the text, and what the best one says alone. A short sentence says
    // it more plainly than a long one.
    fn says(&self, part: &Part) -> (Vec<String>, f64) {
        let sentences: Vec<(Vec<bool>, f64)> = (part.sentences.iter())
            .map(|sentence| {
                let words = words_of(sentence);
                (self.held(&words), plainly(words.len(), LONG_SENTENCE))
            })
            .collect();
        let mut said = vec![false; self.words.len()];
        let mut out: BTreeSet<usize> = BTreeSet::new();
        let mut best = 0.0;
        while out.len() < SAYS {
            let mut next: Option<(usize, f64)> = None;
            for (n, (held, plain)) in sentences.iter().enumerate() {
                let new: Vec<bool> = held.iter().zip(&said).map(|(h, s)| *h && !*s).collect();
                let adds = self.weigh(&new) * plain;
                if adds > next.map_or(0.0, |(_, most)| most) {
                    next = Some((n, adds));
                }
            }
            let Some((n, adds)) = next else { break };
            if out.is_empty() {
                best = adds;
            }
            out.insert(n);
            for (said, held) in said.iter_mut().zip(&sentences[n].0) {
                *said |= *held;
            }
        }
        let whole = |n: &usize| self.is_enough(self.weigh(&sentences[*n].0));
        for n in (0..sentences.len()).filter(whole) {
            if out.len() < SAYS {
                out.insert(n);
            }
        }
        let out = out.iter().map(|n| self.cut(&part.sentences[*n]));
        (out.collect(), best)
    }

    // A long sentence starts a few words before the first one of the topic.
    fn cut(&self, sentence: &str) -> String {
        if sentence.chars().count() <= QUOTED {
            return sentence.to_string();
        }
        let words: Vec<&str> = sentence.split_whitespace().collect();
        let first = words
            .iter()
            .position(|word| self.held(&words_of(word)).contains(&true));
        match first.unwrap_or(0).saturating_sub(BEFORE) {
            0 => truncate(sentence, QUOTED),
            from => truncate(&format!("\u{2026} {}", words[from..].join(" ")), QUOTED),
        }
    }
}

// The texts that say a word of a query, what says most of it first, and how many those are.
// The others follow in their order.
pub fn closest_first(query: &str, texts: &[String]) -> (Vec<usize>, usize) {
    let texts: Vec<Vec<String>> = texts.iter().map(|text| words_of(text)).collect();
    let topic = Topic::of(query, &texts);
    let said = texts.iter().map(|text| topic.weigh(&topic.held(text)));
    let mut order: Vec<(f64, usize)> = said.zip(0..).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let say_it = order.iter().filter(|(said, _)| *said > 0.0).count();
    (order.into_iter().map(|(_, n)| n).collect(), say_it)
}

fn plainly(words: usize, long: f64) -> f64 {
    (long / words.max(1) as f64).min(1.0)
}

impl World {
    // Every section that says a topic, best first: by its text on disk, then by what the
    // graph states there.
    pub(super) fn look_up(&self, query: &str) -> (Topic, Vec<Hit>) {
        let parts: Vec<(&String, &Part)> = (self.docs.iter())
            .flat_map(|(doc, d)| d.parts.iter().map(move |part| (doc, part)))
            .collect();
        let mut texts: Vec<Vec<String>> = (parts.iter())
            .map(|(_, part)| words_of(&format!("{} {}", part.title, part.text)))
            .collect();
        let stated: Vec<(usize, &String, Vec<String>)> = (self.sets.iter().enumerate())
            .flat_map(|(set, view)| {
                let requirements = view.store.graph.requirements.iter();
                requirements.map(move |(id, r)| (set, id, words_of(&r.statement)))
            })
            .collect();
        texts.extend(stated.iter().map(|(_, _, words)| words.clone()));
        let topic = Topic::of(query, &texts);

        let phrase = super::items::fold(query).to_lowercase();
        let mut found: Vec<(f64, Hit)> = Vec::new();
        for ((doc, part), text) in parts.iter().zip(&texts) {
            let said = topic.weigh(&topic.held(text));
            if !topic.is_enough(said) {
                continue;
            }
            let (says, best) = topic.says(part);
            let said = said * (1.0 + plainly(text.len(), LONG_SECTION)) / 2.0;
            let titled = topic.weigh(&topic.held(&words_of(&part.title)));
            let whole = part.title.to_lowercase().contains(&phrase)
                || part.text.to_lowercase().contains(&phrase);
            let whole = if whole { topic.total() } else { 0.0 };
            found.push((
                said + 2.0 * best + (titled + whole) / 2.0,
                Hit {
                    doc: doc.to_string(),
                    section: part.section.clone(),
                    says,
                },
            ));
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut hits: Vec<Hit> = found.into_iter().map(|(_, hit)| hit).collect();

        for (set, id, words) in &stated {
            if !topic.is_enough(topic.weigh(&topic.held(words))) {
                continue;
            }
            for at in self.places_of(*set, id) {
                let Some((doc, section)) = at.split_once('#') else {
                    continue;
                };
                let known = hits.iter().any(|h| h.doc == doc && h.section == section);
                if !known && self.docs.get(doc).is_some_and(|d| d.has(section)) {
                    hits.push(Hit {
                        doc: doc.into(),
                        section: section.into(),
                        says: Vec::new(),
                    });
                }
            }
        }
        (topic, hits)
    }

    // A section as the answer to a topic: what it says about it and the files behind it.
    // Its name asks for the rest.
    pub(super) fn answer(&self, topic: &Topic, doc: &str, part: &Part, says: &[String]) -> Value {
        let at = place(doc, Some(&part.section));
        let mut v = json!({"section": at, "title": part.title});
        if !says.is_empty() {
            v["says"] = json!(says);
        }
        if let Some(how) = self.change.how(doc, &part.section) {
            v["changed"] = json!(how.name());
        }
        let stated = self.requirements_at(doc, &part.section);
        let mut about: Vec<(f64, (usize, String))> = stated
            .iter()
            .filter_map(|(set, id)| {
                let r = self.sets[*set].store.graph.requirements.get(id)?;
                let text = format!("{} {}", r.statement, self.quotes_of(*set, id).join(" "));
                Some((topic.in_text(&text)?, (*set, id.clone())))
            })
            .collect();
        about.sort_by(|a, b| b.0.total_cmp(&a.0));
        about.truncate(TRACE_REQUIREMENTS);
        if !about.is_empty() {
            let about: Vec<(usize, String)> = about.into_iter().map(|(_, one)| one).collect();
            v["requirements"] = self.stated_list(&about, TRACE_REQUIREMENTS);
        }
        let more = stated.len() - v["requirements"].as_array().map_or(0, Vec::len);
        if more > 0 {
            v["moreRequirements"] = json!(more);
        }
        let mut files: Vec<String> = Vec::new();
        for holder in self.holders_at(doc, &part.section) {
            let named = match &holder {
                Holder::Link(set, id) => {
                    let link = &self.sets[*set].links[id];
                    let state = self.state(*set, id, link);
                    let now = |path: &String| state.moved.get(path).unwrap_or(path).clone();
                    link.files.keys().map(now).collect()
                }
                Holder::Row(set, n) => self.sets[*set].bound[*n].files.clone(),
            };
            for file in named {
                if !files.contains(&file) {
                    files.push(file);
                }
            }
        }
        if files.len() > FILES {
            v["moreFiles"] = json!(files.len() - FILES);
            files.truncate(FILES);
        }
        if !files.is_empty() {
            v["files"] = json!(files);
        }
        let carried: BTreeSet<String> = (self.components().iter())
            .filter(|c| (c.stated.iter()).any(|(d, s)| d == doc && *s == part.section))
            .map(|c| self.wire(c.set, &c.id))
            .collect();
        if !carried.is_empty() {
            v["components"] = json!(carried);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_matches_its_other_forms_and_no_other_word() {
        for (a, b) in [
            ("log", "logs"),
            ("entity", "entities"),
            ("remind", "reminders"),
            ("exceeded", "exceeds"),
            ("policy", "policies"),
            ("limit", "limited"),
        ] {
            assert!(kin(a, b) && kin(b, a), "{a} {b}");
        }
        for (a, b) in [
            ("log", "catalog"),
            ("log", "logic"),
            ("contact", "contain"),
            ("event", "eventually"),
            ("order", "ordinary"),
            ("card", "cart"),
        ] {
            assert!(!kin(a, b) && !kin(b, a), "{a} {b}");
        }
    }

    #[test]
    fn a_rare_word_says_more_than_a_common_one() {
        let texts: Vec<Vec<String>> = ["a log limit", "the limit", "one limit", "no limit"]
            .iter()
            .map(|t| words_of(t))
            .collect();
        let topic = Topic::of("the logs limit fax", &texts);
        assert_eq!(topic.absent, ["fax"]);
        let weight = |word: &str| topic.words.iter().find(|(w, _)| w == word).unwrap().1;
        assert!(weight("logs") > weight("limit"));
        assert!(topic.in_text("Logs are cut.").is_some());
        assert!(topic.in_text("A limit holds.").is_none());

        let long = format!(
            "{} before it reaches the log limit of a run",
            "so it goes ".repeat(20)
        );
        assert_eq!(topic.cut("Logs are cut."), "Logs are cut.");
        assert!(topic
            .cut(&long)
            .starts_with("\u{2026} it goes before it reaches the log"));
    }
}
