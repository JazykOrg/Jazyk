// What a path says about the file: whether it is source, whether it is a test, and the
// words of its name. Mirrors docs/compiler/trace.md#the-change.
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
