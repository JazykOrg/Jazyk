// One prompt turn: its request, and what its answer says the turn used. The protocol's own
// answer type drops the usage an agent reports, so this request keeps the answer as it came.
// Mirrors docs/frontends/acp.md#what-a-session-used.
use serde::{Deserialize, Serialize};
use serde_json::Value;

const METHOD: &str = "session/prompt";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRequest {
    pub session_id: String,
    pub prompt: Vec<agent_client_protocol::schema::v1::ContentBlock>,
}

impl TurnRequest {
    pub fn new(session: &str, text: String) -> TurnRequest {
        TurnRequest {
            session_id: session.to_string(),
            prompt: vec![text.into()],
        }
    }
}

impl agent_client_protocol::JsonRpcMessage for TurnRequest {
    fn matches_method(method: &str) -> bool {
        method == METHOD
    }
    fn method(&self) -> &str {
        METHOD
    }
    fn to_untyped_message(
        &self,
    ) -> Result<agent_client_protocol::UntypedMessage, agent_client_protocol::Error> {
        agent_client_protocol::UntypedMessage::new(self.method(), self)
    }
    fn parse_message(
        method: &str,
        params: &impl Serialize,
    ) -> Result<Self, agent_client_protocol::Error> {
        if !Self::matches_method(method) {
            return Err(agent_client_protocol::Error::method_not_found());
        }
        agent_client_protocol::util::json_cast_params(params)
    }
}

impl agent_client_protocol::JsonRpcRequest for TurnRequest {
    type Response = Value;
}

// What a turn used. Without a figure the spend is unknown, which is not the same as free.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Used {
    pub tokens: Option<u64>,
    // The part of them that came from the prompt cache.
    pub cached: u64,
    pub model: Option<String>,
}

impl Used {
    pub fn of(answer: &Value) -> Used {
        let usage = &answer["usage"];
        let parts = [
            "inputTokens",
            "outputTokens",
            "cachedReadTokens",
            "cachedWriteTokens",
        ];
        let sum: u64 = parts.iter().filter_map(|key| usage[*key].as_u64()).sum();
        // A turn that was cancelled before its first result reports zeros.
        let tokens = usage["totalTokens"].as_u64().unwrap_or(sum);
        let rows = answer["_meta"]["quota"]["model_usage"].as_array();
        let most = rows.into_iter().flatten().max_by_key(|row| spent(row));
        Used {
            tokens: Some(tokens).filter(|n| *n > 0),
            cached: usage["cachedReadTokens"].as_u64().unwrap_or(0),
            model: most.and_then(|row| row["model"].as_str()).map(String::from),
        }
    }

    // The turns of one session together. The last one that names a model names it.
    pub fn add(&mut self, turn: Used) {
        if let Some(tokens) = turn.tokens {
            *self.tokens.get_or_insert(0) += tokens;
        }
        self.cached += turn.cached;
        self.model = turn.model.or(self.model.take());
    }

    // E.g. `claude-opus-5-5, 438k tokens, 360k of them cached`.
    pub fn line(&self) -> String {
        let tokens = match self.tokens {
            Some(tokens) => format!("{} tokens", crate::costs::short(tokens)),
            None => "tokens unknown".to_string(),
        };
        let cached = (self.cached > 0)
            .then(|| format!("{} of them cached", crate::costs::short(self.cached)));
        let parts = [self.model.clone(), Some(tokens), cached];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

// The tokens of one `model_usage` row. Its `token_count` is a number or the parts.
fn spent(row: &Value) -> u64 {
    let count = &row["token_count"];
    let total = count.as_u64().or_else(|| count["totalTokens"].as_u64());
    total.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // The answer of claude-agent-acp 0.99.0 to a prompt whose turn called a small model too.
    fn answer() -> Value {
        json!({
            "stopReason": "end_turn",
            "usage": {"inputTokens": 120, "outputTokens": 8_300, "cachedReadTokens": 360_000,
                "cachedWriteTokens": 70_000, "totalTokens": 438_420},
            "_meta": {"quota": {
                "token_count": {"totalTokens": 438_420},
                "model_usage": [
                    {"model": "claude-haiku-5-5", "token_count": {"totalTokens": 900}},
                    {"model": "claude-opus-5-5", "token_count": {"totalTokens": 438_420}},
                ],
            }},
        })
    }

    #[test]
    fn an_answer_says_what_its_turn_used() {
        let used = Used::of(&answer());
        assert_eq!(used.tokens, Some(438_420));
        assert_eq!(used.cached, 360_000);
        assert_eq!(used.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(
            used.line(),
            "claude-opus-5-5, 438k tokens, 360k of them cached"
        );
    }

    #[test]
    fn without_a_total_the_parts_add_up() {
        let mut answer = answer();
        answer["usage"]["totalTokens"].take();
        assert_eq!(Used::of(&answer).tokens, Some(438_420));
    }

    // Nothing and zeros both say that nobody knows.
    #[test]
    fn a_turn_without_a_figure_is_unknown() {
        for usage in [
            Value::Null,
            json!({"totalTokens": 0, "inputTokens": 0, "outputTokens": 0}),
        ] {
            let used = Used::of(&json!({"stopReason": "cancelled", "usage": usage}));
            assert_eq!(used, Used::default());
            assert_eq!(used.line(), "tokens unknown");
        }
    }

    #[test]
    fn the_turns_of_a_session_add_up() {
        let mut session = Used::default();
        session.add(Used::of(&answer()));
        session.add(Used::default());
        session.add(Used {
            tokens: Some(1_580),
            cached: 1_000,
            model: None,
        });
        assert_eq!(session.tokens, Some(440_000));
        assert_eq!(session.cached, 361_000);
        assert_eq!(session.model.as_deref(), Some("claude-opus-5-5"));
    }
}
