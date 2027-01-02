// Model-facing text that is not a whole payload file of its own: the fragment files
// under docs/compiler/goals/prompts/ and the placeholder fill shared by every payload.
// Mirrors docs/compiler/sessions.md#payload-files.

use regex::Regex;
use std::sync::OnceLock;

// A `{{{name}}}` placeholder: letters, digits, and underscores. Literal braces
// in a payload (`{"batch": ...}`, `{goal, justification}`) never match.
fn placeholder() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\{([a-zA-Z][a-zA-Z0-9_]*)\}\}\}").unwrap())
}

// The placeholder names a template carries, in order of first appearance.
pub fn placeholders(template: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for c in placeholder().captures_iter(template) {
        let n = c[1].to_string();
        if !names.contains(&n) {
            names.push(n);
        }
    }
    names
}

// Fill every `{{{name}}}` in one pass, so a value that itself holds `{text}` (a quote, a
// user's reply) is never filled again. A debug build refuses a template and a value
// list that disagree. Mustache handles sections and comments through the same renderer.
pub fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    debug_assert!(
        {
            let mut want = placeholders(template);
            want.sort();
            let mut have: Vec<String> = vars.iter().map(|(k, _)| k.to_string()).collect();
            have.sort();
            have.dedup();
            want == have
        },
        "payload placeholders {:?} do not match the values {:?}",
        placeholders(template),
        vars.iter().map(|(k, _)| *k).collect::<Vec<_>>()
    );
    let values: serde_json::Map<String, serde_json::Value> = vars
        .iter()
        .map(|(key, value)| {
            (
                (*key).to_string(),
                serde_json::Value::String((*value).to_string()),
            )
        })
        .collect();
    render_mustache(template, &serde_json::Value::Object(values)).expect("valid embedded prompt")
}

