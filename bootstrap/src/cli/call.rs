// One tool of the MCP server from a shell, for an agent in a folder that no server serves.
// Mirrors docs/frontends/cli.md#jazyk-call.
use super::trace::{parse_args, read_args, refused, say};
use super::{resolve, Options};
use crate::document_sets::Workspace;
use crate::mcp::{BridgeFlags, McpServer, UNKNOWN_TOOL};
use crate::open_work::{self, Record};
use crate::project::Project;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

// The program that opened a batch, as the record of the batch names it.
const CLIENT: &str = "jazyk call";

// What a call came to: the text of its reply, and whether the tool refused it.
type Said = (String, bool);

// A serving of one call. It knows where the batches of its sets are kept.
struct Serving {
    server: McpServer,
    sets: Vec<(String, PathBuf)>,
}

impl Serving {
    fn of(opts: &Options) -> Serving {
        let (project, _, out) = resolve(&[], opts);
        Serving::at(project, out, opts.set.is_some())
    }

    fn at(mut project: Project, mut out: PathBuf, one: bool) -> Serving {
        let mut sets: Vec<(String, PathBuf)> = Vec::new();
        if let (false, Ok(workspace)) = (one, Workspace::load(&project.root)) {
            for set in &workspace.sets {
                if let Ok(project) = workspace.resolve(Some(&set.id)) {
                    sets.push((set.id.clone(), project.out));
                }
            }
            project = workspace.files_project();
            out = project.root.join(".jazyk");
        } else if let Some(id) = &project.set_id {
            sets.push((id.clone(), out.clone()));
        }
        let modes = crate::mcp::ALL.iter().map(|m| m.to_string()).collect();
        let bridge = BridgeFlags {
            all_tools: true,
            ..BridgeFlags::default()
        };
        let server = McpServer::without_transcript(project, out, modes, false, bridge);
        Serving {
            server: server.named(CLIENT),
            sets,
        }
    }

    // The reply of one tool. An error is a call that no tool answers.
    fn call(&self, tool: &str, args: Value) -> Result<Said, String> {
        let params = json!({"name": tool, "arguments": args});
        let reply = self.server.handle("tools/call", &params);
        let reply = reply.map_err(|(_, message)| match message.starts_with(UNKNOWN_TOOL) {
            true => format!("{message}; `jazyk call --list` names them"),
            false => message,
        })?;
        let text = reply["content"][0]["text"].as_str().unwrap_or_default();
        Ok((text.to_string(), reply["isError"] == true))
    }

    // A call on the batch that `work` names.
    fn call_on(
        &self,
        work: &str,
        tool: &str,
        mut args: Map<String, Value>,
    ) -> Result<Said, String> {
        let (set, record) = self.held(work)?;
        let id = &record.receipt.id;
        match record.state.as_str() {
            "open" => {}
            // The same answer, for an agent that did not see the first one.
            "committed" if tool == "done" => {
                let result = serde_json::to_string_pretty(&record.result);
                return Ok((result.unwrap_or_default(), false));
            }
            state => return Err(format!("batch `{id}` is closed: {state}")),
        }
        if record.identity["clientName"] != CLIENT {
            return Err(format!(
                "another program opened batch `{id}`; once its lease ran out, take it over: \
                 jazyk call adopt_open_work '{{\"id\": \"{id}\", \"expectedEpoch\": {}, \"reason\": \"...\"}}'",
                record.receipt.epoch
            ));
        }
        if tool == "begin_goals" && args.keys().any(|key| key != "full") {
            return Err(
                "begin_goals with --work takes no selection: it prints the opening of that \
                 batch again; leave --work out to open another one"
                    .into(),
            );
        }
        let several = self.sets.len() > 1;
        let mut back = json!({"workId": id, "ownerToken": record.receipt.owner});
        if several {
            back["setId"] = json!(set);
        }
        let (text, refused) = self.call("begin_goals", back)?;
        if refused {
            return Ok((text, true));
        }
        if tool == "begin_goals" {
            args.insert("batch".into(), json!(record.batch));
        }
        if several && self.takes_set(tool) {
            args.entry("setId").or_insert(json!(set));
        }
        self.call(tool, Value::Object(args))
    }

    // The batch whose ID begins with `work`, and the set it belongs to.
    fn held(&self, work: &str) -> Result<(&str, Record), String> {
        let mut found: Vec<(&str, &Path, String)> = Vec::new();
        for (set, out) in &self.sets {
            let ids = open_work::ids(out)?.into_iter();
            let ids = ids.filter(|id| !work.is_empty() && id.starts_with(work));
            found.extend(ids.map(|id| (set.as_str(), out.as_path(), id)));
        }
        match found.as_slice() {
            [(set, out, id)] => Ok((set, open_work::read(out, id)?)),
            [] => Err(format!(
                "no batch is called `{work}`; `jazyk call open_work` lists the open ones"
            )),
            several => {
                let ids: Vec<&str> = several.iter().map(|(_, _, id)| id.as_str()).collect();
                Err(format!("`{work}` is the start of {}", ids.join(", ")))
            }
        }
    }

