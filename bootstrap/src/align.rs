// Alignment: match the fresh section trees against the stored ones, classify every
// change, and carry each anchor (requirement source, entity mention) to the section that
// now holds its text. What is certain applies mechanically; everything else is a proposal
// for the place-anchors turn. Deterministic; no model. Mirrors docs/compiler/alignment.md.
use crate::model::*;
use crate::store::collapsed;
use memchr::memmem::Finder;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

// The alignment thresholds, registry constants (docs/compiler/graph.md#budgets-and-thresholds).
#[derive(Clone, Debug)]
pub struct Thresholds {
    pub move_similarity: f64,
    pub split_coverage: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            move_similarity: crate::limits::ALIGN_MOVE_SIMILARITY,
            split_coverage: crate::limits::ALIGN_SPLIT_COVERAGE,
        }
    }
}

// The least a candidate may score and still be shown to the model.
const CANDIDATE_FLOOR: f64 = 0.3;
// The least a part may be contained in a whole to count toward a split or merge.
const PART_FLOOR: f64 = 0.3;
// The least a further part must add to the whole's coverage to count: the guard that
// keeps a moved section with a loosely similar neighbor from reading as a split.
const PART_MARGIN: f64 = 0.2;
const EXCERPT_CONTEXT: usize = 3;

// A full section reference: document path plus internal reference.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Full {
    pub doc: String,
    pub section: String,
}

impl Full {
    pub fn new(doc: &str, section: &str) -> Full {
        Full {
            doc: doc.to_string(),
            section: section.to_string(),
        }
    }
    pub fn render(&self) -> String {
        format!("{}#{}", self.doc, self.section)
    }
}

// What the deterministic pass concluded for one build.
#[derive(Clone, Debug, Default)]
pub struct AlignPlan {
    // Every computed change except `unchanged`, for the journal and the packs.
    pub ops: Vec<SectionOp>,
    // Byte-identical sections under a new reference: applied without a model.
    pub exact_moves: Vec<(Full, Full)>,
    // Headings renamed in place (same body, same position, new title): the anchors
    // follow the new reference without a model, the section is dirty as an edit.
    pub renames: Vec<(Full, Full)>,
    // Sections at a new place under their old title, with at least half of their text:
    // the same as a rename for the anchors, edited for the reader.
    pub carried: Vec<(Full, Full)>,
    // Anchors whose sentence moved to the one section that can have it, by requirement or
    // entity.
    pub placed: Vec<Went>,
    // The quotes of criteria and attributes, and the section their text went to. No
    // placement asks about them. Mirrors docs/compiler/alignment.md#what-goes-along.
    pub along: Vec<Went>,
    // New sections whose reference and hash are unchanged.
    pub unchanged: BTreeSet<Full>,
    // Sections that only lost sentences to other sections, with those.
    pub thinned: BTreeMap<Full, BTreeSet<Full>>,
    // Anchors the model must place.
    pub proposals: Vec<AnchorProposal>,
    // Anchors with no candidate at all: stale anchors on their old document.
    pub homeless: Vec<(String, Full)>,
}

impl AlignPlan {
    // Some sections, and every one that exchanged something with one of them that `changed`.
    // `beside` names the ones that cannot stand without it.
    // Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
    pub(crate) fn reach(
        &self,
        refreshed: &Refreshed,
        about: impl IntoIterator<Item = Full>,
        changed: &BTreeSet<Full>,
        beside: impl Fn(&Full) -> Vec<Full>,
    ) -> BTreeSet<Full> {
        let full = |at: &String| split_section_ref(at).map(|(doc, at)| Full::new(&doc, &at));
        let sections = [&self.exact_moves, &self.renames, &self.carried];
        let sections = sections.into_iter().flatten();
        let went = [&self.placed, &self.along, &refreshed.placed];
        let went = went.into_iter().flatten().map(|w| (&w.from, &w.to));
        let pairs = sections.map(|(from, to)| (from, to)).chain(went);
        let pairs = pairs.map(|(from, to)| vec![from.clone(), to.clone()]);
        let matched = self.ops.iter().map(|op| {
            let sections = op.from.iter().chain(&op.to);
            sections.filter_map(full).collect()
        });
        let asked = self.proposals.iter().chain(&refreshed.proposals).map(|p| {
            let sections = p.candidates.iter().map(|c| &c.section);
            sections.chain([&p.from]).filter_map(full).collect()
        });
        let thinned = self.thinned.iter();
        let thinned = thinned.map(|(from, to)| to.iter().chain([from]).cloned().collect());
        let groups: Vec<Vec<Full>> = pairs.chain(matched).chain(asked).chain(thinned).collect();
        let mut exchanged: BTreeMap<&Full, Vec<&Vec<Full>>> = BTreeMap::new();
        for group in &groups {
            for at in group {
                exchanged.entry(at).or_default().push(group);
            }
        }
        let mut reached = BTreeSet::new();
        let mut next: Vec<Full> = about.into_iter().collect();
        while let Some(at) = next.pop() {
            if changed.contains(&at) && !reached.contains(&at) {
                let groups = exchanged.remove(&at).into_iter().flatten();
                next.extend(groups.flatten().cloned());
                next.extend(beside(&at));
            }
            reached.insert(at);
        }
        reached
    }
}

// One quote of a node, with its section before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Went {
    pub id: String,
    pub quote: String,
    pub from: Full,
    pub to: Full,
    // The new section says it in other words, so the quote is stale there.
    pub reworded: bool,
}

// One section's derived features. Most sections of a changed document stand as they were,
// so what only a comparison needs is computed when one asks for it.
struct Print {
    full: Full,
    // Identity for exact matching: the title plus the whitespace-collapsed body. Unlike
    // the raw hash it survives a heading level change and trailing blank lines, which
    // move no statement.
    identity: String,
    // The whitespace-collapsed body alone: what a rename in place keeps.
    body: String,
    parent: Option<String>,
    order: usize,
    slug: String,
    // Whether the section around it holds its text too.
    block: bool,
    normalized: String,
    raw: String,
    words: OnceCell<Words>,
    shingles: OnceCell<BTreeSet<u64>>,
    said: OnceCell<Vec<String>>,
}

// The words of a text as written, and the normalized token of each.
type Words = (Vec<String>, Vec<String>);

fn normalize_word(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

// The words of a text and their tokens. An empty token is dropped along with its word.
fn tokenize(text: &str) -> Words {
    let mut words = Vec::new();
    let mut tokens = Vec::new();
    for w in text.split_whitespace() {
        let t = normalize_word(w);
        if !t.is_empty() {
            words.push(w.to_string());
            tokens.push(t);
        }
    }
    (words, tokens)
}

// The runs of three words a text holds, as numbers to compare it with many others.
pub(crate) fn runs(text: &str) -> BTreeSet<u64> {
    shingles(&tokenize(text).1)
}

fn shingles(tokens: &[String]) -> BTreeSet<u64> {
    match tokens.len() {
        0 => BTreeSet::new(),
        1 | 2 => BTreeSet::from([number(tokens)]),
        _ => tokens.windows(3).map(number).collect(),
    }
}

fn number(run: &[String]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    run.hash(&mut hasher);
    hasher.finish()
}

fn dice(a: &BTreeSet<u64>, b: &BTreeSet<u64>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    2.0 * a.intersection(b).count() as f64 / (a.len() + b.len()) as f64
}

// Texts of a pool by the runs they hold. Nearly every pair of sections shares none, so the
// runs of a text lead to the few it has to be compared with.
struct Shared<'a> {
    pool: &'a [Print],
    at: HashMap<u64, Vec<usize>>,
    empty: Vec<usize>,
}

impl<'a> Shared<'a> {
    fn new(pool: &'a [Print], takes_part: impl Fn(usize) -> bool) -> Shared<'a> {
        let mut at: HashMap<u64, Vec<usize>> = HashMap::new();
        let mut empty = Vec::new();
        for (i, p) in pool.iter().enumerate().filter(|(i, _)| takes_part(*i)) {
            for run in p.shingles() {
                at.entry(*run).or_default().push(i);
            }
            if p.shingles().is_empty() {
                empty.push(i);
            }
        }
        Shared { pool, at, empty }
    }

    // How many runs of a text each other one has, without the ones that have none.
    fn with(&self, text: &Print) -> BTreeMap<usize, usize> {
        let mut shared = BTreeMap::new();
        for i in (text.shingles().iter())
            .filter_map(|run| self.at.get(run))
            .flatten()
        {
            *shared.entry(*i).or_default() += 1;
        }
        shared
    }

    // The texts that are a part of a whole, each with the share of it that stands there.
    fn parts(
        &self,
        whole: &Print,
        counts: impl Fn(usize) -> bool,
    ) -> Vec<(f64, usize, &'a BTreeSet<u64>)> {
        let parts = self.with(whole).into_iter().filter(|(i, _)| counts(*i));
        parts
            .map(|(i, shared)| (shared as f64, i, self.pool[i].shingles()))
            .map(|(shared, i, part)| (shared / part.len() as f64, i, part))
            .filter(|(held, _, _)| *held >= PART_FLOOR)
            .collect()
    }

    // How alike a text is to each other one, without the ones that are not alike at all.
    fn alike(&self, text: &Print) -> Vec<(f64, usize)> {
        let own = text.shingles();
        if own.is_empty() {
            return self.empty.iter().map(|i| (1.0, *i)).collect();
        }
        (self.with(text).into_iter())
            .map(|(i, shared)| {
                let both = own.len() + self.pool[i].shingles().len();
                (2.0 * shared as f64 / both as f64, i)
            })
            .collect()
    }
}

fn print(full: Full, sec: &Section) -> Print {
    if sec.kind == "blob" {
        let identity = format!("blob:{}:{}", full.doc, sec.hash);
        return Print {
            full,
            body: identity.clone(),
            parent: None,
            order: sec.order,
            slug: String::new(),
            block: false,
            normalized: String::new(),
            raw: String::new(),
            words: OnceCell::from(Words::default()),
            shingles: OnceCell::from(BTreeSet::from([number(std::slice::from_ref(&identity))])),
            said: OnceCell::new(),
            identity,
        };
    }
    let body: String = match sec.kind.as_str() {
        "heading" | "root" => sec.raw.lines().skip(1).collect::<Vec<_>>().join("\n"),
        _ => sec.raw.clone(),
    };
    let body = collapsed(&body);
    Print {
        slug: full
            .section
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string(),
        full,
        identity: format!("{}\n{}", sec.title.trim(), body),
        body,
        parent: sec.parent.clone(),
        order: sec.order,
        block: sec.kind == "code-block",
        normalized: collapsed(&sec.raw),
        raw: sec.raw.clone(),
        words: OnceCell::new(),
        shingles: OnceCell::new(),
        said: OnceCell::new(),
    }
}

// Longest common subsequence of two token lists, returning its length and the window
// of `hay` it spans (first and last matched index).
fn lcs(needle: &[String], hay: &[String]) -> (usize, Option<(usize, usize)>) {
    let (n, m) = (needle.len(), hay.len());
    if n == 0 || m == 0 {
        return (0, None);
    }
    let mut dp = vec![vec![0u16; m + 1]; n + 1];
    for i in 1..=n {
        for j in 1..=m {
            dp[i][j] = if needle[i - 1] == hay[j - 1] {
                dp[i - 1][j - 1] + 1
            } else {
                dp[i - 1][j].max(dp[i][j - 1])
            };
        }
    }
    let len = dp[n][m] as usize;
    if len == 0 {
        return (0, None);
    }
    // Walk back to find the span of hay the subsequence occupies.
    let (mut i, mut j) = (n, m);
    let (mut first, mut last) = (usize::MAX, 0usize);
    while i > 0 && j > 0 {
        if needle[i - 1] == hay[j - 1] {
            first = j - 1;
            last = last.max(j - 1);
            i -= 1;
            j -= 1;
        } else if dp[i - 1][j] >= dp[i][j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    (len, Some((first, last)))
}

fn excerpt_match_line<'a>(mut lines: impl Iterator<Item = &'a str>, probe: &str) -> Option<usize> {
    let head: Vec<String> = probe
        .split_whitespace()
        .map(normalize_word)
        .filter(|token| !token.is_empty())
        .take(3)
        .collect();
    if head.is_empty() {
        None
    } else {
        lines.position(|line| {
            let (_, tokens) = tokenize(line);
            tokens.windows(head.len()).any(|w| w == head.as_slice())
        })
    }
}

// An excerpt of `raw` around the first line holding `probe` (normalized compare), with
// context lines on either side. Falls back to the head of the section.
fn excerpt_around(raw: &str, probe: &str) -> String {
    let lines: Vec<&str> = raw.lines().collect();
    let center = excerpt_match_line(lines.iter().copied(), probe).unwrap_or(0);
    let start = center.saturating_sub(EXCERPT_CONTEXT);
    let end = (center + EXCERPT_CONTEXT + 1).min(lines.len());
    lines[start..end].join("\n")
}

pub(crate) fn original_section_excerpt<'a>(raw: &'a str, proposal: &AnchorProposal) -> &'a str {
    use crate::limits::{
        ALIGN_ORIGINAL_SECTION_EXCERPT_BYTES, ALIGN_ORIGINAL_SECTION_EXCERPT_LINES,
    };

