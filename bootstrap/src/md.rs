// Parsing: split a markdown document into a tree of sections (deterministic, no LLM).
// Mirrors docs/compiler/parsing.md.
use crate::model::{hash_hex, Section};
use std::collections::{BTreeMap, HashMap};

// Locate `needle` in `text` (possibly multi-line). Returns the 0-based
// (start_line, start_col, end_line, end_col) in character columns, or None. Exact
// substring first; a quote wrapped across source lines locates whitespace-insensitively,
// the same doctrine the store applies to quote containment. Character offsets are never
// stored.
// The byte range of the located needle: what a prose edit splices against.
pub fn locate_bytes(text: &str, needle: &str) -> Option<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    match text.find(needle) {
        Some(b) => Some((b, b + needle.len())),
        None => locate_tokens(text, needle),
    }
}

pub fn locate(text: &str, needle: &str) -> Option<(usize, usize, usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let (byte, end) = match text.find(needle) {
        Some(b) => (b, b + needle.len()),
        None => locate_tokens(text, needle)?,
    };
    let (sl, sc) = line_col(text, byte);
    let (el, ec) = line_col(text, end);
    Some((sl, sc, el, ec))
}

// Source identity includes its section. Repeated quotes in other sections must
// not capture an anchor; current parsing also accounts for unsaved heading moves.
pub fn locate_in_section(
    text: &str,
    section: &str,
    quote: &str,
) -> Option<(usize, usize, usize, usize)> {
    locate_in_lines(text, parse_sections(text).get(section)?.lines, quote)
}

// The same between two lines of a text whose sections are known.
pub fn locate_in_lines(
    text: &str,
    [from, to]: [usize; 2],
    quote: &str,
) -> Option<(usize, usize, usize, usize)> {
    let body = text
        .lines()
        .skip(from)
        .take(to.saturating_sub(from))
        .collect::<Vec<_>>()
        .join("\n");
    let (sl, sc, el, ec) = locate(&body, quote)?;
    Some((sl + from, sc, el + from, ec))
}

// Match the needle's whitespace-separated tokens in order, any whitespace between.
// Returns the matched byte range.
fn locate_tokens(text: &str, needle: &str) -> Option<(usize, usize)> {
    let tokens: Vec<&str> = needle.split_whitespace().collect();
    let first = tokens.first()?;
    for (start, _) in text.match_indices(first) {
        let mut pos = start + first.len();
        let mut ok = true;
        for token in &tokens[1..] {
            let rest = &text[pos..];
            let skipped = rest.len() - rest.trim_start().len();
            if skipped == 0 {
                ok = false;
                break;
            }
            let at = pos + skipped;
            if text[at..].starts_with(token) {
                pos = at + token.len();
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            return Some((start, pos));
        }
    }
    None
}

// 0-based (line, column) of a byte offset within `text`, the column in UTF-16 code
// units: the LSP's default position encoding, which every editor range uses.
pub fn line_col(text: &str, byte: usize) -> (usize, usize) {
    let before = &text[..byte.min(text.len())];
    let line = before.matches('\n').count();
    let col = before
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .encode_utf16()
        .count();
    (line, col)
}

// Whether a handler claims a file: by its extension (`.md`, `.markdown`, `.txt`, and
// natively DOCX and PDF).
// Files without a prose handler compile as opaque whole-file inputs.
// Mirrors docs/compiler/parsing.md#format-handlers.
// Whether a goal or ripple target names a whole document: a path a handler claims.
pub fn is_document_target(target: &str) -> bool {
    !target.contains(':') && supported_format(std::path::Path::new(target))
}

pub fn supported_format(path: &std::path::Path) -> bool {
    #[cfg(all(feature = "native-documents", not(target_arch = "wasm32")))]
    if crate::documents::supported(path) {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "txt" | "adoc" | "asciidoc" | "asc" | "rst" | "rest"
            )
        })
        .unwrap_or(false)
}

// Read a document for its handler: the text, or why it cannot be read (unreadable, or
// not valid UTF-8), the message a `parse-error` diagnostic carries.
pub fn read_doc(path: &std::path::Path) -> Result<String, String> {
    let bytes = crate::vfs::read(path).map_err(|e| format!("cannot read the file: {}", e))?;
    project_bytes(path, &bytes)
}

// A projection must describe the same byte snapshot whose revision was inventoried.
pub fn project_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<String, String> {
    #[cfg(all(feature = "native-documents", not(target_arch = "wasm32")))]
    if crate::documents::supported(path) {
        return crate::documents::from_bytes(path, bytes).map(|d| d.text);
    }
    if !supported_format(path) {
        return Err(
            "opaque whole-file input; load its blob section instead of reading it as prose".into(),
        );
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|e| format!("not valid UTF-8: {}", e))
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in s.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

// The text a Markdown heading shows: without its marks, link targets, and HTML.
pub fn heading_text(title: &str) -> String {
    use pulldown_cmark::Event::{Code, Text};
    pulldown_cmark::Parser::new(&format!("# {title}"))
        .filter_map(|event| match event {
            Text(text) | Code(text) => Some(text.into_string()),
            _ => None,
        })
        .collect()
}

// The anchor GitHub gives a heading: its text lowercased, punctuation dropped, spaces to
// hyphens, so a heading `main.ts` anchors as `maints`. A section's reference has a dash
// where the punctuation was. Mirrors docs/consumers/docsgen.md#glossary.
pub fn github_anchor(title: &str) -> String {
    let mut out = String::new();
    for c in heading_text(title).trim().to_lowercase().chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if c.is_whitespace() {
            out.push('-');
        }
    }
    out
}

