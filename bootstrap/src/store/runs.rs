// Swap one run of a document for other text and keep the shape of what stands around it.
// Mirrors docs/compiler/graph.md#mutations.
use std::ops::{Range, RangeInclusive};

// A paragraph narrower or wider than this has line breaks for another reason than a width.
const WIDTHS: RangeInclusive<usize> = 40..=120;

// `text` with one run replaced by `new`, or cut when `new` is empty.
pub(crate) fn swap(text: &str, run: Range<usize>, new: &str) -> String {
    if new.trim().is_empty() {
        return cut(text, run);
    }
    let line = line_at(text, run.start);
    let head = &text[line.start..run.start];
    let rest = text[run.end..line_at(text, run.end).end].trim_end();
    let lines = prose(text);
    let width = wrap_width(&lines).filter(|width| {
        !new.contains('\n')
            && lines.iter().any(|l| l.start == line.start)
            && chars(head) + chars(new) + chars(rest) > *width
    });
    let Some(width) = width else {
        let new = with_endings(text, new);
        return format!("{}{new}{}", &text[..run.start], &text[run.end..]);
    };
    let filled = fill(head, &format!("{new}{rest}"), width, ending(text));
    format!(
        "{}{filled}{}",
        &text[..line.start],
        &text[run.end + rest.len()..]
    )
}

// New text as a paragraph of its own in `text`.
pub(crate) fn paragraph(text: &str, new: &str) -> String {
    let new = new.trim();
    let own = prose(new);
    let width = wrap_width(&prose(text)).filter(|w| own.len() == 1 && chars(new) > *w);
    match width {
        Some(width) if !new.contains('\n') => fill("", new, width, ending(text)),
        _ => with_endings(text, new),
    }
}

// The text without the run. The space beside it goes too, and so do the lines that held
// nothing else.
pub(crate) fn cut(text: &str, run: Range<usize>) -> String {
    let first = line_at(text, run.start);
    let last = line_at(text, run.end);
    let head = &text[first.start..run.start];
    let rest = &text[run.end..last.end];
    if bare(head) && rest.trim().is_empty() {
        return cut_lines(text, head, first.start, last.end);
    }
    let kept = first.start + head.trim_end().len();
    let gap = rest.len() - rest.trim_start().len();
    let closes = rest.starts_with(['.', ',', ';', ':', '!', '?', ')']);
    let (from, to) = match (rest.trim().is_empty(), gap) {
        (true, _) => (kept, run.end),
        (false, 0) if closes => (kept, run.end),
        (false, gap) => (run.start, run.end + gap),
    };
    format!("{}{}", &text[..from], &text[to..])
}

// Whole lines go. Of two blank lines that then meet, one stays, and none at the end.
fn cut_lines(text: &str, head: &str, from: usize, to: usize) -> String {
    let before = &text[..from];
    let after = after_break(&text[to..]);
    let next = &after[line_at(after, 0)];
    let indent = |line: &str| line.len() - line.trim_start().len();
    // The rest of a list item takes over its marker.
    let continues = marker(head.trim_start()) > 0
        && marker(next.trim_start()) == 0
        && !next.trim().is_empty()
        && indent(next) > indent(head);
    if continues {
        return format!("{before}{head}{}", after.trim_start());
    }
    if !(before.is_empty() || before.ends_with("\n\n") || before.ends_with("\n\r\n")) {
        return format!("{before}{after}");
    }
    let after = if next.trim().is_empty() {
        after_break(&after[next.len()..])
    } else {
        after
    };
    if after.is_empty() && !before.trim_end().is_empty() {
        return format!("{}{}", before.trim_end(), ending(text));
    }
    format!("{before}{after}")
}

// The bytes of the line around an offset, without its ending.
fn line_at(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let end = if text[..end].ends_with('\r') && end > at {
        end - 1
    } else {
        end
    };
    start..end
}

fn after_break(text: &str) -> &str {
    text.strip_prefix("\r\n")
        .or_else(|| text.strip_prefix('\n'))
        .unwrap_or(text)
}