    let line = proposal
        .candidates
        .iter()
        .find(|candidate| candidate.section == proposal.from)
        .and_then(|candidate| candidate.nearest.as_deref())
        .and_then(|nearest| excerpt_match_line(raw.lines(), nearest))
        .or_else(|| excerpt_match_line(raw.lines(), &proposal.quote))
        .unwrap_or(0);
    let mut lines = raw.split_inclusive('\n');
    let start: usize = lines.by_ref().take(line).map(str::len).sum();
    let len: usize = lines
        .take(ALIGN_ORIGINAL_SECTION_EXCERPT_LINES)
        .map(str::len)
        .sum();
    let excerpt = &raw[start..start + len];
    &excerpt[..excerpt.floor_char_boundary(ALIGN_ORIGINAL_SECTION_EXCERPT_BYTES)]
}

fn in_doc<'a>(pool: &'a [Print], doc: &'a str) -> impl Iterator<Item = &'a Print> {
    pool.iter().filter(move |p| p.full.doc == doc)
}

impl Print {
    fn holds(&self, quote: &Sought) -> bool {
        quote.stands_in(&self.normalized)
    }

    fn words(&self) -> &Words {
        self.words.get_or_init(|| tokenize(&self.body))
    }

    fn shingles(&self) -> &BTreeSet<u64> {
        self.shingles.get_or_init(|| shingles(&self.words().1))
    }

    fn said(&self) -> &[String] {
        self.said.get_or_init(|| said(&self.raw))
    }
}

// A quote to look for in many texts whose spaces are folded already, as `text_contains`
// does it for one.
struct Sought(Option<Finder<'static>>);

impl Sought {
    fn new(quote: &str) -> Sought {
        let quote = collapsed(quote);
        Sought((!quote.is_empty()).then(|| Finder::new(&quote).into_owned()))
    }

    fn stands_in(&self, text: &str) -> bool {
        let finder = self.0.as_ref();
        finder.is_some_and(|finder| finder.find(text.as_bytes()).is_some())
    }
}

// The sections of every document, where a quote can stand now. Only the few that hold one
// are compared, so the others get no print.
struct Shelf<'a>(Vec<Shelved<'a>>);

struct Shelved<'a> {
    full: Full,
    section: &'a Section,
    text: String,
    print: OnceCell<Print>,
}

impl<'a> Shelf<'a> {
    fn new(parsed: &'a crate::reconcile::ParsedDocs) -> Shelf<'a> {
        let sections = (parsed.iter())
            .flat_map(|(doc, (_, sections))| sections.iter().map(move |(at, s)| (doc, at, s)));
        // A blob holds no text (`print`).
        let texts = sections.filter(|(_, _, section)| section.kind != "blob");
        let shelved = texts.map(|(doc, at, section)| Shelved {
            full: Full::new(doc, at),
            section,
            text: collapsed(&section.raw),
            print: OnceCell::new(),
        });
        Shelf(shelved.collect())
    }

    fn holding<'s>(&'s self, quote: &Sought) -> Vec<&'s Print> {
        let holds = self.0.iter().filter(|s| quote.stands_in(&s.text));
        holds
            .map(|s| s.print.get_or_init(|| print(s.full.clone(), s.section)))
            .collect()
    }
}

// Neighboring sentences of a text: their words as written, and the token of each.
#[derive(Clone)]
struct Run {
    said: Vec<String>,
    words: Vec<String>,
    tokens: Vec<String>,
}

impl Run {
    fn new(said: Vec<String>) -> Run {
        let (words, tokens) = tokenize(&said.join(" "));
        Run {
            said,
            words,
            tokens,
        }
    }
}

// The sentences of a text, their spaces folded.
fn said(raw: &str) -> Vec<String> {
    let stated = crate::md::stated(raw).into_iter();
    stated.map(|s| collapsed(&s.text)).collect()
}

// What an edit wrote into one document, by the section it stands in now: each run of
// neighboring sentences the old version did not hold. A sentence can only have moved there.
// Mirrors docs/compiler/alignment.md#anchor-relocation.
fn written<'a>(
    old: Option<&DocRecord>,
    now: impl Iterator<Item = &'a Print>,
) -> BTreeMap<Full, Vec<Run>> {
    let sections = old.into_iter().flat_map(|rec| rec.sections.values());
    let before: BTreeSet<String> = sections.flat_map(|s| said(&s.raw)).collect();
    let runs = |p: &Print| {
        let fresh = p.said().split(|sentence| before.contains(sentence));
        fresh
            .filter(|run| !run.is_empty())
            .map(|run| Run::new(run.to_vec()))
            .collect()
    };
    now.map(|p| (p.full.clone(), runs(p))).collect()
}

// The sections that are what they were without the sentences that left them. Each of those
// stands in a section now that did not have it, and nor did any other.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
fn thinned(old_pool: &[Print], new_pool: &[Print]) -> BTreeMap<Full, BTreeSet<Full>> {
    let mut out = BTreeMap::new();
    if old_pool.is_empty() {
        return out;
    }
    type Said<'a> = BTreeMap<&'a str, BTreeSet<&'a Full>>;
    fn places(pool: &[Print]) -> Said<'_> {
        let mut said_by = Said::new();
        for p in pool.iter().filter(|p| !p.block) {
            for sentence in p.said() {
                said_by.entry(sentence).or_default().insert(&p.full);
            }
        }
        said_by
    }
    let (before, after) = (places(old_pool), places(new_pool));
    let title = |p: &Print| p.raw.lines().next().map(|l| l.trim().to_string());
    for was in old_pool.iter().filter(|p| !p.block) {
        let now = new_pool.iter().find(|n| n.full == was.full);
        let now = now.filter(|n| n.identity != was.identity && title(n) == title(was));
        let left = now.map(Print::said).unwrap_or_default();
        if left.is_empty() {
            continue;
        }
        let old = was.said();
        let stays = |sentence: &String| left.contains(sentence);
        let mut lost = old.split(stays).filter(|run| !run.is_empty()).peekable();
        let only = |at: &BTreeSet<&Full>| at.iter().all(|full| **full == was.full);
        let taken = |sentence: &String| {
            let sentence = sentence.as_str();
            before.get(sentence).is_none_or(only) && after.get(sentence).is_some_and(|at| !only(at))
        };
        if lost.peek().is_some()
            && old.iter().filter(|sentence| stays(sentence)).eq(left)
            && lost.all(|run| tells(&run.join(" ")) && run.iter().all(taken))
        {
            let gone = old.iter().filter(|sentence| !stays(sentence));
            let there = gone
                .filter_map(|sentence| after.get(sentence.as_str()))
                .flatten();
            out.insert(was.full.clone(), there.map(|at| (*at).clone()).collect());
        }
    }
    out
}

// Whether a text says enough to be the same text elsewhere, and not one that stands
// anywhere by chance.
fn tells(text: &str) -> bool {
    crate::trace::telling(text).len() >= crate::limits::ALIGN_TELLING_WORDS
}

// Whether the one section that holds a quote now took its sentence over from `was`, whose
// anchors stand at `own` now. Mirrors
// docs/compiler/alignment.md#what-applies-and-what-is-proposed.
fn took_over(quote: &str, was: &Print, own: Option<&Print>, old_pool: &[Print]) -> bool {
    let another = |p: &&Print| !p.block && p.full != was.full;
    let sought = Sought::new(quote);
    let shared = || (old_pool.iter().filter(another)).any(|p| p.holds(&sought));
    let instead = |own: &Print| {
        let before: BTreeSet<&String> = was.said().iter().collect();
        let fresh = own.said().iter();
        let fresh = fresh.filter(|sentence| !before.contains(sentence));
        crate::trace::version_of(quote, fresh).is_some()
    };
    tells(quote) && !shared() && !own.is_some_and(instead)
}

// Whether a section says a version of a quote.
fn says(quote: &str, print: &Print) -> bool {
    crate::trace::version_of(quote, print.said()).is_some()
}

// The one section that an edit wrote a version of a quote into, when nobody has to decide:
// the anchor's own section says no version any more, and that one said none before.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
fn reworded<'a>(
    quote: &str,
    own: Option<&Print>,
    candidates: &[AnchorCandidate],
    old_pool: &[Print],
    wrote: impl Iterator<Item = (&'a Print, &'a Vec<Run>)>,
) -> Option<Full> {
    let exact = candidates.iter().any(|c| c.quote_locates);
    if exact || !tells(quote) || own.is_some_and(|own| says(quote, own)) {
        return None;
    }
    let mut found = wrote.filter(|(print, runs)| {
        let fresh = runs.iter().flat_map(|run| &run.said);
        !print.block && crate::trace::version_of(quote, fresh).is_some()
    });
    let (to, _) = found.next()?;
    let was = old_pool.iter().find(|old| old.full == to.full);
    let listed = candidates.iter().any(|c| c.section == to.full.render());
    let alone = found.next().is_none() && listed;
    (alone && !was.is_some_and(|was| says(quote, was))).then(|| to.full.clone())
}

struct Candidate {
    full: Full,
    similarity: f64,
    quote_locates: bool,
    nearest: Option<String>,
    excerpt: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum CandidateLocation {
    MatchedSection,
    OriginalDocument,
    OtherDocument,
}

// A place of the search. `loose` is the text where other words can count, the whole
// section without one. In a section `apart` from the anchor they count for a version of the
// quote alone.
struct Place<'a> {
    location: CandidateLocation,
    print: &'a Print,
    loose: Option<&'a [Run]>,
    apart: bool,
}

impl<'a> Place<'a> {
    fn whole(location: CandidateLocation, print: &'a Print) -> Self {
        Place {
            location,
            print,
            loose: None,
            apart: false,
        }
    }

    // Every section but the anchor's own, and once that one is gone, but the ones it was
    // matched with. Mirrors docs/compiler/alignment.md#anchor-relocation.
    fn apart_from(self, own: Option<&Print>) -> Self {
        let apart = match own {
            Some(own) => own.full != self.print.full,
            None => self.location != CandidateLocation::MatchedSection,
        };
        Place { apart, ..self }
    }
}

fn score_candidate(place: &Place, quote: &str, sought: &Sought, q: &[String]) -> Option<Candidate> {
    let p = place.print;
    if p.holds(sought) {
        return Some(Candidate {
            full: p.full.clone(),
            similarity: 1.0,
            quote_locates: true,
            nearest: None,
            excerpt: excerpt_around(&p.raw, quote),
        });
    }
    if q.is_empty() {
        return None;
    }
    let window = |words: &[String], tokens: &[String]| {
        let (len, span) = lcs(q, tokens);
        (len, span.map(|(a, b)| words[a..=b].join(" ")))
    };
    let (len, nearest) = match place.loose {
        None => window(&p.words().0, &p.words().1),
        // The first of the longest.
        Some(runs) => (runs.iter().rev())
            .map(|run| window(&run.words, &run.tokens))
            .max_by_key(|(len, _)| *len)?,
    };
    let similarity = len as f64 / q.len() as f64;
    if similarity < CANDIDATE_FLOOR {
        return None;
    }
    if place.apart {
        let runs = place.loose.unwrap_or_default().iter();
        let whole = place.loose.is_none().then(|| p.said());
        let among = runs
            .flat_map(|run| &run.said)
            .chain(whole.into_iter().flatten());
        crate::trace::version_of(quote, among)?;
    }
    let excerpt = nearest
        .as_deref()
        .map(|n| excerpt_around(&p.raw, n))
        .unwrap_or_default();
    Some(Candidate {
        full: p.full.clone(),
        similarity,
        quote_locates: false,
        nearest,
        excerpt,
    })
}

