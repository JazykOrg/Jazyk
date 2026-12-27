// Shared conversational policy and deferred workflows for every agent transport.
// Mirrors docs/frontends/agent-workflows.md.
use serde_json::{json, Value};
use std::path::Path;

pub const TEMPLATE: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/payloads/goals/prompts/conversation/agent-main.md.mustache"
));
pub const TOOLS: [&str; 2] = ["list_jazyk_skills", "read_jazyk_skill"];

// What a skill-gated chat catalog always lists; each workflow skill's front
// matter lists the rest under `tools`.
// Mirrors docs/frontends/agent-workflows.md#skill-gated-tools.
pub const CORE_TOOLS: [&str; 34] = [
    "trace",
    "sync",
    "follow_ups",
    "dismiss",
    "revert",
    // An agent compiles its own change without reading a skill first.
    // Mirrors docs/compiler/trace.md#compiling-the-change.
    "begin_goals",
    "done",
    "list_views",
    "list_diagram_suppressions",
    "project_context",
    "open_work",
    "read_open_work",
    // Served only where no project exists, as the way to create one.
    "init_project",
    "list_jazyk_skills",
    "read_jazyk_skill",
    "load",
    "expand",
    "unload",
    "graph_status",
    "search",
    "read_section",
    "get_entity",
    "get_view",
    "diagnostics",
    "inspect_input",
    "read_text_file",
    "write_text_file",
    "list_files",
    "search_files",
    "read_document",
    "write_document",
    "list_document_sets",
    "recent_edits",
    "report_feedback",
];

// The tools one workflow skill's front matter lists, or None for an unknown skill.
pub fn skill_tools(name: &str) -> Option<Vec<String>> {
    let skill = SKILLS.iter().find(|s| s.name == name)?;
    let metadata = skill.metadata().ok()?;
    Some(
        metadata["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str().map(str::to_owned))
            .collect(),
    )
}

pub struct Skill {
    pub name: &'static str,
    pub source: &'static str,
    pub body: &'static str,
    pub prepared: &'static str,
}

pub const SKILLS: &[Skill] = &[
    Skill {
        name: "inspect-project",
        source: "docs/compiler/skills/agent/inspect-project.md",
        body: include_str!("../../docs/compiler/skills/agent/inspect-project.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/inspect-project.md"
        )),
    },
    Skill {
        name: "edit-documentation",
        source: "docs/compiler/skills/agent/edit-documentation.md",
        body: include_str!("../../docs/compiler/skills/agent/edit-documentation.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/edit-documentation.md"
        )),
    },
    Skill {
        name: "change-code",
        source: "docs/compiler/skills/agent/change-code.md",
        body: include_str!("../../docs/compiler/skills/agent/change-code.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/change-code.md"
        )),
    },
    Skill {
        name: "compile",
        source: "docs/compiler/skills/agent/compile.md",
        body: include_str!("../../docs/compiler/skills/agent/compile.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/compile.md"
        )),
    },
    Skill {
        name: "generate",
        source: "docs/compiler/skills/agent/generate.md",
        body: include_str!("../../docs/compiler/skills/agent/generate.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/generate.md"
        )),
    },
    Skill {
        name: "bind",
        source: "docs/compiler/skills/agent/bind.md",
        body: include_str!("../../docs/compiler/skills/agent/bind.md"),
        prepared: include_str!(concat!(env!("OUT_DIR"), "/payloads/skills/agent/bind.md")),
    },
    Skill {
        name: "verify",
        source: "docs/compiler/skills/agent/verify.md",
        body: include_str!("../../docs/compiler/skills/agent/verify.md"),
        prepared: include_str!(concat!(env!("OUT_DIR"), "/payloads/skills/agent/verify.md")),
    },
    Skill {
        name: "reverse-compile",
        source: "docs/compiler/skills/agent/reverse-compile.md",
        body: include_str!("../../docs/compiler/skills/agent/reverse-compile.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/reverse-compile.md"
        )),
    },
    Skill {
        name: "execute-task",
        source: "docs/compiler/skills/agent/execute-task.md",
        body: include_str!("../../docs/compiler/skills/agent/execute-task.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/execute-task.md"
        )),
    },
    Skill {
        name: "recover-workflow",
        source: "docs/compiler/skills/agent/recover-workflow.md",
        body: include_str!("../../docs/compiler/skills/agent/recover-workflow.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/recover-workflow.md"
        )),
    },
    Skill {
        name: "publish",
        source: "docs/compiler/skills/agent/publish.md",
        body: include_str!("../../docs/compiler/skills/agent/publish.md"),
        prepared: include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/skills/agent/publish.md"
        )),
    },
];

