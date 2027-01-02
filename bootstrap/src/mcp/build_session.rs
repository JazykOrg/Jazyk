// The session of a build that works one graph batch. The batch opens by itself, and the tools
// are the same from the first answer to the last, so the agent has nothing to set up.
// Mirrors docs/frontends/mcp.md#the-open-batch-of-a-build.
use super::*;

// What ends such a batch, beside the tools of its goals.
const ENDS: [&str; 3] = ["done", "abandon_goals", "unstage"];

impl McpServer {
    // Whether this session only does graph work that a build gave it. A batch of ledger goals has
    // a serving of another mode.
    pub(super) fn works_for_a_build(&self) -> bool {
        self.bridge.packaged
            && self.bridge.only.is_some()
            && self.bridge.build_token.is_some()
            && self.modes.iter().any(|mode| mode == "compile")
    }

    // Leaves the tools of its batch on the list.
    pub(super) fn keep_to_a_build(&self, list: &mut Value) {
        let Some(tools) = self.tools_for_a_build() else {
            return;
        };
        if let Some(listed) = list["tools"].as_array_mut() {
            listed.retain(|tool| tools.contains(tool["name"].as_str().unwrap_or_default()));
        }
    }

    // The entry that names the goals is gone after the commit, so the kinds are kept once they
    // are known.
    fn tools_for_a_build(&self) -> Option<BTreeSet<&'static str>> {
        if !self.works_for_a_build() {
            return None;
        }
        let kinds = match self.build_kinds.get() {
            Some(kinds) => kinds,
            None => {
                let given = self.registered_goals()?;
                let kinds = given
                    .iter()
                    .filter_map(|id| crate::goals::parse_goal_id(id));
                let kinds = kinds.map(|(kind, _)| kind.to_string()).collect();
                self.build_kinds.get_or_init(|| kinds)
            }
        };
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let mut tools = BTreeSet::from_iter(toolset_for_kinds(&kinds));
        tools.remove(crate::tools::SPEND_TOOL);
        tools.extend(ENDS);
        Some(tools)
    }

    // Opens its batch unless it is open or done. The answer when it does not open.
    pub(crate) fn open_for_a_build(&self) -> Option<Result<Value, (i64, String)>> {
        let over = self.finished.lock().unwrap().is_some() || self.cancelled();
        if !self.works_for_a_build() || over || self.holds_batch() {
            return None;
        }
        let begin = json!({"name": "begin_goals", "arguments": {}});
        let reply = self.handle("tools/call", &begin);
        (!self.holds_batch()).then_some(reply)
    }

    // What a call is answered before its tool runs: that the batch did not open, or, for an agent
    // that opens it all the same, that it is open.
    pub(super) fn ahead_of_a_build_call(
        &self,
        params: &Value,
    ) -> Option<Result<Value, (i64, String)>> {
        match params["name"].as_str() {
            // What an agent says about jazyk needs no batch.
            Some("report_feedback") => None,
            Some("begin_goals") if self.works_for_a_build() => {
                let open = self.open.lock().unwrap();
                open.as_ref()
                    .map(|o| Ok(text_result(o.open_already(), false)))
            }
            _ => self.open_for_a_build(),
        }
    }

    // Claude Code saves a long reply to a file and shows its start, unless the tool says that the
    // work needs all of it. The session of a build has no tool that reads such a file.
    // Mirrors docs/frontends/mcp.md#long-replies.
    pub(super) fn keep_long_replies(&self, list: &mut Value) {
        let every = self.works_for_a_build();
        for tool in list["tools"].as_array_mut().into_iter().flatten() {
            let name = tool["name"].as_str().unwrap_or_default();
            if every || name.starts_with("begin_") || matches!(name, "done" | "load" | "expand") {
                let most = crate::limits::LONG_REPLY_CHARS;
                tool["_meta"] = json!({"anthropic/maxResultSizeChars": most});
            }
        }
    }
}

impl OpenBatch {
    // The reply that opens a batch whose contract is the session prompt.
    pub(super) fn acknowledged(&self, note: &str) -> Value {
        let goals: Vec<&String> = self.goals.iter().map(|goal| &goal.id).collect();
        json!({"batch": self.id, "goals": goals, "note": note})
    }

    fn open_already(&self) -> Value {
        let staged = self.session.staged.len().to_string();
        self.acknowledged(&SERVING.fill("batch-again", &[("staged", &staged)]))
    }
}