fn ending(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn with_endings(text: &str, new: &str) -> String {
    match ending(text) {
        "\n" => new.to_string(),
        ending => new.replace("\r\n", "\n").replace('\n', ending),
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

// The length of the list marker a line opens with, the space after it included.
fn marker(body: &str) -> usize {
    let digits = body.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = body.strip_prefix(['-', '*', '+']).or_else(|| {
        let numbered = digits.len() < body.len();
        digits.strip_prefix(['.', ')']).filter(|_| numbered)
    });
    match after {
        Some(rest) if rest.is_empty() || rest.starts_with(' ') => {
            body.len() - rest.trim_start().len()
        }
        _ => 0,
    }
}

// Whether a line holds nothing yet but its indentation, a list marker, or a check box.
fn bare(head: &str) -> bool {
    let body = head.trim_start();
    let body = body[marker(body)..].trim_end();
    body.is_empty() || matches!(body, "[ ]" | "[x]" | "[X]")
}

struct Line<'a> {
    number: usize,
    start: usize,
    text: &'a str,
}

// The lines of a text that are paragraphs or list items: no heading, table, quote, markup,
// code block, or front matter.
fn prose(text: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut front = text.lines().next().is_some_and(|line| line.trim() == "---");
    let mut code = false;
    let mut start = 0;
    for (number, raw) in text.split_inclusive('\n').enumerate() {
        let line = raw.trim_end_matches(['\r', '\n']);
        let body = line.trim();
        let fence = body.starts_with("```") || body.starts_with("~~~");
        if front {
            front = number == 0 || body != "---";
        } else if fence {
            code = !code;
        } else if !code && !body.is_empty() && !body.starts_with(['#', '|', '>', '<']) {
            let text = line;
            lines.push(Line {
                number,
                start,
                text,
            });
        }
        start += raw.len();
    }
    lines
}

// The width a text wraps its paragraphs at, read off the lines a paragraph continues after.
// None where every paragraph is one line, or where the lines end for another reason, e.g.
// one sentence per line: their lengths then differ too much.
fn wrap_width(lines: &[Line]) -> Option<usize> {
    let mut lengths: Vec<usize> = lines
        .windows(2)
        .filter(|pair| {
            pair[1].number == pair[0].number + 1 && marker(pair[1].text.trim_start()) == 0
        })
        .map(|pair| chars(pair[0].text))
        .collect();
    lengths.sort_unstable();
    let quartile = |q: usize| {
        let nth = (q * lengths.len()).div_ceil(4);
        lengths.get(nth.checked_sub(1)?).copied()
    };
    let (low, high) = (quartile(1)?, quartile(3)?);
    (low * 4 >= high * 3 && WIDTHS.contains(&high)).then_some(high)
}

// Words set after what a line already holds, breaking before the word that would pass the
// width. A word that would open a list, a heading, or a quote never starts a line.
fn fill(head: &str, words: &str, width: usize, ending: &str) -> String {
    let line = format!("{head}{words}");
    let body = line.trim_start();
    let indent = " ".repeat(line.len() - body.len() + marker(body));
    let mut out = if bare(head) { head } else { head.trim_end() }.to_string();
    let mut column = chars(&out);
    let mut glued = bare(head) || !head.ends_with(' ');
    for word in words.split_whitespace() {
        let opens = marker(word) > 0 || word.starts_with(['#', '>', '|', '=']);
        if std::mem::take(&mut glued) {
            // The word goes right after what is there.
        } else if opens || column + 1 + chars(word) <= width {
            out.push(' ');
            column += 1;
        } else {
            out.push_str(ending);
            out.push_str(&indent);
            column = indent.len();
        }
        out.push_str(word);
        column += chars(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Replace the one place `old` stands at.
    fn swapped(text: &str, old: &str, new: &str) -> String {
        let at = text.find(old).unwrap();
        swap(text, at..at + old.len(), new)
    }

    #[test]
    fn a_removed_sentence_takes_the_space_beside_it_along() {
        for (text, was, now) in [
            // At the end of a line, at its start, and between two others.
            (
                "A pays. B prints.\nC does.\n",
                "B prints.",
                "A pays.\nC does.\n",
            ),
            ("B prints. C does.\n", "B prints.", "C does.\n"),
            (
                "A pays. B prints. C does.\n",
                "B prints.",
                "A pays. C does.\n",
            ),
            // Over a line break, from the start of a line and from its middle.
            (
                "A pays.\nB prints\nit. C does.\n",
                "B prints\nit.",
                "A pays.\nC does.\n",
            ),
            (
                "A pays. B prints\nit. C does.\n",
                "B prints\nit.",
                "A pays. C does.\n",
            ),
            // Part of a sentence.
            ("A pays (or not).\n", "(or not)", "A pays.\n"),
            (
                "It starts ten minutes before.\n",
                "ten minutes",
                "It starts before.\n",
            ),
            // A hard break stays where it was.
            (
                "A pays. B prints.  \nC does.\n",
                "B prints.",
                "A pays.  \nC does.\n",
            ),
        ] {
            assert_eq!(swapped(text, was, ""), now, "{text:?}");
            let crlf = |t: &str| t.replace('\n', "\r\n");
            assert_eq!(swapped(&crlf(text), &crlf(was), ""), crlf(now), "{text:?}");
        }
    }

    #[test]
    fn a_line_that_held_nothing_else_goes_with_its_blank_line() {
        for (text, was, now) in [
            (
                "# A\n\nOne.\n\nTwo.\n\nThree.\n",
                "Two.",
                "# A\n\nOne.\n\nThree.\n",
            ),
            ("# A\n\nOne.\n\nTwo.\n", "Two.", "# A\n\nOne.\n"),
            ("# A\nOne.\n\n# B\n", "One.", "# A\n\n# B\n"),
            ("- One.\n- Two.\n- Three.\n", "Two.", "- One.\n- Three.\n"),
            (
                "1. One.\n2. Two\n   more.\n3. Three.\n",
                "Two\n   more.",
                "1. One.\n3. Three.\n",
            ),
            ("- [ ] One.\n- [ ] Two.\n", "One.", "- [ ] Two.\n"),
            // What is left of an item keeps the marker.
            (
                "- One.\n- Two.\n  And more.\n",
                "Two.",
                "- One.\n- And more.\n",
            ),
            (
                "- One.\n- Two.\n  - Nested.\n",
                "Two.",
                "- One.\n  - Nested.\n",
            ),
            ("Only this.\n", "Only this.", ""),
        ] {
            assert_eq!(swapped(text, was, ""), now, "{text:?}");
        }
    }

    const WRAPPED: &str = "\
# Checkout

The Customer pays the total with one card or with a gift card, and the
Receipt says how the Customer paid. The Receipt also lists the Coupon.

- A Coupon takes an amount off the total, and the Receipt names it with
  its code.

| A row | that never wraps, however long the text in it gets by an edit |
";

    #[test]
    fn new_text_wraps_where_its_document_does() {
        let sentence = "The Customer pays the total with one card or with a gift card, and the\nReceipt says how the Customer paid.";
        let now = swapped(
            WRAPPED,
            sentence,
            "The Customer pays the total with one card, and the Receipt says which card the Customer paid with.",
        );
        assert!(
            now.contains(
                "
The Customer pays the total with one card, and the Receipt says which
card the Customer paid with. The Receipt also lists the Coupon.
"
            ),
            "{now}"
        );
        // The rest of the line moves down when it no longer fits.
        let now = swapped(
            WRAPPED,
            "Receipt says how the Customer paid.",
            "Receipt says how the Customer paid, to the cent.",
        );
        assert!(
            now.contains(
                "
Receipt says how the Customer paid, to the cent. The Receipt also lists
the Coupon.
"
            ),
            "{now}"
        );
        // An item continues under its text.
        let now = swapped(
            WRAPPED,
            "A Coupon takes an amount off the total, and the Receipt names it with\n  its code.",
            "A Coupon takes an amount or a percentage off the total, and the Receipt names it with its code.",
        );
        assert!(
            now.contains(
                "
- A Coupon takes an amount or a percentage off the total, and the
  Receipt names it with its code.
"
            ),
            "{now}"
        );
        // A table row never wraps, and neither does text that brings its own lines.
        let long = "that never wraps, however long the text in it gets by an edit, not even now";
        let row = swapped(
            WRAPPED,
            "that never wraps, however long the text in it gets by an edit",
            long,
        );
        assert!(row.contains(long));
        let own = "Receipt says how the Customer paid, which is by card, by gift card,\nor both.";
        assert!(swapped(WRAPPED, "Receipt says how the Customer paid.", own).contains(own));
    }

    #[test]
    fn a_document_that_does_not_wrap_gets_no_line_break() {
        let long = "The Receipt says how the Customer paid, and it says so for each part of the total that was paid in another way.";
        for text in [
            "# A\n\nOne paragraph per line, however long that line gets when somebody writes it like this.\n\nTwo.\n",
            // One sentence per line.
            "# A\n\nA Customer pays.\nThe Receipt lists every Coupon the Customer used for it, with its code.\nTwo.\nThe Customer takes the Receipt along when the Customer leaves.\n",
        ] {
            assert!(swapped(text, "Two.", long).contains(long), "{text}");
            assert_eq!(paragraph(text, long), long);
        }
        let added = paragraph(WRAPPED, long);
        assert_eq!(added.lines().count(), 2, "{added}");
        assert!(added.lines().all(|l| l.len() <= 71), "{added}");
        assert_eq!(
            paragraph(
                WRAPPED,
                "## A heading that is far too long for the width of this document, but still one"
            ),
            "## A heading that is far too long for the width of this document, but still one"
        );
    }

    // A word that would read as a marker at the start of a line stays on the line before.
    #[test]
    fn no_wrapped_line_opens_a_block() {
        let text =
            "The Customer pays the total with one card, and the total is price\n- discount.\n";
        assert_eq!(wrap_width(&prose(text)), None);
        let long =
            "The Customer pays the total with a card, where the total is a price - a discount.";
        let now = paragraph(WRAPPED, long);
        assert!(now.lines().all(|l| marker(l) == 0), "{now}");
        assert_eq!(now.split_whitespace().collect::<Vec<_>>().join(" "), long);
    }
}