// A fragment file: named sections, each opened by a marker line `<!-- name -->`. A
// section's text runs to the next marker or the end of the file, trailing newlines
// dropped, so blank lines may separate sections. Markers never reach the model.
pub struct Fragments(pub &'static str);

impl Fragments {
    // Every section, in file order.
    pub fn sections(&self) -> Vec<(&'static str, &'static str)> {
        let text: &'static str = self.0;
        let mut out: Vec<(&'static str, &'static str)> = Vec::new();
        let mut open: Option<(&'static str, usize)> = None;
        let mut at = 0usize;
        for line in text.split_inclusive('\n') {
            let bare = line.trim_end_matches('\n');
            if let Some(name) = bare
                .strip_prefix("<!-- ")
                .and_then(|r| r.strip_suffix(" -->"))
                .filter(|n| !n.is_empty() && !n.contains(' '))
            {
                if let Some((n, start)) = open.take() {
                    out.push((n, text[start..at].trim_end_matches('\n')));
                }
                open = Some((name, at + line.len()));
            }
            at += line.len();
        }
        if let Some((n, start)) = open {
            out.push((n, text[start..].trim_end_matches('\n')));
        }
        out
    }

    // One section's text. A missing name is a build defect the payload table test
    // catches, so it panics.
    pub fn get(&self, name: &str) -> &'static str {
        self.sections()
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| t)
            .unwrap_or_else(|| panic!("payload section `{}` is missing", name))
    }

    // One section, filled.
    pub fn fill(&self, name: &str, vars: &[(&str, &str)]) -> String {
        fill(self.get(name), vars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_is_one_pass_and_keeps_literal_braces() {
        let t = "PROTOCOL {{{target}}}: {\"batch\": \"{{{target}}}\"} ({goal, justification}) {{{quote}}}";
        let s = fill(t, &[("target", "b1-0"), ("quote", "{target}")]);
        assert_eq!(
            s,
            "PROTOCOL b1-0: {\"batch\": \"b1-0\"} ({goal, justification}) {target}"
        );
        assert_eq!(placeholders(t), vec!["target", "quote"]);
    }

    #[test]
    fn fragments_split_on_markers_and_drop_trailing_newlines() {
        let f = Fragments("<!-- a -->\nfirst\nline\n\n<!-- b -->\n\nsecond\n");
        assert_eq!(f.sections(), vec![("a", "first\nline"), ("b", "\nsecond")]);
        assert_eq!(f.get("b"), "\nsecond");
    }

    // Every fragment section the code renders, with the placeholders the code fills.
    // A payload edit that adds, drops, or renames a section or a placeholder fails
    // here, and every section filled leaves no placeholder behind.
    // Mirrors docs/compiler/sessions.md#payload-files.
    #[allow(clippy::type_complexity)]
    const TABLE: &[(&str, &Fragments, &[(&str, &[&str])])] = &[
        (
            "gates.md",
            &crate::session::GATES,
            &[
                ("place-anchors", &[]),
                ("reconcile-section", &[]),
                ("rejudge-pair", &[]),
                ("review-entity", &[]),
                ("derive-criteria", &[]),
                ("retrace", &[]),
                ("conform-instance", &[]),
                ("bind", &[]),
                ("generate", &[]),
                ("verify", &[]),
                ("ratify", &[]),
                ("answer", &[]),
                ("declare-edges", &[]),
                ("dedupe-candidates", &[]),
                ("diagram-coverage", &[]),
                ("curate-view", &[]),
                ("split-view", &[]),
                ("abstract-entity", &[]),
                ("unknown", &[]),
                ("consolidate-requirements", &[]),
            ],
        ),
        (
            "diagram-questions.md",
            &crate::goals::DIAGRAM_QUESTIONS,
            &[
                ("structure", &["count", "target", "kinds", "need"]),
                ("system", &["target", "kinds", "members"]),
                ("flow", &["count", "target", "kinds", "need"]),
                ("state", &["target", "kinds"]),
                ("timing", &["target", "kinds"]),
                ("object", &["target", "kinds", "need", "count"]),
                ("deployment", &["target", "kinds", "need", "count"]),
                ("overview", &["count", "target", "kinds", "need"]),
                ("source", &["section"]),
                ("drift", &["view", "missing", "count"]),
            ],
        ),
        (
            "reconcile-section-small-batch.md",
            &crate::session::SMALL_BATCH,
            &[
                ("start", &[]),
                ("new-sentences", &[]),
                ("left", &[]),
                ("moved-here", &[]),
                ("moved-away", &[]),
                ("stale", &[]),
                ("derived", &[]),
                ("lost", &[]),
                ("part", &[]),
                ("part-example", &[]),
                ("mark", &[]),
            ],
        ),
        (
            "session-blocks.md",
            &crate::session::BLOCKS,
            &[
                ("contract-elided", &[]),
                ("skill-active", &["name"]),
                ("skill-delivered", &["name"]),
                ("project", &[]),
                ("project-generation", &["generation", "mode"]),
                ("project-diagnostics-none", &[]),
                ("project-diagnostics", &["counts", "ratification"]),
                ("project-diagnostic-count", &["count", "severity"]),
                ("project-diagnostics-ratification", &["count"]),
                (
                    "project-board",
                    &["here", "elsewhere", "reading", "blocked", "ratification"],
                ),
                ("project-board-ratification", &["count"]),
                ("project-lint", &["rules"]),
                ("project-lint-rule", &["index", "severity", "rule"]),
                ("task-execution", &[]),
                ("goals", &[]),
                ("goal", &["id", "necessity"]),
                ("goal-contract-pointer", &["kind"]),
                ("goal-contract-delivered", &["kind"]),
                ("small-contract", &[]),
                ("small-contract-read", &[]),
                ("small-goal", &["id"]),
                ("small-new", &["sentence"]),
                ("small-new-whole", &[]),
                ("small-new-partly", &["ids"]),
                ("small-new-nothing", &[]),
                ("small-read-again", &["ids"]),
                ("small-part", &["count"]),
                ("small-text", &["title"]),
                ("small-requirements", &[]),
                ("small-requirements-none", &[]),
                ("small-requirements-elsewhere", &[]),
                ("goal-change", &["change"]),
                ("goal-gate", &["gate"]),
                ("goal-hints", &["hints"]),
                ("loaded-items", &[]),
                ("statements", &["shown", "all", "entities", "notes"]),
                ("statements-entities", &["count"]),
                ("statements-several", &[]),
                ("statements-later", &["count"]),
                ("statements-item", &["shown", "all", "entities", "chars"]),
                ("loaded-header", &["used", "budget", "skills"]),
                ("loaded-skills", &["chars"]),
                ("loaded-deferred", &["ids"]),
                ("loaded-unload", &["target", "rounds"]),
            ],
        ),
        (
            "agent-context.md",
            &crate::agent_context::FRAMING,
            &[
                ("project-instructions", &["files"]),
                ("instruction-file", &["name", "text"]),
                ("instructions-cut", &[]),
                ("global-instructions", &["label", "text"]),
                ("skills", &[]),
                ("skill", &["name", "description"]),
                ("read-skill-note", &[]),
                ("warnings", &["warnings"]),
                ("warning", &["warning"]),
                ("warning-server-invalid", &["name", "source", "error"]),
                ("warning-server-untrusted", &["name", "source"]),
                ("warning-skill-invalid", &["skill"]),
                ("warning-skills-untrusted", &["names"]),
                ("warning-remote-reserved", &["name"]),
                ("warning-remote-collision", &["name", "tools"]),
                ("remote-server", &["name", "instructions"]),
            ],
        ),
        (
            "follow-ups.md",
            &crate::followups::TEXT,
            &[
                ("dead-deleted", &["id", "name", "reason"]),
                ("dead-deleted-quietly", &["id", "name"]),
                ("dead-gone", &["id"]),
                ("dead-unknown", &["id"]),
                ("dead-more", &["named", "count"]),
                ("dangling-note", &["named"]),
                ("dangling-from-note", &["named"]),
                ("dangling-requirement-do", &[]),
                ("dangling-requirement-new-do", &[]),
                ("dangling-edges-do", &[]),
                ("dangling-criterion-do", &[]),
                ("dangling-view-do", &[]),
                ("dangling-from-do", &[]),
                ("unquoted-note", &["place"]),
                ("unquoted-attribute-note", &["attribute", "place"]),
                ("unquoted-do", &["tool"]),
                ("unquoted-elsewhere-do", &["tool", "section"]),
                ("unquoted-nearest-do", &["tool", "sentence"]),
                ("unattached-note", &[]),
                ("unattached-do", &[]),
                ("drift-note", &["reason", "place"]),
                ("drift-quiet-note", &["place"]),
                ("drift-do", &["tool"]),
                ("unexplained-note", &[]),
                ("unexplained-do", &[]),
                ("question-do", &["id"]),
                ("choice-do", &["question"]),
                ("contradiction-do", &[]),
                ("answered-do", &[]),
                ("unnamed-note", &[]),
                ("dual-write-note", &[]),
                ("background-one", &["kinds"]),
                ("background-more", &["count", "kinds"]),
                ("nothing-to-revert", &["generation"]),
                ("nothing-to-revert-known", &["generation", "known"]),
                ("revert-kept", &[]),
                ("revert-documents", &[]),
            ],
        ),
        (
            "loop-tools.md",
            &crate::mcp::LOOP_TEXT,
            &[
                ("trace", &[]),
                ("trace-paths", &[]),
                ("trace-query", &[]),
                ("trace-suggest", &[]),
                ("sync", &[]),
                ("sync-links", &[]),
                ("sync-intent", &[]),
                ("sync-quote", &[]),
                ("sync-files", &[]),
                ("sync-tests", &[]),
                ("sync-note", &[]),
                ("sync-confirm", &[]),
                ("sync-components", &[]),
                ("sync-unlink", &[]),
                ("sync-refines", &[]),
                ("sync-requirements", &[]),
                ("sync-questions", &[]),
                ("sync-suggestions", &[]),
                ("sync-authored", &[]),
                ("sync-dry-run", &[]),
                ("follow-ups", &[]),
                ("follow-ups-scope", &[]),
                ("follow-ups-kinds", &[]),
                ("follow-ups-severity", &[]),
                ("dismiss", &[]),
                ("dismiss-id", &[]),
                ("dismiss-undo", &[]),
                ("revert", &[]),
                ("revert-generation", &[]),
                ("suggestion-reason", &[]),
                ("base", &[]),
                ("cursor", &[]),
                ("set", &[]),
                ("revert-set", &[]),
                ("no-such-argument", &["tool", "name", "known"]),
                ("bad-generation", &[]),
            ],
        ),
        (
            "trace.md",
            &crate::trace::TEXT,
            &[
                ("and-more", &["named", "count"]),
                ("did-you-mean", &["name"]),
                ("name-one", &["choices"]),
                ("unknown-base", &["base"]),
                ("git-failed", &[]),
                ("base-without-git", &[]),
                ("base-last-sync", &[]),
                ("first-look", &[]),
                ("nothing-uncommitted", &[]),
                ("change-empty", &[]),
                ("change-waits", &["sections"]),
                ("change-committed", &[]),
                ("change-unknown", &[]),
                ("waiting-text", &["what", "commits"]),
                ("waiting-one", &[]),
                ("waiting-several", &["count"]),
                ("waiting-removed", &[]),
                ("no-document-set", &[]),
                ("intent-changed-note", &["place", "files"]),
                ("moved-place", &["place", "was"]),
                ("intent-changed-do", &[]),
                ("intent-changed-both-note", &["place", "files"]),
                ("intent-changed-both-do", &[]),
                ("gave-away-note", &["place", "to", "files"]),
                ("gave-away-do", &[]),
                ("code-changed-note", &["places"]),
                ("code-changed-do", &[]),
                ("code-changed-tests-do", &["tests"]),
                ("code-changed-many-note", &["files"]),
                ("code-changed-one-of-many", &["path", "places"]),
                ("quote-changed-note", &["place"]),
                ("quote-changed-do", &[]),
                ("quote-changed-near-do", &["files", "sentence"]),
                ("gone-requirement", &["id", "name"]),
                ("intent-gone-note", &["place", "files"]),
                ("intent-gone-do", &[]),
                ("intent-gone-changed-note", &["place", "files"]),
                ("intent-gone-changed-do", &[]),
                ("question-gone-note", &["question", "place"]),
                ("question-gone-do", &["id"]),
                ("both-gone-note", &["place", "files"]),
                ("both-gone-do", &[]),
                ("code-gone-note", &["place", "files"]),
                ("code-gone-changed-note", &["place", "files"]),
                ("code-gone-do", &[]),
                ("code-gone-near-do", &["files"]),
                ("code-gone-partly-do", &[]),
                ("test-gone-note", &["place", "tests"]),
                ("test-gone-do", &[]),
                ("failing-test-note", &["place", "tests"]),
                ("failing-test-do", &[]),
                ("broken-link-note", &["target", "places"]),
                ("broken-link-do", &[]),
                ("broken-link-near-do", &["name"]),
                ("broken-link-moved-do", &["name"]),
                ("untested-note", &["place", "files"]),
                ("untested-do", &[]),
                ("bound-changed-note", &["count", "files"]),
                ("bound-changed-both-note", &["count", "files"]),
                ("bound-changed-do", &[]),
                ("bound-gone-note", &["files"]),
                ("bound-gone-do", &[]),
                ("bound-code-gone-note", &["places"]),
                ("bound-code-gone-do", &[]),
                ("bound-code-gone-near-do", &["files"]),
                ("bound-failing-do", &[]),
                ("unlinked-change-note", &["files"]),
                ("unlinked-change-do", &[]),
                ("stated-owner-do", &["section", "path", "component"]),
                ("stated-owner-itself-do", &["section", "path"]),
                ("stated-owners-do", &["sections"]),
                ("unmapped-code-note", &["files"]),
                ("unmapped-code-do", &[]),
                ("unimplemented-note", &["sections"]),
                ("section-and-below", &["section", "count"]),
                ("unimplemented-do", &[]),
                ("unimplemented-near-do", &[]),
                ("took-over-note", &["place", "from"]),
                ("took-over-do", &[]),
                ("took-over-many-do", &[]),
                ("mapping-empty-note", &["paths"]),
                ("mapping-empty-do", &[]),
                ("mapping-empty-near-do", &["paths"]),
                ("lost-component-note", &["component", "paths"]),
                ("lost-component-do", &[]),
                ("lost-component-empty-do", &[]),
                ("unmapped-component-note", &["sections", "paths"]),
                ("unmapped-component-do", &["component", "paths"]),
                ("stated-path-missing-note", &["paths"]),
                ("stated-path-missing-do", &[]),
                ("stated-path-missing-near-do", &["path"]),
                ("unallocated-note", &["entities"]),
                ("unallocated-do", &[]),
                ("dependency-rule-note", &["line", "to", "stated", "rule"]),
                ("dependency-rule-do", &[]),
                ("rejected-note", &["files", "place"]),
                ("rejected-do", &[]),
                ("pending-suggestion-note", &["place"]),
                ("pending-suggestion-do", &["id"]),
                ("pending-suggestion-link-do", &["id"]),
                ("review-intent-note", &[]),
                ("review-intent-do", &[]),
                ("authored-by", &["sections", "first"]),
                ("suggestion-add-message", &["place", "text"]),
                ("suggestion-after-message", &["place", "beside", "text"]),
                ("suggestion-open-message", &["place", "text"]),
                ("suggestion-change-message", &["place", "beside", "text"]),
                ("suggestion-remove-message", &["place", "text"]),
                ("suggestion-add-goes", &["place"]),
                ("suggestion-after-goes", &["place", "beside"]),
                ("suggestion-open-goes", &["place"]),
                ("suggestion-change-goes", &["place", "beside"]),
                ("suggestion-remove-goes", &["place", "beside"]),
                ("suggestion-goes-link", &["goes", "id"]),
                ("suggestion-beside", &["place", "id"]),
                ("suggestion-reason", &["reason"]),
                ("suggestion-add-question", &["place"]),
                ("suggestion-open-question", &["place"]),
                ("suggestion-change-question", &["place"]),
                ("suggestion-remove-question", &["place"]),
                ("suggestion-add-accept", &[]),
                ("suggestion-open-accept", &[]),
                ("suggestion-change-accept", &[]),
                ("suggestion-remove-accept", &[]),
                ("suggestion-reject", &[]),
                ("suggested-instead", &[]),
                ("written-for-review", &[]),
                ("suggested-nothing", &[]),
                ("suggestion-needs-text", &[]),
                ("suggestion-shape", &[]),
                ("suggestion-old-missing", &["place"]),
                ("suggestion-old-near", &["sentence"]),
                ("no-such-suggestion", &["name"]),
                ("no-such-suggestion-repair", &[]),
                ("suggestion-answered", &["id"]),
                ("suggestion-answered-repair", &["place"]),
                ("suggestion-unfit", &["id"]),
                ("suggestion-unfit-repair", &[]),
                ("suggestion-adds-nothing", &["id"]),
                ("because-names-it", &[]),
                ("because-linked-before", &[]),
                ("because-change", &[]),
                ("because-contains", &["name"]),
                ("because-commit", &[]),
                ("because-commits", &["count"]),
                ("because-name", &["word"]),
                ("because-heading", &["word"]),
                ("because-named", &["name"]),
                ("because-titled", &["name"]),
                ("traces-nothing", &["name"]),
                ("traces-nothing-near", &["name", "repair"]),
                ("matches-nothing", &["query"]),
                ("says-nothing-of", &["words"]),
                ("no-text-linked", &["files"]),
                ("no-candidates", &[]),
                ("background-note", &[]),
                ("unread-note", &[]),
                ("no-such-argument", &["name"]),
                ("no-such-key", &["name"]),
                ("not-an-object", &["keys"]),
                ("missing-key", &["key"]),
                ("no-such-document", &["name"]),
                ("unselected-document", &[]),
                ("several-documents", &["name"]),
                ("no-such-section", &["document", "name"]),
                ("several-sections", &["name"]),
                ("quote-missing", &["place"]),
                ("quote-missing-near", &["sentence"]),
                ("quote-missing-repair", &[]),
                ("several-quotes", &["document"]),
                ("entity-as-intent", &["name"]),
                ("entity-as-intent-repair", &[]),
                ("no-such-requirement", &["name"]),
                ("no-such-requirement-repair", &[]),
                ("no-such-link", &["name"]),
                ("nothing-linked", &["place"]),
                ("several-links", &["place"]),
                ("link-lacks-file", &["id", "file"]),
                ("link-lacks-test", &["id", "test"]),
                ("no-such-test", &["path", "name"]),
                ("no-such-test-repair", &[]),
                ("row-not-link", &["name"]),
                ("row-not-link-repair", &[]),
                ("no-such-file", &["name"]),
                ("outside-project", &["name"]),
                ("own-file", &["name"]),
                ("document-as-file", &["name"]),
                ("document-as-file-repair", &[]),
                ("folder-as-file", &["name"]),
                ("folder-as-file-repair", &["name"]),
                ("link-needs-files", &[]),
                ("bad-result", &["name"]),
                ("vouches-for", &["place", "files"]),
                ("adds-to", &["place", "kept"]),
                ("keeps-named-tests", &["place", "path", "tests"]),
                ("paths-gave-way", &["component", "paths"]),
                ("no-such-component", &["name"]),
                ("no-such-component-repair", &[]),
                ("no-such-component-near", &["choices"]),
                ("several-components", &["name"]),
                ("component-needs-paths", &[]),
                ("bad-pattern", &["name", "why"]),
                (
                    "older-edits-do",
                    &["do", "files", "said", "commits", "paths"],
                ),
                (
                    "confirmed-older-edits",
                    &["places", "files", "said", "commits", "paths"],
                ),
                ("confirm-change-left", &["places"]),
                ("confirm-code-gone", &["files"]),
                ("confirm-intent-gone", &["place"]),
                ("confirm-quote-gone", &["place"]),
                ("confirm-rejected", &[]),
                ("authored-needs-section", &["name"]),
                ("authored-own", &["document"]),
                ("bad-severity", &["name"]),
                ("unknown-kind", &["name", "kinds"]),
                ("dismiss-needs-id", &[]),
                ("dismiss-needs-reason", &[]),
                ("already-dismissed", &[]),
                ("nothing-dismissed", &["id"]),
                ("goal-as-follow-up", &[]),
                ("several-follow-ups", &["ids"]),
                ("no-such-follow-up", &["id"]),
                ("no-such-follow-up-near", &["id", "near"]),
            ],
        ),
        (
            "serving-instructions.md",
            &crate::mcp::SERVING,
            &[
                ("initialize", &["policy", "capabilities"]),
                ("initialize-build", &[]),
                ("project-unloadable", &["config", "error"]),
                ("toolsets", &["modes"]),
                ("initialized", &[]),
                ("uninitialized", &[]),
                ("tab", &[]),
                ("writer-build-note", &[]),
                ("graph-write", &[]),
                ("workflow", &[]),
                ("skill-gated", &[]),
                ("reader", &[]),
                ("tab-build-note", &[]),
                ("begin-goals-next", &[]),
                ("begin-goals-description", &[]),
                ("batch-again", &["staged"]),
                ("done-description", &[]),
                ("stage-description", &[]),
                ("stage-waiting", &[]),
                ("done-edits-waiting", &["waiting"]),
                ("done-leave-out", &[]),
                ("done-edits-refused", &["count", "staged", "waiting"]),
                ("done-edits-kept", &["count"]),
                ("done-claims-kept", &[]),
                ("part-unrecorded", &[]),
                ("part-mark", &["count"]),
                ("stage-section-fields", &["known", "unknown"]),
                ("stage-section-goal", &["section", "goals"]),
                ("quote-of-newer-text", &["docs"]),
                ("newer-text-waits", &["sections"]),
                ("release-beside-batch", &["batch"]),
                ("compile-incomplete", &["failed"]),
                ("compile-converged", &[]),
                ("conversation-converged", &[]),
                ("conversation-backlog", &[]),
                ("derived-wait", &["count"]),
                ("compile-waiting", &["count"]),
                ("backlog-left", &["count"]),
                ("batches-note", &[]),
                ("batches-left", &["count"]),
                ("board-compact", &["count"]),
                ("counts-note", &[]),
                ("selection-has-all", &[]),
                ("selection-read", &["count"]),
                ("selection-read-facts", &[]),
                ("took-in", &[]),
                ("also-followed", &["names"]),
                ("also-mentions", &["names"]),
                ("also-stale", &["names"]),
                ("also-diagrams", &["names"]),
                ("also-placed", &["names"]),
                ("also-settled", &["names"]),
                ("also-unasked", &["names"]),
                ("also-filed", &["names"]),
                ("also-reworded", &["names"]),
                ("also-judged", &["names"]),
                ("select-description", &[]),
                ("select-with-generate", &[]),
                ("select-nothing", &[]),
                ("board-cut", &["shown", "count"]),
                ("optional-ready", &["count"]),
                ("generation-ready", &["count"]),
                ("nothing-pending", &[]),
                ("next-batch", &["batch"]),
                ("rest-of-batch", &["batch"]),
                ("rest-of-open-batch", &["batch"]),
                ("session-over", &[]),
                ("open-batch", &["batch"]),
                ("open-batches", &["batches"]),
                ("unread-beside-batch", &["open"]),
                ("batches-held", &["batches"]),
                ("asked-text-read", &["except", "count"]),
                ("asked-text-failed", &["sections"]),
                ("asked-text-open", &["batches"]),
                ("no-batch-ready", &[]),
                ("began-note", &[]),
                ("ledger-nothing-owed", &[]),
                ("ledger-gated", &["begin"]),
                ("ledger-blocked", &[]),
                ("ledger-verification-status", &[]),
                ("ledger-ready", &["begin"]),
                ("ledger-stale", &["count"]),
                ("source-mapping", &[]),
                ("status-next-goals", &[]),
                ("status-next-binding", &[]),
                ("status-next-generation", &[]),
                ("status-next-verification", &[]),
                ("status-next-gated", &[]),
                ("status-next-unasked", &["count"]),
                ("status-next-none", &[]),
                ("released-generate", &[]),
                ("released-compile", &[]),
                ("decompile-none", &[]),
                ("decompile-next", &[]),
                ("init-next", &[]),
                ("benchmark-scored", &[]),
                ("benchmark-begin", &[]),
                ("benchmark-pending", &["count"]),
                ("benchmark-case", &[]),
                ("benchmark-verify", &[]),
                ("benchmark-generate", &[]),
                ("benchmark-conversation", &[]),
                ("benchmark-no-conversation", &[]),
            ],
        ),
        (
            "generation-steps.md",
            &crate::gen::STEPS,
            &[
                ("medium-line-built", &["form", "toolchain", "artifact"]),
                ("medium-line-written", &["form", "toolchain"]),
                ("medium-undecided", &[]),
                ("decide-tree-empty", &[]),
                ("decide-tree-existing", &["files"]),
                ("decide-commands", &["commands"]),
                ("decide-system", &[]),
                ("decide-user", &["statements", "entities", "tree"]),
                ("decide-retry", &["request", "reason"]),
                ("directive-built", &["form", "toolchain", "artifact"]),
                ("directive-written", &["form", "toolchain"]),
                ("directive-written-toolchain", &["toolchain"]),
                ("directive-undecided", &[]),
                (
                    "header",
                    &[
                        "medium",
                        "build_error",
                        "id",
                        "name",
                        "context",
                        "changed",
                        "group",
                        "generated",
                        "commands",
                        "build",
                    ],
                ),
                ("build-broken", &["error", "whose"]),
                ("build-broken-elsewhere", &[]),
                ("build-broken-yours", &["files"]),
                ("header-group", &["group"]),
                ("header-commands-none", &[]),
                ("header-build-none", &[]),
                ("requirement", &["id", "test", "statement", "quote"]),
                (
                    "product-first",
                    &["header", "directive", "parts", "requirements"],
                ),
                (
                    "product-more",
                    &["header", "group", "parts", "requirements", "path", "code"],
                ),
                ("product-format-retry", &["request", "error"]),
                ("owner-retry", &["request", "path", "owner"]),
                (
                    "tests",
                    &["header", "product", "artifact_rule", "requirements", "code"],
                ),
                ("tests-built", &["artifact"]),
                ("tests-default", &[]),
                ("tests-format-retry", &["request", "error"]),
                (
                    "manifest",
                    &[
                        "id",
                        "files",
                        "deliverable",
                        "commands",
                        "build",
                        "entry",
                        "names",
                        "build_rule",
                        "requirements",
                        "tests",
                        "tests_code",
                    ],
                ),
                ("manifest-commands-none", &[]),
                ("manifest-build-none", &[]),
                ("manifest-entry-none", &[]),
                ("manifest-entry", &["path", "content"]),
                ("manifest-names-none", &[]),
                ("manifest-build-required", &["form", "artifact"]),
                ("manifest-build-omit", &[]),
                ("manifest-build-reuse-built", &["artifact"]),
                ("manifest-build-reuse", &[]),
                ("manifest-requirement", &["id", "test"]),
                ("manifest-format-retry", &["request", "error"]),
                ("mismatch-test", &["id", "problem"]),
                ("mismatch-entry", &["entry", "artifact", "missing"]),
                ("mismatch-build", &["form", "artifact"]),
                ("manifest-retry", &["request", "answer", "problems"]),
                (
                    "llm-criteria",
                    &["id", "hash", "statement", "quote", "files"],
                ),
            ],
        ),
        (
            "judge-input.md",
            &crate::verify::JUDGE,
            &[
                (
                    "input",
                    &["criterion", "criteria", "context", "files", "ask"],
                ),
                ("criterion", &["statement"]),
                ("file", &["path", "text"]),
                ("ask-criterion", &[]),
                ("ask-test", &["test"]),
                ("ask-row", &[]),
            ],
        ),
        (
            "decompile-worker.md",
            &crate::decompile::WORKER,
            &[
                ("system", &["contract"]),
                ("scope", &["scope", "path", "lint", "inventory"]),
                ("retry", &["request", "reason"]),
            ],
        ),
        (
            "answer-handling.md",
            &crate::answer::HANDLING,
            &[
                ("heading", &["id", "rule", "severity", "finding"]),
                ("question", &["question"]),
                ("answer", &["answer"]),
                ("subjects", &[]),
                (
                    "subject-quoted",
                    &["id", "statement", "doc", "section", "quote"],
                ),
                ("subject-derived", &["id", "statement", "provenance"]),
                ("subject-criterion", &["id", "criterion"]),
                ("subject-entity", &["id", "name", "definition"]),
                ("subject", &["id"]),
                ("act-question", &["id"]),
                ("act", &["id"]),
            ],
        ),
    ];

    // The whole-file payloads that carry placeholders.
    const FILES: &[(&str, &str, &[&str])] = &[
        (
            "agent-contract.md",
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/session/agent-contract.md.mustache"
            )),
            &["feedback"],
        ),
        (
            "worker-protocol.md",
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/session/worker-protocol.md.mustache"
            )),
            &["target"],
        ),
        (
            "serving-protocol.md",
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/session/serving-protocol.md.mustache"
            )),
            &["target"],
        ),
        (
            "open-batch-protocol.md",
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/session/open-batch-protocol.md.mustache"
            )),
            &["target"],
        ),
        (
            "integration-context.md",
            crate::project_context::INSTRUCTIONS,
            &["root", "context"],
        ),
    ];

    #[test]
    fn every_payload_renders_with_its_placeholders_filled_and_none_left() {
        let check = |what: &str, text: &str, want: &[&str]| {
            assert_eq!(placeholders(text), want, "{} placeholders", what);
            let vars: Vec<(&str, &str)> = want.iter().map(|n| (*n, "value")).collect();
            let filled = fill(text, &vars);
            assert!(
                placeholders(&filled).is_empty(),
                "{} left a placeholder: {}",
                what,
                filled
            );
            assert!(
                !filled.contains("<!-- "),
                "{} carries a section marker",
                what
            );
        };
        for (file, fragments, sections) in TABLE {
            let have: Vec<&str> = fragments.sections().iter().map(|(n, _)| *n).collect();
            let want: Vec<&str> = sections.iter().map(|(n, _)| *n).collect();
            assert_eq!(have, want, "{} sections", file);
            for (name, vars) in sections.iter() {
                let text = fragments.get(name);
                assert!(!text.trim().is_empty(), "{}#{} is empty", file, name);
                check(&format!("{}#{}", file, name), text, vars);
            }
        }
        for (file, text, vars) in FILES {
            check(file, text, vars);
        }
    }

    // Every goal kind, the two human-blocked ones included, has its own gate line.
    #[test]
    fn every_goal_kind_has_a_gate_line() {
        let gates = crate::session::GATES;
        for k in crate::goals::REGISTRY.iter() {
            assert!(
                gates.sections().iter().any(|(n, _)| *n == k.kind()),
                "gates.md has no line for {}",
                k.kind()
            );
            assert_ne!(crate::session::gate_line(k.kind()), gates.get("unknown"));
        }
    }
}

/// Render a prepared template once. Inserted values are never parsed as source.
pub fn render_mustache(template: &str, values: &serde_json::Value) -> Result<String, String> {
    mustache::compile_str(template)
        .map_err(|e| format!("invalid prompt template: {e}"))?
        .render_to_string(values)
        .map_err(|e| format!("cannot render prompt template: {e}"))
}

#[cfg(test)]
#[path = "../prompt_parser.rs"]
mod source_parser;