    fn tools(&self) -> Vec<Value> {
        let listed = self.server.handle("tools/list", &json!({})).ok();
        let mut tools = listed
            .and_then(|list| list["tools"].as_array().cloned())
            .unwrap_or_default();
        tools.sort_by_key(|tool| tool["name"].as_str().unwrap_or_default().to_string());
        tools
    }

    fn takes_set(&self, tool: &str) -> bool {
        let tools = self.tools();
        let tool = tools.iter().find(|t| t["name"] == tool);
        tool.is_some_and(|t| !t["inputSchema"]["properties"]["setId"].is_null())
    }
}

// The arguments of a call, from the command line or from a file.
fn arguments(typed: Option<&String>, opts: &Options) -> Result<Map<String, Value>, String> {
    let file = match (typed, &opts.input) {
        (Some(_), Some(_)) => {
            return Err("the arguments stand in the call or in --input, not in both".into())
        }
        (Some(typed), None) if typed == "-" => Some("-"),
        (_, file) => file.as_deref(),
    };
    if let Some(file) = file {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        return read_args(&cwd, file);
    }
    typed.map_or(Ok(Map::new()), |typed| {
        parse_args(typed).map_err(|e| {
            format!("the arguments are one JSON object, e.g. '{{\"query\": \"refund\"}}': {e}")
        })
    })
}

// A reply in a shell: its fields, and after them each text of several lines as it is.
fn shown(text: &str) -> String {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(text) else {
        return format!("{}\n", text.trim_end());
    };
    // `--work` stands for the receipt of a batch.
    let opened = (fields.get("ownerToken")).and_then(|_| fields.get("workId")?.as_str());
    let opened = opened.map(|id| id.chars().take(SHORT).collect::<String>());
    let long = |v: &Value| v.as_str().is_some_and(|t| t.trim_end().contains('\n'));
    let (mut short, mut texts) = (Map::new(), String::new());
    for (name, value) in &fields {
        if long(value) {
            let text = value.as_str().unwrap_or_default().trim_end();
            texts.push_str(&format!("\n{name}:\n{text}\n"));
        } else if !["ownerToken", "epoch"].contains(&name.as_str()) {
            short.insert(name.clone(), value.clone());
        }
    }
    let mut out = match short.is_empty() && !texts.is_empty() {
        true => texts.trim_start().to_string(),
        false => {
            let short = serde_json::to_string_pretty(&short).unwrap_or_default();
            format!("{short}\n{texts}")
        }
    };
    if let Some(id) = opened {
        out.push_str(&format!(
            "\nthis batch stays open: name it in every later call, e.g.\n  \
             jazyk call done --work {id} --input -\n"
        ));
    }
    out
}

// Of a batch's ID, as much as tells it from the others.
const SHORT: usize = 10;

// One line per tool, or all of one tool.
fn listed(tools: &[Value], one: Option<&String>) -> Option<String> {
    let text = |tool: &Value, key: &str| tool[key].as_str().unwrap_or_default().to_string();
    if let Some(name) = one {
        let tool = tools.iter().find(|tool| tool["name"] == name.as_str())?;
        let schema = serde_json::to_string_pretty(&tool["inputSchema"]).unwrap_or_default();
        let about = text(tool, "description");
        return Some(format!("{name}: {about}\n\narguments:\n{schema}\n"));
    }
    let width = tools.iter().map(|tool| text(tool, "name").len()).max();
    let width = width.unwrap_or(0);
    let lines = tools.iter().map(|tool| {
        let about = text(tool, "description");
        let line = about.lines().next().unwrap_or_default();
        let sentence = line.find(". ").map_or(line, |end| &line[..end + 1]);
        let (name, sentence) = (text(tool, "name"), crate::llm::truncate(sentence, 100));
        format!("{name:<width$}  {sentence}\n")
    });
    Some(lines.collect())
}

