use super::*;

// A value that says nothing: an empty or blank string, or a list or an object whose
// every member says nothing. Numbers and booleans always say something.
pub(super) fn hollow(v: &Value) -> Option<Value> {
    match v {
        Value::Null => None,
        Value::String(s) => (!s.trim().is_empty()).then(|| v.clone()),
        Value::Array(a) => {
            let kept: Vec<Value> = a.iter().filter_map(hollow).collect();
            (!kept.is_empty()).then(|| Value::Array(kept))
        }
        Value::Object(o) => {
            let mut kept: serde_json::Map<String, Value> = o
                .iter()
                .filter_map(|(k, x)| hollow(x).map(|x| (k.clone(), x)))
                .collect();
            meant(o, &mut kept);
            (!kept.is_empty()).then(|| Value::Object(kept))
        }
        _ => Some(v.clone()),
    }
}

fn empty_list(v: &Value) -> bool {
    v.as_array().is_some_and(Vec::is_empty)
}

// The empty values that an object means. An edit whose new text is empty takes the old
// one out, and a change of `edges` to an empty list takes them off.
// Mirrors docs/compiler/tools.md#validation-and-errors.
fn meant(given: &serde_json::Map<String, Value>, kept: &mut serde_json::Map<String, Value>) {
    if kept.contains_key("old_text") && given.get("new_text").is_some_and(Value::is_string) {
        kept.entry("new_text").or_insert_with(|| json!(""));
    }
    if kept.get("field").is_some_and(|f| f == "edges") && given.get("value").is_some_and(empty_list)
    {
        kept.insert("value".into(), json!([]));
    }
}

// The arguments with every empty value removed, at any depth. A top-level `null`
// stays: some tools read it as "remove" (update_diagnostic's prompt). A transition
// that names no state (`from` and `to` both empty) is a filled-in blank and goes too.
// Mirrors docs/compiler/tools.md#validation-and-errors.
pub(crate) fn normalize_args(args: &Value) -> Value {
    let Value::Object(o) = args else {
        return args.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, v) in o {
        if v.is_null() {
            out.insert(k.clone(), Value::Null);
        } else if let Some(v) = hollow(v) {
            out.insert(k.clone(), v);
        }
    }
    if let Some(t) = out.get("transition") {
        if t.get("from").is_none() && t.get("to").is_none() {
            out.remove("transition");
        }
    }
    meant(o, &mut out);
    Value::Object(out)
}

// The arguments of a call as its tool reads them: filler gone, the tool's own field
// names, and the values kept that are literal data or meant as empty.
// Mirrors docs/compiler/tools.md#validation-and-errors.
pub(crate) fn call_args(name: &str, supplied: &Value) -> Value {
    let mut args = normalize_args(supplied);
    own_names(name, &mut args);
    // Literal file data and supplied guards must not disappear as filler.
    // In particular, blank old_text must never become a full overwrite.
    if name == "write_text_file" {
        for key in ["content", "old_text", "expectedHash"] {
            if let Some(value) = supplied.get(key) {
                args[key] = value.clone();
            }
        }
    }
    // An explicitly empty diagram collection is a replacement, not an unfilled
    // model argument. Keep it so human and model edits can clear the definition.
    if matches!(name, "upsert_view" | "update_view") {
        for key in [
            "members",
            "collapse",
            "exclude",
            "excluded",
            "labels",
            "notes",
            "groups",
            "fragments",
            "links",
        ] {
            if key == "members"
                && ["add_members", "remove_members"]
                    .iter()
                    .any(|key| args.get(*key).is_some())
            {
                continue;
            }
            if supplied.get(key).is_some_and(empty_list) {
                args[key] = json!([]);
            }
        }
    }
    // An empty `edges` list is the new list, unless the call leaves another field empty
    // too. A model that fills in every field leaves several.
    if matches!(name, "update_requirement" | "revise_requirement")
        && supplied.get("edges").is_some_and(empty_list)
    {
        let filled = |key: &String| key == "edges" || args.get(key).is_some_and(|v| !v.is_null());
        if supplied.as_object().is_some_and(|o| o.keys().all(filled)) {
            args["edges"] = json!([]);
        }
    }
    args
}