pub(crate) struct Head {
    pub(crate) level: usize,
    pub(crate) title: String,
    pub(crate) line: usize,
}

// A fence line: the fence character (backtick or tilde), its length, and the info
// string after it. A closing fence carries an empty info string.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_start();
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|&x| x == c).count();
    if n < 3 {
        return None;
    }
    Some((c, n, t[n..].trim()))
}

// Whether `line` closes a fence opened with `c` repeated `n` times.
fn closes(line: &str, c: char, n: usize) -> bool {
    matches!(fence(line), Some((fc, fn_, info)) if fc == c && fn_ >= n && info.is_empty())
}

// One fenced block: its line range (the fences included), its kind, and its title.
pub(crate) struct Block {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: &'static str,
    pub(crate) title: String,
}

// The fenced blocks inside `lines[start..end]`, in order. A block is a `diagram`
// when its info string names PlantUML or its first line opens one (`@start...`),
// else a `code-block`. An unclosed fence runs to the end of the range.
// Mirrors docs/compiler/parsing.md#section-tree.
fn blocks(lines: &[&str], start: usize, end: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        let Some((c, n, info)) = fence(lines[i]) else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < end && !closes(lines[j], c, n) {
            j += 1;
        }
        let close = if j < end { j + 1 } else { end };
        let lang = info.split_whitespace().next().unwrap_or("").to_lowercase();
        let first = lines.get(i + 1).map(|l| l.trim_start()).unwrap_or("");
        let diagram =
            matches!(lang.as_str(), "plantuml" | "puml" | "uml") || first.starts_with("@start");
        let kind = if diagram { "diagram" } else { "code-block" };
        let title = if info.is_empty() && diagram {
            "plantuml".to_string()
        } else {
            info.to_string()
        };
        out.push(Block {
            start: i,
            end: close,
            kind,
            title,
        });
        i = close;
    }
    out
}

// The sentences of one run of text. A boundary is [.!?] followed by the end of the text,
// or by whitespace and a sentence opener (an uppercase letter, a digit, a quote, a
// bracket), so a dot inside `customer.md` or a versioned id never makes a phantom
// sentence and an abbreviation (`vs. its member`, `e.g. `30``) never ends one (a naive
// split trained models to strip document names and plain English from justifications,
// three bounced claims for one `vs.`).
pub fn split_sentences(text: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let stop = |c: char| matches!(c, '.' | '!' | '?');
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        if stop(c) {
            let mut j = i + 1;
            while j < chars.len() && stop(chars[j].1) {
                j += 1;
            }
            let opener = chars[j..]
                .iter()
                .map(|(_, c)| *c)
                .find(|c| !c.is_whitespace());
            let boundary = j >= chars.len()
                || (chars[j].1.is_whitespace()
                    && !leads_on(&text[..at])
                    && opener.is_none_or(|c| {
                        c.is_uppercase()
                            || c.is_ascii_digit()
                            || matches!(c, '"' | '\'' | '(' | '[' | '`' | '«')
                            || opens_with_name(&text[..at], &text[chars[j].0..])
                    }));
            if boundary {
                let end = chars.get(j).map_or(text.len(), |(b, _)| *b);
                if let Some(s) = start.take() {
                    out.push(&text[s..end]);
                }
                i = j;
                continue;
            }
        }
        if !c.is_whitespace() && start.is_none() {
            start = Some(at);
        }
        i += 1;
    }
    if let Some(s) = start {
        out.push(text[s..].trim_end());
    }
    out
}

fn last_word(text: &str) -> String {
    let last = text.split_whitespace().next_back().unwrap_or_default();
    let last = last.trim_start_matches(|c: char| !c.is_alphanumeric());
    last.to_lowercase()
}

// Whether a text before a dot ends in an abbreviation that something always follows.
fn leads_on(before: &str) -> bool {
    matches!(
        last_word(before).as_str(),
        "e.g" | "i.e" | "cf" | "vs" | "approx"
    )
}

// Whether a sentence opens with a name that keeps its small first letter, e.g. iCalendar.
// After `etc.` such a name stands inside a sentence.
fn opens_with_name(before: &str, after: &str) -> bool {
    let word = after.split_whitespace().next().unwrap_or_default();
    let named = word.starts_with(|c: char| c.is_lowercase())
        && word.chars().skip(1).any(char::is_uppercase);
    named && last_word(before) != "etc"
}

// The sentences a section's own text states. Fenced code states none.
pub fn sentences(raw: &str) -> Vec<String> {
    let prose = stated(raw).into_iter().filter(|s| !s.code);
    prose.map(|s| s.text).collect()
}

// One sentence of a text, its line breaks folded, and the lines it stands on.
#[derive(Debug, PartialEq)]
pub struct Stated {
    pub text: String,
    pub lines: std::ops::RangeInclusive<usize>,
    pub code: bool,
}

