// The words of statements and names, quotes, and the search over names.
use super::*;
use std::cell::RefCell;

pub(crate) fn normalize(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// The function words that say nothing about what a text is about: articles, prepositions,
// pronouns, auxiliaries, quantifiers.
// Mirrors docs/compiler/goals/review-entity.md#near-order.
pub(crate) const CONTENT_STOP: [&str; 113] = [
    "the", "a", "an", "shall", "to", "of", "in", "on", "for", "is", "are", "be", "or", "and", "if",
    "with", "by", "it", "its", "when", "then", "that", "which", "this", "system", "not", "no",
    "only", "all", "each", "at", "as", "from", "into", "than", "has", "have", "had", "having",
    "their", "they", "them", "there", "these", "those", "once", "need", "needs", "must", "may",
    "can", "will", "would", "should", "could", "do", "does", "did", "done", "any", "some", "one",
    "two", "per", "before", "after", "within", "without", "every", "more", "less", "so", "up",
    "down", "out", "over", "under", "about", "also", "both", "either", "other", "such", "own",
    "same", "here", "where", "how", "what", "while", "until", "since", "because", "but", "however",
    "yet", "who", "whose", "whom", "was", "were", "been", "being", "get", "gets", "got", "make",
    "makes", "made", "use", "uses", "used", "via",
];

// The one stemmer, in two stages. The suffix stage drops one of "ing", "ed", "s"
// from a word long enough to keep three letters: the vocabulary of the goal hints and
// the lookalike name tokens, whose stems ride in change records and remembered
// lookalike scores. Mirrors docs/compiler/goals/dedupe-candidates.md#the-lookalike-score.
pub(crate) fn suffix_stem(t: &str) -> String {
    for suffix in ["ing", "ed", "s"] {
        if t.len() > suffix.len() + 2 && t.ends_with(suffix) {
            return t[..t.len() - suffix.len()].to_string();
        }
    }
    t.to_string()
}

// The stem that statements are compared by: the suffix stage, then a trailing "e", so
// "files" and "filed" both land on "fil" and "reverses" meets "reversed".
// Mirrors docs/compiler/goals/review-entity.md#near-order.
pub(crate) fn content_stem(t: &str) -> String {
    let mut s = suffix_stem(t);
    if s.len() > 3 && s.ends_with('e') {
        s.pop();
    }
    s
}

// A content token: not a stop word, and three letters or more unless it is a number.
pub(crate) fn is_content_token(t: &str) -> bool {
    static STOP: std::sync::LazyLock<std::collections::HashSet<&str>> =
        std::sync::LazyLock::new(|| CONTENT_STOP.into_iter().collect());
    !t.is_empty() && !STOP.contains(t) && (t.len() >= 3 || t.chars().all(|c| c.is_ascii_digit()))
}

// The content words of a statement in order, each stem with the word as written.
pub(super) fn content_words(
    statement: &str,
    stem: fn(&str) -> String,
) -> impl Iterator<Item = (String, String)> {
    let text = normalize_statement(statement);
    let words = text.split(' ').filter(|word| is_content_token(word));
    let words = words.map(|word| (stem(word), word.to_string()));
    let words: Vec<_> = words.filter(|(stem, _)| is_content_token(stem)).collect();
    words.into_iter()
}

// The stems of an entity's own names, which are no content of a statement about it.
pub(super) fn name_stems(
    entity: &Entity,
    stem: fn(&str) -> String,
) -> impl Iterator<Item = String> + '_ {
    let names = std::iter::once(&entity.name).chain(&entity.aliases);
    names.flat_map(move |name| {
        let text = normalize_statement(name);
        text.split(' ').map(stem).collect::<Vec<_>>()
    })
}

// Punctuation-insensitive statement normalization: the requirement natural key. A comma
// or spacing edit to a sentence keeps matching its existing requirement.
// The punctuation-insensitive form of a statement (graph.md#mutations): case,
// spacing, and punctuation fall away, but a comparison operator, a sign, and a
// decimal point stay, since `x > 30` and `x < 30` are different facts.
pub(crate) fn normalize_statement(s: &str) -> String {
    let chars: Vec<char> = s.to_lowercase().chars().collect();
    let mut tokens: Vec<String> = Vec::new();
    let mut tok = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1).copied();
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if c.is_alphanumeric() || (c == '.' && digit(prev) && digit(next)) {
            tok.push(c);
            continue;
        }
        // A sign is a minus right before a digit that does not follow a word (`-1`,
        // not `2024-09` or `read-only`).
        let sign = c == '-' && digit(next) && !prev.is_some_and(|p| p.is_alphanumeric());
        if !tok.is_empty() {
            tokens.push(std::mem::take(&mut tok));
        }
        if sign {
            tok.push('-');
        } else if "<>=!≤≥≠+*/%".contains(c) {
            tokens.push(c.to_string());
        }
    }
    if !tok.is_empty() {
        tokens.push(tok);
    }
    tokens.join(" ")
}

