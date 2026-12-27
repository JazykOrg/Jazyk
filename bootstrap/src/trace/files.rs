// What a path says about the file: whether it is source, whether it is a test, and the
// words of its name. Mirrors docs/compiler/trace.md#the-change.
use std::collections::BTreeSet;
use std::path::Path;

// The extensions of programming, markup, style, query, and interface languages, for a set
// that names no source. Configuration, data, and lock files are not among them: they
// change with every tool run and implement nothing a document states.
const CODE: &[&str] = &[
    "ada",
    "adb",
    "ads",
    "asm",
    "astro",
    "awk",
    "bash",
    "bat",
    "bicep",
    "bzl",
    "c",
    "cc",
    "cjs",
    "clj",
    "cljc",
    "cljs",
    "cmake",
    "cmd",
    "coffee",
    "cpp",
    "cr",
    "cs",
    "cshtml",
    "css",
    "cts",
    "cu",
    "cxx",
    "d",
    "dart",
    "ejs",
    "el",
    "elm",
    "erb",
    "erl",
    "ex",
    "exs",
    "f",
    "f90",
    "f95",
    "fish",
    "fs",
    "fsi",
    "fsx",
    "fxml",
    "gd",
    "glsl",
    "go",
    "gql",
    "gradle",
    "graphql",
    "groovy",
    "h",
    "haml",
    "hbs",
    "hcl",
    "hh",
    "hlsl",
    "hpp",
    "hrl",
    "hs",
    "htm",
    "html",
    "hx",
    "hxx",
    "ipynb",
    "java",
    "jinja",
    "jl",
    "js",
    "jsp",
    "jsx",
    "kt",
    "kts",
    "less",
    "liquid",
    "lisp",
    "lua",
    "m",
    "metal",
    "mjs",
    "ml",
    "mli",
    "mm",
    "mts",
    "nim",
    "nix",
    "njk",
    "pas",
    "php",
    "pl",
    "pm",
    "prisma",
    "proto",
    "ps1",
    "pug",
    "purs",
    "py",
    "pyi",
    "qml",
    "r",
    "rake",
    "razor",
    "rb",
    "re",
    "res",
    "rkt",
    "rs",
    "s",
    "sass",
    "scala",
    "scm",
    "scss",
    "sh",
    "sml",
    "sol",
    "sql",
    "storyboard",
    "styl",
    "sv",
    "svelte",
    "svh",
    "swift",
    "tcl",
    "tf",
    "thrift",
    "ts",
    "tsx",
    "twig",
    "v",
    "vb",
    "vhd",
    "vhdl",
    "vue",
    "wgsl",
    "xaml",
    "xib",
    "zig",
    "zsh",
];

// The files of a project that can be source, without git to list them: the ones the sets'
// `source` patterns select, and every file once a set has no patterns.
pub(super) fn listed(root: &Path, sources: &[&[String]]) -> BTreeSet<String> {
    let files = match sources.iter().any(|patterns| patterns.is_empty()) {
        true => crate::document_sets::files_under(root),
        false => crate::document_sets::files_matching(root, sources),
    };
    files.into_iter().collect()
}

pub fn is_code(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| CODE.binary_search(&e.to_ascii_lowercase().as_str()).is_ok())
}

// Whether a source file checks other code: its folder or its name says so in a word of
// its own. `latest` and `inspector` say nothing of the kind.
pub fn is_test(path: &str) -> bool {
    if !is_code(path) {
        return false;
    }
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let named = |text: &str, also: &[&str]| {
        words(text)
            .iter()
            .any(|w| matches!(w.as_str(), "test" | "tests") || also.contains(&w.as_str()))
    };
    named(stem, &[])
        || words(stem)
            .last()
            .is_some_and(|w| matches!(w.as_str(), "spec" | "specs"))
        || folders
            .split('/')
            .any(|folder| named(folder, &["spec", "specs", "e2e"]))
}