// What a text states, in order: each paragraph, list item, and table row split at its
// sentence boundaries, and each line of a fenced block.
pub fn stated(raw: &str) -> Vec<Stated> {
    // The paragraph or list item being read, and where in it each of its lines starts.
    #[derive(Default)]
    struct Run {
        text: String,
        lines: Vec<(usize, usize)>,
    }
    impl Run {
        fn flush(&mut self, out: &mut Vec<Stated>) {
            let run = std::mem::take(self);
            let line_of = |at: usize| {
                let before = run.lines.iter().rev().find(|(start, _)| *start <= at);
                before.map_or(0, |(_, line)| *line)
            };
            for sentence in split_sentences(&run.text) {
                let start = sentence.as_ptr() as usize - run.text.as_ptr() as usize;
                let end = start + sentence.len().saturating_sub(1);
                out.push(Stated {
                    text: sentence.to_string(),
                    lines: line_of(start)..=line_of(end),
                    code: false,
                });
            }
        }
    }
    let alone = |text: &str, line: usize, code: bool| Stated {
        text: text.to_string(),
        lines: line..=line,
        code,
    };
    let mut out = Vec::new();
    let mut run = Run::default();
    let mut open: Option<(char, usize)> = None;
    for (n, line) in raw.lines().enumerate() {
        let text = line.trim();
        if let Some((c, count)) = open {
            if closes(line, c, count) {
                open = None;
            } else if !text.is_empty() {
                out.push(alone(text, n, true));
            }
            continue;
        }
        if let Some((c, count, _)) = fence(line) {
            run.flush(&mut out);
            open = Some((c, count));
            continue;
        }
        if text.is_empty() || text.starts_with('#') {
            run.flush(&mut out);
            continue;
        }
        if let Some(row) = text.strip_prefix('|') {
            run.flush(&mut out);
            if row.chars().any(|c| c.is_alphanumeric()) {
                out.push(alone(text, n, false));
            }
            continue;
        }
        let item = list_item(text);
        if item.is_some() {
            run.flush(&mut out);
        }
        if !run.text.is_empty() {
            run.text.push(' ');
        }
        run.lines.push((run.text.len(), n));
        run.text.push_str(item.unwrap_or(text));
    }
    run.flush(&mut out);
    out
}

// The text of a list item or a block quote line without its marker.
fn list_item(text: &str) -> Option<&str> {
    for marker in ["- ", "* ", "+ ", "> "] {
        if let Some(rest) = text.strip_prefix(marker) {
            return Some(rest.trim_start());
        }
    }
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 3 {
        return None;
    }
    text[digits..]
        .strip_prefix(". ")
        .or_else(|| text[digits..].strip_prefix(") "))
        .map(str::trim_start)
}

pub fn parse_document_checked(
    path: &std::path::Path,
    text: &str,
) -> Result<BTreeMap<String, Section>, String> {
    if crate::rst::supported(path) {
        crate::rst::parse_sections(text)
    } else {
        Ok(parse_document(path, text))
    }
}

pub fn parse_document(path: &std::path::Path, text: &str) -> BTreeMap<String, Section> {
    if crate::rst::supported(path) {
        crate::rst::parse_sections(text).unwrap_or_default()
    } else if crate::asciidoc::supported(path) {
        crate::asciidoc::parse_sections(text)
    } else {
        parse_sections(text)
    }
}

pub fn parse_sections(text: &str) -> BTreeMap<String, Section> {
    let lines: Vec<&str> = text.lines().collect();
    let mut heads: Vec<Head> = Vec::new();
    let mut in_code: Option<(char, usize)> = None;
    for (i, l) in lines.iter().enumerate() {
        match in_code {
            Some((c, n)) => {
                if closes(l, c, n) {
                    in_code = None;
                }
                continue;
            }
            None => {
                if let Some((c, n, _)) = fence(l) {
                    in_code = Some((c, n));
                    continue;
                }
            }
        }
        // One to six `#` then a space, a tab, or the end of the line, indented by
        // at most three spaces: deeper indentation is code, as in CommonMark.
        // Mirrors docs/compiler/parsing.md#section-tree.
        let indent: usize = l
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        let t = l.trim_start();
        let hashes = t.chars().take_while(|&c| c == '#').count();
        if indent < 4
            && (1..=6).contains(&hashes)
            && matches!(t.chars().nth(hashes), Some(' ') | Some('\t') | None)
        {
            heads.push(Head {
                level: hashes,
                title: t[hashes..].trim().to_string(),
                line: i,
            });
        }
    }

    section_tree(text, heads, blocks(&lines, 0, lines.len()))
}