fn rank_candidates<'a>(
    pool: impl IntoIterator<Item = Place<'a>>,
    quote: &str,
) -> Vec<AnchorCandidate> {
    let mut seen = BTreeSet::new();
    let (sought, (_, tokens)) = (Sought::new(quote), tokenize(quote));
    let score = |place: Place| {
        let candidate = score_candidate(&place, quote, &sought, &tokens)?;
        Some((place.location, candidate))
    };
    let mut candidates: Vec<_> = pool
        .into_iter()
        .filter(|place| seen.insert(place.print.full.clone()))
        .filter_map(score)
        .collect();
    candidates.sort_by(|(a_location, a), (b_location, b)| {
        b.similarity
            .partial_cmp(&a.similarity)
            .unwrap()
            .then(a_location.cmp(b_location))
            .then(a.full.cmp(&b.full))
    });
    candidates.truncate(crate::limits::ALIGN_CANDIDATES);
    candidates
        .into_iter()
        .map(|(_, c)| AnchorCandidate {
            section: c.full.render(),
            similarity: (c.similarity * 100.0).round() / 100.0,
            quote_locates: c.quote_locates,
            nearest: c.nearest,
            excerpt: c.excerpt,
        })
        .collect()
}

// Whether an anchor stays where it stands: its own section fits it best, and no other
// section holds its quote word for word. Its sentence was edited in place, so there is
// nothing to decide. Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
fn stays(from: &str, candidates: &[AnchorCandidate]) -> bool {
    candidates.first().is_some_and(|best| best.section == from)
        && !candidates.iter().any(|c| c.quote_locates)
}

// The anchors of one section, by the reference a placement writes.
pub(crate) fn anchors_at(graph: &Graph, section: &str) -> Vec<(String, String)> {
    split_section_ref(section)
        .map(|(doc, section)| anchors_in(graph, &Full::new(&doc, &section)))
        .unwrap_or_default()
}

// Every quote of a section, by the node that has it.
pub(crate) fn quotes_at(graph: &Graph, at: &Full) -> Vec<(String, String)> {
    let mut quotes = anchors_in(graph, at);
    quotes.extend(along_in(graph, at));
    quotes
}

// Every anchor sourced from one old section: requirement ids by source, entity ids by
// mention, each with the quote it carries. A mention that coincides with a requirement's
// source was derived from it at commit and follows the requirement when it is placed;
// only a mention of its own (an upsert_entity quote) is an anchor here.
fn anchors_in(graph: &Graph, at: &Full) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut sources: Vec<&SourceRef> = Vec::new();
    for (id, r) in &graph.requirements {
        for src in &r.sources {
            if src.doc == at.doc && src.section == at.section {
                out.push((id.clone(), src.quote.clone()));
                sources.push(src);
            }
        }
    }
    for (id, e) in &graph.entities {
        for m in &e.mentions {
            if m.doc == at.doc && m.section == at.section && !sources.contains(&m) {
                out.push((id.clone(), m.quote.clone()));
            }
        }
    }
    out
}

// Whether a document says what its record holds. The hash alone does not settle it: git can
// take `sources/` back while the document stays. A record from before fenced blocks had
// sections of their own lacks them, and their text stands in the section that holds them.
// Mirrors docs/compiler/graph.md#storage-layout.
pub(crate) fn stands(rec: &DocRecord, hash: &str, sections: &BTreeMap<String, Section>) -> bool {
    let same = |at: &str| {
        let (known, now) = (rec.sections.get(at), sections.get(at));
        known.zip(now).is_some_and(|(k, n)| k.hash == n.hash)
    };
    let held = |s: &Section| {
        matches!(s.kind.as_str(), "code-block" | "diagram") && s.parent.as_deref().is_some_and(same)
    };
    hash == rec.content_hash
        && rec.sections.keys().all(|at| same(at))
        && (sections.iter()).all(|(at, s)| rec.sections.contains_key(at) || held(s))
}

// Whether two texts of one section leave nothing to read: another heading level or other
// blank space moves no statement.
pub(crate) fn says_the_same(a: &Section, b: &Section) -> bool {
    let identity = |s: &Section| print(Full::new("", ""), s).identity;
    a.hash == b.hash || (a.kind != "blob" && identity(a) == identity(b))
}

