//! What one section states, as one entry of `stage`. It stands for ordinary calls, so
//! every gate applies. Mirrors docs/compiler/tools.md#an-entry-for-a-section.
use super::args::hollow;
use serde_json::{json, Value};

pub const SECTION_FIELDS: [&str; 6] = [
    "section",
    "entities",
    "requirements",
    "coverage",
    "note",
    "justification",
];

/// One call that an entry stands for.
#[derive(Debug)]
pub struct SectionWrite {
    /// The part of the entry it comes from, e.g. `requirements[2]`.
    pub at: String,
    /// What the entry's result calls it.
    pub list: &'static str,
    pub tool: &'static str,
    pub arguments: Value,
    /// The position of a criterion's requirement among the writes. Its id is known once it
    /// is staged.
    pub of: Option<usize>,
}

/// Whether an entry of `edits` names a section in place of a tool.
pub fn is_section(entry: &Value) -> bool {
    entry.get("section").is_some() && entry.get("tool").is_none()
}

/// The calls an entry stands for, in order, or the fields it does not know.
pub fn section_writes(entry: &Value) -> Result<Vec<SectionWrite>, String> {
    let unknown: Vec<_> = entry
        .as_object()
        .into_iter()
        .flatten()
        .map(|(field, _)| field.as_str())
        .filter(|field| !SECTION_FIELDS.contains(field))
        .collect();
    if !unknown.is_empty() {
        return Err(unknown.join(", "));
    }
    let section = &entry["section"];
    let mut writes = Vec::new();
    for (at, mut arguments) in items(entry, "entities") {
        move_quote(&mut arguments, "mention", section);
        // Without a quote, the sentence of the section that names the entity is found.
        if let Some(fields) = arguments.as_object_mut() {
            let origins = ["mention", "provenance", "decision"];
            if !origins.iter().any(|origin| fields.contains_key(*origin)) {
                fields.insert("mention".into(), json!({"section": section}));
            }
        }
        let attributes = arguments
            .get_mut("attributes")
            .and_then(Value::as_array_mut);
        for attribute in attributes.into_iter().flatten() {
            move_quote(attribute, "provenance", section);
        }
        writes.push(SectionWrite {
            at,
            list: "entities",
            tool: "upsert_entity",
            arguments,
            of: None,
        });
    }
    for (at, mut arguments) in items(entry, "requirements") {
        let criteria = arguments
            .as_object_mut()
            .and_then(|fields| fields.remove("criteria"));
        let criteria = items(&json!({"criteria": criteria}), "criteria");
        cite(&mut arguments, section);
        let requirement = writes.len();
        let within = at.clone();
        writes.push(SectionWrite {
            at,
            list: "requirements",
            tool: "upsert_requirement",
            arguments,
            of: None,
        });
        for (at, mut arguments) in criteria {
            cite(&mut arguments, section);
            writes.push(SectionWrite {
                at: format!("{within}.{at}"),
                list: "criteria",
                tool: "upsert_criterion",
                arguments,
                of: Some(requirement),
            });
        }
    }
    if let Some(state) = hollow(&entry["coverage"]) {
        // Why a section states nothing is what the claim of its goal says too.
        let note = match hollow(&entry["note"]) {
            None if state == "non-normative" => entry["justification"].clone(),
            note => json!(note),
        };
        writes.push(SectionWrite {
            at: "coverage".into(),
            list: "coverage",
            tool: "set_coverage",
            arguments: json!({"section": section, "state": state, "note": note}),
            of: None,
        });
    }
    Ok(writes)
}

// The items of a list with the place each one stands at.
fn items(entry: &Value, list: &str) -> Vec<(String, Value)> {
    match &entry[list] {
        Value::Null => Vec::new(),
        Value::Array(items) => (items.iter().enumerate())
            .map(|(index, item)| (format!("{list}[{index}]"), item.clone()))
            .collect(),
        item => vec![(list.to_string(), item.clone())],
    }
}

// A quote needs no section beside it: it comes from the section of the entry.
fn cite(item: &mut Value, section: &Value) {
    if let Some(fields) = item.as_object_mut() {
        if fields.contains_key("quote") {
            fields.entry("section").or_insert_with(|| section.clone());
        }
    }
}

// `quote` alone, where the tool takes the section and the quote under a field.
fn move_quote(item: &mut Value, field: &str, section: &Value) {
    if let Some(fields) = item.as_object_mut() {
        if let Some(quote) = fields.remove("quote") {
            fields.insert(field.into(), json!({"section": section, "quote": quote}));
        }
    }
}
