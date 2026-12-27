// The Markdown links between documents: what a section elaborates, and the links that
// lead nowhere. Mirrors docs/compiler/trace.md#links-between-documents.
use super::files::{close, nearest};
use super::items::place;
use super::report::listed;
use super::resolve::{letters, named_sections};
use super::world::{Doc, Part, SetView, World};
use super::TEXT;
use crate::followups::{FollowUp, Severity};
use crate::md;
use std::collections::{BTreeMap, BTreeSet};

// A document or a heading that links name and that does not exist.
struct Missing {
    doc: String,
    // None when the whole document is missing.
    heading: Option<String>,
    // The sections that link to it, and the first sentence that does.
    from: BTreeSet<(String, String)>,
    sentence: String,
}

impl Missing {
    fn target(&self) -> String {
        place(&self.doc, self.heading.as_deref())
    }
}

// The last segment of a reference, which stands for the heading alone.
fn last(reference: &str) -> &str {
    reference.rsplit('/').next().unwrap_or(reference)
}

// The anchor a link to a section takes. A repeated heading is numbered through the whole
// document.
fn anchor_of(d: &Doc, part: &Part) -> String {
    let anchor = md::github_anchor(&part.title);
    let earlier = d.parts.iter().take_while(|p| p.section != part.section);
    match earlier
        .filter(|p| md::github_anchor(&p.title) == anchor)
        .count()
    {
        0 => anchor,
        n => format!("{anchor}-{n}"),
    }
}

// Whether a fragment leads somewhere in a Markdown document. A page has more anchors than
// its headings: its top, the lines of its source, a text in it, and ids in its HTML.
fn is_anchor(d: &Doc, fragment: &str) -> bool {
    let name = fragment.trim_start_matches("user-content-");
    let line = name.strip_prefix('L').unwrap_or_default();
    if name.is_empty() || name == "top" || name.starts_with(":~:") {
        return true;
    }
    if line.starts_with(|c: char| c.is_ascii_digit()) || !named_sections(d, name).is_empty() {
        return true;
    }
    let repeated = name.rsplit_once('-').is_some_and(|(stem, n)| {
        let titled = |p: &&Part| letters(&md::heading_text(&p.title)) == letters(stem);
        n.parse::<usize>()
            .is_ok_and(|n| d.parts.iter().filter(titled).count() > n)
    });
    let marks = ["id=\"", "id='", "name=\"", "name='", "{#"];
    repeated
        || d.parts.iter().any(|p| {
            marks
                .iter()
                .any(|mark| p.raw.contains(&format!("{mark}{name}")))
        })
}

impl World {
    // Every link from one document's section to a section of another document.
    pub(super) fn prose_links(&self) -> &[(String, String)] {
        self.prose_links.get_or_init(|| {
            let mut out = Vec::new();
            self.each_link(|doc, part, target, fragment| {
                if target == doc || fragment.is_empty() || !self.docs.contains_key(target) {
                    return;
                }
                if let Ok(section) = self.find_section(target, fragment) {
                    out.push((
                        place(doc, Some(&part.section)),
                        place(target, Some(&section)),
                    ));
                }
            });
            out
        })
    }

    fn each_link(&self, mut see: impl FnMut(&str, &Part, &str, &str)) {
        for (doc, d) in &self.docs {
            for part in d.parts.iter().filter(|p| p.raw.contains("](")) {
                for (target, fragment) in md::heading_links(&part.raw, doc) {
                    see(doc, part, &target, &fragment);
                }
            }
        }
    }