// Match the stored trees against the fresh parse. `old` is every stored record; `parsed`
// every document on disk. Only documents that changed, appeared, or vanished take part in
// matching; the rest serve as homes for a quote search.
pub fn align(
    old: &BTreeMap<String, DocRecord>,
    parsed: &crate::reconcile::ParsedDocs,
    graph: &Graph,
    th: &Thresholds,
) -> AlignPlan {
    let mut plan = AlignPlan::default();
    let changed: BTreeSet<String> = old
        .iter()
        .filter(|(d, rec)| {
            let now = parsed.get(*d);
            now.is_none_or(|(hash, sections)| !stands(rec, hash, sections))
        })
        .map(|(d, _)| d.clone())
        .chain(parsed.keys().filter(|d| !old.contains_key(*d)).cloned())
        .collect();
    if changed.is_empty() {
        return plan;
    }

    // Pools of prints: old sections from changed documents, new sections from changed
    // documents, and every new section anywhere (for the global quote search).
    let mut old_pool: Vec<Print> = Vec::new();
    for d in &changed {
        if let Some(rec) = old.get(d) {
            for (r, s) in &rec.sections {
                old_pool.push(print(Full::new(d, r), s));
            }
        }
    }
    let mut new_pool: Vec<Print> = Vec::new();
    for d in &changed {
        if let Some((_, secs)) = parsed.get(d) {
            for (r, s) in secs {
                new_pool.push(print(Full::new(d, r), s));
            }
        }
    }
    let everywhere: OnceCell<Shelf> = OnceCell::new();

    let mut old_free: Vec<bool> = vec![true; old_pool.len()];
    let mut new_free: Vec<bool> = vec![true; new_pool.len()];
    // old index -> (op, new indices)
    let mut matched_old: BTreeMap<usize, (String, Vec<usize>, f64)> = BTreeMap::new();

    // Phase 1: exact. Same reference and hash is unchanged; same hash elsewhere is a
    // move, paired one to one preferring the same document, parent, and position.
    for (i, o) in old_pool.iter().enumerate() {
        if let Some(j) = new_pool
            .iter()
            .position(|n| n.full == o.full && n.identity == o.identity)
        {
            old_free[i] = false;
            new_free[j] = false;
            plan.unchanged.insert(o.full.clone());
        }
    }
    // A code block that the record lacks was read with the section that holds it, when that
    // one is unchanged.
    for (j, n) in new_pool.iter().enumerate() {
        let holds = |p: &String| plan.unchanged.contains(&Full::new(&n.full.doc, p));
        if new_free[j] && n.block && n.parent.as_ref().is_some_and(holds) {
            new_free[j] = false;
            plan.unchanged.insert(n.full.clone());
        }
    }
    let mut exact_pairs: Vec<(i64, usize, usize)> = Vec::new();
    for (i, o) in old_pool.iter().enumerate() {
        if !old_free[i] {
            continue;
        }
        for (j, n) in new_pool.iter().enumerate() {
            if !new_free[j] || n.identity != o.identity {
                continue;
            }
            let mut pref: i64 = 0;
            if n.full.doc == o.full.doc {
                pref += 1000;
            }
            if n.parent == o.parent {
                pref += 100;
            }
            pref -= (n.order as i64 - o.order as i64).abs().min(99);
            exact_pairs.push((pref, i, j));
        }
    }
    exact_pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (_, i, j) in exact_pairs {
        if old_free[i] && new_free[j] {
            old_free[i] = false;
            new_free[j] = false;
            matched_old.insert(i, ("moved-exact".into(), vec![j], 1.0));
            plan.exact_moves
                .push((old_pool[i].full.clone(), new_pool[j].full.clone()));
        }
    }

    // Phase 2: same place. Same reference, different identity: edited in place. The new
    // section stays available as a split or merge target. A heading renamed in place
    // (same document, same parent, same order, same body, a new title) is an edit
    // too: its reference followed its slug, so the pair is recorded as a rename and
    // the anchors follow mechanically. Old sections come parent before child, so a
    // parent's rename is known when its children are compared (`carried`).
    // Mirrors docs/compiler/alignment.md#phases.
    let mut carried: BTreeMap<Full, Full> = plan
        .exact_moves
        .iter()
        .map(|(f, t)| (f.clone(), t.clone()))
        .collect();
    for (i, o) in old_pool.iter().enumerate() {
        if !old_free[i] {
            continue;
        }
        if let Some(j) = new_pool.iter().position(|n| n.full == o.full) {
            old_free[i] = false;
            new_free[j] = false;
            let sim = dice(o.shingles(), new_pool[j].shingles());
            matched_old.insert(i, ("edited".into(), vec![j], sim));
            continue;
        }
        let old_parent = o
            .parent
            .as_ref()
            .map(|p| Full::new(&o.full.doc, p))
            .map(|p| carried.get(&p).cloned().unwrap_or(p));
        let renamed = new_pool.iter().enumerate().position(|(j, n)| {
            new_free[j]
                && n.full.doc == o.full.doc
                && n.order == o.order
                && n.body == o.body
                && n.parent.as_ref().map(|p| Full::new(&n.full.doc, p)) == old_parent
        });
        if let Some(j) = renamed {
            old_free[i] = false;
            new_free[j] = false;
            matched_old.insert(i, ("renamed".into(), vec![j], 1.0));
            carried.insert(o.full.clone(), new_pool[j].full.clone());
            plan.renames
                .push((o.full.clone(), new_pool[j].full.clone()));
        }
    }

    // Phase 3: fuzzy. Splits and merges first: they are one-sided containments, and
    // a half would otherwise pair with its whole as a move. Then moves, taken greedily
    // by descending Dice (git's rename rule), one to one.
    let score = |alike: f64, o: &Print, n: &Print| -> f64 {
        let mut s = alike;
        if o.slug == n.slug {
            s += 0.15;
        }
        if o.full.doc == n.full.doc {
            s += 0.05;
        }
        if o.parent == n.parent {
            s += 0.05;
        }
        s.min(1.0)
    };
    // Parts of a whole: candidates sorted by containment, kept while each adds enough
    // of the whole that the earlier parts did not cover.
    let assemble = |whole: &BTreeSet<u64>,
                    mut parts: Vec<(f64, usize, &BTreeSet<u64>)>|
     -> (Vec<usize>, f64) {
        parts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then(a.1.cmp(&b.1)));
        let mut covered: BTreeSet<u64> = BTreeSet::new();
        let mut kept: Vec<usize> = Vec::new();
        for (_, idx, sh) in parts {
            let gain = whole
                .iter()
                .filter(|x| sh.contains(*x) && !covered.contains(*x))
                .count() as f64
                / whole.len().max(1) as f64;
            if kept.is_empty() || gain >= PART_MARGIN {
                covered.extend(whole.intersection(sh));
                kept.push(idx);
            }
        }
        let coverage = covered.len() as f64 / whole.len().max(1) as f64;
        (kept, coverage)
    };
    let take_moves =
        |among: &Shared,
         old_free: &mut Vec<bool>,
         new_free: &mut Vec<bool>,
         matched_old: &mut BTreeMap<usize, (String, Vec<usize>, f64)>| {
            let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
            for (i, o) in old_pool.iter().enumerate() {
                if !old_free[i] {
                    continue;
                }
                // One that shares nothing stays below the threshold, whatever its place adds.
                for (alike, j) in among.alike(o) {
                    let s = score(alike, o, &new_pool[j]);
                    if new_free[j] && s >= th.move_similarity {
                        pairs.push((s, i, j));
                    }
                }
            }
            pairs.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap()
                    .then(a.1.cmp(&b.1))
                    .then(a.2.cmp(&b.2))
            });
            for (s, i, j) in pairs {
                if old_free[i] && new_free[j] {
                    old_free[i] = false;
                    new_free[j] = false;
                    matched_old.insert(i, ("moved".into(), vec![j], s));
                }
            }
        };
    let edited: BTreeSet<usize> = (matched_old.values())
        .filter(|(op, _, _)| op == "edited")
        .map(|(_, js, _)| js[0])
        .collect();
    let among_new = Shared::new(&new_pool, |j| new_free[j] || edited.contains(&j));
    // Splits: one old section covered by two or more new sections. The old may be
    // free, or `edited` in place: the common split keeps the original heading for one
    // half and gives the rest a new one, and that half must count as a part.
    for i in 0..old_pool.len() {
        let own = match matched_old.get(&i) {
            None if old_free[i] => None,
            Some((op, js, _)) if op == "edited" => Some(js[0]),
            _ => continue,
        };
        let o = &old_pool[i];
        let parts = among_new.parts(o, |j| new_free[j] || Some(j) == own);
        let (js, coverage) = assemble(o.shingles(), parts);
        if js.len() >= 2
            && coverage >= th.split_coverage
            && own.map(|j| js.contains(&j)).unwrap_or(true)
        {
            old_free[i] = false;
            for j in &js {
                new_free[*j] = false;
            }
            matched_old.insert(i, ("split".into(), js, coverage));
        }
    }
    // Merges: one free new covering two or more free old sections.
    let among_old = Shared::new(&old_pool, |i| old_free[i]);
    let mut merged_new: BTreeMap<usize, (Vec<usize>, f64)> = BTreeMap::new();
    for j in 0..new_pool.len() {
        if !new_free[j] {
            continue;
        }
        let n = &new_pool[j];
        let parts = among_old.parts(n, |i| old_free[i]);
        let (is, coverage) = assemble(n.shingles(), parts);
        if is.len() >= 2 && coverage >= th.split_coverage {
            new_free[j] = false;
            for i in &is {
                old_free[*i] = false;
                matched_old.insert(*i, ("merged".into(), vec![j], coverage));
            }
            merged_new.insert(j, (is, coverage));
        }
    }
    take_moves(&among_new, &mut old_free, &mut new_free, &mut matched_old);

    // A title kept together with most of the text makes it the same section.
    let carried: BTreeMap<usize, usize> = matched_old
        .iter()
        .filter(|(_, (op, _, _))| op == "moved")
        .map(|(i, (_, js, _))| (*i, js[0]))
        .filter(|(i, j)| {
            let (o, n) = (&old_pool[*i], &new_pool[*j]);
            o.slug == n.slug && dice(o.shingles(), n.shingles()) >= th.move_similarity
        })
        .collect();
    plan.carried = carried
        .iter()
        .map(|(i, j)| (old_pool[*i].full.clone(), new_pool[*j].full.clone()))
        .collect();

    // Record the ops.
    let pct = |s: f64| (s * 100.0).round() / 100.0;
    for (i, (op, js, sim)) in &matched_old {
        if op == "merged" {
            continue;
        }
        plan.ops.push(SectionOp {
            op: match op.as_str() {
                "moved-exact" => "moved".into(),
                "renamed" => "edited".into(),
                _ => op.clone(),
            },
            from: vec![old_pool[*i].full.render()],
            to: js.iter().map(|j| new_pool[*j].full.render()).collect(),
            similarity: Some(pct(*sim)),
        });
    }
    for (j, (is, cov)) in &merged_new {
        plan.ops.push(SectionOp {
            op: "merged".into(),
            from: is.iter().map(|i| old_pool[*i].full.render()).collect(),
            to: vec![new_pool[*j].full.render()],
            similarity: Some(pct(*cov)),
        });
    }
    for (i, o) in old_pool.iter().enumerate() {
        if old_free[i] {
            plan.ops.push(SectionOp {
                op: "deleted".into(),
                from: vec![o.full.render()],
                to: vec![],
                similarity: None,
            });
        }
    }
    for (j, n) in new_pool.iter().enumerate() {
        if new_free[j] {
            plan.ops.push(SectionOp {
                op: "added".into(),
                from: vec![],
                to: vec![n.full.render()],
                similarity: None,
            });
        }
    }

    plan.thinned = thinned(&old_pool, &new_pool);

    // The sections that stand as they were, at their old place or a new one.
    let settled: BTreeSet<&Full> = (plan.unchanged.iter())
        .chain(plan.exact_moves.iter().map(|(_, to)| to))
        .collect();

    // Anchor relocation. Section matching supplied the candidates; the quote decides.
    let mut fresh: BTreeMap<&str, BTreeMap<Full, Vec<Run>>> = BTreeMap::new();
    for (i, o) in old_pool.iter().enumerate() {
        if plan.unchanged.contains(&o.full) {
            continue;
        }
        let matched = matched_old.get(&i);
        // An exact move or a rename carried its anchors already: the body is the same,
        // so every quote in it locates under the new reference. A quote from the old
        // heading line surfaces as a stale anchor on the renamed section instead.
        if matches!(matched, Some((op, _, _)) if op == "moved-exact" || op == "renamed") {
            continue;
        }
        // Where the anchors stand without a decision.
        let home = carried.get(&i).map_or(&o.full, |j| &new_pool[*j].full);
        let own = new_pool.iter().find(|n| n.full == *home);
        for (anchor, quote) in anchors_in(graph, &o.full) {
            // A quote that still locates under its own reference has not moved,
            // whatever happened around it (an edit, or a split that kept the heading).
            let sought = Sought::new(&quote);
            if own.is_some_and(|n| n.holds(&sought)) {
                continue;
            }
            let shelf = everywhere.get_or_init(|| Shelf::new(parsed));
            let holders = shelf.holding(&sought);
            let mut alone = holders.iter().filter(|n| !n.block);
            if let (Some(to), None) = (alone.next(), alone.next()) {
                if changed.contains(&to.full.doc) && took_over(&quote, o, own, &old_pool) {
                    plan.placed.push(Went {
                        id: anchor,
                        quote,
                        from: o.full.clone(),
                        to: to.full.clone(),
                        reworded: false,
                    });
                    continue;
                }
            }
            let matched: Vec<&Print> = (matched.iter())
                .flat_map(|(_, js, _)| js.iter().map(|j| &new_pool[*j]))
                .collect();
            // The other sections of the document count where the edit wrote them.
            let doc = o.full.doc.as_str();
            let mut docs: BTreeSet<&str> = [doc].into();
            docs.extend(matched.iter().map(|n| n.full.doc.as_str()));
            for doc in &docs {
                (fresh.entry(*doc))
                    .or_insert_with(|| written(old.get(*doc), in_doc(&new_pool, doc)));
            }
            let places = matched.into_iter();
            let mut pool: Vec<Place> = places
                .map(|n| Place::whole(CandidateLocation::MatchedSection, n))
                .collect();
            pool.extend(in_doc(&new_pool, doc).map(|n| Place {
                loose: (n.full != o.full).then(|| fresh[doc][&n.full].as_slice()),
                ..Place::whole(CandidateLocation::OriginalDocument, n)
            }));
            // Elsewhere, only a quote hit counts (whitespace-insensitive, like every
            // location): a fuzzy window in an unrelated document is noise, and scoring
            // every section of every document against every anchor is a cost with no
            // signal behind it. Mirrors docs/compiler/alignment.md#anchor-relocation.
            let elsewhere = holders.into_iter().filter(|n| n.full.doc != o.full.doc);
            pool.extend(elsewhere.map(|n| Place::whole(CandidateLocation::OtherDocument, n)));
            let pool = pool.into_iter().map(|place| place.apart_from(own));
            let candidates = rank_candidates(pool, &quote);
            if candidates.is_empty() {
                if !carried.contains_key(&i) {
                    plan.homeless.push((anchor, o.full.clone()));
                }
                continue;
            }
            if stays(&home.render(), &candidates) {
                continue;
            }
            let wrote = (docs.iter())
                .flat_map(|doc| in_doc(&new_pool, doc).map(|n| (n, &fresh[*doc][&n.full])));
            if let Some(to) = reworded(&quote, own, &candidates, &old_pool, wrote) {
                plan.placed.push(Went {
                    id: anchor,
                    quote,
                    from: o.full.clone(),
                    to,
                    reworded: true,
                });
                continue;
            }
            plan.proposals.push(AnchorProposal {
                anchor,
                from: o.full.render(),
                quote: quote.clone(),
                excerpt: excerpt_around(&o.raw, &quote),
                candidates,
            });
        }
        // What goes along looks for its quote where the edit wrote, the matched sections
        // first. Mirrors docs/compiler/alignment.md#what-goes-along.
        let matched: Vec<&Print> = matched
            .iter()
            .flat_map(|(_, js, _)| js.iter().map(|j| &new_pool[*j]))
            .collect();
        let wrote = |n: &&Print| !settled.contains(&n.full);
        for (id, quote) in along_in(graph, &o.full) {
            let deciding = || deciding(graph, &plan.proposals, &id, &o.full);
            if deciding().any(|p| same_quote(&p.quote, &quote)) {
                continue;
            }
            let here = in_doc(&new_pool, &o.full.doc).filter(wrote);
            let elsewhere = (new_pool.iter()).filter(|n| n.full.doc != o.full.doc);
            let mut places = (own.into_iter())
                .chain(matched.iter().copied())
                .chain(here)
                .chain(elsewhere.filter(wrote));
            let owner = |w: &&Went| w.from == o.full && speaks_for(graph, &w.id, &id);
            let sought = Sought::new(&quote);
            let to = places
                .find(|n| n.holds(&sought))
                .map(|n| n.full.clone())
                .or_else(|| {
                    // It quotes the sentence that its owner took along.
                    let mut owners = plan.placed.iter().filter(owner);
                    let same = owners.find(|w| same_quote(&w.quote, &quote))?;
                    Some(same.to.clone())
                })
                .or_else(|| {
                    // Its section stands where it was, or a placement decides about its owner.
                    let stands = own.is_some_and(|n| n.full == o.full);
                    if stands || deciding().next().is_some() {
                        return None;
                    }
                    if let Some(owner) = plan.placed.iter().find(owner) {
                        return Some(owner.to.clone());
                    }
                    let places = (matched.iter())
                        .map(|n| Place::whole(CandidateLocation::MatchedSection, n));
                    let best = rank_candidates(places, &quote).into_iter().next();
                    let best = best.and_then(|c| split_section_ref(&c.section));
                    best.map(|(doc, section)| Full::new(&doc, &section))
                        .or_else(|| matched.first().map(|n| n.full.clone()))
                });
            if let Some(to) = to.filter(|to| *to != o.full) {
                plan.along.push(Went {
                    id,
                    quote,
                    from: o.full.clone(),
                    to,
                    reworded: false,
                });
            }
        }
    }
    plan
}

// The quotes of one section that no placement asks about: a criterion's by its id, an
// attribute's by its entity.
fn along_in(graph: &Graph, at: &Full) -> Vec<(String, String)> {
    let here = |s: &&SourceRef| s.doc == at.doc && s.section == at.section;
    let criteria = graph.criteria.iter().filter_map(|(id, c)| {
        let source = c.source.as_ref().filter(here)?;
        Some((id.clone(), source.quote.clone()))
    });
    let attributes = graph.entities.iter().flat_map(|(id, e)| {
        let quoted = e.attributes.iter().filter_map(|a| match &a.provenance {
            Provenance::Quote(s) => Some(s),
            _ => None,
        });
        let quotes: BTreeSet<&str> = quoted.filter(here).map(|s| s.quote.as_str()).collect();
        quotes.into_iter().map(move |q| (id.clone(), q.to_string()))
    });
    criteria.chain(attributes).collect()
}

// Whether an anchor is the owner of such a quote: the requirement of a criterion, and for
// an attribute its entity or a requirement that names it.
fn speaks_for(graph: &Graph, anchor: &str, id: &str) -> bool {
    match graph.criteria.get(id) {
        Some(c) => c.requirement == anchor,
        None => {
            let requirement = graph.requirements.get(anchor);
            anchor == id || requirement.is_some_and(|r| r.entities.iter().any(|e| e == id))
        }
    }
}