pub fn run_call(words: &[String], opts: &Options) -> i32 {
    let wrong = |message: String| {
        let error = json!({"error": {"rule": "bad-argument", "message": message}});
        refused(&error, opts, 2)
    };
    let serving = Serving::of(opts);
    let tool = words.first();
    if opts.list {
        let tools = serving.tools();
        let Some(text) = listed(&tools, tool) else {
            let name = tool.map_or("", String::as_str);
            return wrong(format!(
                "unknown tool `{name}`; `jazyk call --list` names them"
            ));
        };
        match (opts.json, tool) {
            (false, _) => print!("{text}"),
            (true, None) => say(&json!(tools)),
            (true, Some(name)) => say(tools
                .iter()
                .find(|t| t["name"] == name.as_str())
                .unwrap_or(&Value::Null)),
        }
        return 0;
    }
    let Some(tool) = tool else {
        return wrong("name a tool; `jazyk call --list` names them".into());
    };
    let said = arguments(words.get(1), opts).and_then(|args| match &opts.work {
        Some(work) => serving.call_on(work, tool, args),
        None => serving.call(tool, Value::Object(args)),
    });
    serving.server.finish();
    match said {
        Ok((text, refused)) => {
            match opts.json {
                true => println!("{text}"),
                false => print!("{}", shown(&text)),
            }
            i32::from(refused)
        }
        Err(message) => wrong(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A project whose sets have one document each, and the folder it goes away with.
    struct Folder(PathBuf);

    impl Folder {
        fn new(tag: &str, sets: &[&str]) -> Folder {
            let name = format!("jazyk-call-{tag}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join(".jazyk")).unwrap();
            let mut config = String::from("version = 1\n");
            for set in sets {
                config.push_str(&format!(
                    "\n[[sets]]\nid = \"ds_{set}\"\nname = \"{set}\"\ndocs = [\"{set}/*.md\"]\n"
                ));
                std::fs::create_dir_all(dir.join(set)).unwrap();
                std::fs::write(dir.join(set).join("a.md"), "# A\n\nFor readers.\n").unwrap();
            }
            std::fs::write(dir.join(".jazyk/jazyk.toml"), config).unwrap();
            Folder(dir)
        }

        // Each call of the command is a process of its own.
        fn serving(&self) -> Serving {
            let project = Project::load(&self.0);
            let out = project.out.clone();
            Serving::at(project, out, false)
        }

        fn out(&self, set: &str) -> PathBuf {
            self.0.join(".jazyk").join(set)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn read(said: Result<Said, String>) -> Value {
        let (text, refused) = said.unwrap();
        assert!(!refused, "{text}");
        serde_json::from_str(&text).unwrap()
    }

    fn fields(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn covered(set: &str) -> Map<String, Value> {
        fields(
            json!({"summary": "read it", "edits": [{"section": format!("{set}/a.md#/a"),
            "coverage": "non-normative", "note": "\"For readers.\" names the audience alone.",
            "justification": "It states nothing."}]}),
        )
    }

    #[test]
    fn a_batch_goes_on_in_the_next_call() {
        let folder = Folder::new("goes-on", &["docs"]);
        let opened = read(folder.serving().call("begin_goals", json!({})));
        let id = opened["workId"].as_str().unwrap();
        let start = &id[..SHORT];
        // A write of one call is there in the next one.
        let args =
            fields(json!({"section": "docs/a.md#/a", "state": "non-normative", "note": "x"}));
        read(folder.serving().call_on(start, "set_coverage", args));
        let again = read(folder.serving().call_on(start, "begin_goals", Map::new()));
        assert_eq!(again["batch"], opened["batch"], "{again}");
        assert!(
            again["note"].as_str().unwrap().contains("1 staged"),
            "{again}"
        );
        let wrong = folder.serving();
        let wrong = wrong.call_on(start, "begin_goals", fields(json!({"select": ["change"]})));
        assert!(wrong.unwrap_err().contains("takes no selection"));

        let done = read(folder.serving().call_on(start, "done", covered("docs")));
        assert_eq!(done["committed"], true, "{done}");
        assert!(crate::control::leases(&folder.out("ds_docs")).is_empty());
        // An agent that did not see the answer asks once more.
        let twice = read(folder.serving().call_on(start, "done", covered("docs")));
        assert_eq!(twice["generation"], done["generation"], "{twice}");
        let closed = folder.serving().call_on(start, "graph_status", Map::new());
        assert!(closed.unwrap_err().contains("is closed: committed"));
    }

    #[test]
    fn a_batch_says_which_set_a_call_is_about() {
        let folder = Folder::new("sets", &["guide", "book"]);
        let begin = |set: &str| read(folder.serving().call("begin_goals", json!({"setId": set})));
        let (guide, book) = (begin("ds_guide"), begin("ds_book"));
        let id = |opened: &Value| opened["workId"].as_str().unwrap().to_string();
        let missing = folder
            .serving()
            .call("done", Value::Object(covered("book")));
        assert!(missing.unwrap().1);
        let done = read(
            folder
                .serving()
                .call_on(&id(&book), "done", covered("book")),
        );
        assert_eq!(done["committed"], true, "{done}");
        let both = folder
            .serving()
            .call_on("w-", "done", Map::new())
            .unwrap_err();
        assert!(
            both.contains(&id(&guide)) && both.contains(&id(&book)),
            "{both}"
        );
        for none in ["w-none", ""] {
            let none = folder.serving().call_on(none, "done", Map::new());
            assert!(none.unwrap_err().contains("no batch is called"));
        }
    }

    // Another program can still work on its batch, so a call takes it over in the open.
    #[test]
    fn a_batch_of_another_program_is_adopted_first() {
        let folder = Folder::new("adopted", &["docs"]);
        let project = Workspace::load(&folder.0).unwrap().files_project();
        let out = project.out.clone();
        let other = McpServer::new(project, out, vec!["compile".into(), "chat".into()], false);
        let params = json!({"name": "begin_goals", "arguments": {}});
        let reply = other.handle("tools/call", &params).unwrap();
        let text = reply["content"][0]["text"].as_str().unwrap();
        let opened: Value = serde_json::from_str(text).unwrap();
        let id = opened["workId"].as_str().unwrap();
        let why = folder
            .serving()
            .call_on(id, "done", covered("docs"))
            .unwrap_err();
        assert!(why.contains("jazyk call adopt_open_work"), "{why}");
        drop(other);

        let out = folder.out("ds_docs");
        let mut record = open_work::read(&out, id).unwrap();
        let sequence = record.sequence;
        record.expires_at = 0;
        open_work::save(&out, &mut record, Some(sequence)).unwrap();
        let args = json!({"id": id, "expectedEpoch": 1, "reason": "its program ended"});
        read(folder.serving().call("adopt_open_work", args));
        let done = read(folder.serving().call_on(id, "done", covered("docs")));
        assert_eq!(done["committed"], true, "{done}");
        assert!(crate::control::leases(&out).is_empty());
    }

    #[test]
    fn a_reply_reads_as_fields_and_then_text() {
        let reply = json!({"batch": "b1-1", "instructions": "Read it.\nWrite it down.\n",
            "workId": "w-797d336e0b58369b", "ownerToken": "secret", "epoch": 1});
        let text = shown(&reply.to_string());
        assert!(text.contains("\"batch\": \"b1-1\""), "{text}");
        assert!(
            text.contains("\n}\n\ninstructions:\nRead it.\nWrite it down.\n"),
            "{text}"
        );
        assert!(
            text.ends_with("\n  jazyk call done --work w-797d336e --input -\n"),
            "{text}"
        );
        assert!(
            !text.contains("secret") && !text.contains("epoch"),
            "{text}"
        );
        // A reply on an open batch does not say again how to go on.
        let reply = json!({"ok": true, "workId": "w-797d336e0b58369b"});
        assert!(!shown(&reply.to_string()).contains("stays open"));
        assert_eq!(
            shown(&json!({"text": "One.\nTwo."}).to_string()),
            "text:\nOne.\nTwo.\n"
        );
        assert_eq!(shown("plain"), "plain\n");
    }

    #[test]
    fn arguments_come_from_one_place() {
        let none = Options::default();
        let typed = |text: &str| arguments(Some(&text.to_string()), &none);
        assert_eq!(arguments(None, &none), Ok(Map::new()));
        assert_eq!(
            typed("{\"a\": \"\\ud83d\\ude00\"}"),
            Ok(fields(json!({"a": "\u{1f600}"})))
        );
        // What an agent types is not always JSON.
        assert_eq!(
            typed("{select: [change]}"),
            Ok(fields(json!({"select": ["change"]})))
        );
        let wrong = typed("docs/a.md").unwrap_err();
        assert!(
            wrong.contains("one JSON object, e.g. '{\"query\""),
            "{wrong}"
        );
        let both = Options {
            input: Some("a.json".into()),
            ..Options::default()
        };
        assert!(arguments(Some(&"{}".to_string()), &both).is_err());
    }

    #[test]
    fn every_tool_is_listed_with_its_arguments() {
        let folder = Folder::new("listed", &["docs"]);
        let tools = folder.serving().tools();
        let all = listed(&tools, None).unwrap();
        for name in [
            "begin_goals",
            "done",
            "trace",
            "update_requirement",
            "write_document",
        ] {
            assert!(
                all.lines()
                    .any(|line| line.starts_with(&format!("{name} "))),
                "{name}"
            );
        }
        assert!(all.lines().all(|line| line.chars().count() < 140), "{all}");
        let one = listed(&tools, Some(&"begin_goals".to_string())).unwrap();
        assert!(one.starts_with("begin_goals: Open changed text"), "{one}");
        assert!(one.contains("\"select\""), "{one}");
        assert!(listed(&tools, Some(&"begin".to_string())).is_none());
    }
}