    fn missing_targets(&self) -> Vec<Missing> {
        use crate::vfs::VPathExt;
        // The links somebody waved through when a check filed them.
        let triaged: BTreeSet<(&str, &str)> = self
            .sets
            .iter()
            .flat_map(|view| view.store.graph.diagnostics.values())
            .filter(|d| d.rule == "broken-link" && d.lifecycle == "open" && d.triage.is_some())
            .filter_map(|d| Some((d.subjects.first()?.as_str(), d.subjects.get(1)?.as_str())))
            .collect();
        let mut stands: BTreeMap<String, bool> = BTreeMap::new();
        let mut out: BTreeMap<String, Missing> = BTreeMap::new();
        self.each_link(|doc, part, target, fragment| {
            let there = self.docs.contains_key(target)
                || *stands
                    .entry(target.to_string())
                    .or_insert_with(|| self.root.join(target).vis_file());
            let heading = match self.docs.get(target) {
                _ if !there => None,
                Some(d) if md::is_markdown(target) && !is_anchor(d, fragment) => {
                    Some(fragment.to_string())
                }
                _ => return,
            };
            if !there && triaged.contains(&(doc, target)) {
                return;
            }
            let missing = Missing {
                doc: target.to_string(),
                heading,
                from: BTreeSet::new(),
                sentence: String::new(),
            };
            let missing = out.entry(missing.target()).or_insert(missing);
            missing.from.insert((doc.to_string(), part.section.clone()));
            if missing.sentence.is_empty() {
                let tail = self.tail_of(&missing.target());
                let mut sentences = part.sentences.iter();
                missing.sentence = sentences
                    .find(|s| s.contains(&tail))
                    .cloned()
                    .unwrap_or_default();
            }
        });
        out.into_values().collect()
    }

    // How a link to a target ends in the text.
    fn tail_of(&self, target: &str) -> String {
        match target.split_once('#') {
            Some((_, heading)) => format!("#{heading}"),
            None => target.rsplit('/').next().unwrap_or(target).to_string(),
        }
    }

    // Links that lead nowhere, one follow-up for each document or heading they miss.
    pub(super) fn of_prose(&self, out: &mut Vec<(usize, FollowUp)>) {
        for missing in self.missing_targets() {
            let target = missing.target();
            let from: Vec<String> = missing
                .from
                .iter()
                .map(|(doc, section)| place(doc, Some(section)))
                .collect();
            let action = match self.in_place_of(&missing) {
                Some((name, true)) => TEXT.fill("broken-link-moved-do", &[("name", &name)]),
                Some((name, false)) => TEXT.fill("broken-link-near-do", &[("name", &name)]),
                None => TEXT.get("broken-link-do").into(),
            };
            let mut f = FollowUp::new("broken-link", Severity::Warning, &target)
                .says(
                    TEXT.fill(
                        "broken-link-note",
                        &[("target", &target), ("places", &listed(&from))],
                    ),
                    action,
                )
                .excerpt(&missing.sentence)
                .about(from.iter().cloned())
                .about(self.taken_away(&missing).into_iter().cloned());
            f.parts = from.into_iter().collect();
            let home = missing.from.first().map_or(0, |(doc, _)| self.home(doc));
            out.push((home, f));
        }
    }

    // The sections the change removed that a missing target named.
    fn taken_away(&self, missing: &Missing) -> Vec<&String> {
        let below = format!("{}#", missing.doc);
        let heading = missing.heading.as_deref().map(|h| letters(last(h)));
        let named = |section: &str| match &heading {
            Some(heading) => letters(last(section)) == *heading,
            None => true,
        };
        self.change
            .dropped
            .iter()
            .filter(|at| at.strip_prefix(&below).is_some_and(named))
            .collect()
    }