// The placements from the same section that decide about the owner of such a quote.
// Mirrors docs/compiler/alignment.md#what-goes-along.
pub(crate) fn deciding<'a>(
    graph: &'a Graph,
    pending: impl IntoIterator<Item = &'a AnchorProposal>,
    id: &'a str,
    from: &Full,
) -> impl Iterator<Item = &'a AnchorProposal> {
    let from = from.render();
    let pending = pending.into_iter();
    pending.filter(move |p| p.from == from && speaks_for(graph, &p.anchor, id))
}

// The pending placements after an edit.
#[derive(Default)]
pub(crate) struct Refreshed {
    pub proposals: Vec<AnchorProposal>,
    // The section changes that explain them.
    pub history: Vec<SectionOp>,
    // The ones with one possible answer by now.
    pub placed: Vec<Went>,
}

// The section an earlier question can only mean by now, and whether it says the sentence in
// other words. What the documents said before the edit that asked is not known any more, so
// a section with an anchor of its own on the sentence leaves the question open.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
fn one_answer<'a>(
    graph: &Graph,
    p: &AnchorProposal,
    own: Option<&Print>,
    candidates: &[AnchorCandidate],
    current: impl Iterator<Item = &'a Print> + Clone,
) -> Option<(Full, bool)> {
    let quote = &p.quote;
    if !tells(quote) || own.is_some_and(|own| says(quote, own)) {
        return None;
    }
    let open = current.filter(|s| !s.block);
    let sought = Sought::new(quote);
    let mut holders = open.clone().filter(|s| s.holds(&sought));
    let holder = holders.next();
    let to = match (holder, holders.next()) {
        (Some(to), None) => to,
        (Some(_), Some(_)) => return None,
        (None, _) => {
            let doc = |at: &str| split_section_ref(at).map(|(doc, _)| doc);
            let at = candidates.iter().map(|c| &c.section).chain([&p.from]);
            let docs: BTreeSet<String> = at.filter_map(|at| doc(at)).collect();
            let near = open.filter(|s| docs.contains(&s.full.doc));
            let mut versions = near.filter(|s| says(quote, s));
            let to = versions.next()?;
            let listed = candidates.iter().any(|c| c.section == to.full.render());
            (listed && versions.next().is_none()).then_some(to)?
        }
    };
    let mut there = anchors_in(graph, &to.full).into_iter();
    let taken = there.any(|(_, said)| crate::trace::version_of(quote, [&said]).is_some());
    (!taken).then(|| (to.full.clone(), holder.is_none()))
}

// Replan from the original anchor and follow historical section matches and earlier
// candidates through this edit. Candidate scores and excerpts always use the current parse.
pub(crate) fn refresh_pending(
    pending: &[DocAlignment],
    old: &BTreeMap<String, DocRecord>,
    parsed: &crate::reconcile::ParsedDocs,
    graph: &Graph,
    edits: &[SectionOp],
) -> Refreshed {
    let mut out = Refreshed::default();
    if pending.is_empty() {
        return out;
    }
    let current: BTreeMap<_, _> = parsed
        .iter()
        .flat_map(|(doc, (_, sections))| {
            sections.iter().map(move |(section, s)| {
                let full = Full::new(doc, section);
                (full.render(), print(full, s))
            })
        })
        .collect();
    let edit_targets: BTreeMap<_, _> = edits
        .iter()
        .flat_map(|op| op.from.iter().map(move |from| (from, &op.to)))
        .collect();
    let follow = |prior: &String| {
        let targets = edit_targets.get(prior);
        targets.map_or_else(|| vec![prior.clone()], |targets| (*targets).clone())
    };
    let mut anchors = BTreeMap::new();
    let mut fresh: BTreeMap<String, BTreeMap<Full, Vec<Run>>> = BTreeMap::new();
    for block in pending {
        for p in &block.proposals {
            let Some((doc, section)) = split_section_ref(&p.from) else {
                continue;
            };
            let fresh = fresh.entry(doc.clone()).or_insert_with(|| {
                let now = current.values().filter(|s| s.full.doc == doc);
                written(old.get(&doc), now)
            });
            let from = Full::new(&doc, &section);
            let sought = Sought::new(&p.quote);
            if !anchors
                .entry(from.clone())
                .or_insert_with(|| anchors_in(graph, &from))
                .iter()
                .any(|(id, quote)| id == &p.anchor && quote == &p.quote)
                || current.get(&p.from).is_some_and(|s| s.holds(&sought))
            {
                continue;
            }
            let mut matches: Vec<SectionOp> = block
                .changes
                .iter()
                .filter(|op| op.from.contains(&p.from) && !op.to.is_empty())
                .cloned()
                .collect();
            if matches.is_empty() {
                // Local records written before portable alignment may have left out
                // the match if another document held the highest-ranked exact hit.
                let to: Vec<_> = p
                    .candidates
                    .iter()
                    .filter(|c| {
                        !c.quote_locates
                            && split_section_ref(&c.section)
                                .is_some_and(|(target, _)| target != doc)
                    })
                    .map(|c| c.section.clone())
                    .collect();
                if !to.is_empty() {
                    matches.push(SectionOp {
                        op: "moved".into(),
                        from: vec![p.from.clone()],
                        to,
                        similarity: None,
                    });
                }
            }
            for op in &mut matches {
                op.to = op
                    .to
                    .iter()
                    .flat_map(follow)
                    .filter(|target| current.contains_key(target))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
            }
            let matched: BTreeSet<_> = matches.iter().flat_map(|op| &op.to).collect();
            // An earlier edit wrote what made a section a candidate. It counts while it
            // stands there, beside what this edit wrote.
            let mut earlier: BTreeMap<String, Vec<Run>> = BTreeMap::new();
            for c in &p.candidates {
                let window = Run::new(c.nearest.iter().cloned().collect());
                let stands = |now: &&Print| {
                    let (_, tokens) = now.words();
                    let mut spans = tokens.windows(window.tokens.len().max(1));
                    spans.any(|span| span == window.tokens)
                };
                for at in follow(&c.section) {
                    if let Some(now) = current.get(&at).filter(stands) {
                        let new = fresh.get(&now.full).into_iter().flatten();
                        let runs = std::iter::once(&window).chain(new).cloned();
                        earlier.insert(at, runs.collect());
                    }
                }
            }
            let pool = matched
                .iter()
                .filter_map(|target| current.get(*target))
                .map(|s| Place::whole(CandidateLocation::MatchedSection, s))
                .chain(current.iter().filter_map(|(at, s)| {
                    if s.full.doc == doc {
                        Some(Place {
                            loose: (*at != p.from).then(|| {
                                let new = &fresh[&s.full];
                                earlier.get(at).unwrap_or(new).as_slice()
                            }),
                            ..Place::whole(CandidateLocation::OriginalDocument, s)
                        })
                    } else {
                        s.holds(&sought)
                            .then(|| Place::whole(CandidateLocation::OtherDocument, s))
                    }
                }));
            let own = current.get(&p.from);
            let candidates = rank_candidates(pool.map(|place| place.apart_from(own)), &p.quote);
            if candidates.is_empty() || stays(&p.from, &candidates) {
                continue;
            }
            let answer = one_answer(graph, p, own, &candidates, current.values());
            if let Some((to, reworded)) = answer {
                out.placed.push(Went {
                    id: p.anchor.clone(),
                    quote: p.quote.clone(),
                    from,
                    to,
                    reworded,
                });
                continue;
            }
            out.proposals.push(AnchorProposal {
                candidates,
                ..p.clone()
            });
            for op in matches {
                if !op.to.is_empty() && !out.history.contains(&op) {
                    out.history.push(op);
                }
            }
        }
    }
    out
}