pub(crate) fn section_tree(
    text: &str,
    heads: Vec<Head>,
    blocks: Vec<Block>,
) -> BTreeMap<String, Section> {
    let lines: Vec<&str> = text.lines().collect();
    let mut sections: BTreeMap<String, Section> = BTreeMap::new();
    // Content before the first heading, or a whole document without headings, forms a
    // preamble section at `/`, so no prose is invisible to extraction. Mirrors
    // docs/compiler/parsing.md#section-tree.
    let pre_end = heads.first().map(|h| h.line).unwrap_or(lines.len());
    if lines[..pre_end].iter().any(|l| !l.trim().is_empty()) {
        let raw = lines[..pre_end].join("\n");
        sections.insert(
            "/".to_string(),
            Section {
                reflected: None,
                title: String::new(),
                kind: "preamble".to_string(),
                order: 0,
                parent: None,
                hash: hash_hex(&raw),
                raw,
                lines: [0, pre_end],
            },
        );
    }
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut sibling_counts: HashMap<String, usize> = HashMap::new();
    for (idx, h) in heads.iter().enumerate() {
        while let Some(top) = stack.last() {
            if top.0 >= h.level {
                stack.pop();
            } else {
                break;
            }
        }
        let parent_ref = if stack.is_empty() {
            None
        } else {
            Some(format!(
                "/{}",
                stack
                    .iter()
                    .map(|(_, s)| s.clone())
                    .collect::<Vec<_>>()
                    .join("/")
            ))
        };
        let mut sl = slug(&h.title);
        if sl.is_empty() {
            sl = "section".to_string();
        }
        // A slug repeated under one parent takes a numeric suffix, the GitHub
        // convention, so no heading's prose vanishes behind a sibling's reference.
        // Mirrors docs/compiler/parsing.md#references.
        let prefix: String = stack.iter().map(|(_, s)| format!("{}/", s)).collect();
        let base = sl.clone();
        let mut n = 1;
        while sections.contains_key(&format!("/{}{}", prefix, sl)) {
            n += 1;
            sl = format!("{}-{}", base, n);
        }
        let reference = format!("/{}{}", prefix, sl);
        let pkey = parent_ref.clone().unwrap_or_else(|| "/".to_string());
        let order = {
            let c = sibling_counts.entry(pkey).or_insert(0);
            let v = *c;
            *c += 1;
            v
        };
        let end = if idx + 1 < heads.len() {
            heads[idx + 1].line
        } else {
            lines.len()
        };
        let raw = lines[h.line..end].join("\n");
        let kind = if stack.is_empty() && idx == 0 {
            "root"
        } else {
            "heading"
        };
        sections.insert(
            reference,
            Section {
                reflected: None,
                title: h.title.clone(),
                kind: kind.to_string(),
                order,
                parent: parent_ref,
                hash: hash_hex(&raw),
                raw,
                lines: [h.line, end],
            },
        );
        stack.push((h.level, sl));
    }
    // Fenced blocks are sections of their own under the section whose body holds
    // them, ordered before that section's subheadings; the parent keeps its whole
    // body, so a quote locates in the section that states it.
    // Mirrors docs/compiler/parsing.md#section-tree.
    let holders: Vec<(String, usize, usize)> = sections
        .iter()
        .filter(|(_, s)| matches!(s.kind.as_str(), "preamble" | "root" | "heading"))
        .map(|(r, s)| (r.clone(), s.lines[0], s.lines[1]))
        .collect();
    let mut block_sections: Vec<(String, Section)> = Vec::new();
    let mut shifts: HashMap<String, usize> = HashMap::new();
    for (parent, start, end) in holders {
        let found: Vec<_> = blocks
            .iter()
            .filter(|b| b.start >= start && b.end <= end)
            .collect();
        let mut per_kind: HashMap<&str, usize> = HashMap::new();
        for (order, b) in found.iter().enumerate() {
            let n = per_kind.entry(b.kind).or_insert(0);
            *n += 1;
            let base = if parent == "/" {
                format!("/{}-{}", b.kind, n)
            } else {
                format!("{}/{}-{}", parent, b.kind, n)
            };
            // A heading that already holds the reference (`## Diagram 1`) keeps it;
            // the block takes the next numeric suffix, as a repeated slug does.
            // Mirrors docs/compiler/parsing.md#references.
            let mut reference = base.clone();
            let mut k = 1;
            while sections.contains_key(&reference) {
                k += 1;
                reference = format!("{}-{}", base, k);
            }
            let raw = lines[b.start..b.end].join("\n");
            block_sections.push((
                reference,
                Section {
                    reflected: None,
                    title: b.title.clone(),
                    kind: b.kind.to_string(),
                    order,
                    parent: Some(parent.clone()),
                    hash: hash_hex(&raw),
                    raw,
                    lines: [b.start, b.end],
                },
            ));
        }
        if !found.is_empty() {
            shifts.insert(parent, found.len());
        }
    }
    for s in sections.values_mut() {
        if let Some(n) = s.parent.as_ref().and_then(|p| shifts.get(p)) {
            s.order += n;
        }
    }
    sections.extend(block_sections);
    sections
}