// The fields that go by another name in the reply or the entry an agent copies from, as
// (tool, the other name, the tool's own). Mirrors docs/compiler/tools.md#validation-and-errors.
const OTHER_NAMES: [(&str, &str, &str); 3] = [
    ("place_anchor", "anchor", "id"),
    ("orphan_anchor", "anchor", "id"),
    ("set_coverage", "coverage", "state"),
];

pub(super) fn own_names(tool: &str, args: &mut Value) {
    let Some(fields) = args.as_object_mut() else {
        return;
    };
    for (_, other, own) in OTHER_NAMES.iter().filter(|(of, _, _)| *of == tool) {
        if let Some(value) = fields.remove(*other) {
            fields.entry(*own).or_insert(value);
        }
    }
}

// A fact that arrives with its quote and a derivation or a decision keeps the quote: the
// one provenance of a stated fact is the sentence that states it. The other is dropped and
// the reply says so. Mirrors docs/compiler/tools.md#validation-and-errors.
pub(super) fn prefer_quote(name: &str, args: &mut Value) -> Option<String> {
    let quoted = match name {
        "upsert_entity" => args.get("mention").is_some(),
        "upsert_requirement" | "upsert_criterion" => {
            args.get("quote").is_some() && args.get("section").is_some()
        }
        _ => false,
    };
    if !quoted {
        return None;
    }
    let args = args.as_object_mut()?;
    let beside = [("provenance", "a derivation"), ("decision", "a decision")];
    let given = beside.map(|(field, origin)| args.remove(field).map(|_| (field, origin)));
    let (field, origin) = given.into_iter().flatten().next()?;
    let what = if name == "upsert_entity" {
        "the mention"
    } else {
        "section and quote"
    };
    Some(format!(
        include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/tools-args/provenance-dropped-the-call-carried-and-a-0cc94.md"
        )),
        what, origin, field
    ))
}

// A statement is free-form; the only shape gate is that it says something.
pub(super) fn statement_present(statement: &str) -> Result<(), ToolError> {
    if statement.trim().is_empty() {
        return Err(ToolError::new(
            "bad-args",
            "statement is empty; state the one obligation the sentence carries".into(),
        ));
    }
    Ok(())
}