// One line per set, from the project's configuration, with who owns its documents.
// Mirrors docs/compiler/authority.md#settings.
fn sets_text(workspace: &crate::document_sets::Workspace) -> String {
    if workspace.sets.is_empty() {
        return String::new();
    }
    let list = |patterns: &[String]| {
        let shown: Vec<String> = patterns
            .iter()
            .filter(|p| !p.starts_with('!'))
            .map(|p| format!("`{p}`"))
            .collect();
        let excluded = patterns.iter().filter(|p| p.starts_with('!')).count();
        let mut s = if shown.is_empty() {
            "none".to_string()
        } else {
            shown.join(", ")
        };
        if excluded > 0 {
            s.push_str(&format!(
                " ({excluded} exclusion{})",
                if excluded == 1 { "" } else { "s" }
            ));
        }
        s
    };
    let mut lines = vec!["Document sets:".to_string(), String::new()];
    for set in &workspace.sets {
        let mut line = format!(
            "- `{}` ({}): docs {}",
            set.id,
            set.name.trim(),
            list(&set.docs)
        );
        if !set.roots.is_empty() {
            line.push_str(&format!(", roots {}", list(&set.roots)));
        }
        // A set that selects nothing takes every source file.
        // Mirrors docs/compiler/trace.md#the-change.
        line.push_str(&format!(
            ", source {}",
            if set.source.is_empty() {
                "every code file".to_string()
            } else {
                list(&set.source)
            }
        ));
        let authority = workspace.authority(set);
        let (human, others) = authority.split();
        let others: Vec<String> = others.into_iter().map(String::from).collect();
        match (human, others.is_empty()) {
            (false, true) => {}
            (false, false) => line.push_str(&format!("; a person owns {}", list(&others))),
            (true, true) => line.push_str("; a person owns the documents"),
            (true, false) => line.push_str(&format!(
                "; a person owns the documents except {}",
                list(&others)
            )),
        }
        lines.push(line);
    }
    lines.join("\n")
}

// Both AGENTS.md and MCP initialize call this renderer with the same root.
pub fn render(root: &Path) -> Result<String, String> {
    let workspace = crate::document_sets::Workspace::load(root).map_err(|e| e.1)?;
    let person = workspace
        .sets
        .iter()
        .any(|set| workspace.authority(set).any_human());
    let context = json!({"sets": sets_text(&workspace), "person": person});
    crate::payload::render_mustache(TEMPLATE, &context)
}

fn tool_payload() -> Value {
    serde_json::from_str(include_str!(
        "../../docs/compiler/goals/prompts/conversation/agent-skill-tools.json"
    ))
    .expect("valid embedded workflow skill tool definitions")
}

impl Skill {
    pub(crate) fn content(&self) -> &str {
        if self.name == "bind" {
            static CONTENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            CONTENT.get_or_init(|| {
                format!(
                    "{}\n\n{}",
                    self.prepared.trim_end(),
                    crate::bind::contract()
                )
            })
        } else {
            self.prepared
        }
    }

    fn metadata(&self) -> Result<Value, String> {
        let (mut metadata, _) = crate::agent_context::front_matter(self.body)
            .ok_or_else(|| format!("invalid built-in skill front matter: {}", self.source))?;
        if metadata["name"] != self.name
            || !["description", "requiredCapabilities", "cost"]
                .iter()
                .all(|key| metadata[*key].as_str().is_some_and(|s| !s.is_empty()))
        {
            return Err(format!("invalid built-in skill metadata: {}", self.source));
        }
        metadata["source"] = json!(self.source);
        Ok(metadata)
    }
}

pub fn catalog() -> Result<Value, String> {
    let skills = SKILLS
        .iter()
        .map(Skill::metadata)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"skills":skills,"note":tool_payload()["note"]}))
}

pub fn read(name: &str) -> Result<Value, String> {
    let skill = SKILLS.iter().find(|s| s.name == name).ok_or_else(|| {
        format!(
            "unknown Jazyk skill `{name}`; one of {}",
            SKILLS.iter().map(|s| s.name).collect::<Vec<_>>().join(", ")
        )
    })?;
    let mut reply = skill.metadata()?;
    reply["body"] = json!(skill.content());
    reply["contentHash"] = json!(crate::model::hash_hex(skill.content()));
    Ok(reply)
}

