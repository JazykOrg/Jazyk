// A new version of a document as edits of its sections, so what an agent wrote for a
// document a person owns reaches the person one section at a time.
// Mirrors docs/compiler/authority.md#suggestions.
use super::items::fold;
use super::world::Doc;
use crate::model::SuggestedEdit;
use std::cmp::Reverse;

// The edit of one section, and the section it is about: a new one when it adds one.
#[derive(Debug)]
pub struct Rewrite {
    pub at: String,
    pub edit: SuggestedEdit,
}

pub fn rewrites(path: &str, was: &Doc, now: &Doc) -> Vec<Rewrite> {
    // The sections each old one turns into. Between two kept sections, a new one takes
    // the place of a removed one, else it follows the section before it.
    let mut into: Vec<Vec<usize>> = vec![Vec::new(); was.parts.len()];
    if into.is_empty() {
        return Vec::new();
    }
    let (mut from, mut next) = (0, 0);
    let end = (was.parts.len(), now.parts.len());
    for (old, new) in kept(was, now).into_iter().chain([end]) {
        for (i, fresh) in (next..new).enumerate() {
            let host = if from < old {
                (from + i).min(old - 1)
            } else {
                from.saturating_sub(1)
            };
            into[host].push(fresh);
        }
        if let Some(place) = into.get_mut(old) {
            place.push(new);
        }
        (from, next) = (old + 1, new + 1);
    }
    was.parts
        .iter()
        .zip(into)
        .filter_map(|(part, into)| {
            let text = into
                .iter()
                .map(|n| now.parts[*n].raw.trim_matches('\n'))
                .collect::<Vec<_>>()
                .join("\n\n");
            if fold(&text) == part.flat {
                return None;
            }
            let own = into.iter().map(|n| &now.parts[*n]);
            let as_it_was = own
                .clone()
                .any(|p| p.section == part.section && p.flat == part.flat);
            let added = own.map(|p| &p.section).find(|s| !was.has(s));
            let (old_text, new_text) = narrow(&part.raw, &text);
            Some(Rewrite {
                at: added.filter(|_| as_it_was).unwrap_or(&part.section).clone(),
                edit: SuggestedEdit {
                    doc: path.into(),
                    section: part.section.clone(),
                    old_text,
                    new_text,
                    facts: Vec::new(),
                },
            })
        })
        .collect()
}

// The sections both versions have in one order, as their places in each. One that moved
// is gone from its old place and new in the other.
fn kept(was: &Doc, now: &Doc) -> Vec<(usize, usize)> {
    let both: Vec<(usize, usize)> = now
        .parts
        .iter()
        .enumerate()
        .filter_map(|(n, p)| {
            let w = was.parts.iter().position(|q| q.section == p.section)?;
            Some((w, n))
        })
        .collect();
    // The longest rising run that ends at each, and the one before it in that run.
    let mut runs: Vec<(usize, Option<usize>)> = Vec::new();
    for (i, (w, _)) in both.iter().enumerate() {
        let before = (0..i)
            .filter(|j| both[*j].0 < *w)
            .max_by_key(|j| (runs[*j].0, Reverse(*j)));
        runs.push((before.map_or(1, |j| runs[j].0 + 1), before));
    }
    let mut at = (0..both.len()).max_by_key(|i| (runs[*i].0, Reverse(*i)));
    let mut out = Vec::new();
    while let Some(i) = at {
        out.push(both[i]);
        at = runs[i].1;
    }
    out.reverse();
    out
}

// Whether a line starts a block of its own rather than continuing the one above.
fn opens(line: &str) -> bool {
    let line = line.trim_start();
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.is_empty()
        || ["- ", "* ", "+ ", "#", "|", ">", "```", "~~~"]
            .iter()
            .any(|mark| line.starts_with(mark))
        || (number.len() < line.len() && number.starts_with(['.', ')']))
}

