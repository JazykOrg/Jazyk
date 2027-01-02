// The suggested edit of a prompt option: where its text stands, the text, and what
// replaces it. Mirrors docs/compiler/model/diagnostic.md#prompts.

use super::*;
use crate::model::SuggestedEdit;

// Where an edit lands, before its facts are read.
struct Place {
    doc: String,
    section: String,
    old_text: String,
    new_text: String,
}

impl ToolSession {
    pub(super) fn parse_edit(&self, i: usize, e: &Value) -> Result<SuggestedEdit, ToolError> {
        let Place {
            doc,
            section,
            old_text,
            new_text,
        } = match (text(e, "section"), text(e, "subject")) {
            (None, Some(subject)) => self.place_in_quote(i, subject, e)?,
            _ => self.place_as_given(i, e)?,
        };
        let raw = self.section_text(i, &doc, &section)?;
        if !old_text.trim().is_empty() && crate::md::locate_bytes(raw, &old_text).is_none() {
            return Err(bad(format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-diagnostics/option-old-text-does-not-locate-in-6b974.md"
                )),
                i, doc, section
            )));
        }
        let of_option =
            |err: ToolError| ToolError::new(&err.rule, format!("option {}: {}", i, err.message));
        let facts = self.parse_facts(&e["facts"]).map_err(of_option)?;
        self.fact_ops(&doc, &section, &facts).map_err(of_option)?;
        Ok(SuggestedEdit {
            doc,
            section,
            old_text,
            new_text,
            facts,
        })
    }

    fn place_as_given(&self, i: usize, e: &Value) -> Result<Place, ToolError> {
        let get = |k: &str| match text(e, k) {
            Some(text) => Ok(text.to_string()),
            None => Err(bad(format!("option {}: edit.{} is required", i, k))),
        };
        let (doc, mut section) = (get("doc")?, get("section")?);
        // Both reference forms are accepted: `/ref` and the full
        // `doc.md#/ref` the packs display.
        if let Some((sd, sr)) = crate::model::split_section_ref(&section) {
            if sd != doc {
                return Err(bad(format!(
                    "option {}: edit.section names document `{}` but edit.doc says `{}`",
                    i, sd, doc
                )));
            }
            section = sr;
        }
        // An empty old_text appends new_text to the section's body, and an empty
        // new_text takes old_text out.
        let old_text = e["old_text"].as_str().unwrap_or_default().to_string();
        let new_text = match e["new_text"].as_str() {
            Some(new) if new.trim().is_empty() && !old_text.trim().is_empty() => String::new(),
            _ => get("new_text")?,
        };
        Ok(Place {
            doc,
            section,
            old_text,
            new_text,
        })
    }

    // The place of an edit that names the statement it changes. The words stand in one of
    // its quotes, or beside one in the same section, as the value of an example does.
    fn place_in_quote(&self, i: usize, subject: &str, e: &Value) -> Result<Place, ToolError> {
        let graph = &self.snapshot.graph;
        let id = self
            .canon_req_id(subject)
            .ok()
            .or_else(|| self.canon_entity_id(subject))
            .unwrap_or_else(|| self.snapshot.resolve_id(subject).to_string());
        let quotes = graph.quotes_of(&id);
        let Some(first) = quotes.first() else {
            return Err(bad(format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/tools-diagnostics/option-subject-quotes-no-document.md"
                )),
                i, subject
            )));
        };
        let Some(new_text) = e["new_text"].as_str().map(str::to_string) else {
            return Err(bad(format!("option {}: edit.new_text is required", i)));
        };
        let at = |q: &SourceRef, old_text: &str, new_text: String| Place {
            doc: q.doc.clone(),
            section: q.section.clone(),
            old_text: old_text.to_string(),
            new_text,
        };
        let Some(words) = text(e, "old_text").map(str::trim) else {
            return Ok(at(first, &first.quote, new_text));
        };
        for q in quotes {
            let (Some((from, to)), Ok(raw)) = (
                crate::md::locate_bytes(&q.quote, words),
                self.section_text(i, &q.doc, &q.section),
            ) else {
                continue;
            };
            let Some((_, end)) = crate::md::locate_bytes(raw, words) else {
                continue;
            };
            // Another sentence of the section holds the same words: only the whole quote
            // says which one the edit is about.
            if crate::md::locate_bytes(&raw[end..], words).is_some() {
                let whole = [&q.quote[..from], &new_text, &q.quote[to..]].concat();
                return Ok(at(q, &q.quote, whole));
            }
            return Ok(at(q, words, new_text));
        }
        let beside = quotes.iter().find(|q| {
            self.section_text(i, &q.doc, &q.section)
                .is_ok_and(|raw| crate::md::locate_bytes(raw, words).is_some())
        });
        if let Some(q) = beside {
            return Ok(at(q, words, new_text));
        }
        let shown: Vec<String> = quotes
            .iter()
            .map(|q| format!("- {}#{}: \"{}\"", q.doc, q.section, q.quote))
            .collect();
        Err(bad(format!(
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/tools-diagnostics/option-words-are-not-in-the-quote.md"
            )),
            i,
            words,
            subject,
            shown.join("\n")
        )))
    }

    fn section_text(&self, i: usize, doc: &str, section: &str) -> Result<&str, ToolError> {
        let Some(record) = self.snapshot.docs.get(doc) else {
            return Err(bad(format!("option {}: unknown document `{}`", i, doc)));
        };
        let Some(found) = record.sections.get(section) else {
            return Err(bad(format!(
                "option {}: unknown section `{}#{}`",
                i, doc, section
            )));
        };
        Ok(&found.raw)
    }
}

// A field that says something.
fn text<'a>(e: &'a Value, key: &str) -> Option<&'a str> {
    e[key].as_str().filter(|s| !s.trim().is_empty())
}

fn bad(message: String) -> ToolError {
    ToolError::new("bad-prompt", message)
}
