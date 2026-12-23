use super::*;
use crate::followups::consequences;
use crate::model::{same_quote, SourceRef};
use crate::store::EditPolicy;
use std::path::Path;

fn select_requirement_source<'a>(
    sources: &'a [SourceRef],
    args: &Value,
) -> Result<Option<&'a SourceRef>, Value> {
    let section = args["section"].as_str();
    let quote = args["quote"].as_str();
    if section.is_none() && quote.is_none() && sources.len() <= 1 {
        return Ok(sources.first());
    }
    let mut matches = sources.iter().filter(|source| {
        section.is_some_and(|section| section == format!("{}#{}", source.doc, source.section))
            && quote.is_none_or(|quote| same_quote(quote, &source.quote))
    });
    if let Some(source) = matches.next() {
        if matches.next().is_none() {
            return Ok(Some(source));
        }
    }
    Err(json!({"error": {
        "rule": "source-selection-required",
        "message": "Select one source with section (doc#section) and its exact quote if the section has several sources.",
        "sources": sources
    }}))
}

fn source_prose_edit(root: &Path, source: &SourceRef, new_text: &str) -> Result<ProseEdit, Value> {
    let file = root.join(&source.doc);
    let old_full = crate::vfs::read_to_string(&file).map_err(
        |e| json!({"error": {"rule": "read-failed", "message": format!("{}: {}", source.doc, e)}}),
    )?;
    let stale = || {
        json!({"error": {"rule": "stale-anchor", "message": format!(
            "the requirement's quote no longer locates in {}#{}; compile first",
            source.doc, source.section
        )}})
    };
    let sections = crate::md::parse_document_checked(&file, &old_full).map_err(|_| stale())?;
    let section = sections.get(&source.section).ok_or_else(stale)?;
    let [first_line, end_line] = section.lines;
    if first_line >= end_line {
        return Err(stale());
    }
    let mut offsets =
        std::iter::once(0).chain(old_full.match_indices('\n').map(|(offset, _)| offset + 1));
    let start = offsets.nth(first_line).ok_or_else(stale)?;
    let end = offsets
        .nth(end_line - first_line - 1)
        .unwrap_or(old_full.len());
    let body = &old_full[start..end];
    let (begin, end) = crate::md::locate_bytes(body, &source.quote).ok_or_else(|| {
        let mut error = stale();
        error["error"]["message"] = json!(format!(
            "{}. The section reads:\n{}",
            error["error"]["message"].as_str().unwrap_or_default(),
            section.raw
        ));
        error
    })?;
    if crate::md::locate_bytes(&body[..begin], &source.quote).is_some()
        || crate::md::locate_bytes(&body[end..], &source.quote).is_some()
    {
        return Err(
            json!({"error": {"rule": "ambiguous-anchor", "message": format!(
                "the quote occurs more than once in {}#{}; use a more specific source quote",
                source.doc, source.section
            )}}),
        );
    }
    let full = crate::store::swap(&old_full, start + begin..start + end, new_text);
    if !new_text.is_empty() {
        let updated = crate::md::parse_document_checked(&file, &full).map_err(|_| stale())?;
        if !updated
            .get(&source.section)
            .is_some_and(|section| crate::store::text_contains(&section.raw, new_text))
        {
            return Err(stale());
        }
    }
    Ok(ProseEdit {
        doc: source.doc.clone(),
        section: source.section.clone(),
        old_text: source.quote.clone(),
        new_text: new_text.to_string(),
        old_full,
        full,
    })
}

// ---- the chat tools: dual writes and project setup ----
// A requirement lives in the prose; a chat edit moves the document and the graph in
// one atomic commit. Mirrors docs/compiler/tools.md#chat-tools and
// docs/frontends/acp.md#dual-write-tools.
impl McpServer {
    // The ledger row for an entity or requirement id, as recorded now.
    fn ledger_row(&self, target: &str) -> Value {
        let ledger = crate::gen::Ledger::load(&self.out);
        // Entity rows are keyed by the entity's slug, without `ent:`.
        ledger
            .entities
            .get(target.strip_prefix("ent:").unwrap_or(target))
            .map(|row| serde_json::to_value(row).unwrap_or_default())
            .or_else(|| {
                ledger
                    .requirements
                    .get(target)
                    .map(|row| serde_json::to_value(row).unwrap_or_default())
            })
            .unwrap_or(Value::Null)
    }

    // Remember the row as this serving sees it now: at begin, and after its own record.
    pub(super) fn note_ledger_row(&self, target: &str) {
        let row = self.ledger_row(target);
        self.ledger_seen
            .lock()
            .unwrap()
            .insert(target.to_string(), row);
    }

    // First recording wins: the refusal when another worker recorded the row after
    // this serving began it. Mirrors docs/compiler/graph.md#commit-conflicts.
    pub(super) fn ledger_row_conflict(&self, target: &str) -> Option<Value> {
        let seen = self.ledger_seen.lock().unwrap().get(target).cloned()?;
        if self.ledger_row(target) == seen {
            return None;
        }
        self.ledger_seen.lock().unwrap().remove(target);
        Some(
            json!({"error": {"rule": "commit-conflict", "message": include_str!(concat!(
            env!("OUT_DIR"),
            "/payloads/goals/prompts/inline/mcp-lifecycle/ledger-row-conflict-2e8a1.md"
        ))
        .replacen("{}", target, 1)}}),
        )
    }

