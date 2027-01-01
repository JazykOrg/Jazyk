use super::*;
use std::collections::HashMap;

pub struct ConsolidateRequirements;

// The pairs of statements that share at least four fifths of their words, by position. Words
// go from rare to common, and a statement is filed under its rarest few: two statements that
// share four fifths share one of those, so no other pair is compared.
pub(crate) fn near_identical(words: &[BTreeSet<&str>]) -> Vec<(usize, usize)> {
    let mut carried: HashMap<&str, usize> = HashMap::new();
    for word in words.iter().flatten() {
        *carried.entry(word).or_default() += 1;
    }
    // A word is the number of its place in that order.
    let mut order: Vec<(usize, &str)> = carried.into_iter().map(|(w, n)| (n, w)).collect();
    order.sort_unstable();
    let places = order.iter().enumerate().map(|(n, (_, word))| (*word, n));
    let places: HashMap<&str, usize> = places.collect();
    let numbered = words.iter().map(|mine| {
        let mut mine: Vec<usize> = mine.iter().map(|word| places[word]).collect();
        mine.sort_unstable();
        mine
    });
    let words: Vec<Vec<usize>> = numbered.collect();

    let mut filed: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    let mut met_by: Vec<usize> = vec![usize::MAX; words.len()];
    let mut met: Vec<usize> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (i, mine) in words.iter().enumerate() {
        let rare = (mine.len() + 1).saturating_sub((mine.len() * 8).div_ceil(10));
        for word in mine.iter().take(rare) {
            for &j in &filed[*word] {
                if met_by[j] != i {
                    met_by[j] = i;
                    met.push(j);
                }
            }
            filed[*word].push(i);
        }
        for j in met.drain(..) {
            let shared = shared_count(mine, &words[j]);
            let union = mine.len() + words[j].len() - shared;
            if union > 0 && shared * 10 >= union * 8 {
                pairs.push((j, i));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

// How many numbers two sorted lists share.
fn shared_count(a: &[usize], b: &[usize]) -> usize {
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    shared
}

// Connected components of near-identical obligations, independent of document location.
pub fn requirement_clusters(store: &Store) -> Vec<Vec<String>> {
    let mut clusters: Vec<BTreeSet<String>> = Vec::new();
    let reqs: Vec<_> = store.graph.requirements.iter().collect();
    // Each statement is read once, not once per pair.
    let statements: Vec<String> = reqs
        .iter()
        .map(|(_, r)| store::normalize_statement(&r.statement))
        .collect();
    let words: Vec<BTreeSet<&str>> = statements
        .iter()
        .map(|s| s.split_whitespace().collect())
        .collect();
    for (i, j) in near_identical(&words) {
        let ((a, ra), (b, rb)) = (reqs[i], reqs[j]);
        if !ra.entities.iter().any(|e| rb.entities.contains(e)) {
            continue;
        }
        if store
            .decisions
            .pairs
            .get(&pair_target(a, b))
            .is_some_and(|p| {
                p.verdict == "distinct"
                    && p.statements.get(a) == Some(&hash_hex(&statements[i]))
                    && p.statements.get(b) == Some(&hash_hex(&statements[j]))
            })
        {
            continue;
        }
        let mut component: BTreeSet<String> = [a.clone(), b.clone()].into_iter().collect();
        let mut n = 0;
        while n < clusters.len() {
            if !clusters[n].is_disjoint(&component) {
                component.extend(clusters.remove(n));
            } else {
                n += 1;
            }
        }
        clusters.push(component);
    }
    clusters
        .into_iter()
        .filter(|c| c.len() >= limits::REQUIREMENT_CLUSTER_SOFT)
        .map(|c| c.into_iter().collect())
        .collect()
}

impl GoalKind for ConsolidateRequirements {
    fn kind(&self) -> &'static str {
        "consolidate-requirements"
    }
    fn class(&self) -> Class {
        Class::Gc
    }
    fn unit(&self) -> &'static str {
        "requirement cluster"
    }
    fn derive_goals(&self, store: &Store, _gen: &GenSettings) -> Vec<Goal> {
        requirement_clusters(store)
            .into_iter()
            .map(|cluster| {
                let mandatory = cluster.len() >= limits::REQUIREMENT_CLUSTER_HARD;
                let target = cluster[0].clone();
                build_goal(
                    self,
                    &target,
                    mandatory,
                    json!({"requirements": cluster}),
                    None,
                    cluster.iter().map(|id| format!("load {}", id)).collect(),
                )
            })
            .collect()
    }
    fn ready(&self, goal: &Goal, board: &Board) -> Ready {
        gc_ready(goal, board)
    }
    fn pack(&self, _store: &Store, batch: &[Goal]) -> String {
        batch
            .iter()
            .flat_map(|g| g.change["requirements"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .map(|id| format!("- {} full", id))
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn toolset(&self) -> &'static [&'static str] {
        &[
            "merge_requirements",
            "update_requirement",
            "report_diagnostic",
        ]
    }
    fn gates(&self, _store: &Store, _staged: &[Op]) -> Vec<Violation> {
        Vec::new()
    }
    fn prompt(&self) -> &'static str {
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/goals/consolidate-requirements.md"
        ))
    }
}

#[cfg(test)]
mod near_identical_tests {
    use super::*;

    // Every pair one comparison of all statements finds, and no other.
    #[test]
    fn finds_what_a_comparison_of_every_pair_finds() {
        let mut seed = 11u64;
        let mut pick = move |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let all: Vec<String> = (0..14).map(|n| format!("w{n}")).collect();
        for _ in 0..20 {
            let words: Vec<BTreeSet<&str>> = (0..90)
                .map(|_| {
                    let most = pick(12) as usize;
                    let some = all.iter().filter(|_| pick(3) > 0);
                    some.map(String::as_str).take(most).collect()
                })
                .collect();
            let mut expected = Vec::new();
            for i in 0..words.len() {
                for j in i + 1..words.len() {
                    let shared = words[i].intersection(&words[j]).count();
                    let union = words[i].union(&words[j]).count();
                    if union > 0 && shared * 10 >= union * 8 {
                        expected.push((i, j));
                    }
                }
            }
            assert_eq!(near_identical(&words), expected);
        }
    }
}