// Link positions are read-time projections, not persistent graph identities.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LinkPosition {
    pub line: usize,
    pub character: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LinkRange {
    pub start: LinkPosition,
    pub end: LinkPosition,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DocumentLink {
    pub target: String,
    pub href: String,
    pub range: LinkRange,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LinkDiagnostic {
    pub rule: &'static str,
    pub severity: &'static str,
    pub target: String,
    pub href: String,
    pub message: String,
    pub range: LinkRange,
}

pub(crate) fn link_position(text: &str, byte: usize) -> LinkPosition {
    let before = &text[..byte];
    LinkPosition {
        line: before.bytes().filter(|b| *b == b'\n').count(),
        character: before
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .encode_utf16()
            .count(),
    }
}

// Resolve only a project-contained relative Markdown URL. The query and fragment
// do not name a file; percent-encoded separators are normalized after decoding.
pub fn resolve_document_link(from_doc: &str, href: &str) -> Option<String> {
    let path = href.split(['?', '#']).next()?;
    let bytes = path.as_bytes();
    if bytes.iter().enumerate().any(|(i, b)| {
        *b == b'%'
            && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
    }) {
        return None;
    }
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || path.split('/').next()?.contains(':')
        || !supported_format(std::path::Path::new(path.as_ref()))
    {
        return None;
    }
    resolve_rel(from_doc, &path)
}

// The CommonMark parser excludes images, code and raw HTML and resolves reference
// link definitions. Offsets cover the occurrence, including reference-link labels.
pub fn document_links(text: &str, from_doc: &str) -> Vec<DocumentLink> {
    if crate::rst::supported(std::path::Path::new(from_doc)) {
        return crate::rst::document_links(text, from_doc);
    }
    if crate::asciidoc::supported(std::path::Path::new(from_doc)) {
        return crate::asciidoc::document_links(text, from_doc);
    }
    pulldown_cmark::Parser::new(text)
        .into_offset_iter()
        .filter_map(|(event, bytes)| {
            let pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) = event
            else {
                return None;
            };
            Some(DocumentLink {
                target: resolve_document_link(from_doc, &dest_url)?,
                href: dest_url.into_string(),
                range: LinkRange {
                    start: link_position(text, bytes.start),
                    end: link_position(text, bytes.end),
                },
            })
        })
        .collect()
}

pub fn is_markdown(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.ends_with(".md") || path.ends_with(".markdown")
}

// The document and the fragment each link of a text names. A Markdown link that is only a
// fragment names a heading of its own document.
pub fn heading_links(text: &str, from_doc: &str) -> Vec<(String, String)> {
    let fragment = |href: &str| {
        let (_, fragment) = href.split_once('#').unwrap_or_default();
        percent_encoding::percent_decode_str(fragment)
            .decode_utf8_lossy()
            .into_owned()
    };
    if !is_markdown(from_doc) {
        return document_links(text, from_doc)
            .into_iter()
            .map(|link| (link.target, fragment(&link.href)))
            .collect();
    }
    pulldown_cmark::Parser::new(text)
        .filter_map(|event| {
            let pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) = event
            else {
                return None;
            };
            let target = if dest_url.starts_with('#') {
                from_doc.to_string()
            } else {
                resolve_document_link(from_doc, &dest_url)?
            };
            Some((target, fragment(&dest_url)))
        })
        .collect()
}

// The same document link graph feeds scheduling and missing-target diagnostics.
pub fn doc_links(text: &str, from_doc: &str) -> Vec<String> {
    let mut out: Vec<_> = document_links(text, from_doc)
        .into_iter()
        .map(|link| link.target)
        .collect();
    out.sort();
    out.dedup();
    out
}

// Current files decide existence, never stale graph records. VFS keeps this check
// identical for local folders, WASM workspaces and isolated hosted snapshots.
pub fn missing_document_links(
    root: &std::path::Path,
    doc: &str,
    text: &str,
) -> Vec<LinkDiagnostic> {
    use crate::vfs::VPathExt;
    document_links(text, doc)
        .into_iter()
        .filter(|link| !root.join(&link.target).vis_file())
        .map(|link| LinkDiagnostic {
            rule: "broken-link",
            severity: "warning",
            message: format!(
                "{}:{}:{} links to {} which does not exist. Create the document or fix the link.",
                doc,
                link.range.start.line + 1,
                link.range.start.character + 1,
                link.target
            ),
            target: link.target,
            href: link.href,
            range: link.range,
        })
        .collect()
}