// Parse the edges argument of a requirement call: directional, typed from the catalog,
// cardinality one of the four forms. `entities` restricts the ends when given.
pub(super) fn parse_edges(
    session: &ToolSession,
    arr: &[Value],
    entities: Option<&[String]>,
) -> Result<Vec<ReqEdge>, ToolError> {
    let mut edges = Vec::new();
    for e in arr {
        // Empty means absent (docs/compiler/tools.md#validation-and-errors): an
        // all-empty item is a filled-in blank, not an edge.
        if !ToolSession::present(e) {
            continue;
        }
        let raw_a = e["a"].as_str().unwrap_or_default();
        let raw_b = e["b"].as_str().unwrap_or_default();
        // In a conversational edit an end the requirement does not list joins the list,
        // so the end itself has to be an entity's id or name.
        let end = |raw: &str| -> Result<String, ToolError> {
            if session.open() {
                return session.entity_ref(raw);
            }
            Ok(session
                .canon_entity_id(raw)
                .unwrap_or_else(|| raw.to_string()))
        };
        if session.open() && (raw_a.trim().is_empty() || raw_b.trim().is_empty()) {
            return Err(ToolError::new(
                "bad-edge",
                "an edge names two entities, a and b".into(),
            ));
        }
        let (a, b) = (end(raw_a)?, end(raw_b)?);
        if let Some(listed) = entities.filter(|_| !session.open()) {
            if !listed.contains(&a) || !listed.contains(&b) {
                return Err(ToolError::new(
                    "bad-edge",
                    format!(
                        "edge {}~{} may only tie entities the requirement itself references",
                        a, b
                    ),
                ));
            }
        }
        let t = e["type"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(t) = &t {
            if !REL_TYPES.contains(&t.as_str()) {
                return Err(ToolError::new(
                    "bad-edge",
                    format!(
                        "unknown relationship type `{}`; one of: {}",
                        t,
                        REL_TYPES.join(", ")
                    ),
                ));
            }
        }
        let cardinality = e["cardinality"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(c) = &cardinality {
            if !crate::model::is_cardinality(c) {
                return Err(ToolError::new(
                    "bad-cardinality",
                    format!(
                        "unknown cardinality `{}`; a multiplicity: *, a count (1, 4), or a range (0..1, 1..*, 2..3)",
                        c
                    ),
                ));
            }
        }
        if a == b {
            return Err(ToolError::new(
                "bad-edge",
                format!(
                    "edge {}~{} ties an entity to itself; a and b are distinct",
                    a, b
                ),
            ));
        }
        // Edges are directional: the same pair in the other direction, or under
        // another type, is another edge. The same (a, b, type) again is the same one.
        if edges
            .iter()
            .any(|x: &ReqEdge| x.a == a && x.b == b && x.rel_type == t)
        {
            continue;
        }
        edges.push(ReqEdge {
            a,
            b,
            rel_type: t,
            cardinality,
        });
    }
    Ok(edges)
}

// The membership rule of a view kind: what its members are.
// Mirrors docs/compiler/model/view.md#kinds.
pub(super) fn member_rule(kind: &str) -> &'static str {
    match kind {
        "class" | "object" | "package" | "component" | "deployment" => "entities",
        "composite" | "state" => "one entity",
        "timing" => "one entity then requirements",
        _ => "requirements",
    }
}

// Names that look like syntax rather than a concept. Rejected without an explaining note.
pub(super) fn junk_name(name: &str) -> Option<&'static str> {
    let n = name.trim();
    let lower = n.to_lowercase();
    if n.starts_with('-') {
        return Some("looks like a CLI flag");
    }
    if n.contains('/') || n.contains('\\') {
        return Some("looks like a file path");
    }
    for ext in [".md", ".rs", ".yaml", ".yml", ".toml", ".json", ".html"] {
        if lower.ends_with(ext) {
            return Some("looks like a file name");
        }
    }
    if n.contains('`') || n.contains('#') {
        return Some("contains markup");
    }
    // A single camelCase token is a code identifier: an operation or accessor named in
    // the docs. Operations are requirement detail, never entities.
    if !n.contains(' ')
        && n.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && n.chars().any(|c| c.is_ascii_uppercase())
    {
        return Some("looks like a code identifier (an operation or function); operations belong in the requirement statement, not the entity list");
    }
    const MD_TERMS: [&str; 12] = [
        "heading",
        "headings",
        "code block",
        "code blocks",
        "blockquote",
        "blockquotes",
        "list item",
        "list items",
        "markdown",
        "table",
        "link",
        "bullet",
    ];
    if MD_TERMS.contains(&lower.as_str()) {
        return Some("is a markdown construct, not a domain concept");
    }
    for article in ["the ", "a ", "an "] {
        if lower.starts_with(article) {
            return Some("starts with an article; name the concept itself");
        }
    }
    if n.len() > 60 {
        return Some("too long for a concept name");
    }
    if n.is_empty() {
        return Some("empty");
    }
    None
}

