// Finding the files of a set opens only the folders its patterns reach, and finds what a
// look into every folder would.
// Mirrors docs/compiler/document-sets.md#matching-and-file-roles.
use super::*;

const FILES: &[&str] = &[
    "README.md",
    "AGENTS.md",
    "docs/a.md",
    "docs/deep/b.md",
    "docs/deep/er/c.md",
    "docs/deep/AGENTS.md",
    "prompts/top.mustache",
    "prompts/goal/inner.mustache",
    "prompts/goal/notes.txt",
    "out/app/main.ts",
    "out/app/build/made.ts",
    "out/app/core/lib.ts",
    "out/app/core/build/made.ts",
    "out/build/AGENTS.md",
    "out/build/made.md",
    "out/third_party/lib/y.ts",
    "a[b]/c.md",
    ".github/workflows/check.yml",
];

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for file in FILES {
        let path = root.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "text\n").unwrap();
    }
    root
}

fn list(patterns: &[&str]) -> Vec<String> {
    patterns.iter().map(|p| p.to_string()).collect()
}

#[test]
fn a_set_has_the_files_a_look_into_every_folder_finds() {
    let root = project();
    let all = files_under(root.path());
    assert_eq!(all.len(), FILES.len(), "{all:?}");
    let lists: Vec<Vec<String>> = [
        &["**"][..],
        &["*.md"],
        &["**/*.md"],
        &["docs/**"],
        &["docs/**/*.md"],
        &["docs/*/*.md"],
        &["docs/deep/b.md"],
        &["docs"],
        &["d*/**", "!docs/deep/**"],
        &["*.md", "!AGENTS.md", "prompts/**/*.mustache"],
        &[
            "out/**",
            "!out/build/**",
            "!out/third_party/**",
            "!out/app/**/build/**",
        ],
        &["!**", "docs/**/*.md"],
        // A later inclusion opens a part of what an exclusion took out.
        &["out/**", "!out/app/**", "out/app/core/**"],
        &["out/**", "!**/build/**"],
        &["out/**", "!out/app"],
        // Only a pattern that names agent instructions reaches them, and an exclusion with
        // a wildcard does not take them out.
        &["out/build/AGENTS.md", "!out/**"],
        &["docs/**", "docs/deep/AGENTS.md", "!docs/**"],
        // Parts that span folders, or that no single name is compared with.
        &["{docs/deep,prompts}/*"],
        &["{docs,prompts}/**", "!{docs/deep,prompts/goal}/**"],
        &["docs/[a-e]*/b.md"],
        &["a[[]b[]]/*.md"],
        &[".github/**"],
        &["missing/**"],
    ]
    .iter()
    .map(|patterns| list(patterns))
    .collect();
    for patterns in &lists {
        let expected: Vec<String> = (all.iter())
            .filter(|f| included(patterns, f))
            .cloned()
            .collect();
        assert_eq!(
            files_matching(root.path(), &[patterns]),
            expected,
            "{patterns:?}"
        );
    }
    let every: Vec<&[String]> = lists.iter().skip(1).map(Vec::as_slice).collect();
    let expected: Vec<String> = (all.iter())
        .filter(|f| every.iter().any(|patterns| included(patterns, f)))
        .cloned()
        .collect();
    assert_eq!(files_matching(root.path(), &every), expected);
}

#[test]
fn a_folder_no_pattern_reaches_stays_closed() {
    let docs = list(&["*.md", "!AGENTS.md", "prompts/**/*.mustache"]);
    let source = list(&["out/**", "!out/build/**", "!out/app/**/build/**"]);
    for (patterns, folder, opened) in [
        (&docs, "prompts", true),
        (&docs, "prompts/goal/deep", true),
        (&docs, "out", false),
        (&docs, "docs", false),
        (&source, "out", true),
        (&source, "out/app/core", true),
        (&source, "out/build", false),
        (&source, "out/build/deep/er", false),
        (&source, "out/app/build", false),
        (&source, "out/app/core/build", false),
        (&source, "prompts", false),
    ] {
        assert_eq!(
            reaches_into(patterns, folder),
            opened,
            "{folder} {patterns:?}"
        );
    }
}

// Which of the two paths is met first depends on the file system. The one in a closed folder
// is never met.
#[cfg(unix)]
#[test]
fn a_folder_reached_by_two_paths_is_read_under_the_one_a_pattern_reaches() {
    let root = project();
    std::os::unix::fs::symlink(root.path().join("out/build"), root.path().join("docs/made"))
        .unwrap();
    let files = files_matching(root.path(), &[&list(&["docs/**"])]);
    assert!(files.contains(&"docs/made/made.md".into()), "{files:?}");
}

// A pattern another one takes back still names something, so only a pattern without any file
// is worth a warning.
#[test]
fn only_a_pattern_without_any_file_is_warned_about() {
    let root = project();
    let config = root.path().join(CONFIG);
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        config,
        "version = 1\n[[sets]]\nid = 'ds_a'\nname = 'A'\ndocs = ['docs/**', 'out/build/**', '!out/build/**', 'gone/**']\nsource = ['out/app/**']\n",
    )
    .unwrap();
    let summary = Workspace::load(root.path()).unwrap().summary();
    let set = &summary["sets"][0];
    assert_eq!(set["warnings"], json!(["No files match gone/**"]));
    assert_eq!(
        set["sourceFiles"],
        json!([
            "out/app/build/made.ts",
            "out/app/core/build/made.ts",
            "out/app/core/lib.ts",
            "out/app/main.ts"
        ])
    );
}
