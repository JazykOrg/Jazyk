// What an agent could not decide, left where a person finds it.
// Mirrors docs/compiler/trace.md#questions-in-sync.
use super::authority::record;
use super::items::{fold, Anchor};
use super::resolve::Reject;
use super::sync::{needed, only};
use super::world::{Refusal, World};
use crate::model::{Diagnostic, DiagnosticPrompt};
use crate::store::{Commit, Op, Store};
use serde_json::Value;

// The rule of a question. Mirrors docs/compiler/model/diagnostic.md#rules-catalog.
pub const RULE: &str = "question";

impl World {
    // Take the open questions and suggestions along with the sections they are about.
    // Whether one moved. Mirrors docs/compiler/trace.md#questions-in-sync.
    pub fn follow_questions(&self) -> Result<bool, Refusal> {
        let mut any = false;
        for view in &self.sets {
            let moved: Vec<Op> = view
                .asked
                .iter()
                .filter_map(|(id, was)| {
                    let mut now = view.store.graph.diagnostics.get(id)?.clone();
                    now.follow(|doc, section| self.moved_section(doc, section));
                    let stays = now.subjects == was.subjects && now.prompt == was.prompt;
                    (!stays).then(|| Op::RestoreNode {
                        id: id.clone(),
                        node: serde_json::to_value(now).ok(),
                        redirect: None,
                        placements: Vec::new(),
                    })
                })
                .collect();
            if moved.is_empty() {
                continue;
            }
            let commit = Commit {
                all_or_nothing: true,
                ..Commit::store("chat-graph-edit").without_docs()
            };
            let report = Store::load(view.out()).apply(moved, &commit.open());
            if !report.skipped.is_empty() {
                return Err(Refusal::new("not-recorded", report.skipped.join("; ")));
            }
            any = true;
        }
        Ok(any)
    }

    // File one question. The answer is the set and the id it has there, which the same
    // question about the same place keeps.
    pub fn question(&self, item: &Value, dry: bool) -> Result<(usize, String), Reject> {
        only(item, &["intent", "question", "reason"])?;
        let found = self.find_intent(needed(item, "intent")?, None)?;
        let question = fold(needed(item, "question")?);
        let subject = match &found.anchor {
            // The section of a suggestion is in no document yet.
            Anchor::Text { doc, .. } if found.suggestion.is_some() => doc.clone(),
            anchor => anchor.label(),
        };
        let reason = item["reason"].as_str().map(str::trim);
        let diagnostic = Diagnostic {
            rule: RULE.into(),
            severity: "info".into(),
            subjects: vec![subject.clone()],
            message: question.clone(),
            reasoning: reason.filter(|r| !r.is_empty()).map(str::to_string),
            lifecycle: "open".into(),
            triage: None,
            prompt: Some(DiagnosticPrompt {
                question: question.clone(),
                options: Vec::new(),
                freeform: true,
            }),
            answer: None,
            goal: None,
            created: None,
            updated: None,
        };
        let same = |d: &Diagnostic| {
            d.rule == RULE
                && d.lifecycle == "open"
                && d.subjects.first() == Some(&subject)
                && d.message == question
        };
        // Two branches that ask different things about one section write different files.
        let key = format!("{RULE}\n{subject}\n{question}");
        let new =
            |taken: &dyn Fn(&str) -> bool| crate::ids::unique(&format!("diag:{RULE}"), &key, taken);
        if dry {
            return Ok((found.set, new(&|_| false)));
        }
        let store = &self.sets[found.set].store;
        let id = new(&|id| store.graph.diagnostics.contains_key(id));
        let store = record(self.sets[found.set].out(), id, diagnostic).map_err(Reject::new)?;
        let mut held = store.graph.diagnostics.iter().filter(|(_, d)| same(d));
        match held.next() {
            Some((id, _)) => Ok((found.set, id.clone())),
            None => Err(Reject::new("the question was not recorded".into())),
        }
    }
}