// The document a proposal belongs to: where its best candidate lives.
pub fn target_doc(p: &AnchorProposal) -> String {
    p.candidates
        .first()
        .and_then(|c| split_section_ref(&c.section))
        .map(|(d, _)| d)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::parse_sections;

    #[test]
    fn original_section_excerpt_respects_utf8_byte_cap() {
        let prefix = "x".repeat(crate::limits::ALIGN_ORIGINAL_SECTION_EXCERPT_BYTES - 1);
        let raw = format!("{prefix}é tail");
        let proposal = AnchorProposal {
            anchor: "req:old".into(),
            from: "docs/a.md#/a".into(),
            quote: "No match here".into(),
            excerpt: String::new(),
            candidates: Vec::new(),
        };
        assert_eq!(original_section_excerpt(&raw, &proposal), prefix);
    }

    fn docs(files: &[(&str, &str)]) -> crate::reconcile::ParsedDocs {
        files
            .iter()
            .map(|(d, t)| (d.to_string(), (hash_hex(t), parse_sections(t))))
            .collect()
    }

    fn stored(parsed: &crate::reconcile::ParsedDocs) -> BTreeMap<String, DocRecord> {
        parsed
            .iter()
            .map(|(d, (h, s))| {
                (
                    d.clone(),
                    DocRecord {
                        content_hash: h.clone(),
                        sections: s.clone(),
                        coverage: BTreeMap::new(),
                    },
                )
            })
            .collect()
    }

    fn graph_with(reqs: &[(&str, &str, &str, &str)]) -> Graph {
        let mut g = Graph::default();
        g.entities.insert(
            "ent:x".into(),
            Entity {
                name: "X".into(),
                ..Default::default()
            },
        );
        for (id, doc, sec, quote) in reqs {
            g.requirements.insert(
                id.to_string(),
                Requirement {
                    statement: format!("The system shall {}.", quote),
                    entities: vec!["ent:x".into()],
                    sources: vec![SourceRef {
                        doc: doc.to_string(),
                        section: sec.to_string(),
                        quote: quote.to_string(),
                    }],
                    ..Default::default()
                },
            );
        }
        g
    }

    const BODY_A: &str = "The cart holds items a customer intends to buy. Items stay until checkout. A cart may hold up to fifty items at once.";
    const BODY_B: &str = "Orders are placed from a cart. An order records the address and the total. Payment is taken at placement.";

    fn op<'a>(plan: &'a AlignPlan, kind: &str) -> Vec<&'a SectionOp> {
        plan.ops.iter().filter(|o| o.op == kind).collect()
    }

    fn places(went: &[Went]) -> Vec<(&str, String)> {
        went.iter()
            .map(|w| (w.id.as_str(), w.to.render()))
            .collect()
    }

    fn asked(plan: &AlignPlan) -> Vec<&str> {
        plan.proposals.iter().map(|p| p.anchor.as_str()).collect()
    }

    fn reworded_in(plan: &AlignPlan) -> Vec<&str> {
        let went = plan.placed.iter().filter(|w| w.reworded);
        went.map(|w| w.id.as_str()).collect()
    }

    #[test]
    fn no_change_is_empty() {
        let before = docs(&[("a.md", &format!("# T\n\n## Cart\n{}\n", BODY_A))]);
        let plan = align(
            &stored(&before),
            &before,
            &Graph::default(),
            &Thresholds::default(),
        );
        assert!(plan.ops.is_empty() && plan.proposals.is_empty() && plan.exact_moves.is_empty());
    }

    // A sentence went from one page to the next, and a section from there to a third. The
    // other changes only happened at the same time, one of them in the first page.
    // Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
    #[test]
    fn sections_that_exchanged_something_go_together() {
        let sentence = "Items stay in the cart until checkout.";
        let page = |title: &str, text: &str| format!("# {title}\n\n{title} is a page.\n\n{text}\n");
        let orders = format!("## Orders\n\n{BODY_B}");
        let beside = "## Beside\n\nNobody moved this.";
        let before = docs(&[
            ("a.md", &page("A", &format!("{sentence}\n\n{beside}"))),
            ("b.md", &page("B", &orders)),
            ("c.md", &page("C", "The third page says little.")),
            ("d.md", &page("D", "The fourth page is short.")),
        ]);
        let edited = beside.replace("moved", "touched");
        let after = docs(&[
            (
                "a.md",
                &page("A", &format!("Nothing else is here.\n\n{edited}")),
            ),
            ("b.md", &page("B", sentence)),
            (
                "c.md",
                &page("C", &format!("The third page says little.\n\n{orders}")),
            ),
            ("d.md", &page("D", "The fourth page is long.")),
        ]);
        let g = graph_with(&[
            ("req:1", "a.md", "/a", sentence),
            ("req:4", "d.md", "/d", "The fourth page is short."),
        ]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(places(&plan.placed), [("req:1", "b.md#/b".to_string())]);
        let set = |places: &[&str]| -> BTreeSet<Full> {
            let places = places.iter().map(|at| split_section_ref(at).unwrap());
            places.map(|(doc, at)| Full::new(&doc, &at)).collect()
        };
        let changed = set(&[
            "a.md#/a",
            "a.md#/a/beside",
            "b.md#/b",
            "b.md#/b/orders",
            "c.md#/c/orders",
            "d.md#/d",
        ]);
        let alone = |_: &Full| Vec::new();
        let near = |pending: &Refreshed, about: &str| -> Vec<String> {
            let reached = plan.reach(pending, set(&[about]), &changed, alone);
            reached.iter().map(Full::render).collect()
        };
        let none = Refreshed::default();
        for about in ["a.md#/a", "b.md#/b"] {
            assert_eq!(near(&none, about), ["a.md#/a", "b.md#/b"], "{about}");
        }
        let moved = ["b.md#/b/orders", "c.md#/c/orders"];
        for about in moved {
            assert_eq!(near(&none, about), moved, "{about}");
        }
        for about in ["a.md#/a/beside", "d.md#/d", "c.md#/c"] {
            assert_eq!(near(&none, about), [about]);
        }
        // An open question holds two places together as well. What nobody changed leads
        // nowhere else.
        let question = |from: &str, at: &str| AnchorProposal {
            anchor: "req:4".into(),
            from: from.into(),
            quote: "The fourth page is short.".into(),
            excerpt: String::new(),
            candidates: vec![AnchorCandidate {
                section: at.into(),
                similarity: 0.5,
                quote_locates: false,
                nearest: None,
                excerpt: String::new(),
            }],
        };
        let asked = Refreshed {
            proposals: vec![
                question("d.md#/d", "e.md#/e"),
                question("a.md#/a", "e.md#/e"),
            ],
            ..Default::default()
        };
        assert_eq!(near(&asked, "d.md#/d"), ["d.md#/d", "e.md#/e"]);
        assert_eq!(near(&asked, "e.md#/e"), ["e.md#/e"]);
        // A section can need another one, and only what changed asks for it.
        let needs = |at: &Full| match at.render().as_str() {
            "d.md#/d" | "c.md#/c" => vec![Full::new("a.md", "/a/beside")],
            _ => Vec::new(),
        };
        let reached = |about: &str| plan.reach(&none, set(&[about]), &changed, needs).len();
        assert_eq!((reached("d.md#/d"), reached("c.md#/c")), (2, 1));
    }

    #[test]
    fn blank_space_leaves_nothing_to_read() {
        let text = |body: &str| parse_sections(&format!("# T\n\n## Cart\n{body}"));
        let same = |a: &str, b: &str| {
            let (a, b) = (text(a), text(b));
            says_the_same(&a["/t/cart"], &b["/t/cart"])
        };
        assert!(same("Items stay.\n", "\nItems\nstay.\n\n## Next\nMore.\n"));
        assert!(!same("Items stay.\n", "Items go.\n"));
        let blob = |hash: &str| Section {
            kind: "blob".into(),
            hash: hash.into(),
            ..text("")["/t/cart"].clone()
        };
        assert!(says_the_same(&blob("one"), &blob("one")));
        assert!(!says_the_same(&blob("one"), &blob("two")));
    }

    #[test]
    fn byte_identical_move_is_exact_and_mechanical() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let after = docs(&[(
            "a.md",
            &format!(
                "# T\n\n## Group\n\n### Cart\n{}\n\n## Orders\n{}\n",
                BODY_A, BODY_B
            ),
        )]);
        let g = graph_with(&[("req:1", "a.md", "/t/cart", "Items stay until checkout.")]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(
            plan.exact_moves,
            vec![(
                Full::new("a.md", "/t/cart"),
                Full::new("a.md", "/t/group/cart")
            )]
        );
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert_eq!(op(&plan, "added").len(), 1);
    }

    #[test]
    fn moved_and_edited_is_a_fuzzy_move_that_takes_its_anchors_along() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let edited = BODY_A.replace("fifty", "sixty");
        let after = |more: &str| {
            docs(&[(
                "a.md",
                &format!("# T\n\n## Orders\n{BODY_B}\n\n## Basket\n{edited}\n{more}"),
            )])
        };
        let g = graph_with(&[
            ("req:1", "a.md", "/t/cart", "Items stay until checkout."),
            (
                "req:2",
                "a.md",
                "/t/cart",
                "A cart may hold up to fifty items at once.",
            ),
        ]);
        let find = |after| align(&stored(&before), &after, &g, &Thresholds::default());
        let basket = "a.md#/t/basket".to_string();
        let plan = find(after(""));
        let moved = op(&plan, "moved");
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].to, vec![basket.clone()]);
        assert!(plan.exact_moves.is_empty());
        // No other section says either sentence, so nobody has to decide.
        assert_eq!(
            places(&plan.placed),
            [("req:1", basket.clone()), ("req:2", basket.clone())]
        );
        assert_eq!(reworded_in(&plan), ["req:2"]);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        // A second version of the edited one makes it a question.
        let plan = find(after(
            "\n## Limits\nA cart may hold up to seventy items at once.\n",
        ));
        assert_eq!(places(&plan.placed), [("req:1", basket.clone())]);
        assert_eq!(asked(&plan), ["req:2"]);
        let p2 = &plan.proposals[0];
        assert_eq!(
            candidates_of(&plan.proposals, "req:2"),
            [basket.as_str(), "a.md#/t/limits"]
        );
        assert!(!p2.candidates[0].quote_locates);
        assert!(p2.candidates[0]
            .nearest
            .as_deref()
            .unwrap()
            .contains("sixty"));
        assert!(p2.candidates[0].similarity > 0.8);
    }

    #[test]
    fn parent_rename_moves_children_exactly() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Group\nintro\n\n### Cart\n{}\n", BODY_A),
        )]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Bunch\nintro\n\n### Cart\n{}\n", BODY_A),
        )]);
        let g = graph_with(&[(
            "req:1",
            "a.md",
            "/t/group/cart",
            "Items stay until checkout.",
        )]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert!(plan.exact_moves.contains(&(
            Full::new("a.md", "/t/group/cart"),
            Full::new("a.md", "/t/bunch/cart")
        )));
        assert!(plan.proposals.is_empty());
    }

    // A heading renamed in place (same body, same position) is an edit whose anchors
    // follow the new reference mechanically: no proposal, the pair recorded as a
    // rename, the op `edited`. Mirrors docs/compiler/alignment.md#phases.
    #[test]
    fn rename_in_place_is_an_edit_with_anchors_carried() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Basket\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let g = graph_with(&[
            ("req:1", "a.md", "/t/cart", "Items stay until checkout."),
            (
                "req:2",
                "a.md",
                "/t/cart",
                "A cart may hold up to fifty items at once.",
            ),
        ]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(
            plan.renames,
            vec![(Full::new("a.md", "/t/cart"), Full::new("a.md", "/t/basket"))]
        );
        assert!(plan.exact_moves.is_empty());
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert!(plan.homeless.is_empty());
        let edited = op(&plan, "edited");
        assert_eq!(edited.len(), 1, "{:?}", plan.ops);
        assert_eq!(edited[0].from, vec!["a.md#/t/cart"]);
        assert_eq!(edited[0].to, vec!["a.md#/t/basket"]);
        assert!(op(&plan, "moved").is_empty() && op(&plan, "added").is_empty());
        assert!(plan.unchanged.contains(&Full::new("a.md", "/t/orders")));
    }

    // Nested renames: the root and a child heading renamed together. The child's
    // parent is the renamed root, known from the pass over its parent first; the
    // grandchild, untouched, is an exact move under the new path.
    #[test]
    fn nested_renames_carry_the_children() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Group\nintro\n\n### Cart\n{}\n", BODY_A),
        )]);
        let after = docs(&[(
            "a.md",
            &format!("# U\n\n## Bunch\nintro\n\n### Cart\n{}\n", BODY_A),
        )]);
        let g = graph_with(&[(
            "req:1",
            "a.md",
            "/t/group/cart",
            "Items stay until checkout.",
        )]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(
            plan.renames,
            vec![
                (Full::new("a.md", "/t"), Full::new("a.md", "/u")),
                (Full::new("a.md", "/t/group"), Full::new("a.md", "/u/bunch")),
            ]
        );
        assert_eq!(
            plan.exact_moves,
            vec![(
                Full::new("a.md", "/t/group/cart"),
                Full::new("a.md", "/u/bunch/cart")
            )]
        );
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert_eq!(op(&plan, "edited").len(), 2, "{:?}", plan.ops);
    }

    // The same heading and body at a different position is a move, exact and
    // mechanical: the anchor's reference is rewritten and nothing is dirty.
    #[test]
    fn move_unchanged_is_an_exact_move() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Orders\n{}\n\n### Cart\n{}\n", BODY_B, BODY_A),
        )]);
        let g = graph_with(&[("req:1", "a.md", "/t/cart", "Items stay until checkout.")]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(
            plan.exact_moves,
            vec![(
                Full::new("a.md", "/t/cart"),
                Full::new("a.md", "/t/orders/cart")
            )]
        );
        assert!(plan.renames.is_empty());
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        let moved = op(&plan, "moved");
        assert_eq!(moved.len(), 1, "{:?}", plan.ops);
        assert_eq!(moved[0].similarity, Some(1.0));
        assert!(op(&plan, "edited").is_empty());
    }

    // A new title at a new position with the same body is neither an exact move nor
    // a rename in place: the fuzzy phase pairs it as a move, and each sentence takes its
    // anchor along.
    #[test]
    fn rename_and_move_is_a_fuzzy_move_that_takes_its_sentences_along() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Orders\n{}\n\n### Basket\n{}\n", BODY_B, BODY_A),
        )]);
        let g = graph_with(&[("req:1", "a.md", "/t/cart", "Items stay until checkout.")]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert!(plan.exact_moves.is_empty());
        assert!(plan.renames.is_empty());
        let moved = op(&plan, "moved");
        assert_eq!(moved.len(), 1, "{:?}", plan.ops);
        assert_eq!(moved[0].to, vec!["a.md#/t/orders/basket"]);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert_eq!(
            places(&plan.placed),
            [("req:1", "a.md#/t/orders/basket".to_string())]
        );
    }

    // A new title and a new body at the same place is not a rename: it falls through
    // to the fuzzy phase and, unrelated, reads as a deletion plus an addition.
    #[test]
    fn replaced_section_at_the_same_place_is_not_a_rename() {
        let before = docs(&[("a.md", &format!("# T\n\n## Cart\n{}\n", BODY_A))]);
        let after = docs(&[("a.md", &format!("# T\n\n## Orders\n{}\n", BODY_B))]);
        let plan = align(
            &stored(&before),
            &after,
            &Graph::default(),
            &Thresholds::default(),
        );
        assert!(plan.renames.is_empty());
        assert_eq!(op(&plan, "deleted").len(), 1, "{:?}", plan.ops);
        assert_eq!(op(&plan, "added").len(), 1, "{:?}", plan.ops);
    }

    #[test]
    fn split_sends_each_anchor_to_its_half() {
        let before = docs(&[("a.md", &format!("# T\n\n## Both\n{}\n{}\n", BODY_A, BODY_B))]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let g = graph_with(&[
            ("req:1", "a.md", "/t/both", "Items stay until checkout."),
            ("req:2", "a.md", "/t/both", "Payment is taken at placement."),
        ]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        let split = op(&plan, "split");
        assert_eq!(split.len(), 1, "{:?}", plan.ops);
        assert_eq!(split[0].to.len(), 2);
        assert_eq!(
            places(&plan.placed),
            [
                ("req:1", "a.md#/t/cart".to_string()),
                ("req:2", "a.md#/t/orders".to_string())
            ]
        );
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
    }

    #[test]
    fn split_that_keeps_the_original_heading_is_still_a_split() {
        let before = docs(&[("a.md", &format!("# T\n\n## Cart\n{}\n{}\n", BODY_A, BODY_B))]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let g = graph_with(&[
            ("req:1", "a.md", "/t/cart", "Items stay until checkout."),
            ("req:2", "a.md", "/t/cart", "Payment is taken at placement."),
        ]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        let split = op(&plan, "split");
        assert_eq!(split.len(), 1, "{:?}", plan.ops);
        assert!(
            split[0].to.contains(&"a.md#/t/cart".to_string())
                && split[0].to.contains(&"a.md#/t/orders".to_string())
        );
        assert!(op(&plan, "edited").is_empty() && op(&plan, "added").is_empty());
        // The anchor whose sentence stayed in place still locates there: nothing moves it.
        assert_eq!(
            places(&plan.placed),
            [("req:2", "a.md#/t/orders".to_string())]
        );
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
    }

    #[test]
    fn merge_pulls_both_anchors_into_one() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let edited = BODY_A.replace("fifty", "sixty");
        let after = docs(&[("a.md", &format!("# T\n\n## Both\n{}\n{}\n", edited, BODY_B))]);
        let g = graph_with(&[
            ("req:1", "a.md", "/t/cart", "Items stay until checkout."),
            (
                "req:2",
                "a.md",
                "/t/orders",
                "Payment is taken at placement.",
            ),
            (
                "req:3",
                "a.md",
                "/t/cart",
                "A cart may hold up to fifty items at once.",
            ),
        ]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        let merged = op(&plan, "merged");
        assert_eq!(merged.len(), 1, "{:?}", plan.ops);
        assert_eq!(merged[0].from.len(), 2);
        let both = "a.md#/t/both".to_string();
        assert_eq!(
            places(&plan.placed),
            [
                ("req:1", both.clone()),
                ("req:3", both.clone()),
                ("req:2", both)
            ]
        );
        assert_eq!(reworded_in(&plan), ["req:3"]);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
    }

    #[test]
    fn cross_document_move_from_a_deleted_file() {
        let before = docs(&[
            ("a.md", &format!("# A\n\n## Cart\n{}\n", BODY_A)),
            ("b.md", "# B\nhello\n"),
        ]);
        let after = docs(&[(
            "b.md",
            &format!(
                "# B\nhello\n\n## Cart\n{}\n",
                BODY_A.replace("fifty", "sixty")
            ),
        )]);
        let g = graph_with(&[("req:1", "a.md", "/a/cart", "Items stay until checkout.")]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        let moved = op(&plan, "moved");
        assert_eq!(moved.len(), 1, "{:?}", plan.ops);
        assert_eq!(moved[0].from, vec!["a.md#/a/cart"]);
        assert_eq!(moved[0].to, vec!["b.md#/b/cart"]);
        // Its title and most of its text make it the same section.
        let pair = (Full::new("a.md", "/a/cart"), Full::new("b.md", "/b/cart"));
        assert_eq!(plan.carried, vec![pair]);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
    }

    // A sentence of a carried section that another section took word for word goes there,
    // with the criteria that quote it. Mirrors docs/compiler/alignment.md#what-goes-along.
    #[test]
    fn a_sentence_that_left_a_carried_section_goes_its_own_way() {
        let left = "Items stay until checkout.";
        let gone = "Totals are rounded to two decimal places.";
        let body = format!("{BODY_A} {gone}");
        let before = docs(&[("a.md", &format!("# A\n\n## Cart\n{body}\n"))]);
        let after = docs(&[(
            "b.md",
            &format!("# B\n\n## Cart\n{BODY_A}\n\n## Money\n{gone}\n"),
        )]);
        let mut g = graph_with(&[
            ("req:1", "a.md", "/a/cart", left),
            ("req:2", "a.md", "/a/cart", gone),
        ]);
        let criterion = |requirement: &str, quote: &str| Criterion {
            requirement: requirement.into(),
            source: Some(SourceRef {
                doc: "a.md".into(),
                section: "/a/cart".into(),
                quote: quote.into(),
            }),
            ..Default::default()
        };
        g.criteria
            .insert("crit:own".into(), criterion("req:1", gone));
        g.criteria
            .insert("crit:same".into(), criterion("req:2", gone));
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(plan.carried.len(), 1, "{:?}", plan.ops);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        let money = "b.md#/b/money".to_string();
        assert_eq!(places(&plan.placed), [("req:2", money.clone())]);
        assert_eq!(
            places(&plan.along),
            [("crit:own", money.clone()), ("crit:same", money)]
        );
    }

    // One section said it before, and one says it now. Everything else is a question.
    // Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
    #[test]
    fn a_sentence_that_can_be_another_one_is_asked_about() {
        let (small, large) = (
            "A workspace holds at most five open projects.",
            "A workspace holds at most ninety open projects.",
        );
        let page = |sections: &[(&str, &str)]| {
            let body = |(title, text): &(&str, &str)| format!("\n## {title}\n{text}\n");
            let text = sections.iter().map(body).collect::<String>();
            docs(&[("a.md", &format!("# T\n{text}"))])
        };
        let find = |before: &[(&str, &str)], after: &[(&str, &str)], quote: &str| {
            let g = graph_with(&[("req:1", "a.md", "/t/free", quote)]);
            align(
                &stored(&page(before)),
                &page(after),
                &g,
                &Thresholds::default(),
            )
        };
        // The sentence left its section, which says something else now.
        let other = "The free plan needs no card.";
        let plan = find(
            &[("Free", small)],
            &[("Free", other), ("Limits", small)],
            small,
        );
        assert_eq!(
            places(&plan.placed),
            [("req:1", "a.md#/t/limits".to_string())]
        );

        // Two sections traded their values.
        let traded = find(
            &[("Free", small), ("Team", large)],
            &[("Free", large), ("Team", small)],
            small,
        );
        // Another section said it before, and still does.
        let known = find(
            &[("Free", small), ("Limits", small)],
            &[("Free", other), ("Limits", small)],
            small,
        );
        // Two sections say it now.
        let twice = find(
            &[("Free", small)],
            &[("Free", other), ("Limits", small), ("Team", small)],
            small,
        );
        // A default of another feature reads the same.
        let short = "Default: 10 minutes.";
        let little = find(
            &[("Free", short)],
            &[("Free", other), ("Snooze", short)],
            short,
        );
        for plan in [traded, known, twice, little] {
            assert!(plan.placed.is_empty(), "{:?}", plan.placed);
            assert_eq!(asked(&plan), ["req:1"]);
            assert!(plan.proposals[0].candidates[0].quote_locates);
        }
    }

    // Common words meet in any two sentences. While its section stands, an anchor leaves it
    // for a version of its sentence alone. Mirrors docs/compiler/alignment.md#anchor-relocation.
    #[test]
    fn an_anchor_stays_in_its_section_beside_text_that_shares_common_words() {
        let page = |events: &str, agenda: &str| {
            docs(&[(
                "a.md",
                &format!("# P\n\n## Events\n{events}\n\n## Agenda\n{agenda}\n"),
            )])
        };
        let quote = "The end time is after the start time.";
        let before = page(
            &format!("An event has a title and a start time. {quote}"),
            "The agenda lists the events of a day.",
        );
        let g = graph_with(&[("req:1", "a.md", "/p/events", quote)]);
        let find = |after| align(&stored(&before), &after, &g, &Thresholds::default());
        let merged = "An event has a title, a start time, and a later end time.";
        let loose = "The agenda is a list by the time of the day.";
        let plan = find(page(merged, loose));
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert!(plan.placed.is_empty(), "{:?}", plan.placed);

        // Said there in other words, and nowhere else, it goes along.
        let version = "In the agenda the end time comes after the start time.";
        let agenda = "a.md#/p/agenda".to_string();
        let plan = find(page("An event has a title.", version));
        assert_eq!(places(&plan.placed), [("req:1", agenda.clone())]);
        assert_eq!(reworded_in(&plan), ["req:1"]);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        // Two places that say it are a question.
        let twice = format!("{version}\n\n## Rules\nThe end time lies after the start time.");
        let plan = find(page("An event has a title.", &twice));
        assert!(plan.placed.is_empty(), "{:?}", plan.placed);
        assert_eq!(
            candidates_of(&plan.proposals, "req:1"),
            [agenda.as_str(), "a.md#/p/rules"]
        );
        // While its own section says a version of it, the anchor stays there.
        let own = "The end time of an event is never before the start time.";
        let plan = find(page(own, version));
        assert!(plan.placed.is_empty(), "{:?}", plan.placed);
    }

    // The cross-document quote search locates whitespace-insensitively, like every
    // location: a quote rewrapped across lines in another file has moved there, and is a
    // candidate with `quoteLocates: true` beside a second one. A fuzzy window in another
    // document never is. Mirrors docs/compiler/alignment.md#anchor-relocation.
    #[test]
    fn cross_document_quote_search_is_whitespace_insensitive_and_never_fuzzy() {
        let before = docs(&[
            ("a.md", &format!("# A\n\n## Cart\n{}\n", BODY_A)),
            (
                "b.md",
                "# B\n\n## Notes\nShipping rules and delivery windows are listed by region.\n",
            ),
        ]);
        let after = |more: &str| {
            docs(&[
                ("a.md", "# A\n\nnothing left here about carts.\n"),
                (
                    "b.md",
                    &format!("# B\n\n## Notes\nShipping rules and delivery windows are listed by region.\nItems\n  stay until\ncheckout.\nItems remain until payment.\n{more}"),
                ),
            ])
        };
        let g = graph_with(&[
            ("req:1", "a.md", "/a/cart", "Items stay until checkout."),
            ("req:2", "a.md", "/a/cart", "Items remain until checkout."),
        ]);
        let find = |after| align(&stored(&before), &after, &g, &Thresholds::default());
        let moved = find(after(""));
        assert_eq!(op(&moved, "deleted").len(), 1, "{:?}", moved.ops);
        assert_eq!(
            places(&moved.placed),
            [("req:1", "b.md#/b/notes".to_string())]
        );
        let twice = find(after("\n## Rules\nItems stay until checkout.\n"));
        let candidates: Vec<(&str, f64, bool)> = (twice.proposals.iter())
            .flat_map(|p| &p.candidates)
            .map(|c| (c.section.as_str(), c.similarity, c.quote_locates))
            .collect();
        assert_eq!(
            candidates,
            [("b.md#/b/notes", 1.0, true), ("b.md#/b/rules", 1.0, true)]
        );
        // req:2 has only a fuzzy window in b.md (3 of 4 tokens): not a candidate there.
        for plan in [moved, twice] {
            assert!(plan.proposals.iter().all(|p| p.anchor != "req:2"));
            assert!(plan
                .homeless
                .contains(&("req:2".to_string(), Full::new("a.md", "/a/cart"))));
        }
    }

    #[test]
    fn fuzzy_anchor_reports_its_closest_window_in_the_original_document() {
        let before = docs(&[
            (
                "a.md",
                "# Queue\n\n## Rule\n\nAmber bronze copper denim emerald.\n",
            ),
            ("b.md", "# Other\n\nAmber bronze copper denim flax.\n"),
        ]);
        let after = docs(&[
            (
                "a.md",
                "# Queue\n\n## Rule\n\nThe handbook explains it.\n\n## Colors\n\nAmber bronze copper denim gold.\n\n## Metals\n\nAmber bronze copper silver.\n",
            ),
            ("b.md", "# Other\n\nAmber bronze copper denim flax.\n"),
        ]);
        let graph = graph_with(&[(
            "req:1",
            "a.md",
            "/queue/rule",
            "Amber bronze copper denim emerald.",
        )]);
        let plan = align(&stored(&before), &after, &graph, &Thresholds::default());
        assert_eq!(plan.proposals.len(), 1);
        let candidates = &plan.proposals[0].candidates;
        assert_eq!(
            candidates_of(&plan.proposals, "req:1"),
            ["a.md#/queue/colors", "a.md#/queue/metals"]
        );
        assert_eq!(candidates[0].similarity, 0.8);
        assert_eq!(
            candidates[0].nearest.as_deref(),
            Some("Amber bronze copper denim")
        );
        assert!(!candidates[0].quote_locates);
    }

    #[test]
    fn anchor_candidates_keep_only_the_three_highest_qualifying_scores() {
        // The exact one stood there before, so the anchor is still a question.
        let before = docs(&[("a.md", "# Queue\n\n## Rule\n\nThe original context stays here. Amber bronze copper denim emerald. Lima maple neon opal pine.\n\n## Exact\n\nAmber bronze copper denim emerald.\n")]);
        let after = docs(&[("a.md", "# Queue\n\n## Rule\n\nThe original context stays here.\n\n## Exact\n\nAmber bronze copper denim emerald.\n\n## Four\n\nAmber bronze copper denim flax.\n\n## Three\n\nAmber bronze copper flax.\n\n## Two\n\nAmber bronze flax.\n\n## Below\n\nAmber and pine.\n")]);
        let graph = graph_with(&[
            (
                "req:1",
                "a.md",
                "/queue/rule",
                "Amber bronze copper denim emerald.",
            ),
            ("req:2", "a.md", "/queue/rule", "Lima maple neon opal pine."),
        ]);
        let plan = align(&stored(&before), &after, &graph, &Thresholds::default());
        assert_eq!(plan.proposals.len(), 1);
        assert_eq!(plan.proposals[0].anchor, "req:1");
        assert_eq!(
            plan.proposals[0]
                .candidates
                .iter()
                .map(|c| (c.section.as_str(), c.similarity))
                .collect::<Vec<_>>(),
            [
                ("a.md#/queue/exact", 1.0),
                ("a.md#/queue/four", 0.8),
                ("a.md#/queue/three", 0.6)
            ]
        );
        assert_eq!(
            plan.homeless,
            [("req:2".into(), Full::new("a.md", "/queue/rule"))]
        );
    }

    #[test]
    fn identical_twins_pair_one_to_one() {
        let before = docs(&[(
            "a.md",
            &format!(
                "# T\n\n## P\n\n### Item\n{}\n\n## Q\n\n### Item\n{}\n",
                BODY_A, BODY_A
            ),
        )]);
        let after = docs(&[(
            "a.md",
            &format!(
                "# T\n\n## R\n\n### Item\n{}\n\n## S\n\n### Item\n{}\n",
                BODY_A, BODY_A
            ),
        )]);
        let plan = align(
            &stored(&before),
            &after,
            &Graph::default(),
            &Thresholds::default(),
        );
        assert_eq!(plan.exact_moves.len(), 2);
        let targets: BTreeSet<String> = plan
            .exact_moves
            .iter()
            .map(|(_, t)| t.section.clone())
            .collect();
        assert_eq!(targets.len(), 2);
    }

    #[test]
    fn reordered_siblings_are_unchanged() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Orders\n{}\n\n## Cart\n{}\n", BODY_B, BODY_A),
        )]);
        let plan = align(
            &stored(&before),
            &after,
            &Graph::default(),
            &Thresholds::default(),
        );
        assert!(plan.unchanged.contains(&Full::new("a.md", "/t/cart")));
        assert!(plan.ops.is_empty());
    }

    // Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
    #[test]
    fn an_anchor_edited_in_place_is_no_placement_to_decide() {
        let before = docs(&[("a.md", &format!("# T\n\n## Cart\n{}\n", BODY_A))]);
        let after = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n", BODY_A.replace("fifty", "sixty")),
        )]);
        let g = graph_with(&[
            ("req:1", "a.md", "/t/cart", "Items stay until checkout."),
            (
                "req:2",
                "a.md",
                "/t/cart",
                "A cart may hold up to fifty items at once.",
            ),
        ]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(op(&plan, "edited").len(), 1);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert!(plan.homeless.is_empty(), "{:?}", plan.homeless);

        // Another section that says the old sentence word for word leaves a choice.
        let copied = docs(&[(
            "a.md",
            &format!(
                "# T\n\n## Cart\n{}\n\n## History\nThe first release said this. A cart may hold up to fifty items at once.\n",
                BODY_A.replace("fifty", "sixty")
            ),
        )]);
        let plan = align(&stored(&before), &copied, &g, &Thresholds::default());
        assert_eq!(plan.proposals.len(), 1, "{:?}", plan.proposals);
        assert_eq!(plan.proposals[0].anchor, "req:2");
        let exact = &plan.proposals[0].candidates[0];
        assert_eq!(exact.section, "a.md#/t/history");
        assert!(exact.quote_locates);
    }

    // What stood in the document before shares a few words with anything. The sentence was
    // not there, so only what the edit wrote can be its new home.
    // Mirrors docs/compiler/alignment.md#anchor-relocation.
    const QUIET: &str =
        "\n## Quiet hours\nNo reminder fires during quiet hours. Quiet hours are off by default.\n";
    const SAID_ELSEWHERE: &str = " Reminders never fire during quiet hours.";
    const NIGHT: &str = "\n## Night\nNo reminder ever fires in quiet hours.\n";

    fn planner(reminders: &str, rest: &str) -> crate::reconcile::ParsedDocs {
        docs(&[(
            "a.md",
            &format!("# P\n\n## Reminders\nA reminder fires before its event starts. The lead time is fifteen minutes by default.{reminders}\n{rest}"),
        )])
    }

    fn quiet_facts() -> Graph {
        graph_with(&[
            (
                "req:1",
                "a.md",
                "/p/quiet-hours",
                "No reminder fires during quiet hours.",
            ),
            (
                "req:2",
                "a.md",
                "/p/quiet-hours",
                "Quiet hours are off by default.",
            ),
        ])
    }

    fn candidates_of<'a>(proposals: &'a [AnchorProposal], anchor: &str) -> Vec<&'a str> {
        let found = proposals.iter().filter(|p| p.anchor == anchor);
        found
            .flat_map(|p| &p.candidates)
            .map(|c| c.section.as_str())
            .collect()
    }

    #[test]
    fn a_removed_sentence_finds_no_home_in_text_that_stood_there_before() {
        let (before, g) = (planner("", QUIET), quiet_facts());
        let find = |after| align(&stored(&before), &after, &g, &Thresholds::default());
        // The neighbor is as it was, or says something else too.
        for more in ["", " It names the event."] {
            let plan = find(planner(more, ""));
            assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
            assert_eq!(plan.homeless.len(), 2, "{:?}", plan.homeless);
        }
        // The edit says it there in other words.
        let reminders = "a.md#/p/reminders";
        let plan = find(planner(SAID_ELSEWHERE, ""));
        assert_eq!(places(&plan.placed), [("req:1", reminders.to_string())]);
        assert_eq!(reworded_in(&plan), ["req:1"]);
        // The other one only shares two words with it, which is no home.
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert_eq!(
            plan.homeless,
            [("req:2".to_string(), Full::new("a.md", "/p/quiet-hours"))]
        );
        // It says it in two sections.
        let plan = find(planner(SAID_ELSEWHERE, NIGHT));
        assert!(plan.placed.is_empty(), "{:?}", plan.placed);
        assert_eq!(
            candidates_of(&plan.proposals, "req:1"),
            ["a.md#/p/night", reminders]
        );
        let nearest = plan.proposals[0].candidates[1].nearest.as_deref();
        assert_eq!(nearest, Some("during quiet hours."));
    }

    // A section that said a version before the edit kept its own facts, so whether the
    // sentence went there is a question.
    #[test]
    fn a_section_that_said_it_before_does_not_take_an_anchor_along() {
        let said = " Reminders rest during quiet hours.";
        let (before, g) = (planner(said, QUIET), quiet_facts());
        let plan = align(
            &stored(&before),
            &planner(SAID_ELSEWHERE, ""),
            &g,
            &Thresholds::default(),
        );
        assert!(plan.placed.is_empty(), "{:?}", plan.placed);
        assert_eq!(asked(&plan), ["req:1"]);
    }

    // The words of a deleted section stand in many others. Its sentences went only where one
    // of them says the same.
    #[test]
    fn a_deleted_section_asks_only_about_what_another_one_says() {
        let list = "The newest update appears first in the list.";
        let dismiss = "The dismiss button removes the update from the list of this device.";
        let survive = "Dismissals survive restarts and upgrades of the app.";
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## News\n{list} {dismiss} {survive}\n\n## Changelog\nIt is planned.\n\n## Alerts\nThe alert of an event shows its name.\n"),
        )]);
        let after = docs(&[(
            "a.md",
            "# T\n\n## Changelog\nThe newest release appears first in the list. The entry of the device shows its date when the release has one.\n\n## Alerts\nThe alert of the device shows its name when the screen is on. An alert is off by default.\n",
        )]);
        let quoted = [
            ("req:1", "a.md", "/t/news", list),
            ("req:2", "a.md", "/t/news", dismiss),
            ("req:3", "a.md", "/t/news", survive),
        ];
        let g = graph_with(&quoted);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert_eq!(
            places(&plan.placed),
            [("req:1", "a.md#/t/changelog".into())]
        );
        let homeless: Vec<&str> = plan.homeless.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(homeless, ["req:2", "req:3"]);
    }

    #[test]
    fn a_later_edit_keeps_the_candidate_an_earlier_one_wrote() {
        let g = quiet_facts();
        let th = Thresholds::default();
        let first = planner(SAID_ELSEWHERE, NIGHT);
        let plan = align(&stored(&planner("", QUIET)), &first, &g, &th);
        let pending = [DocAlignment {
            doc: "a.md".into(),
            changes: plan.ops,
            proposals: plan.proposals,
        }];
        let refreshed = |reminders: &str, rest: &str| {
            let now = planner(reminders, rest);
            let edits = align(&stored(&first), &now, &g, &th).ops;
            refresh_pending(&pending, &stored(&first), &now, &g, &edits)
        };
        let again = |reminders: &str, rest: &str| refreshed(reminders, rest).proposals;
        // An edit elsewhere leaves the proposal as it is.
        let agenda = "\n## Agenda\nThe agenda lists the events by day.\n";
        let kept = again(SAID_ELSEWHERE, &format!("{NIGHT}{agenda}"));
        assert_eq!(
            candidates_of(&kept, "req:1"),
            ["a.md#/p/night", "a.md#/p/reminders"]
        );
        let windows = |proposals: &[AnchorProposal]| -> Vec<(f64, Option<String>)> {
            let all = proposals.iter().flat_map(|p| &p.candidates);
            all.map(|c| (c.similarity, c.nearest.clone())).collect()
        };
        assert_eq!(windows(&kept), windows(&pending[0].proposals));
        // What the later edit writes counts too, and what it takes away does not.
        let quiet = "\n## Agenda\nDuring quiet hours no reminder is listed.\n";
        let kept = again(SAID_ELSEWHERE, quiet);
        assert_eq!(
            candidates_of(&kept, "req:1"),
            ["a.md#/p/agenda", "a.md#/p/reminders"]
        );
        // With one section left that says it, there is nothing to ask.
        let left = refreshed("", quiet);
        assert!(left.proposals.is_empty(), "{:?}", left.proposals);
        assert_eq!(places(&left.placed), [("req:1", "a.md#/p/agenda".into())]);
        let left = refreshed("", "");
        assert!(left.proposals.is_empty() && left.placed.is_empty());
    }

    #[test]
    fn deleted_without_a_candidate_is_homeless() {
        let before = docs(&[(
            "a.md",
            &format!("# T\n\n## Cart\n{}\n\n## Orders\n{}\n", BODY_A, BODY_B),
        )]);
        let after = docs(&[("a.md", &format!("# T\n\n## Orders\n{}\n", BODY_B))]);
        let g = graph_with(&[("req:1", "a.md", "/t/cart", "Items stay until checkout.")]);
        let plan = align(&stored(&before), &after, &g, &Thresholds::default());
        assert_eq!(op(&plan, "deleted").len(), 1);
        assert!(plan.proposals.is_empty());
        assert_eq!(
            plan.homeless,
            vec![("req:1".to_string(), Full::new("a.md", "/t/cart"))]
        );
    }
}
