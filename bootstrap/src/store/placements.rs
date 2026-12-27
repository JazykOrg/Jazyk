// Pending placements follow the source they are about: they go with it, a merge hands them
// on, and a revert brings them back.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
use super::*;

// What tells one placement from another.
fn key(p: &AnchorProposal) -> (&str, &str, &str) {
    (&p.anchor, &p.from, &p.quote)
}

impl Store {
    // The placements nobody decided yet.
    pub fn pending_placements(&self) -> impl Iterator<Item = &AnchorProposal> {
        self.status.alignment.iter().flat_map(|b| &b.proposals)
    }

    // Drop the placements whose source no node holds, and name the node that took a
    // merged one's source over. The same definition of an anchor that alignment reads
    // from, so what is saved is what a load leaves in.
    pub(super) fn settle_placements(&mut self) {
        let graph = &self.graph;
        let mut anchors: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
        for block in &mut self.status.alignment {
            block.proposals.retain_mut(|p| {
                p.anchor = Store::resolve_redirect(&graph.redirects, &p.anchor).to_string();
                let here = anchors
                    .entry(p.from.clone())
                    .or_insert_with(|| crate::align::anchors_at(graph, &p.from));
                here.iter()
                    .any(|(id, quote)| *id == p.anchor && *quote == p.quote)
                    && seen.insert((p.anchor.clone(), p.from.clone(), p.quote.clone()))
            });
        }
        self.status.alignment.retain(|b| !b.proposals.is_empty());
    }

    // The placements that were pending for one node in `before` and are not any more,
    // each with the section changes that explain it.
    pub(super) fn placements_gone(&self, before: &[DocAlignment], id: &str) -> Vec<DocAlignment> {
        let mut out = Vec::new();
        for block in before {
            let mut left = block.clone();
            left.proposals.retain(|p| {
                p.anchor == id && !self.pending_placements().any(|now| key(now) == key(p))
            });
            if left.proposals.is_empty() {
                continue;
            }
            let proposals = &left.proposals;
            (left.changes).retain(|op| proposals.iter().any(|p| op.from.contains(&p.from)));
            out.push(left);
        }
        out
    }

    // Make placements pending again beside the node a revert put back, as far as they
    // still stand: the quote is away from its old place, and a candidate section exists.
    pub(super) fn restore_placements(&mut self, blocks: &[DocAlignment]) {
        let there = |section: &str| {
            split_section_ref(section).is_some_and(|(doc, section)| {
                (self.docs.get(&doc)).is_some_and(|d| d.sections.contains_key(&section))
            })
        };
        let mut back = blocks.to_vec();
        for block in &mut back {
            block.proposals.retain_mut(|p| {
                p.candidates.retain(|c| there(&c.section));
                let home = split_section_ref(&p.from)
                    .is_some_and(|(doc, section)| self.quote_locates(&doc, &section, &p.quote));
                !home && !p.candidates.is_empty()
            });
        }
        back.retain(|b| !b.proposals.is_empty());
        for block in back {
            match self
                .status
                .alignment
                .iter_mut()
                .find(|b| b.doc == block.doc)
            {
                Some(now) => {
                    for change in block.changes {
                        if !now.changes.contains(&change) {
                            now.changes.push(change);
                        }
                    }
                    now.proposals.extend(block.proposals);
                }
                None => self.status.alignment.push(block),
            }
        }
        self.status.alignment.sort_by(|a, b| a.doc.cmp(&b.doc));
    }
}