// Same fact reworded: one statement's content tokens contained in the other's. A
// resumed build often re-extracts "X" as "X using Y" from the same sentence; that is
// one fact, not two. The loose form serves the stale-anchor path, where the dead quote
// is the signal that a statement is being re-recorded.
pub(crate) fn statement_subsumes(a: &str, b: &str) -> bool {
    let toks = |s: &str| -> std::collections::BTreeSet<String> {
        normalize_statement(s)
            .split(' ')
            .map(String::from)
            .collect()
    };
    let (ta, tb) = (toks(a), toks(b));
    !ta.is_empty() && !tb.is_empty() && (ta.is_subset(&tb) || tb.is_subset(&ta))
}

// The tight form for two statements quoting the same live sentence: two facts from one
// sentence share most of their words too ("An Order is paid within 21 days of
// placement" inside "When an Order is not paid within 21 days of placement, Orderly
// cancels it"), so a rewording may add at most two tokens and no negation.
// Mirrors docs/compiler/tools.md#write-tools.
// The obligation modals are set aside and an `-s` or `-ies` ending reduced, so "empties"
// restates "shall empty"; `can`, `should`, and `may` change what is required and count.
pub(crate) fn statement_rewords(a: &str, b: &str) -> bool {
    const NEGATIONS: [&str; 12] = [
        "not",
        "never",
        "no",
        "unless",
        "except",
        "otherwise",
        "cannot",
        // A permission or a recommendation is not the obligation.
        "can",
        "may",
        "should",
        "might",
        "could",
    ];
    let toks = |s: &str| -> std::collections::BTreeSet<String> {
        normalize_statement(s)
            .split(' ')
            .filter(|w| !["shall", "must", "will"].contains(w))
            .map(|w| {
                if w.len() > 4 && w.ends_with("ies") {
                    format!("{}y", &w[..w.len() - 3])
                } else if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
                    w[..w.len() - 1].to_string()
                } else {
                    w.to_string()
                }
            })
            .collect()
    };
    let (ta, tb) = (toks(a), toks(b));
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let (small, large) = if ta.len() <= tb.len() {
        (&ta, &tb)
    } else {
        (&tb, &ta)
    };
    small.is_subset(large)
        && large.len() - small.len() <= 2
        && !large
            .difference(small)
            .any(|t| NEGATIONS.contains(&t.as_str()))
}

pub(crate) fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// Whitespace-insensitive containment: a quote wrapped across source lines still locates.
pub fn text_contains(hay: &str, needle: &str) -> bool {
    let (h, n) = (collapsed(hay), collapsed(needle));
    !n.is_empty() && h.contains(&n)
}

// The quote checks of one pass over many sources. A section is asked about every quote
// taken from it, so its collapsed text is computed at the first one and kept.
pub(super) struct QuoteChecks<'a> {
    docs: &'a BTreeMap<String, DocRecord>,
    texts: RefCell<BTreeMap<(&'a str, &'a str), String>>,
}

impl<'a> QuoteChecks<'a> {
    pub(super) fn new(docs: &'a BTreeMap<String, DocRecord>) -> Self {
        QuoteChecks {
            docs,
            texts: RefCell::default(),
        }
    }

    // Where a source's quote starts in its section's collapsed text; nothing for a section
    // the records do not hold.
    pub(super) fn position(&self, source: &SourceRef) -> Option<Option<usize>> {
        let (doc, record) = self.docs.get_key_value(&source.doc)?;
        let (section, text) = record.sections.get_key_value(&source.section)?;
        let mut texts = self.texts.borrow_mut();
        let text = texts
            .entry((doc.as_str(), section.as_str()))
            .or_insert_with(|| collapsed(&text.raw));
        Some(text.find(&collapsed(&source.quote)))
    }

    // Whether a source's section holds its quote, as `text_contains` answers it.
    pub(super) fn holds(&self, source: &SourceRef) -> bool {
        self.position(source).flatten().is_some() && !source.quote.trim().is_empty()
    }

    // Whether a source's section is known and no longer holds its quote.
    pub(super) fn stale(&self, source: &SourceRef) -> bool {
        self.position(source)
            .is_some_and(|at| at.is_none() || source.quote.trim().is_empty())
    }
}

impl Store {
    // Deterministic search over names and aliases: exact, then substring, then token overlap.
    pub fn search(&self, query: &str) -> Vec<(String, String, String)> {
        let q = normalize(query);
        let q_tokens: BTreeSet<&str> = q.split(' ').collect();
        let mut scored: Vec<(u32, String, String, String)> = Vec::new();
        for (id, e) in &self.graph.entities {
            let mut names = vec![normalize(&e.name)];
            names.extend(e.aliases.iter().map(|a| normalize(a)));
            let mut best: Option<u32> = None;
            for n in &names {
                let tier = if *n == q {
                    Some(0)
                } else if n.contains(&q) || q.contains(n.as_str()) {
                    Some(1)
                } else {
                    let n_tokens: BTreeSet<&str> = n.split(' ').collect();
                    let overlap = q_tokens.intersection(&n_tokens).count();
                    if overlap > 0 {
                        Some(2)
                    } else {
                        None
                    }
                };
                if let Some(t) = tier {
                    best = Some(best.map_or(t, |b: u32| b.min(t)));
                }
            }
            if let Some(t) = best {
                scored.push((
                    t,
                    id.clone(),
                    e.name.clone(),
                    e.definition.clone().unwrap_or_default(),
                ));
            }
        }
        scored.sort();
        scored
            .into_iter()
            .take(8)
            .map(|(_, id, n, d)| (id, n, d))
            .collect()
    }