    // What stands where a missing document or heading stood, and whether that is sure: it
    // took over the text. Otherwise only its name is near.
    fn in_place_of(&self, missing: &Missing) -> Option<(String, bool)> {
        if let Some(to) = self.change.diff.moved.get(&missing.doc) {
            if missing.heading.is_none() {
                return Some((to.clone(), true));
            }
        }
        let named = |doc: &str, d: &Doc, p: &Part| place(doc, Some(&anchor_of(d, p)));
        let gone = self.taken_away(missing);
        let moved = gone.iter().find_map(|at| {
            let (doc, section) = at.split_once('#')?;
            // A document went where the text under its title did.
            let whole = missing.heading.is_some() || section.rfind('/') == Some(0);
            let (doc, section) = whole.then(|| self.went_to(doc, section))??;
            let d = self.docs.get(&doc)?;
            Some(named(&doc, d, d.part(&section)?))
        });
        if let Some(name) = moved {
            return Some((name, true));
        }
        let Some(heading) = &missing.heading else {
            let near = nearest(&missing.doc, self.docs.keys().map(String::as_str))?;
            return Some((near, false));
        };
        let want = last(heading).to_lowercase();
        let words = |name: &str| -> BTreeSet<String> {
            let long = name.split('-').filter(|w| w.len() > 2);
            long.map(str::to_string).collect()
        };
        let wanted = words(&want);
        let d = self.docs.get(&missing.doc)?;
        let titled = d.parts.iter().filter(|p| !p.title.is_empty());
        let near = titled
            .filter_map(|p| {
                let anchor = md::github_anchor(&p.title);
                let shared = words(&anchor).intersection(&wanted).count();
                (2 * shared > wanted.len() || close(&anchor, &want)).then_some((shared, p))
            })
            .max_by_key(|(shared, p)| (*shared, std::cmp::Reverse(p.section.len())))?;
        Some((named(&missing.doc, d, near.1), false))
    }

    // Whether a link was broken before the change, which only edited the text around it.
    pub(super) fn was_broken(&self, f: &FollowUp) -> bool {
        let doc = f.target.split('#').next().unwrap_or_default();
        let gone = f.about.iter().any(|at| self.change.dropped.contains(at));
        if gone || self.change.diff.moved.contains_key(doc) {
            return false;
        }
        let tail = self.tail_of(&f.target);
        f.parts
            .iter()
            .filter_map(|at| at.split_once('#'))
            .filter(|(doc, section)| self.change.how(doc, section).is_some())
            .all(|(doc, section)| {
                let mut before = self.change.sentences_before(doc, section).iter();
                before.any(|s| s.contains(&tail))
            })
    }

    // Drops what a check filed and what no longer holds.
    // Mirrors docs/compiler/follow-ups.md#findings-and-goals.
    pub(super) fn drop_cleared(&self, view: &SetView, findings: &mut Vec<FollowUp>) {
        findings.retain(|f| self.still_reads(f) != Some(false));
        let of_graph = findings.iter().filter(|f| self.still_reads(f).is_none());
        let ids: Vec<&str> = of_graph.map(|f| f.id.as_str()).collect();
        let cleared = crate::reconcile::cleared(&view.store, &view.project, &ids);
        findings.retain(|f| !cleared.contains(&f.id));
    }

    // Whether the text on disk still shows what a check found in it. None for what the text
    // does not decide.
    fn still_reads(&self, f: &FollowUp) -> Option<bool> {
        // The links on disk speak for themselves.
        if f.kind == "broken-link" {
            return Some(false);
        }
        let (doc, section) = f.target.split_once('#').unwrap_or((&f.target, ""));
        reads(self.docs.get(doc), section, &f.kind)
    }

    // The same for the text before the change.
    pub(super) fn read_before(&self, f: &FollowUp) -> bool {
        let (doc, section) = f.target.split_once('#').unwrap_or((&f.target, ""));
        reads(self.change.found(doc), section, &f.kind) == Some(true)
    }
}

// Whether a document shows what a check finds in its text. None for another kind.
fn reads(d: Option<&Doc>, section: &str, kind: &str) -> Option<bool> {
    let is = |of: &dyn Fn(&Doc) -> bool| Some(d.is_some_and(of));
    match kind {
        "section-too-large" => is(&|d| {
            let part = d.part(section);
            part.is_some_and(|p| p.raw.len() > crate::limits::MAX_SECTION_CHARS)
        }),
        "doc-too-large" => is(&|d| d.parts.len() > crate::limits::MAX_DOC_SECTIONS),
        "empty-file" => is(&|d| d.parts.iter().all(|p| p.raw.trim().is_empty())),
        _ => None,
    }
}
