// docs/compiler/tools.schema.yaml against what a serving lists and answers.
use super::follow_ups::refused;
use super::graph_edits::{call, fixture};
use super::lifecycle::{links_edits, noted, served, LINKS, TALK};
use super::*;

struct Schemas {
    tools: Value,
    graph: Value,
}

impl Schemas {
    fn load() -> Schemas {
        let read = |text: &str| serde_norway::from_str(text).unwrap();
        Schemas {
            tools: read(include_str!("../../../../docs/compiler/tools.schema.yaml")),
            graph: read(include_str!("../../../../docs/compiler/graph.schema.yaml")),
        }
    }

    // The definition a reference names, and the file it stands in.
    fn resolve<'a>(&'a self, reference: &str, from: &'a Value) -> (&'a Value, &'a Value) {
        let (file, name) = reference.split_once("#/definitions/").unwrap();
        let file = match file {
            "" => from,
            _ => &self.graph,
        };
        (&file["definitions"][name], file)
    }

    // The fields and the required ones of a request, items and references followed.
    fn fields(&self, v: &Value, at: &str, out: &mut BTreeSet<String>) {
        if let Some(reference) = v["$ref"].as_str() {
            return self.fields(self.resolve(reference, &self.tools).0, at, out);
        }
        for (name, field) in v["properties"].as_object().into_iter().flatten() {
            let required = v["required"].as_array();
            let needed = required.is_some_and(|r| r.contains(&json!(name)));
            let at = format!("{at}.{name}{}", if needed { "!" } else { "" });
            self.fields(field, &at, out);
            out.insert(at);
        }
        if v["items"].is_object() {
            self.fields(&v["items"], at, out);
        }
    }

    // How a reply differs from the definition of this name.
    fn differences(&self, reply: &Value, name: &str) -> Vec<String> {
        let shape = &self.tools["definitions"][name];
        assert!(shape.is_object(), "no definition {name}");
        self.differs(reply, shape, &self.tools, name)
    }

    fn differs(&self, v: &Value, shape: &Value, file: &Value, at: &str) -> Vec<String> {
        if let Some(reference) = shape["$ref"].as_str() {
            let (shape, file) = self.resolve(reference, file);
            return self.differs(v, shape, file, at);
        }
        let kind = match v {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(n) if n.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        let kinds = match &shape["type"] {
            Value::Array(kinds) => kinds.clone(),
            Value::Null => Vec::new(),
            kind => vec![kind.clone()],
        };
        let fits = |k: &Value| k == kind || (k == "number" && kind == "integer");
        if !kinds.is_empty() && !kinds.iter().any(fits) {
            return vec![format!("{at} is {kind}")];
        }
        let mut out = Vec::new();
        for name in shape["required"].as_array().into_iter().flatten() {
            if v.get(name.as_str().unwrap()).is_none() {
                out.push(format!("{at} lacks {name}"));
            }
        }
        for (name, field) in v.as_object().into_iter().flatten() {
            let at = format!("{at}.{name}");
            match (&shape["properties"][name], &shape["additionalProperties"]) {
                (Value::Null, Value::Bool(false)) => out.push(format!("{at} is not documented")),
                (Value::Null, Value::Object(_)) => {
                    let each = &shape["additionalProperties"];
                    out.extend(self.differs(field, each, file, &at));
                }
                (Value::Null, _) => {}
                (known, _) => out.extend(self.differs(field, known, file, &at)),
            }
        }
        for item in v.as_array().into_iter().flatten() {
            out.extend(self.differs(item, &shape["items"], file, &format!("{at}[]")));
        }
        for alternatives in ["anyOf", "oneOf"] {
            let all = shape[alternatives].as_array().into_iter().flatten();
            let each = all.map(|shape| self.differs(v, shape, file, at));
            out.extend(each.min_by_key(Vec::len).unwrap_or_default());
        }
        out
    }
}

