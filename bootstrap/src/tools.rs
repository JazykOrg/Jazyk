use crate::vfs::VPathExt;
// The tool registry: the graph's only interface for models. One registry, served
// in-process to the turn harness and over stdio as the MCP server.
// Mirrors docs/compiler/tools.md.
use crate::context::LoadedSet;
use crate::model::*;
use crate::session::{SkillLoad, SkillState};
use crate::store::{Op, Store};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

mod anchors_coverage;
mod args;
mod catalog;
mod claims;
mod diagnostics;
mod entities;
mod files;
mod guard;
mod ledger;
mod open;
mod read;
mod requirements;
mod scope;
mod sections;
mod session;
mod suggested_edits;
#[cfg(test)]
mod tests;
mod views;

use self::args::*;
use self::catalog::*;
use self::open::Quoted;
use self::scope::each_once;

pub(crate) use self::args::{call_args, normalize_args};
pub use self::catalog::{
    catalog, toolset, toolset_for_kinds, ToolDef, BIND_TOOLS, CHAT_TOOLS, FEEDBACK_LIMIT,
    FEEDBACK_TOOL, FILE_TOOLS, GEN_TOOLS, GOAL_TOOLS, GRAPH_WRITE_TOOLS, PAIR_SETTLE_TOOL,
    PAIR_VERDICTS, READ_TOOLS, REVIEW_RULES, SPEND_TOOL, VERIFY_TOOLS, VIEW_TOOLS,
};
pub(crate) use self::catalog::{
    done_parameters, for_conversation, prompt_schema, read_only, staged_edits,
};
pub(crate) use self::files::{edit_match_error, literal_edit};
pub use self::scope::{harness_owned_rule, GoalOutcome, GoalScope, WorkScope};
pub(crate) use self::sections::{is_section, section_writes, SectionWrite, SECTION_FIELDS};
pub use self::session::{opened_package, CallMemory, ToolSession};

// A rejection: names the violated rule and how to repair the call, because the caller is a
// model that will read it and try again.
#[derive(Debug)]
pub struct ToolError {
    pub rule: String,
    pub message: String,
}

impl ToolError {
    pub fn new(rule: &str, message: String) -> ToolError {
        ToolError {
            rule: rule.to_string(),
            message,
        }
    }
    pub fn to_value(&self) -> Value {
        json!({"error": {"rule": self.rule, "message": self.message}})
    }

    // One refusal for everything a call got wrong, so one repair answers it. The first
    // problem gives the rule. Mirrors docs/compiler/sessions.md#commit.
    pub fn joined(problems: Vec<ToolError>) -> ToolError {
        let mut told: Vec<ToolError> = Vec::new();
        for problem in problems {
            if !told.iter().any(|known| known.message == problem.message) {
                told.push(problem);
            }
        }
        if told.len() == 1 {
            return told.remove(0);
        }
        let shown = told.iter().take(crate::limits::PROBLEMS_IN_REFUSAL);
        let shown = shown.enumerate();
        let mut lines: Vec<String> = shown
            .map(|(index, problem)| format!("({}) {}", index + 1, problem.message.trim()))
            .collect();
        let more = told.len() - lines.len();
        if more > 0 {
            lines.push(format!("And {more} more."));
        }
        let rule = told.first().map_or("", |first| first.rule.as_str());
        let message = format!("{} problems. {}", told.len(), lines.join(" "));
        ToolError::new(rule, message)
    }

    // The refusal of a call with these problems, when there are any.
    pub fn all(problems: Vec<ToolError>) -> Result<(), ToolError> {
        match problems.is_empty() {
            true => Ok(()),
            false => Err(ToolError::joined(problems)),
        }
    }
}