// Resolve a relative link target against the directory of `from_doc` (both '/'-separated,
// relative to the project root). Returns None if the path escapes the root.
pub fn resolve_rel(from_doc: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = from_doc.split('/').collect();
    parts.pop(); // drop the file name
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod crlf_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn a_sentence_can_open_with_a_name_in_small_letters() {
        let split = super::split_sentences;
        assert_eq!(
            split("The export writes a file. iCalendar is its format. It has no time zone."),
            [
                "The export writes a file.",
                "iCalendar is its format.",
                "It has no time zone."
            ]
        );
        for whole in [
            "It runs on a desktop, e.g. macOS or Windows.",
            "It has the field `lead`, in minutes, e.g. `30`.",
            "A shop (e.g. Corner Books) opens at nine, i.e. 9:00.",
            "It reads 2.5 files. and goes on",
        ] {
            assert_eq!(split(whole), [whole]);
        }
        assert_eq!(split("Tea, coffee, etc. It is cold.").len(), 2);
    }

    // A paragraph, list items, and table rows are cut apart, and code states nothing.
    #[test]
    fn the_sentences_of_a_section_leave_its_marks_and_its_code_out() {
        let raw = "## Alerts\n\nAn alert rings once.\nIt stops\nafter a minute.\n\n- One tone.\n2. A quiet mode.\n\n```\nring()\n```\n\n| Tone | Use |\n|---|---|\n| low | night |\n";
        assert_eq!(
            super::sentences(raw),
            [
                "An alert rings once.",
                "It stops after a minute.",
                "One tone.",
                "A quiet mode.",
                "| Tone | Use |",
                "| low | night |",
            ]
        );
    }

    #[test]
    fn a_sentence_knows_the_lines_it_stands_on() {
        let raw =
            "An alert rings once. It\nstops after\na minute.\n\n```\nring()\n```\n- One tone.\n";
        let stated: Vec<_> = (super::stated(raw).into_iter())
            .map(|s| (s.text, s.lines, s.code))
            .collect();
        assert_eq!(
            stated,
            [
                ("An alert rings once.".to_string(), 0..=0, false),
                ("It stops after a minute.".to_string(), 0..=2, false),
                ("ring()".to_string(), 5..=5, true),
                ("One tone.".to_string(), 7..=7, false),
            ]
        );
    }

    #[test]
    fn source_locations_stay_within_their_section() {
        let text = "# Rules\n\n## First\n\nUse blue. Use #1E40AF.\n\n## Second\n\nUse blue.\nUse #1E40AF.\n";
        assert_eq!(
            super::locate_in_section(text, "/rules/second", "Use blue. Use #1E40AF."),
            Some((8, 0, 9, 12))
        );
        assert_eq!(
            super::locate_in_section(text, "/rules/missing", "Use blue."),
            None
        );
        assert_eq!(
            super::locate_in_section(text, "/rules/first", "Not present."),
            None
        );
    }

    #[test]
    fn locate_wrapped_quote() {
        let text = "intro text\nAn Order shall be paid within 21 days of placement; otherwise the system shall\ncancel it.\nmore";
        let needle = "An Order shall be paid within 21 days of placement; otherwise the system shall cancel it.";
        let (sl, sc, el, ec) = super::locate(text, needle).expect("wrapped quote locates");
        assert_eq!((sl, sc), (1, 0));
        assert_eq!(el, 2);
        assert_eq!(ec, "cancel it.".chars().count());
    }

    // Columns count UTF-16 code units: an emoji before the quote is two.
    #[test]
    fn locate_reports_utf16_columns() {
        let (sl, sc, el, ec) = super::locate("é 😀 An order ships.", "An order ships.").unwrap();
        assert_eq!((sl, el), (0, 0));
        assert_eq!(sc, 5);
        assert_eq!(ec, 5 + "An order ships.".len());
    }

    use super::*;

    #[test]
    fn headings_follow_commonmark_spacing_and_indentation() {
        let text = "# Doc\n\n##\tTabbed\nBody.\n\n    # Indented code\n\n#hashtag is prose\n\n##\n\n  ## Two spaces in\n";
        let s = parse_sections(text);
        let mut refs: Vec<&String> = s.keys().collect();
        refs.sort();
        assert_eq!(
            refs,
            vec!["/doc", "/doc/section", "/doc/tabbed", "/doc/two-spaces-in"]
        );
        assert!(s["/doc/tabbed"].raw.contains("# Indented code"));
        assert!(s["/doc/tabbed"].raw.contains("#hashtag is prose"));
    }

    #[test]
    fn repeated_headings_take_numeric_suffixes_and_an_empty_title_slugs_to_section() {
        let text = "# Doc\n\n## Notes\nFirst notes.\n\n## Notes\nSecond notes.\n\n### Notes\nNested.\n\n## \nUntitled.\n";
        let s = parse_sections(text);
        let mut refs: Vec<&String> = s.keys().collect();
        refs.sort();
        assert_eq!(
            refs,
            vec![
                "/doc",
                "/doc/notes",
                "/doc/notes-2",
                "/doc/notes-2/notes",
                "/doc/section"
            ]
        );
        assert!(s["/doc/notes"].raw.contains("First notes."));
        assert!(s["/doc/notes-2"].raw.contains("Second notes."));
        assert_eq!(
            s["/doc/notes-2/notes"].parent.as_deref(),
            Some("/doc/notes-2")
        );
        assert!(s["/doc/section"].raw.contains("Untitled."));
    }

    #[test]
    fn parses_tree_with_refs_and_hashes() {
        let text = "# Top\nintro\n\n## A\nbody a\n\n### A1\ndeep\n\n## B\nbody b\n";
        let s = parse_sections(text);
        assert_eq!(s.len(), 4);
        assert_eq!(s["/top"].kind, "root");
        assert_eq!(s["/top/a"].parent.as_deref(), Some("/top"));
        assert_eq!(s["/top/a/a1"].parent.as_deref(), Some("/top/a"));
        assert_eq!(s["/top/b"].order, 1);
        assert!(s["/top/a"].raw.contains("body a"));
        assert!(!s["/top/a"].raw.contains("deep"));
        assert_ne!(s["/top/a"].hash, s["/top/b"].hash);
    }

    #[test]
    fn ignores_headings_in_code_blocks() {
        let text = "# Top\n```\n# not a heading\n```\n## Real\n";
        let s = parse_sections(text);
        assert_eq!(s.len(), 3, "{:?}", s.keys().collect::<Vec<_>>());
        assert_eq!(s["/top/code-block-1"].kind, "code-block");
        assert_eq!(s["/top/real"].kind, "heading");
        // A tilde fence closes only on tildes, so a backtick line inside stays.
        let text = "# Top\n~~~\n```\n# still code\n~~~\n## Real\n";
        let s = parse_sections(text);
        assert_eq!(s.len(), 3, "{:?}", s.keys().collect::<Vec<_>>());
    }

    // A fenced block is a section of its own under the section whose body holds it:
    // a PlantUML block is a `diagram` (by info string or an `@start` first line), any
    // other fence a `code-block`. The parent keeps its whole body, block orders come
    // before subheadings, references count per kind, and every kind is in the
    // model's list. Mirrors docs/compiler/parsing.md#section-tree.
    #[test]
    fn fenced_blocks_become_diagram_and_code_block_sections() {
        let text = "Intro.\n\n```yaml\nkey: 1\n```\n\n# Top\n\nThe Cart holds items.\n\n```plantuml\n@startuml\nCart --> Item : holds\n@enduml\n```\n\nMore prose.\n\n```\n@startuml\nA -> B\n@enduml\n```\n\n```rust\nfn x() {}\n```\n\n## Sub\nbody\n";
        let s = parse_sections(text);
        let keys: Vec<&String> = s.keys().collect();
        assert!(s.contains_key("/code-block-1"), "{:?}", keys);
        assert_eq!(s["/code-block-1"].parent.as_deref(), Some("/"));
        assert_eq!(s["/code-block-1"].title, "yaml");
        let d1 = &s["/top/diagram-1"];
        assert_eq!(d1.kind, "diagram");
        assert_eq!(d1.title, "plantuml");
        assert_eq!(d1.parent.as_deref(), Some("/top"));
        assert!(d1.raw.starts_with("```plantuml\n@startuml"));
        assert!(d1.raw.ends_with("```"));
        assert_eq!(d1.lines, [10, 15]);
        let d2 = &s["/top/diagram-2"];
        assert_eq!(d2.title, "plantuml", "a bare fence opening with @startuml");
        assert_eq!(d2.order, 1);
        let c = &s["/top/code-block-1"];
        assert_eq!(c.kind, "code-block");
        assert_eq!(c.title, "rust");
        assert_eq!(c.order, 2);
        // The subheading follows the three blocks; the parent's raw still holds them.
        assert_eq!(s["/top/sub"].order, 3);
        assert!(s["/top"].raw.contains("Cart --> Item"));
        assert!(s["/top"].raw.contains("More prose."));
        assert_ne!(d1.hash, d2.hash);
        for sec in s.values() {
            assert!(
                crate::model::SECTION_KINDS.contains(&sec.kind.as_str()),
                "{}",
                sec.kind
            );
        }
        // An unclosed fence runs to the end of its section.
        let s = parse_sections("# Top\n```\nopen\n## Next\nbody\n");
        assert_eq!(s["/top/code-block-1"].lines, [1, 5]);
        assert!(
            !s.contains_key("/top/next"),
            "{:?}",
            s.keys().collect::<Vec<_>>()
        );
    }

    // A heading whose slug is a block reference keeps it; the block takes the next
    // suffix, so neither section overwrites the other.
    // Mirrors docs/compiler/parsing.md#references.
    #[test]
    fn a_heading_named_like_a_block_keeps_its_reference() {
        let text = "# Top\n\n```plantuml\n@startuml\nA -> B\n@enduml\n```\n\n## Diagram 1\nThe heading's own prose.\n";
        let s = parse_sections(text);
        let keys: Vec<&String> = s.keys().collect();
        assert_eq!(s["/top/diagram-1"].kind, "heading", "{:?}", keys);
        assert!(s["/top/diagram-1"].raw.contains("The heading's own prose."));
        let block = &s["/top/diagram-1-2"];
        assert_eq!(block.kind, "diagram");
        assert!(block.raw.contains("A -> B"));
    }

    #[test]
    fn preamble_and_headingless_content_is_captured() {
        // Prose before the first heading lands in a preamble section at `/`.
        let s = parse_sections("Intro line before any heading.\n\n# Top\nbody\n");
        assert_eq!(s["/"].kind, "preamble");
        assert!(s["/"].raw.contains("Intro line"));
        assert_eq!(s["/top"].kind, "root");
        assert_eq!(s.len(), 2);
        // A heading-less document is one preamble holding everything.
        let n = parse_sections("Just prose, no headings at all.\n");
        assert_eq!(n.len(), 1);
        assert!(n["/"].raw.contains("Just prose"));
        // A blank-only file still yields no sections: empty-file check territory.
        assert!(parse_sections("\n\n").is_empty());
    }

    // A handler claims a file by its extension; a file it cannot read says why.
    // Mirrors docs/compiler/parsing.md#format-handlers.
    #[test]
    fn handler_claims_markdown_extensions_and_reports_unreadable_files() {
        use std::path::Path;
        assert!(supported_format(Path::new("docs/a.md")));
        assert!(supported_format(Path::new("docs/A.MARKDOWN")));
        assert!(supported_format(Path::new("docs/a.txt")));
        assert!(!supported_format(Path::new("docs/a.rs")));
        assert!(is_document_target("docs/a.txt"));
        assert!(!is_document_target("ent:a.md"));
        assert!(!supported_format(Path::new("docs/README")));
        let dir =
            std::env::temp_dir().join(format!("jazyk-read-doc-test-{}", crate::sys::process_id()));
        crate::vfs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.md");
        crate::vfs::write(&good, "# T\nbody\n").unwrap();
        assert_eq!(read_doc(&good).unwrap(), "# T\nbody\n");
        let bad = dir.join("bad.md");
        crate::vfs::write(&bad, b"# T\n\xff\xfe not utf-8\n").unwrap();
        let err = read_doc(&bad).unwrap_err();
        assert!(err.contains("not valid UTF-8"), "{}", err);
        let missing = dir.join("missing.md");
        assert!(read_doc(&missing).unwrap_err().contains("cannot read"));
        crate::vfs::remove_dir_all(&dir).ok();
    }

    // Every `docs/<file>.md#<anchor>` a source comment cites names a heading (GitHub
    // slug) or an `<a id>` in that file, and none cites a pointer the moved editor
    // specification left in gui.md: those comments cite the engine doc or the
    // jazyk-cloud page itself (docs/frontends/gui.md#editor-specification).
    #[test]
    fn source_comments_cite_existing_doc_anchors() {
        use std::collections::{BTreeMap, BTreeSet};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let cite =
            regex::Regex::new(r"(?:^|[^\w/-])(docs/[\w/.-]+?\.md)#([A-Za-z0-9_-]+)").unwrap();
        let id = regex::Regex::new(r#"<a id="([^"]+)""#).unwrap();
        let github = |t: &str| -> String {
            t.trim()
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == ' ')
                .map(|c| if c == ' ' { '-' } else { c })
                .collect()
        };
        let mut cache: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
        let mut anchors = |doc: &str| -> Option<(BTreeSet<String>, BTreeSet<String>)> {
            if let Some(v) = cache.get(doc) {
                return Some(v.clone());
            }
            let text = std::fs::read_to_string(root.join(doc)).ok()?;
            let (mut all, mut moved) = (BTreeSet::new(), BTreeSet::new());
            let mut seen: BTreeMap<String, usize> = BTreeMap::new();
            let mut in_moved = false;
            for line in text.lines() {
                if let Some(h) = line.strip_prefix('#') {
                    let h = h.trim_start_matches('#');
                    let base = github(h);
                    in_moved = base == "editor-specification";
                    let n = seen.entry(base.clone()).or_insert(0);
                    all.insert(if *n == 0 {
                        base.clone()
                    } else {
                        format!("{}-{}", base, n)
                    });
                    *n += 1;
                }
                for c in id.captures_iter(line) {
                    all.insert(c[1].to_string());
                    if in_moved {
                        moved.insert(c[1].to_string());
                    }
                }
            }
            cache.insert(doc.to_string(), (all.clone(), moved.clone()));
            Some((all, moved))
        };
        let mut bad = Vec::new();
        let mut stack = vec![root.join("bootstrap/src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (n, line) in text.lines().enumerate() {
                    for c in cite.captures_iter(line) {
                        let (doc, anchor) = (&c[1], &c[2]);
                        let at = c.get(1).unwrap().start();
                        if line[..at].ends_with("jazyk-cloud ") {
                            continue;
                        }
                        let ok = match anchors(doc) {
                            Some((all, moved)) => all.contains(anchor) && !moved.contains(anchor),
                            None => false,
                        };
                        if !ok {
                            bad.push(format!("{}:{}: {}#{}", path.display(), n + 1, doc, anchor));
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "stale doc citations:\n{}", bad.join("\n"));
    }

    #[test]
    fn extracts_doc_links() {
        let text = "see [a](./sub/a.md) and [b](../b.md#anchor) and [x](http://x.md)";
        let links = doc_links(text, "docs/main.md");
        assert_eq!(links, vec!["b.md".to_string(), "docs/sub/a.md".to_string()]);
    }

    #[test]
    fn document_links_follow_markdown_syntax_and_preserve_utf16_occurrence_ranges() {
        let text = "# Slides\n😀 See [Intro](slide-intro.md?mode=read#top \"Title\") and [More][more].\n\n[more]: <../More%20Info.MARKDOWN> \"More\"\n\n`[code](inline.md)`\n\n```md\n[fenced](code.md)\n```\n\n![asset](image.md) [site](https://host/a.md) [mail](mailto:a.md) [anchor](#here) [pdf](notes.pdf)\n";
        let links = document_links(text, "slides/main.md");
        let binary_formats = cfg!(all(
            feature = "native-documents",
            not(target_arch = "wasm32")
        ));
        assert_eq!(
            links.len(),
            if binary_formats { 3 } else { 2 },
            "{:?}",
            links
        );
        if binary_formats {
            assert_eq!(links[2].target, "slides/notes.pdf");
        }
        assert_eq!(links[0].target, "slides/slide-intro.md");
        assert_eq!(links[0].href, "slide-intro.md?mode=read#top");
        assert_eq!(
            links[0].range.start,
            LinkPosition {
                line: 1,
                character: 7
            }
        );
        assert_eq!(links[1].target, "More Info.MARKDOWN");
        let start = text.find("[More][more]").unwrap();
        assert_eq!(links[1].range.start, link_position(text, start));
        assert_eq!(
            links[1].range.end,
            link_position(text, start + "[More][more]".len())
        );
    }

    #[test]
    fn document_link_resolution_rejects_external_and_escaping_targets() {
        for href in [
            "#intro",
            "?query=notes.md",
            "//host/a.md",
            "/root.md",
            "file:a.md",
            "https://host/a.md",
            "../outside.md",
            "%2e%2e/outside.md",
            "C:/file.md",
            "dir\\file.md",
            "bad%00.md",
            "bad%0A.md",
            "bad%FF.md",
            "bad%xy.md",
            "%2Foutside.md",
            "https%3Aother.md",
            "image.svg",
        ] {
            assert!(resolve_document_link("main.md", href).is_none(), "{}", href);
        }
        assert_eq!(
            resolve_document_link("slides/main.md", "../notes%20one.md?x=1#top").as_deref(),
            Some("notes one.md")
        );
        assert_eq!(
            resolve_document_link("slides/main.md", "./sub/../intro.md").as_deref(),
            Some("slides/intro.md")
        );
    }

    #[test]
    fn locates_quotes() {
        let text = "line one\nthe exact quote here\nline three";
        assert!(locate(text, "exact quote").is_some());
        assert!(locate(text, "not there").is_none());
    }
}