// Every request of the loop tools and of the batch tools, down to the fields of its items.
#[test]
fn the_tools_of_a_conversation_match_their_documented_requests() {
    let schemas = Schemas::load();
    let listed = |server: &McpServer, tool: &str| {
        let list = server.handle("tools/list", &json!({})).unwrap();
        let mut tools = list["tools"].as_array().unwrap().iter();
        tools.find(|t| t["name"] == tool).unwrap().clone()
    };
    let fields = |shape: &Value| {
        let mut out = BTreeSet::new();
        schemas.fields(shape, "", &mut out);
        assert!(!out.is_empty());
        out
    };
    let (dir, _, server) = fixture("loop-schema");
    for (tool, definition) in [
        ("trace", "traceRequest"),
        ("sync", "syncRequest"),
        ("follow_ups", "followUpsRequest"),
        ("dismiss", "dismissRequest"),
        ("revert", "revertRequest"),
    ] {
        let have = fields(&listed(&server, tool)["inputSchema"]);
        let want = fields(&schemas.tools["definitions"][definition]);
        assert_eq!(have, want, "{tool}");
    }
    crate::vfs::remove_dir_all(dir).unwrap();

    let (dir, _, server) = served("batch-schema", &[("docs/links.md", LINKS)], &TALK);
    // Which set, batch, or lease a call means is not said for each tool.
    let which = [".setId", ".batch", ".workId", ".ownerToken", ".epoch"];
    let which = BTreeSet::from(which.map(String::from));
    for (tool, definition) in [
        ("release_work", "releaseWork"),
        ("goals", "goalsRequest"),
        ("begin_goals", "beginGoals"),
        ("stage", "stage"),
        ("done", "done"),
    ] {
        let have = fields(&listed(&server, tool)["inputSchema"]);
        let want = fields(&schemas.tools["definitions"][definition]);
        assert_eq!(&have - &which, &want - &which, "{tool}");
    }
    crate::vfs::remove_dir_all(dir).unwrap();
}

// What the batch tools answer, to an agent in a conversation and to a worker.
#[test]
fn the_replies_of_the_batch_tools_match_their_documented_shapes() {
    let schemas = Schemas::load();
    let docs = [
        ("docs/links.md", LINKS),
        ("docs/more.md", "# More\n\nA Page holds text.\n"),
    ];
    for (tag, modes) in [
        ("reply-talk", &TALK[..]),
        ("reply-worker", &["compile"][..]),
    ] {
        let (dir, _, server) = served(tag, &docs, modes);
        let ask = |tool: &str, arguments: Value, definition: &str| {
            let v = call(&server, tool, arguments);
            let differences = schemas.differences(&v, definition);
            assert!(differences.is_empty(), "{tag} {tool}: {differences:?}\n{v}");
            v
        };
        let talk = tag == "reply-talk";
        if talk {
            let select = json!({"stage": "compile", "select": ["docs/links.md", "docs/more.md"]});
            ask("release_work", select, "releaseWorkResponse");
        }
        ask("goals", json!({}), "goalsResponse");
        ask("goals", json!({"full": true}), "goalsResponse");
        ask("begin_goals", json!({}), "beginGoalsResponse");
        ask("goals", json!({}), "goalsResponse");
        for queries in [
            json!({"queries": ["Link", "Page"]}),
            json!({"query": "Link"}),
        ] {
            ask("search", queries, "searchResponse");
        }
        ask("stage", json!({"edits": links_edits()}), "stageResponse");
        let v = refused(&server, "done", json!({"summary": "read"}));
        let staged = schemas.differences(&v["staged"], "stageResponse");
        assert!(staged.is_empty(), "{staged:?}\n{v}");
        // The entity arrives, the other one is left out, and the next batch opens.
        let link = noted("Link", "A Link opens a page.");
        let text = "What the section states is recorded.";
        let goals = call(&server, "goals", json!({"full": true}))["goals"].clone();
        let mine = goals.as_array().unwrap().iter().filter(|g| {
            let you = g["openBy"]
                .as_array()
                .is_some_and(|by| by.contains(&json!("you")));
            you && g["target"].as_str().unwrap().contains("links.md")
        });
        let claims: Vec<Value> = mine
            .map(|g| json!({"goal": g["id"], "justification": text}))
            .collect();
        let last = json!({"summary": "read", "edits": [link], "goals": claims, "leaveOut": true, "beginNext": true, "checkpoint": true});
        ask("done", last, "doneResponse");
        crate::vfs::remove_dir_all(dir).unwrap();
    }
}
