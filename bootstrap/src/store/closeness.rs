// How close the statements of one list are, by the weight of the words they share.
// Mirrors docs/compiler/goals/review-entity.md#near-order.
use super::text::content_words;
use super::*;

pub(crate) struct Closeness {
    // The words of each text, each once, and the texts that carry each word.
    words: Vec<Vec<usize>>,
    carriers: Vec<Vec<usize>>,
    // A word weighs more the fewer texts carry it; a text weighs what its words weigh.
    weights: Vec<u64>,
    sizes: Vec<u64>,
}

impl Closeness {
    pub(crate) fn of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Closeness {
        let mut known = std::collections::HashMap::<String, usize>::new();
        let mut words: Vec<Vec<usize>> = Vec::new();
        let mut carriers: Vec<Vec<usize>> = Vec::new();
        for (at, text) in texts.into_iter().enumerate() {
            let mut own = BTreeSet::new();
            for (stem, _) in content_words(text, content_stem) {
                let word = *known.entry(stem).or_insert_with(|| {
                    carriers.push(Vec::new());
                    carriers.len() - 1
                });
                if own.insert(word) {
                    carriers[word].push(at);
                }
            }
            words.push(own.into_iter().collect());
        }
        let steps = |n: usize| u64::from(n.ilog2());
        let all = steps(words.len().max(crate::limits::REVIEW_LEAST_COUNT));
        let weights: Vec<u64> = (carriers.iter())
            .map(|texts| 1 + all.saturating_sub(steps(texts.len())))
            .collect();
        let sizes = (words.iter())
            .map(|own| own.iter().map(|word| weights[*word]).sum())
            .collect();
        Closeness {
            words,
            carriers,
            weights,
            sizes,
        }
    }

    // The texts that share a word with one, each with the weight of what they share.
    fn shared(&self, at: usize) -> Vec<(u64, usize)> {
        let mut weight = vec![0; self.words.len()];
        let mut met = Vec::new();
        for word in &self.words[at] {
            for other in &self.carriers[*word] {
                if weight[*other] == 0 {
                    met.push(*other);
                }
                weight[*other] += self.weights[*word];
            }
        }
        met.retain(|other| *other != at);
        met.into_iter()
            .map(|other| (weight[other], other))
            .collect()
    }

    // The closer one of two texts first, and the earlier one of two equally close. What a
    // text shares counts against the square root of its weight, in whole numbers.
    fn closer(&self, a: &(u64, usize), b: &(u64, usize)) -> std::cmp::Ordering {
        let (left, right) = (a.0 * a.0 * self.sizes[b.1], b.0 * b.0 * self.sizes[a.1]);
        right.cmp(&left).then(a.1.cmp(&b.1))
    }

    // Every other text, the closest first. The ones that share no word come last, in order.
    pub(crate) fn beside(&self, at: usize) -> Vec<usize> {
        let mut near = self.shared(at);
        near.sort_by(|a, b| self.closer(a, b));
        let mut met: Vec<bool> = vec![false; self.words.len()];
        met[at] = true;
        let mut out = Vec::with_capacity(self.words.len());
        for (_, other) in near {
            met[other] = true;
            out.push(other);
        }
        out.extend((0..self.words.len()).filter(|other| !met[*other]));
        out
    }

    // Every text, each followed by the closest one that is left.
    pub(crate) fn chain(&self) -> Vec<usize> {
        let mut left = vec![true; self.words.len()];
        let mut first = 0;
        let mut order: Vec<usize> = Vec::with_capacity(left.len());
        while order.len() < left.len() {
            let near = order.last().and_then(|at| {
                let others = self
                    .shared(*at)
                    .into_iter()
                    .filter(|(_, other)| left[*other]);
                others.min_by(|a, b| self.closer(a, b))
            });
            let next = near.map_or_else(
                || {
                    while !left[first] {
                        first += 1;
                    }
                    first
                },
                |(_, other)| other,
            );
            left[next] = false;
            order.push(next);
        }
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXTS: [&str; 6] = [
        "An order on hold expires after 14 days.",
        "A refund goes to the card the customer paid with.",
        "A hold on an order expires after 30 days.",
        "The warehouse counts its stock every night.",
        "The customer gets a refund on another card.",
        "Zebras.",
    ];

    #[test]
    fn the_closest_text_shares_the_rarest_words() {
        let near = Closeness::of(TEXTS);
        assert_eq!(near.beside(0).first(), Some(&2));
        assert_eq!(near.beside(1).first(), Some(&4));
        assert_eq!(near.beside(5), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_chain_keeps_what_belongs_together_and_holds_every_text_once() {
        let chain = Closeness::of(TEXTS).chain();
        assert_eq!(chain, [0, 2, 1, 4, 3, 5]);
        assert!(Closeness::of([]).chain().is_empty());
    }

    // A short text is not close because it has few words, and a long one not because it
    // has many.
    #[test]
    fn a_long_text_is_not_close_by_its_length() {
        let near = Closeness::of([
            "An invoice carries a due date.",
            "An invoice carries a due date, a number, an address, a currency, a tax rate, a discount, and a footer.",
            "An invoice carries a due date and a number.",
        ]);
        assert_eq!(near.beside(0), [2, 1]);
    }
}