    pub(super) fn release_own_ledger_claim(&self, target: &str) {
        if let Some(claim) = crate::control::owned_lease(&self.out, target, &self.worker_id()) {
            let _ = crate::control::release_owned_lease(&claim);
        }
    }

    // Write a document (or jazyk.toml) edit: through the delegating sink when the
    // spawning proxy listens, straight to disk otherwise.
    // Mirrors docs/frontends/acp.md#doc-edit-delegation.
    pub(super) fn write_edit(
        &self,
        rel: &str,
        old_text: &str,
        new_text: &str,
        full: &str,
    ) -> Result<(), String> {
        let path = self.project.root.join(rel);
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("docx") || e.eq_ignore_ascii_case("pdf"))
        {
            return Err(include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/mcp-chat/docx-and-pdf-cannot-be-changed-by-8eb2f.md"
            ))
            .into());
        }
        if let Some(sink) = &self.bridge.edit_sink {
            match sink_write(sink, &path, old_text, new_text, full) {
                Ok(()) => return Ok(()),
                // Nothing listening, or an IDE that cannot take edits: write directly.
                Err(SinkError::Unavailable(reason)) => self.note(&format!(
                    "edit sink unavailable ({reason}); writing {rel} directly"
                )),
                // A refusal or an unanswered edit is the call's failure; writing the
                // disk behind the IDE could race or override its answer.
                Err(SinkError::Failed(e)) => {
                    return Err(format!(
                        "the editor did not apply the edit to {}: {}",
                        rel, e
                    ))
                }
            }
        }
        crate::vfs::write(&path, full).map_err(|e| format!("write {}: {}", path.display(), e))
    }

    // A tool session for one chat call over a synced snapshot (the prose edit already
    // absorbed when one is given, so the usual gates validate the new quote).
    fn chat_session(
        &self,
        parsed: &std::collections::BTreeMap<
            String,
            (
                String,
                std::collections::BTreeMap<String, crate::model::Section>,
            ),
        >,
        edit: Option<&ProseEdit>,
        target: &str,
    ) -> ToolSession {
        let mut snapshot = Store::load(&self.out);
        snapshot.sync_docs_in_memory(parsed);
        if let Some(e) = edit {
            snapshot.absorb_doc_edit(&e.doc, &e.full);
        }
        let mut scope = WorkScope::serving("mcp-write");
        scope.target = target.to_string();
        let mut session =
            ToolSession::new(snapshot, scope, self.mutation_limit, self.context_budget)
                .conversational();
        session.gen = self.current_gen_settings();
        session.lint = self.project.linting.clone();
        session.caller = self.caller("chat", target);
        session
    }

    // The shared tail of every dual write: the staged graph mutations commit with
    // the prose replacement as one changeset through the store, the file written
    // first (through the delegating sink when the proxy listens) and put back when
    // the commit skips. Mirrors docs/compiler/compilation.md#edit-paths.
    fn commit_dual_write(&self, edit: &ProseEdit, ops: Vec<crate::store::Op>, kind: &str) -> Value {
        if ops.is_empty() {
            return json!({"error": {"rule": "edit-needs-mutation", "message": include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-chat/the-call-staged-no-graph-mutation-a-3493c.md"))}});
        }
        let (parsed, _) = crate::reconcile::parse_all(&self.project);
        let mut s = Store::load(&self.out);
        let mut about = crate::store::documents_of(&ops, &s);
        about.insert(edit.doc.clone());
        s.sync_part(&parsed, Some(&about), true);
        let write =
            |doc: &str, old: &str, new: &str, full: &str| self.write_edit(doc, old, new, full);
        let before = s.graph.clone();
        let standing = crate::followups::standing(&s);
        let commit = crate::store::Commit {
            intake: Some(crate::store::Intake::part(about)),
            ..crate::store::Commit::store(kind).open()
        };
        match s.dual_write(&self.project.root, edit, ops, &commit, Some(&write)) {
            Ok(report) => {
                let mut v = json!({"committed": true, "applied": report.applied, "doc": edit.doc,
                   "generation": report.generation,
                   "note": crate::followups::TEXT.get("dual-write-note")});
                consequences(&mut v, &s, &standing, &report);
                self.attach_effects(
                    &mut v,
                    &before,
                    &s.graph,
                    &[(
                        edit.doc.as_str(),
                        Some(edit.old_full.as_str()),
                        edit.full.as_str(),
                    )],
                );
                v
            }
            Err(e) => json!({"error": {"rule": "commit-skipped", "message": e}}),
        }
    }

    // Validate the graph calls through the session gates, then commit them with the edit.
    // A removal validates against the original document because it can remove the
    // selected section itself.
    fn dual_commit(
        &self,
        edit: ProseEdit,
        graph_calls: &[(&str, Value)],
        target: &str,
        reason: &Value,
    ) -> Value {
        let (parsed, _) = crate::reconcile::parse_all(&self.project);
        let removes = graph_calls
            .iter()
            .any(|(name, _)| *name == "remove_requirement_source");
        let mut session = self.chat_session(&parsed, (!removes).then_some(&edit), target);
        let mut advice = Vec::new();
        for (name, args) in graph_calls {
            match session.dispatch(name, args) {
                Ok(reply) => advice.extend(reply["advice"].as_array().cloned().unwrap_or_default()),
                Err(e) => return e.to_value(),
            }
        }
        let ops = std::mem::take(&mut session.staged);
        let mut v = if self.person_owns(&edit.doc) {
            self.suggest_dual_write(&edit, &ops, reason)
        } else {
            self.commit_dual_write(&edit, ops, "dual-write")
        };
        if v["error"].is_null() && !advice.is_empty() {
            v["advice"] = json!(advice);
        }
        v
    }

    // The section's stored body, for locating a prose edit inside it.
    fn section_raw(&self, doc: &str, section: &str) -> Option<String> {
        Store::load(&self.out)
            .docs
            .get(doc)
            .and_then(|d| d.sections.get(section))
            .map(|s| s.raw.clone())
    }

    // Independent chat edits use compiler validators without claiming build goals.
    // All entries share one snapshot and changeset, including staging budgets. An agent's
    // edit is open: it applies and reports what it broke. A person editing in a frontend
    // keeps the gates. Mirrors docs/compiler/graph.md#validation-gates.
    pub(crate) fn commit_graph_edits(
        &self,
        edits: &[(String, Value)],
        policy: EditPolicy,
    ) -> Value {
        let mut store = Store::load(&self.out);
        let (parsed, _) = crate::reconcile::parse_all(&self.project);
        let mut snapshot = store.clone();
        snapshot.sync_docs_in_memory(&parsed);
        let mut session = ToolSession::new(
            snapshot,
            WorkScope::serving("chat"),
            self.mutation_limit,
            self.context_budget,
        );
        session.policy = policy;
        session.gen = self.current_gen_settings();
        session.lint = self.project.linting.clone();
        session.caller = self.caller("chat", "graph-edit");
        let mut results = Vec::new();
        for (index, (name, args)) in edits.iter().enumerate() {
            if !crate::tools::GRAPH_WRITE_TOOLS.contains(&name.as_str()) && name != "edit_fact" {
                return json!({"error":{"rule":"bad-graph-edit","message":format!("edit {index}: `{name}` is not an authored graph mutation")}});
            }
            if !args.is_object() || args.get("setId").is_some() {
                return json!({"error":{"rule":"bad-graph-edit","message":format!("edit {index}: arguments must be an object in the transaction's document set")}});
            }
            match session.dispatch(name, args) {
                Ok(reply) if reply["prose"].is_object() => {
                    return json!({"error":{"rule":"bad-graph-edit","message":"a graph transaction cannot contain a prose dual write"}});
                }
                Ok(reply) => {
                    if session.staged.len() > self.mutation_limit {
                        return json!({"error":{"rule":"mutation-budget","message":"the graph transaction exceeds its mutation budget"}});
                    }
                    results.push(reply);
                }

                Err(error) => {
                    let mut reply = error.to_value();
                    reply["error"]["edit"] = json!(index);
                    return reply;
                }
            }
        }
        let staged = std::mem::take(&mut session.staged);
        // An agent's edit takes in the documents it is about, and its consequences are the
        // ones of the edit. Mirrors docs/compiler/graph.md#the-documents-a-commit-takes-in.
        let about = policy
            .open()
            .then(|| crate::store::documents_of(&staged, &session.snapshot));
        let mut found = store.clone();
        found.sync_part(&parsed, about.as_ref(), false);
        let before = found.graph.clone();
        let standing = policy.open().then(|| crate::followups::standing(&found));
        let kind = if results.iter().any(|reply| reply["path"] == "decree") {
            "decree"
        } else {
            "chat-graph-edit"
        };
        let report = store.apply_with_docs(
            staged,
            &crate::store::Commit {
                all_or_nothing: true,
                policy,
                intake: Some(crate::store::Intake {
                    about,
                    opened: None,
                }),
                ..crate::store::Commit::store(kind)
            },
            &parsed,
        );
        if !report.skipped.is_empty() {
            return json!({"error":{"rule":"commit-skipped","message":report.skipped.join("; ")}});
        }
        let mut reply = if results.len() == 1 {
            results[0].clone()
        } else {
            json!({})
        };
        reply["results"] = json!(results);
        reply["committed"] = json!(true);
        reply["applied"] = json!(report.applied);
        reply["generation"] = json!(report.generation);
        if let Some(standing) = &standing {
            consequences(&mut reply, &store, standing, &report);
        }
        self.attach_effects(&mut reply, &before, &store.graph, &[]);
        reply
    }

    pub(super) fn edit_graph_chat(&self, args: &Value) -> Value {
        let Some(edits) = args["edits"].as_array().filter(|edits| !edits.is_empty()) else {
            return json!({"error":{"rule":"bad-graph-edit","message":"edits must be a non-empty list of {tool, arguments}"}});
        };
        if edits.len() > self.mutation_limit {
            return json!({"error":{"rule":"mutation-budget","message":"too many edits in one graph transaction"}});
        }
        let entries = edits
            .iter()
            .map(|edit| {
                (
                    edit["tool"].as_str().unwrap_or_default().to_string(),
                    edit["arguments"].clone(),
                )
            })
            .collect::<Vec<_>>();
        self.commit_graph_edits(&entries, EditPolicy::Open)
    }

    // One authored field on one node: a dual write when the fact is quoted and a
    // sentence rewrite was accepted, otherwise explicit provenance with a proposal. Mirrors docs/compiler/tools.md#chat-tools.
    pub(super) fn edit_fact(&self, args: &Value) -> Value {
        if !args["provenance"].is_null() || !args["decision"].is_null() {
            return self
                .commit_graph_edits(&[("edit_fact".into(), args.clone())], EditPolicy::Open);
        }
        let target = args["id"].as_str().unwrap_or_default().to_string();
        let (parsed, _) = crate::reconcile::parse_all(&self.project);
        let mut session = self.chat_session(&parsed, None, &target);
        let reply = match session.dispatch("edit_fact", args) {
            Ok(v) => v,
            Err(e) => return e.to_value(),
        };
        let ops = std::mem::take(&mut session.staged);
        if reply["prose"].is_object() {
            let p = &reply["prose"];
            let (doc, section) = (
                p["doc"].as_str().unwrap_or_default().to_string(),
                p["section"].as_str().unwrap_or_default().to_string(),
            );
            let path = self.project.root.join(&doc);
            let old_full = match crate::vfs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    return json!({"error": {"rule": "read-failed", "message": format!("{}: {}", doc, e)}})
                }
            };
            let edit = match ProseEdit::locate(
                &doc,
                &section,
                self.section_raw(&doc, &section).as_deref(),
                &old_full,
                p["old_text"].as_str().unwrap_or_default(),
                p["new_text"].as_str().unwrap_or_default(),
            ) {
                Ok(e) => e,
                Err(e) => return json!({"error": {"rule": "stale-anchor", "message": e}}),
            };
            if self.person_owns(&doc) {
                return self.suggest_dual_write(&edit, &ops, &Value::Null);
            }
            let mut v = self.commit_dual_write(&edit, ops, "dual-write");
            if v["error"].is_null() {
                v["path"] = json!("dual-write");
            }
            return v;
        }
        self.commit_graph_edits(&[("edit_fact".into(), args.clone())], EditPolicy::Open)
    }

    // The reply's `effects`: the file hunks written and the graph as it differs from
    // `before` after the commit. Mirrors docs/frontends/acp.md#edit-effects.
    fn attach_effects(
        &self,
        v: &mut Value,
        before: &crate::model::Graph,
        after: &crate::model::Graph,
        files: &[(&str, Option<&str>, &str)],
    ) {
        let files = files
            .iter()
            .filter_map(|(rel, old, new)| {
                crate::effects::file_effect(&self.project.root, rel, *old, new)
            })
            .collect();
        if let Some(e) = crate::effects::record(files, crate::effects::graph_effects(before, after))
        {
            v["effects"] = e;
        }
    }

    // The decree's author: the connected client's name, else the login, else `human`,
    // the same ladder a chat ToolSession climbs for edit_fact.
    fn chat_decree_author(&self) -> String {
        self.client
            .lock()
            .unwrap()
            .clone()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| crate::sys::env_var("USER").ok().filter(|u| !u.is_empty()))
            .unwrap_or_else(|| "human".to_string())
    }

    // Undo one decree as its own `decree` changeset. The store holds the gate (a
    // quoted or otherwise non-pending node is refused as `not-a-decree`) and the
    // commit closes the open ratify goal. Mirrors docs/compiler/tools.md#chat-tools.
    pub(super) fn retract_decree(&self, args: &Value) -> Value {
        let id = args["id"].as_str().unwrap_or_default().trim();
        let reason = args["reason"].as_str().unwrap_or_default().trim();
        if id.is_empty() || reason.is_empty() {
            return json!({"error": {"rule": "missing-argument", "message": "pass id (the decreed node) and reason (one line, journaled)"}});
        }
        let mut s = Store::load(&self.out);
        let rid = s.resolve_id(id).to_string();
        // The store's predicate, asked first so a refusal writes no generation: a
        // decree or derivation is any provenance but a quote, on a node with no
        // sentence of its own; a default view was never decreed.
        let pending = |p: &Option<crate::model::Provenance>| {
            p.as_ref()
                .is_some_and(|p| !matches!(p, crate::model::Provenance::Quote(_)))
        };
        let is_decree = if let Some(r) = s.graph.requirements.get(&rid) {
            r.sources.is_empty() && pending(&r.provenance)
        } else if let Some(e) = s.graph.entities.get(&rid) {
            pending(&e.provenance)
        } else if let Some(v) = s.graph.views.get(&rid) {
            !v.default && pending(&v.provenance)
        } else if let Some(c) = s.graph.criteria.get(&rid) {
            pending(&c.provenance)
        } else {
            return json!({"error": {"rule": "unknown-id", "message": format!("unknown node `{}`", rid)}});
        };
        if !is_decree {
            return json!({"error": {"rule": "not-a-decree", "message": format!(
                "{} is quoted from the documents, not decreed; retract_requirement or edit_fact changes it", rid)}});
        }
        let standing = crate::followups::standing(&s);
        let report = s.apply(
            vec![crate::store::Op::RetractDecree {
                id: rid.clone(),
                reason: reason.to_string(),
            }],
            &crate::store::Commit::store("decree").open(),
        );
        if !report.skipped.is_empty() {
            let msg = report.skipped.join("; ");
            let rule = if msg.contains("not a decree") {
                "not-a-decree"
            } else {
                "commit-skipped"
            };
            return json!({"error": {"rule": rule, "message": msg}});
        }
        let mut v = json!({
            "id": rid, "retracted": true, "path": "decree",
            "generation": report.generation,
        });
        consequences(&mut v, &s, &standing, &report);
        v["swept"] = json!(report.swept);
        v
    }

    // Raise one node's own threshold, recorded with decree provenance, as its own
    // `decree` changeset. The store holds the gates (registry name, applies to the
    // kind, positive value). Mirrors docs/compiler/tools.md#chat-tools and
    // docs/compiler/graph.md#per-node-bumps.
    pub(super) fn bump_limit(&self, args: &Value) -> Value {
        let id = args["id"].as_str().unwrap_or_default().trim();
        let limit = args["limit"].as_str().unwrap_or_default().trim();
        let Some(value) = args["value"].as_u64().filter(|v| *v > 0) else {
            return json!({"error": {"rule": "bad-value", "message": "value is a positive integer: the node's new threshold"}});
        };
        if id.is_empty() || limit.is_empty() {
            return json!({"error": {"rule": "missing-argument", "message": format!(
                "pass id (an entity or view) and limit, one of: {}",
                crate::limits::LIMITS.iter().map(|l| l.name).collect::<Vec<_>>().join(", "))}});
        }
        let mut s = Store::load(&self.out);
        let rid = s.resolve_id(id).to_string();
        let is_entity = s.graph.entities.contains_key(&rid);
        let is_view = s.graph.views.contains_key(&rid);
        if !is_entity && !is_view {
            return json!({"error": {"rule": "unknown-id", "message": format!("no entity or view `{}`", rid)}});
        }
        // The store's gates, asked first so a refusal writes no generation: a
        // registry name that applies to the node's kind.
        let Some(l) = crate::limits::limit(limit) else {
            return json!({"error": {"rule": "bad-limit", "message": format!(
                "unknown limit `{}`; one of: {}", limit,
                crate::limits::LIMITS.iter().map(|l| l.name).collect::<Vec<_>>().join(", "))}});
        };
        let applies = (is_entity && crate::limits::ENTITY_LIMITS.contains(&l.name))
            || (is_view && crate::limits::VIEW_LIMITS.contains(&l.name));
        if !applies {
            return json!({"error": {"rule": "bad-limit", "message": format!(
                "`{}` does not apply to {}; {} limits: {}", limit, rid,
                if is_entity { "entity" } else { "view" },
                if is_entity { crate::limits::ENTITY_LIMITS.join(", ") } else { crate::limits::VIEW_LIMITS.join(", ") })}});
        }
        let note = args["note"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("raised {} to {}", limit, value));
        let provenance = crate::model::Provenance::Decree {
            author: self.chat_decree_author(),
            at: crate::verify::now_iso(),
            note: Some(note),
        };
        let standing = crate::followups::standing(&s);
        let report = s.apply(
            vec![crate::store::Op::BumpLimit {
                id: rid.clone(),
                limit: limit.to_string(),
                value,
                provenance,
            }],
            &crate::store::Commit::store("decree").open(),
        );
        if !report.skipped.is_empty() {
            return json!({"error": {"rule": "bad-limit", "message": report.skipped.join("; ")}});
        }
        let mut v = json!({
            "id": rid, "limit": limit, "value": value, "path": "bump",
            "generation": report.generation,
        });
        consequences(&mut v, &s, &standing, &report);
        v
    }

    // Record a human answer relayed from conversation. An edit option is applied by
    // the answer engine (through this serving's edit sink when the proxy listens);
    // any other answer is recorded and the handling contract returns to the calling
    // agent. Mirrors docs/frontends/acp.md#questions-in-chat.
    pub(super) fn answer_diagnostic(&self, args: &Value) -> Value {
        if let Some(document) = args["document"].as_str() {
            return self.answer_document(document, args);
        }
        let id = args["id"].as_str().unwrap_or_default().to_string();
        let reply = if let Some(i) = args["option"].as_u64() {
            crate::answer::Reply::Choice(i as usize)
        } else if let Some(t) = args["text"].as_str() {
            crate::answer::Reply::Text(t.to_string())
        } else {
            return json!({"error": {"rule": "missing-argument", "message": include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-chat/pass-option-an-index-into-the-prompt-a828d.md"))}});
        };
        let write =
            |doc: &str, old: &str, new: &str, full: &str| self.write_edit(doc, old, new, full);
        match crate::answer::answer(&self.project, &self.out, &id, reply, Some(&write)) {
            Ok(mut v) => {
                if crate::answer::asks_an_agent(&v) {
                    if let Ok(p) = crate::answer::handling_prompt(&self.out, &id) {
                        v["next"] = json!(p);
                    }
                }
                v
            }
            Err(e) => json!({"error": {"rule": "answer-failed", "message": e}}),
        }
    }

    // One answer for every ratification proposal of a document.
    // Mirrors docs/compiler/goals/ratify.md#by-document.
    fn answer_document(&self, document: &str, args: &Value) -> Value {
        let decision = args["decision"].as_str().unwrap_or_default();
        let Some(decision) = crate::ratify::Decision::parse(decision) else {
            return json!({"error": {"rule": "missing-argument", "message": "decision is what the person decided for the document: accept or retract"}});
        };
        let write =
            |doc: &str, old: &str, new: &str, full: &str| self.write_edit(doc, old, new, full);
        let (project, out) = (&self.project, &self.out);
        match crate::ratify::answer_document(project, out, document, decision, Some(&write)) {
            Ok(v) => v,
            Err(e) => json!({"error": {"rule": "answer-failed", "message": e}}),
        }
    }

    pub(super) fn revise_requirement(&self, args: &Value) -> Value {
        // A field a model leaves empty is absent here too.
        // Mirrors docs/compiler/tools.md#validation-and-errors.
        let args = &crate::tools::call_args("revise_requirement", args);
        let rid = args["id"].as_str().unwrap_or_default();
        let new_text = args["new_text"].as_str().unwrap_or_default().trim();
        if new_text.is_empty() {
            return json!({"error": {"rule": "missing-argument", "message": "new_text is required: the prose sentence that replaces the old quote"}});
        }
        let store = Store::load(&self.out);
        let rid = store.resolve_id(rid).to_string();
        let Some(r) = store.graph.requirements.get(&rid) else {
            return json!({"error": {"rule": "unknown-id", "message": format!("unknown requirement `{}`", rid)}});
        };
        let src = match select_requirement_source(&r.sources, args) {
            Ok(Some(src)) => src,
            Ok(None) => {
                return json!({"error": {"rule": "not-quoted", "message": format!(
                "{} has no sentence in the documents yet ({}); ratify or retract it instead of revising prose", rid, crate::session::provenance_line(r))}})
            }
            Err(error) => return error,
        };
        let edit = match source_prose_edit(&self.project.root, src, new_text) {
            Ok(edit) => edit,
            Err(error) => return error,
        };
        // A statement that repeats the sentence follows it.
        let plain = crate::store::normalize_statement;
        let follows = plain(&r.statement) == plain(&src.quote);
        let statement = args["statement"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or(if follows { new_text } else { &r.statement });
        let mut calls = vec![(
            "edit_fact",
            json!({"id": rid, "field": "statement", "value": statement, "source": src, "note": new_text}),
        )];
        let mut fields = json!({"id": rid});
        for field in ["entities", "edges", "transition"] {
            if !args[field].is_null() {
                fields[field] = args[field].clone();
                calls.truncate(1);
                calls.push(("update_requirement", fields.clone()));
            }
        }
        let unnamed: Vec<Value> = if args["entities"].is_null() {
            let was = format!("{}\n{}", src.quote, r.statement);
            let now = format!("{new_text}\n{statement}");
            let listed = store.unnamed(r, &was, &now);
            let entry = |(id, name)| json!({"id": id, "name": name});
            listed.into_iter().map(entry).collect()
        } else {
            Vec::new()
        };
        drop(store);
        let mut v = self.dual_commit(edit, &calls, &rid, &args["reason"]);
        if v["error"].is_null() && !unnamed.is_empty() {
            v["unnamed"] = json!(unnamed);
            v["unnamedNote"] = json!(crate::followups::TEXT.get("unnamed-note"));
        }
        v
    }

    pub(super) fn add_requirement(&self, args: &Value) -> Value {
        let doc = args["doc"].as_str().unwrap_or_default().to_string();
        let section = args["section"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches(&format!("{}#", doc))
            .to_string();
        let text = args["text"].as_str().unwrap_or_default().trim().to_string();
        let statement = args["statement"].as_str().unwrap_or_default();
        if doc.is_empty() || section.is_empty() || text.is_empty() || statement.is_empty() {
            return json!({"error": {"rule": "missing-argument", "message": "doc, section, text, statement, and entities are required"}});
        }
        let Some(sec_raw) = self.section_raw(&doc, &section) else {
            return json!({"error": {"rule": "unknown-section", "message": format!(include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-chat/no-section-in-the-graph-for-a-64836.md")), doc, section)}});
        };
        let path = self.project.root.join(&doc);
        let old_full = match crate::vfs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                return json!({"error": {"rule": "read-failed", "message": format!("{}: {}", doc, e)}})
            }
        };
        // The insertion point: after the quote located inside the named section, or at
        // the section's end. A quote elsewhere in the document is not this section's.
        let window = Some(sec_raw.trim())
            .filter(|raw| !raw.is_empty())
            .and_then(|raw| old_full.find(raw).map(|b| (b, b + raw.len())));
        let edit = match args["after_quote"].as_str() {
            Some(_) if window.is_none() => {
                return json!({"error": {"rule": "stale-anchor", "message": format!(
                    "section {}#{} drifted from the document on disk; compile first", doc, section)}})
            }
            Some(q) => match window.and_then(|(wb, we)| {
                crate::md::locate_bytes(&old_full[wb..we], q).map(|(_, e)| wb + e)
            }) {
                Some(at) => ProseEdit {
                    doc: doc.clone(),
                    section: section.clone(),
                    old_text: String::new(),
                    new_text: text.clone(),
                    full: format!(
                        "{}\n\n{}{}",
                        old_full[..at].trim_end_matches('\n'),
                        crate::store::paragraph(&old_full, &text),
                        &old_full[at..]
                    ),
                    old_full,
                },
                None => {
                    return json!({"error": {"rule": "stale-anchor", "message": format!(
                        include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-chat/after-quote-does-not-locate-in-copy-ce5d1.md")), doc, section)}})
                }
            },
            None => match ProseEdit::locate(&doc, &section, Some(&sec_raw), &old_full, "", &text) {
                Ok(e) => e,
                Err(e) => return json!({"error": {"rule": "stale-anchor", "message": e}}),
            },
        };
        let entities: Vec<String> = args["entities"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        self.dual_commit(
            edit,
            &[("upsert_requirement", json!({"statement": statement, "entities": entities, "section": format!("{}#{}", doc, section), "quote": text}))],
            &doc,
            &args["reason"],
        )
    }

    pub(super) fn retract_requirement(&self, args: &Value) -> Value {
        let rid = args["id"].as_str().unwrap_or_default();
        let reason = args["reason"].as_str().unwrap_or_default();
        let store = Store::load(&self.out);
        let rid = store.resolve_id(rid).to_string();
        let Some(r) = store.graph.requirements.get(&rid) else {
            return json!({"error": {"rule": "unknown-id", "message": format!("unknown requirement `{}`", rid)}});
        };
        let src = match select_requirement_source(&r.sources, args) {
            Ok(Some(src)) => src,
            Ok(None) => {
                return json!({"error": {"rule": "not-quoted", "message": format!(
                "{} has no sentence in the documents ({}); retract the decree or derivation instead", rid, crate::session::provenance_line(r))}})
            }
            Err(error) => return error,
        };
        let edit = match source_prose_edit(&self.project.root, src, "") {
            Ok(edit) => edit,
            Err(error) => return error,
        };
        let graph_args = json!({
            "id": rid, "reason": reason,
            "section": format!("{}#{}", src.doc, src.section), "quote": src.quote
        });
        drop(store);
        self.dual_commit(
            edit,
            &[("remove_requirement_source", graph_args)],
            &rid,
            &args["reason"],
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn init_project(&self) -> Value {
        let root = &self.project.root;
        if root.join(crate::document_sets::CONFIG).vexists() {
            return json!({"error": {"rule": "already-a-project", "message": "jazyk.toml already exists here"}});
        }
        let path = root.join(crate::document_sets::CONFIG);
        let written = path
            .parent()
            .map_or(Ok(()), crate::vfs::create_dir_all)
            .and_then(|_| crate::vfs::write(&path, crate::cli::INIT_TOML));
        if let Err(e) = written {
            return json!({"error": {"rule": "write-failed", "message": format!("{}: {}", path.display(), e)}});
        }
        let made = match crate::cli::init_scaffold(root) {
            Ok(made) => made,
            Err(e) => return json!({"error": {"rule": "write-failed", "message": e}}),
        };
        json!({"initialized": root.display().to_string(), "created": made,
               "next": SERVING.get("init-next")})
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn init_project(&self) -> Value {
        json!({"error": "the browser backend does not scaffold a project"})
    }

    // Edits the allowlisted keys under the project lock and a configuration hash, never
    // while a build runs. The agent, executor, and model settings stay out of reach.
    // Mirrors docs/frontends/acp.md#project-tools.
    pub(super) fn update_project_settings(&self, args: &Value) -> Value {
        const KEYS: [(&str, &[&str]); 4] = [
            ("workflow.compile", &["manual", "auto"]),
            ("workflow.generate", &["manual", "auto"]),
            ("workflow.worker", &["internal", "agent", "any"]),
            ("gen.worker", &["agentic", "pipeline"]),
        ];
        let supported = || KEYS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ");
        let Some(settings) = args["settings"].as_object() else {
            return json!({"error": {"rule": "missing-argument", "message": "settings is required: a map of key to value"}});
        };
        if !self.initialized() {
            return json!({"error": {"rule": "not-a-project", "message":
                "no jazyk.toml here to edit; call init_project first"}});
        }
        for (key, value) in settings {
            let Some((_, allowed)) = KEYS.iter().find(|(k, _)| k == key) else {
                return json!({"error": {"rule": "unsupported-key", "message": format!(
                    "`{}` is not editable here; supported: {}", key, supported())}});
            };
            let Some(value) = value.as_str() else {
                return json!({"error": {"rule": "bad-value", "message": format!("`{}` takes a string value", key)}});
            };
            if !allowed.is_empty() && !allowed.contains(&value) {
                return json!({"error": {"rule": "bad-value", "message": format!(
                    "`{}` takes one of {}", key, allowed.join(", "))}});
            }
            // `auto` is a standing approval of all future work: only a human makes
            // it (docs/compiler/control-plane.md#modes-and-releases).
            if matches!(key.as_str(), "workflow.compile" | "workflow.generate") && value == "auto" {
                return json!({"error": {"rule": "needs-human", "message": format!(
                    include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-chat/key-auto-lets-work-run-with-no-dc569.md")), key = key)}});
            }
        }
        let Some(base) = args["baseHash"].as_str() else {
            return json!({"error": {"rule": "missing-argument", "message":
                "baseHash is required: the configuration hash list_document_sets returns"}});
        };
        let root = &self.project.root;
        let Ok(_project) = crate::document_sets::ProjectLock::acquire(root, "project.lock") else {
            return json!({"error": {"rule": "project-busy", "message":
                "another project configuration write is in progress; retry"}});
        };
        let before = match crate::document_sets::Workspace::load(root) {
            Ok(w) => w,
            Err((_, e)) => return json!({"error": {"rule": "bad-config", "message": e}}),
        };
        let path = root.join(crate::document_sets::CONFIG);
        let Ok(_config) = crate::document_sets::ProjectLock::acquire(root, "config.lock") else {
            return json!({"error": {"rule": "project-busy", "message": "another configuration edit is in progress; retry"}});
        };
        let old_full = match crate::vfs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                return json!({"error": {"rule": "read-failed", "message": format!("{}: {}", path.display(), e)}})
            }
        };
        if crate::model::hash_hex(&old_full) != base || before.hash != base {
            return json!({"error": {"rule": "stale-config", "message":
                include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-chat/configuration-changed-call-list-document-sets-for-c1210.md"))}});
        }
        let mut full = old_full.clone();
        for (key, value) in settings {
            let (section, k) = key.split_once('.').unwrap_or(("", key.as_str()));
            full = match try_toml_set(&full, section, k, value.as_str().unwrap_or_default()) {
                Ok(text) => text,
                Err(e) => return json!({"error": {"rule": "bad-config", "message": e}}),
            };
        }
        if let Err((_, e)) = crate::document_sets::Workspace::parse(root, &full, true) {
            return json!({"error": {"rule": "bad-config", "message": e}});
        }
        if let Err(e) = self.write_edit(crate::document_sets::CONFIG, &old_full, &full, &full) {
            return json!({"error": {"rule": "write-failed", "message": e}});
        }
        drop(_config);
        crate::agents_md::sync(root).report();
        json!({"updated": settings.keys().cloned().collect::<Vec<_>>(),
               "hash": crate::model::hash_hex(&full),
               "note": "jazyk.toml edited in place; a running GUI reloads it live"})
    }
}

// Minimal line edit on a TOML text: set `key = "value"` inside `[section]`, appending
// the section or the key when missing, touching nothing else. A text that does not
// parse, or a section path that names a non-table value, comes back unchanged.
pub fn toml_set(text: &str, section: &str, key: &str, value: &str) -> String {
    try_toml_set(text, section, key, value).unwrap_or_else(|_| text.to_string())
}

// The same edit, saying why it cannot apply instead of panicking or guessing.
pub fn try_toml_set(text: &str, section: &str, key: &str, value: &str) -> Result<String, String> {
    let mut document = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("{} does not parse: {}", crate::document_sets::CONFIG, e))?;
    let mut table: &mut dyn toml_edit::TableLike = document.as_table_mut();
    let mut path = String::new();
    for part in section.split('.').filter(|p| !p.is_empty()) {
        path = if path.is_empty() {
            part.to_string()
        } else {
            format!("{path}.{part}")
        };
        table = table
            .entry(part)
            .or_insert(toml_edit::Item::Table(toml_edit::Table::new()))
            .as_table_like_mut()
            .ok_or_else(|| {
                format!(
                    "`{path}` is not a table in {}",
                    crate::document_sets::CONFIG
                )
            })?;
    }
    if table.get(key).is_some_and(|item| item.is_table_like()) {
        return Err(format!(
            "`{key}` is a table in {}, not a value",
            crate::document_sets::CONFIG
        ));
    }
    table.insert(key, toml_edit::value(value));
    Ok(document.to_string())
}