    pub fn has_section(&self, doc: &str, section: &str) -> bool {
        let record = self.docs.get(doc);
        record.is_some_and(|d| d.sections.contains_key(section))
    }

    // Whether a quote is the heading of a section, which is its title and no body text.
    pub fn is_title(&self, doc: &str, section: &str, quote: &str) -> bool {
        let words = |text: &str| {
            let text = text.trim_start_matches('#').split_whitespace();
            text.collect::<Vec<_>>().join(" ").to_lowercase()
        };
        let record = self.docs.get(doc);
        let title = record
            .and_then(|d| d.sections.get(section))
            .map(|s| &s.title);
        title.is_some_and(|title| !title.trim().is_empty() && words(title) == words(quote))
    }

    // Another section of the document that holds a quote in its text, for one that was filed
    // under the wrong section.
    pub fn section_holding(&self, doc: &str, not: &str, quote: &str) -> Option<&str> {
        let sections = self.docs.get(doc)?.sections.keys().map(String::as_str);
        let mut others = sections.filter(|section| *section != not);
        others.find(|section| {
            self.quote_locates(doc, section, quote) && !self.is_title(doc, section, quote)
        })
    }

    // Whether a quote locates inside the named section (whitespace-insensitive).
    pub fn quote_locates(&self, doc: &str, section: &str, quote: &str) -> bool {
        self.docs
            .get(doc)
            .and_then(|d| d.sections.get(section))
            .map(|s| s.kind != "blob" && text_contains(&s.raw, quote))
            .unwrap_or(false)
    }

    pub fn requirements_referencing(&self, entity_id: &str) -> Vec<String> {
        if let Some(ix) = ScopeIndex::of(self) {
            return ix
                .requirements_of(self)
                .get(entity_id)
                .cloned()
                .unwrap_or_default();
        }
        self.graph
            .requirements
            .iter()
            .filter(|(_, r)| r.entities.iter().any(|e| self.resolve_id(e) == entity_id))
            .map(|(id, _)| id.clone())
            .collect()
    }

    // The one content tokenizer: the statement's normalized words that are content
    // tokens, each stemmed by `stem` and paired with the word as written, minus the
    // given entities' own name tokens under the same stem.
    pub(crate) fn content_token_words(
        &self,
        statement: &str,
        entities: &[String],
        stem: fn(&str) -> String,
    ) -> Vec<(String, String)> {
        let named = entities.iter().map(|e| self.resolve_id(e));
        let named = named.filter_map(|id| self.graph.entities.get(id));
        let names: BTreeSet<String> = named.flat_map(|e| name_stems(e, stem)).collect();
        content_words(statement, stem)
            .filter(|(stemmed, _)| !names.contains(stemmed))
            .collect()
    }

    // Open diagnostic counts by severity, suppressed excluded: the health line that
    // rides beside every verdict. Mirrors docs/compiler/compilation.md#convergence.
    pub fn open_diag_counts(&self) -> BTreeMap<String, u64> {
        // Proposals are questions, counted on their own line
        // (docs/compiler/model/diagnostic.md#ratification-proposals).
        let counted = |d: &&Diagnostic| d.rule != "ratification-pending";
        tally(self.standing_diags().filter(counted).map(|d| &d.severity))
    }

    // The errors and warnings that an agent can do something about, by rule.
    // Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
    pub fn open_rules(&self, about: impl Fn(&Diagnostic) -> bool) -> BTreeMap<String, u64> {
        let mine = |d: &&Diagnostic| {
            d.severity != "info" && !crate::followups::bookkeeping(&d.rule) && about(d)
        };
        tally(self.standing_diags().filter(mine).map(|d| &d.rule))
    }

    fn standing_diags(&self) -> impl Iterator<Item = &Diagnostic> {
        let all = self.graph.diagnostics.values();
        all.filter(|d| d.lifecycle == "open" && d.triage.as_deref() != Some("suppressed"))
    }

    // Open ratification proposals: one per derived or decreed fact that stands.
    pub fn pending_proposals(&self) -> u64 {
        self.graph
            .diagnostics
            .values()
            .filter(|d| d.lifecycle == "open" && d.rule == "ratification-pending")
            .count() as u64
    }
}

// Each name with how often it came.
fn tally<'a>(names: impl Iterator<Item = &'a String>) -> BTreeMap<String, u64> {
    let mut counts = BTreeMap::new();
    for name in names {
        *counts.entry(name.clone()).or_default() += 1;
    }
    counts
}