pub(crate) fn bind_reference() -> Value {
    let skill = SKILLS.iter().find(|s| s.name == "bind").unwrap();
    json!({
        "name": skill.name,
        "contentHash": crate::model::hash_hex(skill.content()),
        "fetch": {"name": "read_jazyk_skill", "arguments": {"name": skill.name}},
    })
}

pub fn tools() -> Vec<Value> {
    let mut tools = tool_payload()["tools"]
        .as_array()
        .expect("embedded tool list")
        .clone();
    tools[1]["inputSchema"]["properties"]["name"]["enum"] =
        json!(SKILLS.iter().map(|s| s.name).collect::<Vec<_>>());
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mirrors docs/compiler/authority.md#settings.
    #[test]
    fn the_policy_says_who_owns_the_documents() {
        let dir = std::env::temp_dir().join(format!("jazyk-policy-{}", crate::sys::process_id()));
        crate::vfs::create_dir_all(dir.join(".jazyk")).unwrap();
        let policy = |settings: &str| {
            let config = format!(
                "version = 1\n\n[[sets]]\nid = \"app\"\nname = \"App\"\ndocs = [\"docs/**/*.md\"]\nsource = [\"src/**\"]\n{settings}"
            );
            crate::vfs::write(dir.join(".jazyk/jazyk.toml"), config).unwrap();
            let text = render(&dir).unwrap();
            assert!(!text.contains("\n\n\n"), "{text}");
            text
        };
        let line = "- `app` (App): docs `docs/**/*.md`, source `src/**`";
        let agents = policy("");
        assert!(agents.contains(&format!("{line}\n")), "{agents}");
        assert!(!agents.contains("A person owns"), "{agents}");
        let people = policy("authority = \"human\"\n");
        assert!(
            people.contains(&format!("{line}; a person owns the documents\n")),
            "{people}"
        );
        assert!(people.contains("A person owns some documents"), "{people}");
        let paths = |owner: &str| {
            format!("\n[[sets.authority_paths]]\npaths = [\"docs/product/**\"]\nauthority = \"{owner}\"\n")
        };
        let whole =
            "version = 1\n\n[[sets]]\nid = \"app\"\nname = \"App\"\ndocs = [\"docs/**/*.md\"]\n";
        crate::vfs::write(dir.join(".jazyk/jazyk.toml"), whole).unwrap();
        let text = render(&dir).unwrap();
        assert!(
            text.contains("- `app` (App): docs `docs/**/*.md`, source every code file\n"),
            "{text}"
        );
        let mixed = policy(&paths("human"));
        assert!(
            mixed.contains(&format!("{line}; a person owns `docs/product/**`\n")),
            "{mixed}"
        );
        let mixed = policy(&format!("authority = \"human\"\n{}", paths("agent")));
        assert!(
            mixed.contains(&format!(
                "{line}; a person owns the documents except `docs/product/**`\n"
            )),
            "{mixed}"
        );
        crate::vfs::remove_dir_all(dir).ok();
    }

    #[test]
    fn catalog_and_exact_bodies_are_self_contained_and_resolve_every_route() {
        let names = SKILLS
            .iter()
            .map(|s| s.name)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(names.len(), SKILLS.len());
        for skill in SKILLS {
            let reply = read(skill.name).unwrap();
            assert_eq!(reply["body"], skill.content());
            assert!(crate::agent_context::front_matter(skill.body)
                .unwrap()
                .1
                .starts_with("# "));
            assert!(TEMPLATE.contains(&format!("`{}`", skill.name)));
            for token in skill.body.split('`').skip(1).step_by(2) {
                if token.contains('-')
                    && !token.contains(' ')
                    && !token.contains('/')
                    && !token.contains('*')
                {
                    assert!(
                        names.contains(token),
                        "unresolved skill reference `{token}` in {}",
                        skill.name
                    );
                }
            }
        }
        assert!(read("../../secret")
            .unwrap_err()
            .contains("unknown Jazyk skill"));
        assert!(TEMPLATE.contains("{{{sets}}}"));
        assert_eq!(
            catalog().unwrap()["skills"].as_array().unwrap().len(),
            SKILLS.len()
        );
        assert!(TEMPLATE.contains("Never invent requirements"));
        assert!(TEMPLATE.contains("A docs edit does not authorize"));
    }
}