impl ToolSession {
    // Parse a transition argument: the subject resolves, is among the requirement's
    // entities, and the two states are named. Mirrors docs/compiler/model/requirement.md#transition.
    pub(super) fn parse_transition(
        &self,
        v: &Value,
        entities: &[String],
    ) -> Result<Transition, ToolError> {
        if !v.is_object() {
            return Err(ToolError::new(
                "bad-transition",
                "transition is {subject, from, to, trigger?, guard?}".into(),
            ));
        }
        let raw = v["subject"].as_str().unwrap_or_default().trim();
        if raw.is_empty() {
            return Err(ToolError::new(
                "bad-transition",
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-args/transition-subject-is-empty-name-the-subject-50f4d.md"
                ))
                .into(),
            ));
        }
        let subject = self.entity_ref(raw).map_err(|e| {
            ToolError::new("unknown-id", format!("transition subject: {}", e.message))
        })?;
        if !entities.contains(&subject) && !self.open() {
            return Err(ToolError::new(
                "bad-transition",
                format!(
                    "transition subject {} is not among the requirement's entities ({}); list it there",
                    subject,
                    entities.join(", ")
                ),
            ));
        }
        let state = |k: &str| -> Result<String, ToolError> {
            v[k].as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    let coach = if k == "from" {
                        include_str!(concat!(
                            env!("OUT_DIR"),
                            "/payloads/goals/prompts/inline/tools-args/name-the-state-the-documents-place-the-59849.md"
                        ))
                    } else {
                        ""
                    };
                    ToolError::new(
                        "bad-transition",
                        format!("transition.{} names a state; it is empty.{}", k, coach),
                    )
                })
        };
        let opt = |k: &str| {
            v[k].as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        Ok(Transition {
            subject,
            from: state("from")?,
            to: state("to")?,
            trigger: opt("trigger"),
            guard: opt("guard"),
        })
    }

    // Parse an attributes argument: named, unique by name, each with a located quote
    // provenance or the call's own. Mirrors docs/compiler/graph.md#validation-gates.
    pub(super) fn parse_attributes(
        &self,
        v: &Value,
        default: Option<&Provenance>,
    ) -> Result<Vec<Attribute>, ToolError> {
        let Some(arr) = v.as_array() else {
            return Err(ToolError::new(
                "bad-attribute",
                "attributes is a list of {name, type?, value?, provenance?: {section, quote}}"
                    .into(),
            ));
        };
        let mut out: Vec<Attribute> = Vec::new();
        for a in arr {
            // Empty means absent (docs/compiler/tools.md#validation-and-errors): an
            // all-empty item is a filled-in blank, not an attribute.
            if !Self::present(a) {
                continue;
            }
            let name = a["name"].as_str().unwrap_or_default().trim().to_string();
            if name.is_empty() {
                return Err(ToolError::new(
                    "bad-attribute",
                    "an attribute needs a name".into(),
                ));
            }
            if out.iter().any(|x| x.name == name) {
                return Err(ToolError::new(
                    "bad-attribute",
                    format!(
                        "attribute `{}` is listed twice; attributes are unique by name",
                        name
                    ),
                ));
            }
            let opt = |k: &str| {
                a[k].as_str()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            };
            // A hollow provenance object counts as absent: the attribute falls
            // back to the call's own quote, as the schema promises.
            let provenance = if Self::present(&a["provenance"]) {
                let section = a["provenance"]["section"].as_str().unwrap_or_default();
                let quote = a["provenance"]["quote"].as_str().unwrap_or_default();
                let (doc, sec) = self.resolve_section(section)?;
                match self.quoted(doc, sec, quote)? {
                    Quoted::Found(source) => Provenance::Quote(source),
                    Quoted::Missing(source) => Provenance::unquoted(Vec::new(), &source),
                }
            } else {
                match default {
                    Some(own) => own.clone(),
                    None => {
                        return Err(ToolError::new(
                            "bad-attribute",
                            format!(
                                include_str!(concat!(
                                    env!("OUT_DIR"),
                                    "/payloads/goals/prompts/inline/tools-args/attribute-needs-a-provenance-section-quote-the-d0871.md"
                                )),
                                name
                            ),
                        ))
                    }
                }
            };
            out.push(Attribute {
                name,
                r#type: opt("type"),
                value: opt("value"),
                provenance,
            });
        }
        Ok(out)
    }

    // An optional argument that is empty counts as absent: a model that fills every
    // schema field with "" / [] / {} makes the same call as one that omits them.
    // Mirrors docs/compiler/tools.md#validation-and-errors.
    pub(super) fn present(v: &Value) -> bool {
        match v {
            Value::Null => false,
            Value::String(s) => !s.trim().is_empty(),
            Value::Array(a) => a.iter().any(Self::present),
            Value::Object(o) => o.values().any(Self::present),
            _ => true,
        }
    }

    // An update names a field to change. One that names none would commit nothing, answer
    // `updated`, and raise the generation. A list that is still empty after the arguments
    // were normalized is meant, so it counts.
    // Mirrors docs/compiler/tools.md#write-tools.
    pub(super) fn names_a_field(
        args: &Value,
        fields: &[&str],
        repair: &str,
    ) -> Result<(), ToolError> {
        let given = |field: &&str| {
            let value = &args[*field];
            value.is_array() || (Self::present(value) && *value != json!(false))
        };
        if fields.iter().any(given) {
            return Ok(());
        }
        Err(ToolError::new("bad-args", repair.into()))
    }

    // In a conversation the decision of a person has an argument of its own.
    // Mirrors docs/compiler/tools.md#a-decision-no-document-states.
    pub(super) fn takes_derivations(&self, provenance: &Value) -> Result<(), ToolError> {
        let derived = provenance["derived"].is_object() && !provenance["decree"].is_object();
        if derived || self.scope.serving != "chat" {
            return Ok(());
        }
        Err(ToolError::new(
            "bad-provenance",
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/tools-args/a-decision-goes-beside-the-statement.md"
            ))
            .trim()
            .into(),
        ))
    }

    // Parse a provenance argument a session may stage: a derivation naming live nodes
    // with its reasoning. A decree is refused: only a human path stages one.
    pub(super) fn parse_derived(&self, v: &Value) -> Result<Provenance, ToolError> {
        self.takes_derivations(v)?;
        if v["decree"].is_object() {
            return Err(ToolError::new(
                "bad-provenance",
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-args/a-session-never-stages-a-decree-pass-fb2c8.md"
                ))
                .into(),
            ));
        }
        let d = &v["derived"];
        if !d.is_object() {
            return Err(ToolError::new(
                "bad-provenance",
                "provenance is {derived: {from: [ids], reasoning}}".into(),
            ));
        }
        let mut from: Vec<String> = Vec::new();
        for raw in Self::str_list(d, "from") {
            let Some(id) = self.node_ref(&raw) else {
                // A section reference is no node: the fact it states is quoted.
                // Mirrors docs/compiler/model.md#provenance.
                if raw.contains('#') {
                    return Err(ToolError::new(
                        "unknown-id",
                        format!(
                            "provenance.derived.from names `{}`, a section, and from names graph nodes (ent:, req:, view: ids); a fact the section states enters as mention {{section, quote}} with a body sentence, and a heading is no body sentence",
                            raw
                        ),
                    ));
                }
                return Err(ToolError::new(
                    "unknown-id",
                    format!(
                        "provenance.derived.from names `{}`, which is no node of the graph; from lists the nodes the fact follows from (ent:, req:, view: ids)",
                        raw
                    ),
                ));
            };
            if !from.contains(&id) {
                from.push(id);
            }
        }
        if from.is_empty() {
            return Err(ToolError::new(
                "bad-provenance",
                "provenance.derived.from names at least one live node".into(),
            ));
        }
        let reasoning = d["reasoning"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string();
        if reasoning.is_empty() {
            return Err(ToolError::new(
                "bad-provenance",
                "provenance.derived.reasoning says why the fact holds".into(),
            ));
        }
        Ok(Provenance::Derived { from, reasoning })
    }

    pub(super) fn str_arg(args: &Value, key: &str) -> Result<String, ToolError> {
        args[key]
            .as_str()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                ToolError::new(
                    "bad-args",
                    format!("missing required string argument `{}`", key),
                )
            })
    }

    pub(super) fn opt_str(args: &Value, key: &str) -> Option<String> {
        args[key]
            .as_str()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
    }

    // The owner recorded for tasks a batch adds: its binding, generation, or
    // verification goals. Other batches and scopes add the author's tasks.
    // Mirrors docs/consumers/gen.md#session-tasks-are-swept-when-unused.
    pub(super) fn task_owner(&self) -> Option<String> {
        let goals: Vec<&str> = self
            .scope
            .goals
            .iter()
            .filter(|g| matches!(g.kind.as_str(), "bind" | "generate" | "verify"))
            .map(|g| g.goal.as_str())
            .collect();
        (!goals.is_empty()).then(|| goals.join(","))
    }

    pub(super) fn str_list(args: &Value, key: &str) -> Vec<String> {
        // Empty means absent (docs/compiler/tools.md#validation-and-errors): every
        // caller is an id or name list, where "" is a filled-in blank, never data.
        args[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .filter(|s| !s.trim().is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }
}