// Whether a test file holds a test of this name, as the file writes it or as its runner
// reports it: `TestGroups::test_expand[two]`, `TestExpand/two_groups`, or
// `groups > expands each member`. Mirrors docs/compiler/trace.md#sync.
pub fn names_test(text: &str, name: &str) -> bool {
    let name = name.trim();
    // A runner adds the case it ran: a parameter, or a number of its own.
    let bare = match name.find(['[', '(']) {
        Some(at) if at > 0 => name[..at].trim_end(),
        _ => name,
    };
    let bare = match bare.rsplit_once("::") {
        Some((test, case)) if case.starts_with("case") => test,
        _ => bare,
    };
    let last = |separator: &str| bare.rsplit(separator).next().unwrap_or(bare).trim();
    let mut names = vec![name, bare];
    names.extend(["::", " > ", " \u{203a} ", "#", ".", "/"].map(last));
    // A Go subtest writes its own name in words.
    names.extend(bare.split_once('/').map(|(test, _)| test));
    // A runner joins a group and a test with a space.
    let words: Vec<&str> = bare.split(' ').collect();
    let joined: Vec<String> = (1..=words.len() / 2)
        .map(|n| words[n..].join(" "))
        .collect();
    names.extend(joined.iter().map(String::as_str));
    let plain = text.replace('\\', "");
    names
        .into_iter()
        .filter(|n| !n.is_empty())
        .any(|n| holds_name(text, n) || holds_name(&plain, n))
}

// Whether a text holds a name that is not part of a longer one.
fn holds_name(text: &str, name: &str) -> bool {
    let inside = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let (first, last) = (name.chars().next(), name.chars().next_back());
    text.match_indices(name).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + name.len()..]);
        !(inside(first) && inside(before.chars().next_back())
            || inside(last) && inside(after.chars().next()))
    })
}

// The words of a name: split at punctuation and at the humps of a camel case name, in
// lowercase.
pub fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            out.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
            continue;
        }
        // `ReminderTest` breaks before the T, `HTTPServer` before the S.
        let hump = c.is_uppercase()
            && i > 0
            && (chars[i - 1].is_lowercase()
                || chars[i - 1].is_ascii_digit()
                || (chars[i - 1].is_uppercase()
                    && chars.get(i + 1).is_some_and(|n| n.is_lowercase())));
        if hump && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        word.extend(c.to_lowercase());
    }
    out.extend((!word.is_empty()).then_some(word));
    out
}

// The folder a path lies in, empty at the project root.
pub fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

// Every folder a path lies in, the innermost first, the project root left out.
pub fn folders(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(folder(path)), |f| Some(folder(f))).take_while(|f| !f.is_empty())
}

// The candidate that shares the longest run of trailing segments with a path, else the
// one with the same file name. What a repair names for a path that does not exist.
pub fn nearest<'a>(path: &str, among: impl Iterator<Item = &'a str>) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let stem = |n: &str| n.split('.').next().unwrap_or(n).to_string();
    let mut best: Option<(usize, &str)> = None;
    for other in among {
        let theirs = other.rsplit('/').next().unwrap_or(other).to_lowercase();
        let tail = path
            .rsplit('/')
            .zip(other.rsplit('/'))
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count();
        let score = if tail > 0 {
            10 + tail
        } else if stem(&theirs) == stem(&name) {
            9
        } else if folder(path) == folder(other) && close(&name, &theirs) {
            8
        } else {
            continue;
        };
        if best.is_none_or(|(s, p)| score > s || (score == s && other.len() < p.len())) {
            best = Some((score, other));
        }
    }
    best.map(|(_, p)| p.to_string())
}

// Whether two names are a typing slip apart: at most two edits, and at most a quarter of
// the longer one.
pub fn close(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let limit = 2.min(a.len().max(b.len()) / 4);
    if a.len().abs_diff(b.len()) > limit {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = cost.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()] <= limit
}

#[cfg(test)]
mod tests {
    use super::names_test;

    #[test]
    fn a_test_goes_by_its_name_in_the_file_or_in_its_runner() {
        let python = "class TestGroups:\n    def test_expand(self): ...\n";
        for name in [
            "test_expand",
            "TestGroups::test_expand",
            "tests.test_groups.TestGroups.test_expand",
            "TestGroups::test_expand[two-3]",
        ] {
            assert!(names_test(python, name), "{name}");
        }
        for name in [
            "test_expands",
            "test_exp",
            "TestGroups::test_merge",
            "expand",
        ] {
            assert!(!names_test(python, name), "{name}");
        }
        let go = "func TestExpand(t *testing.T) { t.Run(\"two groups\", ...) }";
        assert!(names_test(go, "TestExpand/two_groups"));
        assert!(!names_test(go, "TestMerge/two_groups"));
        let js = "describe('groups', () => { it('doesn\\'t expand itself', () => {}) })";
        for name in [
            "doesn't expand itself",
            "groups > doesn't expand itself",
            "groups doesn't expand itself",
        ] {
            assert!(names_test(js, name), "{name}");
        }
        assert!(!names_test(js, "groups > expands each member"));
        let rust = "#[rstest]\nfn expands(#[case] n: u8) {}\n";
        assert!(names_test(rust, "groups::tests::expands::case_1_two"));
    }
}