// The smallest run of whole blocks that holds the difference and stands once in the old
// text, and what replaces it.
fn narrow(was: &str, now: &str) -> (String, String) {
    let old: Vec<&str> = was.trim_end().lines().collect();
    let new: Vec<&str> = now.trim_end().lines().collect();
    let same = |a: &str, b: &str| a.trim_end() == b.trim_end();
    let mut head = old.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let mut tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let flat = fold(was);
    loop {
        let (gone, fresh) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
        let text = fold(&gone.join("\n"));
        let once = !text.is_empty() && flat.matches(&text).count() == 1;
        let first = fresh.first().or(gone.first());
        let last = fresh.last().or(gone.last());
        let cut_above =
            head > 0 && !old[head - 1].trim().is_empty() && first.is_some_and(|line| !opens(line));
        let cut_below = tail > 0
            && last.is_some_and(|line| !line.trim().is_empty())
            && !opens(old[old.len() - tail]);
        if head > 0 && (!once || cut_above) {
            head -= 1;
        } else if tail > 0 && (!once || cut_below) {
            tail -= 1;
        } else {
            return (gone.join("\n"), fresh.join("\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ProseEdit;

    const WAS: &str = "# App

It keeps events.

## Reminders

A reminder fires ten minutes
before the event.
A second line stands here.

- one
- two

## Attendees

Groups expand.

### Limits

At most fifty.
";

    fn doc(text: &str) -> Doc {
        Doc::from_bytes("docs/a.md", text.as_bytes()).unwrap()
    }

    // Landing every edit gives the new text, whatever order they are accepted in.
    fn landed(now: &str) -> Vec<Rewrite> {
        let found = rewrites("docs/a.md", &doc(WAS), &doc(now));
        for order in [false, true] {
            let mut edits: Vec<&Rewrite> = found.iter().collect();
            if order {
                edits.reverse();
            }
            let mut text = WAS.to_string();
            for r in edits {
                let raw = doc(&text).part(&r.edit.section).map(|p| p.raw.clone());
                text = ProseEdit::locate(
                    "docs/a.md",
                    &r.edit.section,
                    raw.as_deref(),
                    &text,
                    &r.edit.old_text,
                    &r.edit.new_text,
                )
                .unwrap()
                .full;
            }
            assert_eq!(fold(&text), fold(now), "{found:?}");
        }
        found
    }

    fn places(found: &[Rewrite]) -> Vec<&str> {
        found.iter().map(|r| r.at.as_str()).collect()
    }

    #[test]
    fn a_changed_sentence_is_one_edit_of_its_paragraph() {
        assert!(landed(WAS).is_empty());
        assert!(landed(&WAS.replace("ten minutes\nbefore", "ten minutes before")).is_empty());
        let found = landed(&WAS.replace("before the event", "before an event"));
        assert_eq!(places(&found), ["/app/reminders"]);
        assert_eq!(
            found[0].edit.old_text,
            "A reminder fires ten minutes\nbefore the event.\nA second line stands here."
        );
        // A list item stands alone, and an added one names what it follows.
        let found = landed(&WAS.replace("- two", "- 2"));
        assert_eq!(found[0].edit.old_text, "- two");
        let found = landed(&WAS.replace("- two", "- two\n- three"));
        assert_eq!(found[0].edit.new_text, "- two\n- three");
    }

    #[test]
    fn sections_come_go_and_move_one_edit_each() {
        // New ones, at the end, between two, and before the first.
        let found = landed(&format!("{WAS}\n## Export\n\nTo a file.\n"));
        assert_eq!(places(&found), ["/app/export"]);
        let found = landed(&WAS.replace("## Attendees", "## Export\n\nTo a file.\n\n## Attendees"));
        assert_eq!(places(&found), ["/app/export"]);
        landed(&format!("Read this first.\n\n{WAS}"));
        // Gone, with and without another section in its place.
        let found = landed(&WAS.replace("### Limits\n\nAt most fifty.\n", ""));
        assert_eq!(places(&found), ["/app/attendees/limits"]);
        assert_eq!(found[0].edit.new_text, "");
        let found = landed(&WAS.replace("### Limits", "### Bounds"));
        assert_eq!(places(&found), ["/app/attendees/limits"]);
        assert_eq!(found[0].edit.new_text, "### Bounds");
        // Moved: out of one place and into the other.
        let moved = WAS
            .replace(
                "\n## Attendees\n\nGroups expand.\n\n### Limits\n\nAt most fifty.\n",
                "",
            )
            .replace(
                "## Reminders",
                "## Attendees\n\nGroups expand.\n\n### Limits\n\nAt most fifty.\n\n## Reminders",
            );
        let found = landed(&moved);
        assert!(found.len() >= 2, "{found:?}");
        // Everything at once.
        landed("# App\n\nIt keeps meetings.\n\n## Export\n\nTo a file.\n\n## Reminders\n\n- two\n");
    }
}
