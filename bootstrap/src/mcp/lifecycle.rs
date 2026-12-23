use super::*;
use crate::tools::ToolError;
use std::path::Path;

struct CheckpointBoard {
    // What the commit before it wrote, nodes, sections, and documents, while the checks
    // about it did not run yet.
    unchecked: BTreeSet<String>,
    // What a conversation reads about the rest of what the commit wrote.
    beside: Option<super::beside::Beside>,
    board: crate::board::Board,
    config_hash: String,
    doc_hashes: BTreeMap<String, String>,
    control: crate::control::Control,
}

impl CheckpointBoard {
    fn inputs_match(&self, project: &crate::project::Project, out: &Path) -> bool {
        let _phase = crate::sys::CheckpointTrace::phase("post_commit_input_check");
        let committed = self.board.committed_generation;
        Store::matches_committed_generation(out, committed)
            && self.config_hash == project.config_hash
            && self.control == crate::control::Control::load(project, out)
            && self.doc_hashes == crate::control::current_doc_hashes(project)
            && Store::matches_committed_generation(out, committed)
    }
}

// The write tools of a batch: its goal kinds' toolset without the reads and the goal
// tools.
fn write_tools(kinds: &[String]) -> Vec<&'static str> {
    let refs: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let mut tools = toolset_for_kinds(&refs);
    tools.retain(|t| {
        !crate::tools::READ_TOOLS.contains(t)
            && !crate::tools::GOAL_TOOLS.contains(t)
            && *t != crate::tools::FEEDBACK_TOOL
            && *t != crate::tools::SPEND_TOOL
    });
    tools
}

// The refusal of a write that no goal of the batch may make.
pub(super) fn not_of_batch(tool: &str, kinds: &[String]) -> ToolError {
    ToolError::new(
        "wrong-toolset",
        format!(
            "`{tool}` is not part of a {} batch; this batch's write tools: {}",
            kinds.join("+"),
            write_tools(kinds).join(", ")
        ),
    )
}

// The writes of one `stage` call: what was accepted, what was refused, and what the batch
// says once for all of them. Mirrors docs/compiler/tools.md#compilation-tools.
#[derive(Default)]
struct Staging {
    // An agent in a conversation reads neither the status block nor the backlog.
    conversation: bool,
    accepted: usize,
    results: Vec<Value>,
    // How many writes were refused, and one entry for each that has a reason of its own.
    refused: usize,
    rejected: Vec<Value>,
    // What a write can call a refused entity, with the place of its entry.
    missing: Vec<([String; 2], usize)>,
    opens: Vec<Value>,
    status: Value,
    claims: Vec<Claim>,
}

// The claim an entry for a section makes, and the result that names its goal.
struct Claim {
    edit: usize,
    result: usize,
    section: String,
    why: String,
}

impl Staging {
    // One write, under the gates of a call of its own.
    fn write(
        &mut self,
        session: &mut ToolSession,
        tool: &str,
        arguments: &Value,
    ) -> Result<Value, ToolError> {
        let kinds = session.scope.kinds();
        if !write_tools(&kinds).contains(&tool) {
            return Err(not_of_batch(tool, &kinds));
        }
        if !arguments.is_object() {
            let why = "arguments must be an object".into();
            return Err(ToolError::new("bad-args", why));
        }
        let reply = self.run(session, tool, arguments)?;
        self.accepted += 1;
        Ok(reply)
    }

    fn run(
        &mut self,
        session: &mut ToolSession,
        tool: &str,
        arguments: &Value,
    ) -> Result<Value, ToolError> {
        let mut reply = session.dispatch(tool, arguments)?;
        if let Some(fields) = reply.as_object_mut() {
            let opens = fields.remove("opens");
            for goal in opens.iter().flat_map(Value::as_array).flatten() {
                let kind = goal.as_str().and_then(|line| line.split(' ').next());
                let told = !self.conversation || kind.is_some_and(comes_before_backlog);
                if told && !self.opens.contains(goal) {
                    self.opens.push(goal.clone());
                }
            }
            let status = fields.remove("status").filter(|_| !self.conversation);
            if let Some(status) = status {
                self.status = status;
            }
            fields.remove("opensRepeated");
        }
        Ok(reply)
    }

    fn refuse(&mut self, edit: usize, at: &str, tool: &str, arguments: &Value, why: ToolError) {
        self.refused += 1;
        let mut place = json!({"edit": edit});
        for (key, value) in [("at", at), ("tool", tool)] {
            if !value.is_empty() {
                place[key] = json!(value);
            }
        }
        // It names an entity this call refused, so it waits for that one.
        let mut missing = self.missing.iter();
        let missing = missing.find(|(names, _)| why.rule == "unknown-id" && uses(arguments, names));
        if let Some((_, reason)) = missing {
            return push(&mut self.rejected[*reason]["waiting"], place);
        }
        if let Some(name) = arguments["name"]
            .as_str()
            .filter(|_| tool == "upsert_entity")
        {
            let id = format!("ent:{}", crate::ids::slug(name));
            let names = [name.trim().to_lowercase(), id];
            self.missing.push((names, self.rejected.len()));
        }
        let mut entry = why.to_value();
        if let (Some(entry), Value::Object(place)) = (entry.as_object_mut(), place) {
            entry.extend(place);
        }
        self.rejected.push(entry);
    }

    // Everything one section states. The claim of its goal waits for the other entries.
    // Mirrors docs/compiler/tools.md#an-entry-for-a-section.
    fn section(&mut self, session: &mut ToolSession, edit: usize, entry: &Value) {
        let writes = match crate::tools::section_writes(entry) {
            Ok(writes) => writes,
            Err(unknown) => {
                let known = crate::tools::SECTION_FIELDS.join(", ");
                let fields = [("known", known.as_str()), ("unknown", &unknown)];
                let why = SERVING.fill("stage-section-fields", &fields);
                return self.refuse(edit, "", "", entry, ToolError::new("bad-args", why));
            }
        };
        let (accepted, refused) = (self.accepted, self.refused);
        let mut result = json!({"section": entry["section"]});
        let mut ids: Vec<Value> = Vec::new();
        for write in writes {
            let mut arguments = write.arguments;
            if let (Some(of), Some(fields)) = (write.of, arguments.as_object_mut()) {
                if ids[of].is_null() {
                    // It goes again with its requirement, which was refused.
                    ids.push(Value::Null);
                    continue;
                }
                fields.insert("requirement".into(), ids[of].clone());
            }
            let mut reply = match self.write(session, write.tool, &arguments) {
                Ok(reply) => reply,
                Err(why) => {
                    self.refuse(edit, &write.at, write.tool, &arguments, why);
                    ids.push(Value::Null);
                    continue;
                }
            };
            ids.push(reply["id"].clone());
            if write.list == "coverage" {
                result["coverage"] = arguments["state"].clone();
            } else {
                push(&mut result[write.list], reply["id"].clone());
            }
            if let Some(more) = reply.as_object_mut() {
                more.retain(|key, _| !["id", "created", "updated", "set"].contains(&key.as_str()));
                if !more.is_empty() {
                    more.insert("at".into(), json!(write.at));
                    push(&mut result["notes"], reply);
                }
            }
        }
        let why = entry["justification"].as_str().map_or("", str::trim);
        let claims = !why.is_empty() && self.refused == refused;
        if claims {
            self.claims.push(Claim {
                edit,
                result: self.results.len(),
                section: entry["section"].as_str().unwrap_or_default().to_string(),
                why: why.to_string(),
            });
        }
        if claims || self.accepted > accepted {
            self.results.push(result);
        }
    }

    // The claims come after every write of the call, so an entry can rest on a later one.
    fn claim_all(&mut self, session: &mut ToolSession) {
        for claim in std::mem::take(&mut self.claims) {
            match self.claim(session, &claim) {
                Ok(goal) => self.results[claim.result]["goal"] = json!(goal),
                Err(why) => {
                    let (at, tool) = ("justification", "mark_goal_done");
                    self.refuse(claim.edit, at, tool, &Value::Null, why)
                }
            }
        }
        // An entry that held a claim alone and lost it did nothing.
        let empty = |result: &Value| {
            let fields = result.as_object();
            fields.is_some_and(|fields| fields.len() == 1 && fields.contains_key("section"))
        };
        self.results.retain(|result| !empty(result));
    }

    fn claim(&mut self, session: &mut ToolSession, claim: &Claim) -> Result<String, ToolError> {
        let Some(goal) = session.section_goal(&claim.section)? else {
            let goals = session.scope.goal_ids().join(", ");
            let fields = [("section", claim.section.as_str()), ("goals", &goals)];
            let why = SERVING.fill("stage-section-goal", &fields);
            return Err(ToolError::new("unknown-goal", why));
        };
        let arguments = json!({"goal": goal, "justification": claim.why});
        self.run(session, "mark_goal_done", &arguments)?;
        Ok(goal)
    }

    fn reply(self) -> Value {
        let mut reply = json!({"accepted": self.accepted, "results": self.results});
        if self.refused > self.rejected.len() {
            reply["note"] = json!(SERVING.get("stage-refused-waiting"));
        }
        for (key, list) in [("rejected", self.rejected), ("opens", self.opens)] {
            if !list.is_empty() {
                reply[key] = json!(list);
            }
        }
        if !self.status.is_null() {
            reply["status"] = self.status;
        }
        reply
    }
}

// The goals an agent goes on with, or tells a person about. The others are backlog, or start
// on request.
fn comes_before_backlog(kind: &str) -> bool {
    crate::goals::is_extraction(kind) || crate::goals::blocked_on_human(kind) || kind == "retrace"
}

// Whether some value of a call is one of these names.
fn uses(arguments: &Value, names: &[String]) -> bool {
    match arguments {
        Value::String(text) => names.contains(&text.trim().to_lowercase()),
        Value::Array(items) => items.iter().any(|item| uses(item, names)),
        Value::Object(fields) => fields.values().any(|value| uses(value, names)),
        _ => false,
    }
}

// The refused writes of a `stage` reply, with the ones that wait for another.
fn refused_in(staged: &Value) -> usize {
    let entries = staged["rejected"].as_array().into_iter().flatten();
    entries
        .map(|entry| 1 + entry["waiting"].as_array().map_or(0, Vec::len))
        .sum()
}

// A conversation reads no list that says nothing.
// Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
fn drop_empty(reply: &mut Value, lists: &[&str]) {
    if let Some(reply) = reply.as_object_mut() {
        reply.retain(|key, value| {
            !lists.contains(&key.as_str()) || value.as_array().is_none_or(|list| !list.is_empty())
        });
    }
}

fn push(list: &mut Value, item: Value) {
    match list {
        Value::Array(items) => items.push(item),
        list => *list = json!([item]),
    }
}

fn goals_of(batch: &OpenBatch) -> Vec<String> {
    batch.goals.iter().map(|goal| goal.id.clone()).collect()
}

fn goal_row(goal: &Goal) -> Value {
    json!({"id": goal.id, "kind": goal.kind, "target": goal.target, "mandatory": goal.mandatory})
}

// The structured opening carries the same evidence as the session snapshot.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
fn opening_goal_row(goal: &Goal, store: &Store) -> Value {
    let mut row = goal_row(goal);
    match goal.kind.as_str() {
        "place-anchors" => {
            row["change"] = goal.change.clone();
            let proposals = store
                .status
                .alignment
                .iter()
                .find(|block| block.doc == goal.target)
                .map(|block| block.proposals.as_slice())
                .unwrap_or_default();
            row["alignmentProposals"] = Value::Array(
                proposals
                    .iter()
                    .map(|proposal| {
                        let mut row = json!(proposal);
                        let origin = crate::model::split_section_ref(&proposal.from)
                            .and_then(|(doc, section)| store.docs.get(&doc)?.sections.get(&section));
                        if let Some(origin) = origin {
                            row["originalSection"] = json!({
                                "section": proposal.from,
                                "excerpt": crate::align::original_section_excerpt(&origin.raw, proposal),
                            });
                        }
                        row
                    })
                    .collect(),
            );
        }
        "reconcile-section" => {
            row["change"] = goal.change.clone();
            row["pendingReevaluation"] = json!(crate::goals::read_again(store, goal));
        }
        _ => {}
    }
    row
}

// Every goal of the board, up to what one reply can hold.
// Mirrors docs/frontends/mcp.md#compilation-over-mcp.
fn whole_board(board: &crate::board::Board) -> Value {
    let mut v = board.answer();
    let Some(goals) = v["goals"].as_array_mut() else {
        return v;
    };
    let count = goals.len();
    goals.sort_by_key(|goal| goal["ready"] != true);
    let mut size = 0;
    let fits = goals.iter().position(|goal| {
        size += serde_json::to_string_pretty(goal).map_or(0, |text| text.len());
        size > crate::limits::BOARD_CHARS
    });
    let Some(shown) = fits.map(|fits| fits.max(1)).filter(|fits| *fits < count) else {
        return v;
    };
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for goal in goals.split_off(shown) {
        let kind = goal["kind"].as_str().unwrap_or_default();
        *kinds.entry(kind.to_string()).or_default() += 1;
    }
    v["leftOut"] = json!(kinds);
    // The batches name every goal once more.
    let mut compact = board.answer_compact();
    for list in ["batches", "moreBatches", "batchesNote"] {
        if let Some(short) = compact.get_mut(list) {
            v[list] = short.take();
        }
    }
    let cut = SERVING.fill(
        "board-cut",
        &[("shown", &shown.to_string()), ("count", &count.to_string())],
    );
    v["note"] = json!(match v["note"].as_str() {
        Some(note) => format!("{note}; {cut}"),
        None => cut,
    });
    v
}

impl McpServer {
    pub(crate) fn unfinished_work(&self) -> Option<Value> {
        if !self.modes.iter().any(|mode| mode == "compile") {
            return None;
        }
        let open = self.open.lock().unwrap();
        let batch = open.as_ref()?;
        if batch.goals.is_empty() || batch.session.done.is_some() {
            return None;
        }
        Some(json!({
            "batch":batch.id,
            "stagedMutations":batch.session.staged.len(),
            "unfinishedGoals":batch.session.unfinished_goals().iter().map(|goal| json!({"id":goal.goal,"kind":goal.kind,"target":goal.target})).collect::<Vec<_>>()
        }))
    }

    // ---- the compilation lifecycle ----

    // The serving's identity in leases: the running build's token when this serving
    // is part of one, its registration id otherwise, or a pid-scoped fallback when
    // the client never sent initialize.
    pub(super) fn worker_id(&self) -> String {
        if let Some(t) = &self.bridge.build_token {
            return t.clone();
        }
        self.worker
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.id().to_string())
            .unwrap_or_else(|| format!("agent-{}-{}", crate::sys::process_id(), self.serving_seq))
    }

    // The `goals` tool: the board with readiness sentences, gated and claimedBy, the
    // batches the scheduler would form, and the verdict with its counts when nothing
    // is open. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    pub(super) fn goals_answer(&self, args: &Value) -> Value {
        if self.conversational_graph_writer() {
            if let Err(refused) = self.hold_selection(args) {
                return refused;
            }
        }
        let full = args["full"].as_bool() == Some(true);
        let selection = self.held_selection();
        let mut board = self.own_board(&self.current_project());
        // An empty board with a stale `incomplete` verdict settles here: the tail is
        // deterministic and idempotent, and a lister that finds nothing to do may as
        // well say so truthfully. A dangling judged diagnostic settles the same way.
        // Sections that wait for their release leave nothing to settle.
        let settles = !board.verdict.converged() && board.unread() == 0;
        if board.open_mandatory() == 0
            && selection.is_none()
            && (settles || board.dangling_diags)
            && self.open.lock().unwrap().is_none()
        {
            let mut s = Store::load(&self.out);
            let quiet = crate::session::Trace::stderr(crate::session::TraceLevel::Quiet);
            crate::reconcile::finalize(&mut s, &self.current_project(), Vec::new(), None, &quiet);
            board = self.own_board(&self.current_project());
        }
        board.mark_own(&self.worker_id());
        board.keep_selected();
        let mut v = if full {
            whole_board(&board)
        } else {
            board.answer_compact()
        };
        if let Some(items) = &selection {
            v["selection"] = super::part::labels(items);
            v["elsewhere"] = json!(board.elsewhere().1);
            if let Some(read) = board.selection_read() {
                let whole = SERVING.fill(
                    "board-compact",
                    &[("count", &board.goals.len().to_string())],
                );
                v["note"] = match full {
                    true => json!(read),
                    false => json!(format!("{read}; {whole}")),
                };
                v.as_object_mut().and_then(|v| v.remove("verdict"));
            }
        }
        if !self.conversational_graph_writer() {
            v["committedGeneration"] = json!(board.committed_generation);
            v["previewGeneration"] = json!(board.generation);
        }
        if self.bridge.only.is_some() {
            if let Some(fin) = self.finished.lock().unwrap().as_ref() {
                v["note"] = json!(format!(
                    "this session is complete (batch `{}` committed); goals listed here belong to the next session",
                    fin
                ));
            }
        }
        match self.open_batches().as_slice() {
            [] => {}
            [batch] => v["openBatch"] = json!(SERVING.fill("open-batch", &[("batch", batch)])),
            several => {
                v["openBatch"] =
                    json!(SERVING.fill("open-batches", &[("batches", &several.join(", "))]))
            }
        }
        v
    }

    // The board this serving works from. A conversation takes the small batches of an edit in
    // one. Mirrors docs/frontends/mcp.md#one-batch-for-an-edit.
    fn own_board(&self, project: &crate::project::Project) -> crate::board::Board {
        let _selected = self.enter_selection();
        let held = self
            .conversational_graph_writer()
            .then(|| self.held_goals());
        crate::board::Board::compute_for(project, &self.out, held.as_ref(), |_, _, _| ()).0
    }

    // The goals of the batches this serving has open.
    fn held_goals(&self) -> BTreeSet<String> {
        let mut held = self.parked_goals();
        held.extend(self.open.lock().unwrap().iter().flat_map(goals_of));
        held
    }

    // The ones of the batches it put aside.
    fn parked_goals(&self) -> BTreeSet<String> {
        let parked = self.parked.lock().unwrap();
        parked.values().flat_map(goals_of).collect()
    }

    // The batches this serving has open, the active one and those put aside.
    fn open_batches(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.parked.lock().unwrap().keys().cloned().collect();
        ids.extend(self.open.lock().unwrap().as_ref().map(|o| o.id.clone()));
        ids.sort();
        ids
    }

    // Claim a goal batch: the named batch, the named goals when one batch holds them
    // all (one locality, one executor), the --only scope, or the next ready batch.
    // Opens the changeset and returns the assembled session prompt as `instructions`
    // and the initially loaded set as `package`.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    // A scoped serving whose batch already committed: the session's work is done, and
    // every later write, goal tool, done, or abandon says so instead of the
    // `no-open-batch` refusal that sends an agent back to begin_goals.
    // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
    pub(super) fn session_complete(&self) -> Option<Value> {
        if self.open.lock().unwrap().is_some() {
            return None;
        }
        self.session_complete_closed()
    }

    // The same answer for a caller that already holds the `open` lock and found no
    // batch: locking it again would deadlock.
    pub(super) fn session_complete_closed(&self) -> Option<Value> {
        self.bridge.only.as_ref()?;
        let fin = self.finished.lock().unwrap().clone()?;
        Some(
            json!({"error": {"rule": "session-complete", "message": format!(
            "this session is complete: batch `{}` committed at generation {}. Nothing is left to stage, mark, or commit in this session; end your turn now",
            fin, crate::store::read_generation(&self.out))}}),
        )
    }

    // An opened batch writes the pending document edits it was derived from, so its commit
    // finds the text it read. When another commit moved the store since, the documents are
    // read again, because that commit can have brought newer ones. A refused call writes
    // nothing. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    fn journal_pending_docs(&self, pending: &Option<(u64, crate::reconcile::ParsedDocs)>) {
        let Some((generation, parsed)) = pending else {
            return;
        };
        let mut current = Store::load_read_only(&self.out);
        if !current.load_errors.is_empty() {
            return;
        }
        if current.status.generation == *generation {
            current.sync_docs(parsed);
        } else {
            current.sync_docs(&crate::reconcile::parse_all(&self.current_project()).0);
        }
    }

    // Says beside a refused quote that its document changed after the batch read it.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    pub(super) fn note_newer_text(&self, o: &OpenBatch, reply: &mut Value) {
        let rejected = reply["rejected"].as_array().into_iter().flatten();
        let refused: Vec<&str> = std::iter::once(&reply["error"])
            .chain(rejected.map(|entry| &entry["error"]))
            .filter(|error| error["rule"] == "quote-not-found")
            .filter_map(|error| error["message"].as_str())
            .collect();
        if refused.is_empty() {
            return;
        }
        let now = crate::control::current_doc_hashes(&self.current_project());
        let read = o.session.snapshot.docs.iter();
        let docs: Vec<&str> = read
            .filter(|(doc, rec)| now.get(*doc) != Some(&rec.content_hash))
            .map(|(doc, _)| doc.as_str())
            .filter(|doc| refused.iter().any(|why| why.contains(doc)))
            .collect();
        if !docs.is_empty() {
            let docs = docs.join(", ");
            let why = SERVING.fill("quote-of-newer-text", &[("docs", &docs)]);
            reply["changedSince"] = json!(why);
        }
    }

    // What the reply of `done` says about sections of the batch that have newer text by now.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    fn newer_text(
        &self,
        o: &OpenBatch,
        board: &crate::board::Board,
        now: &BTreeMap<String, String>,
    ) -> Option<String> {
        if self.bridge.only.is_some() {
            return None;
        }
        let read = &o.session.snapshot.docs;
        let changed = |goal: &&Goal| {
            crate::goals::is_extraction(&goal.kind)
                && board.goal(&goal.id).is_some()
                && crate::board::target_doc(&goal.target)
                    .is_some_and(|doc| now.get(&doc) != read.get(&doc).map(|rec| &rec.content_hash))
        };
        let sections = o.goals.iter().filter(changed);
        let sections: Vec<&str> = sections.map(|goal| goal.target.as_str()).collect();
        let named = [("sections", sections.join(", "))];
        let named = named.each_ref().map(|(key, value)| (*key, value.as_str()));
        (!sections.is_empty()).then(|| SERVING.fill("newer-text-waits", &named))
    }

    pub(super) fn begin_goals(&self, params: &Value) -> Value {
        let args = &params["arguments"];
        let exact = args.get("reviewScope");
        if exact.is_some() {
            if let Err(error) = self.exact_review_allowed() {
                return error;
            }
            if args.as_object().is_some_and(|args| {
                args.keys()
                    .any(|key| !matches!(key.as_str(), "reviewScope" | "full" | "setId"))
            }) || args.get("full").is_some_and(|value| !value.is_boolean())
            {
                return super::review_scope::bad_request(
                    "reviewScope is an exclusive selector; full may be a boolean",
                );
            }
        } else if let Some(o) = self.open.lock().unwrap().as_ref() {
            return json!({"error": {"rule": "batch-open", "message": format!(
                "batch `{}` is already open with {} staged mutation(s); done or abandon_goals first",
                o.id, o.session.staged.len())}});
        }
        let exact = match exact.map(super::review_scope::request_items).transpose() {
            Ok(items) => items,
            Err(error) => return error,
        };
        // A scoped serving serves exactly one batch. Once it has committed, the goals
        // now open on the board belong to the next session; say so instead of the
        // wrong-target/stale refusal pair a confused agent bounces between.
        if self.bridge.only.is_some() {
            if let Some(fin) = self.finished.lock().unwrap().as_ref() {
                return json!({"error": {"rule": "session-complete", "message": format!(
                    "this session is complete: batch `{}` committed. Goals reopened since belong to the next session; finish without claiming more", fin)}});
            }
        }
        let conversation = self.conversational_graph_writer();
        if conversation && exact.is_none() {
            if let Err(refused) = self.hold_selection(args) {
                return refused;
            }
        }
        let _selected = exact.is_none().then(|| self.enter_selection());
        // The snapshot and the board derive from the same synced store.
        let mut opened = None;
        let super::review_scope::ReviewSnapshot {
            store,
            project,
            control,
            mut board,
            pending_docs,
            inputs,
        } = if exact.is_some() {
            match self.review_snapshot() {
                Ok(snapshot) => snapshot,
                Err(error) => return error,
            }
        } else {
            let mut store = Store::load(&self.out);
            let committed = store.status.generation;
            let project = self.current_project();
            let (parsed, _) = crate::reconcile::parse_all(&project);
            // In a conversation the documents wait for the commit.
            // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
            opened = conversation.then(|| store.opened(&parsed));
            store.sync_docs_in_memory(&parsed);
            let control = crate::control::Control::load(&project, &self.out);
            let board = crate::board::Board::derive(&store, &project, &control);
            super::review_scope::ReviewSnapshot {
                pending_docs: (store.status.generation != committed).then_some((committed, parsed)),
                store,
                project,
                control,
                board,
                inputs: None,
            }
        };
        let review = match exact
            .map(|items| super::review_scope::select(&store, &board, &project, items, None))
            .transpose()
        {
            Ok(review) => review,
            Err(error) => return error,
        };
        // An agent in a conversation has mostly edited a few sentences, so it takes them in
        // one batch, and its opening is short.
        // Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
        let listed = board.batches.clone();
        if conversation && review.is_none() {
            board.join_small(&store, &self.held_goals());
        }
        // A change that left nothing to read needs no batch, and what judges the graph is
        // other work. Mirrors docs/frontends/mcp.md#what-a-commit-writes.
        let named = |key: &str| !args[key].is_null();
        if conversation && review.is_none() && !named("batch") && !named("goals") {
            if let Some(reply) = self.take_in(&board) {
                return reply;
            }
        }
        let wanted_batch = args["batch"].as_str();
        let wanted_goals: Vec<String> = args["goals"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        // A scoped serving of a concurrent build's session takes the batch the build
        // opened under its id, with the goals the build registered that are still
        // open: a board re-derived since another session's commit numbers its
        // batches anew. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
        let registered: Option<crate::board::Batch> = self.bridge.only.as_ref().and_then(|only| {
            if wanted_batch.is_some_and(|b| b != only) {
                return None;
            }
            let entry = crate::control::leases(&self.out)
                .into_iter()
                .find(|l| &l.task == only && !l.goals.is_empty())?;
            if !wanted_goals.iter().all(|g| entry.goals.contains(g)) {
                return None;
            }
            // The build's command is the approval its sessions work under.
            let approved = |g: &str| self.bridge.build_token.is_some() && board.gated.contains(g);
            let goals: Vec<String> = entry
                .goals
                .into_iter()
                .filter(|g| board.open(g) || approved(g))
                .collect();
            let first = board.goal(goals.first()?)?;
            Some(crate::board::Batch {
                id: only.clone(),
                class: crate::goals::Class::parse(&first.class),
                tier: crate::goals::tier(&first.kind),
                executor: project
                    .executors
                    .resolve(&first.kind, &first.class)
                    .map(String::from),
                locality: String::new(),
                goals,
            })
        });
        let selected = if let Some(review) = &review {
            Some(&review.batch)
        } else if let Some(b) = registered.as_ref() {
            Some(b)
        } else if let Some(bid) = wanted_batch {
            // An earlier list can name a batch that has joined another one since.
            let mut batches = board.batches.iter().chain(&listed);
            batches.find(|b| b.id == bid)
        } else if !wanted_goals.is_empty() {
            // Named goals form one batch only when one scheduled batch already holds
            // them all: same locality, same tier, executors agreeing. A joined batch is
            // for goals of several (docs/frontends/mcp.md#one-batch-for-an-edit).
            let mut batches = listed.iter().chain(&board.batches);
            batches.find(|b| wanted_goals.iter().all(|g| b.goals.contains(g)))
        } else if let Some(only) = &self.bridge.only {
            board
                .batches
                .iter()
                .find(|b| b.id == *only || b.goals.iter().any(|g| g == only))
        } else {
            let next = board.next_batch(&self.held_goals());
            if next.is_none() && self.holds_all(&board) {
                return json!({"error": {"rule": "batch-open", "message": self.batches_held(),
                    "open": self.open_batches()}});
            }
            next
        };
        let Some(batch) = selected else {
            let unnamed = wanted_batch.is_none() && wanted_goals.is_empty();
            if let Some(read) = board.selection_read().filter(|_| unnamed) {
                return json!({"generation": board.generation,
                    "error": {"rule": "selection-done", "message": read}});
            }
            let mut v = board.answer_compact();
            // The board holds nothing to open because its sections wait for a release:
            // the refusal names it. Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
            let unnamed = wanted_batch.is_none() && self.bridge.only.is_none();
            let gated = board.compile_gated().filter(|_| {
                board.batches.is_empty()
                    || (unnamed && wanted_goals.is_empty())
                    || wanted_goals.iter().any(|id| {
                        board.gated.contains(id)
                            && board
                                .goal(id)
                                .is_some_and(|g| crate::goals::is_extraction(&g.kind))
                    })
            });
            if wanted_batch.is_none() && !wanted_goals.is_empty() {
                let unavailable: Vec<Value> = wanted_goals
                    .iter()
                    .filter_map(|id| match board.goal(id) {
                        None => Some(json!({"id": id, "state": "unknown"})),
                        Some(goal) if !board.open(id) || !board.is_ready(id) => {
                            Some(board.goal_json(goal))
                        }
                        Some(_) => None,
                    })
                    .collect();
                if !unavailable.is_empty() {
                    v["error"] = match gated {
                        Some(message) => json!({
                            "rule": "awaiting-release",
                            "message": message,
                            "unavailableGoals": unavailable,
                        }),
                        None => json!({
                            "rule": "named-goals-unavailable",
                            "message": "some named goals are unavailable; review their state and blockers, then pick ready goals from the current batches",
                            "unavailableGoals": unavailable,
                        }),
                    };
                    return v;
                }
            }
            if let Some(message) = gated {
                let error = json!({"rule": "awaiting-release", "message": message});
                if unnamed && wanted_goals.is_empty() {
                    return json!({"generation": board.generation, "error": error});
                }
                v["error"] = error;
                return v;
            }
            v["error"] = json!({"rule": "no-ready-batch", "message": match (wanted_batch, wanted_goals.is_empty()) {
                (Some(b), _) => format!("`{}` is not a batch on the current board; pick from the batches above", b),
                (None, false) => include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-lifecycle/the-named-goals-do-not-share-one-86eca.md")).to_string(),
                _ => "no batch is ready; the board above says why".to_string(),
            }});
            return v;
        };
        let mut batch = batch.clone();
        if review.is_some() {
            // This is a live opening, independent of the scheduler's transient ordinals.
            let mut nonce = [0; 16];
            if let Err(error) = getrandom::fill(&mut nonce) {
                return json!({"error":{"rule":"open-work-persistence","message":error.to_string()}});
            }
            batch.id = format!("b{}-{}", board.generation, u128::from_le_bytes(nonce));
        }
        let enabled = self.enabled_tools();
        if let Some(kind) = batch
            .goals
            .iter()
            .filter_map(|id| board.goal(id))
            .find_map(|goal| {
                crate::goals::kind(&goal.kind)
                    .filter(|kind| kind.toolset().iter().any(|tool| !enabled.contains(tool)))
                    .map(|_| goal.kind.as_str())
            })
        {
            return json!({"error":{"rule":"wrong-toolset","message":format!(
                "this serving cannot execute the {kind} batch; connect the generate, verify or all toolset for that work")}});
        }
        // A bridge serving scoped to one batch (or one of its goals) refuses
        // everything else, so a confused agent cannot claim the rest of the board.
        if let Some(only) = &self.bridge.only {
            if batch.id != *only && !batch.goals.iter().any(|g| g == only) {
                return json!({"error": {"rule": "wrong-target", "message": format!(
                    "this serving is scoped to `{}`; batch `{}` belongs to another session", only, batch.id)}});
            }
        }
        // A gated batch awaits its release; a serving carrying the build's own token is
        // approved by the build's command. Nothing else refuses: another worker's open
        // batch or a running build never blocks opening work, and commits synchronize
        // them. Mirrors docs/compiler/control-plane.md#workers-and-open-work.
        if self.bridge.build_token.is_none()
            && batch.goals.iter().any(|id| board.gated.contains(id))
        {
            let stage = batch
                .goals
                .iter()
                .filter(|id| board.gated.contains(*id))
                .filter_map(|id| crate::goals::parse_goal_id(id))
                .find_map(|(kind, _)| crate::board::Board::release_stage(kind))
                .unwrap_or("compile");
            return json!({"error": {"rule": "awaiting-release", "message": format!(
                "batch `{}` is awaiting release: `jazyk release {stage}` (or the GUI) approves it", batch.id)}});
        }
        if review.is_none() {
            if let Err(why) =
                crate::control::claim_goals(&self.out, &batch.id, &self.worker_id(), &batch.goals)
            {
                return json!({"error": {"rule": "store-newer", "message": why}});
            }
            if opened.is_none() {
                self.journal_pending_docs(&pending_docs);
            }
            self.note_opening(&batch.id);
        }
        let goals: Vec<Goal> = batch
            .goals
            .iter()
            .filter_map(|id| board.goal(id))
            .cloned()
            .map(|mut g| {
                if board.gated.contains(&g.id) {
                    g.state = crate::model::GoalState::Open;
                }
                g
            })
            .collect();
        let records: BTreeMap<String, Vec<String>> = goals
            .iter()
            .map(|g| (g.id.clone(), board.records_of(&g.id)))
            .collect();
        let known_open: BTreeSet<String> =
            board.open_goals().iter().map(|g| g.id.clone()).collect();
        // The assembled prompt and the loaded set, before the store moves into the
        // session. The first batch of a serving ships the agent contract, the goal
        // contracts, and the skills in full; later batches elide what the agent
        // already saw.
        let full = args["full"].as_bool() == Some(true);
        let small =
            conversation && !full && review.is_none() && crate::session::is_small(&store, &goals);
        let protocol = match (conversation, small) {
            (_, true) => crate::session::Protocol::SmallBatch,
            (true, _) => crate::session::Protocol::Conversation,
            _ => crate::session::Protocol::Serving,
        };
        let (loaded, mut skills) = if let Some(review) = &review {
            match review.initial_context(&store, &goals, self.context_budget) {
                Ok(context) => context,
                Err(error) => return error,
            }
        } else if small {
            // Its prompt holds what the goals need, so nothing beside their sections is loaded.
            let others = |target: &str| goals.iter().all(|goal| goal.target != target);
            let (loaded, mut skills) =
                crate::session::initial_loaded_excluding(&store, &goals, others);
            skills.forget("extraction");
            (loaded, skills)
        } else {
            crate::session::initial_loaded(&store, &goals)
        };
        let mut pb = crate::session::ProjectBlock::from_goals(
            &store,
            &board.goals,
            &goals,
            &control.compile,
        )
        .with_lint(&self.project.linting);
        pb.batch = batch.id.clone();
        let seen = match full {
            true => Delivered::default(),
            false => self.delivered.lock().unwrap().clone(),
        };
        let mut instructions = crate::session::session_prompt_elided(
            &store, &goals, &loaded, &skills, &pb, &seen, protocol,
        );
        // A first reply over the client's inline limit ships the skills as pointers
        // (docs/frontends/mcp.md#compilation-over-mcp).
        const INLINE_LIMIT: usize = 45_000;
        let inline_skills: Vec<String> = skills
            .rendered_names()
            .into_iter()
            .filter(|n| !seen.skills.contains(n))
            .collect();
        if instructions.len() > INLINE_LIMIT && !inline_skills.is_empty() {
            // An omitted payload has not entered this serving's model context.
            for name in &inline_skills {
                skills.forget(name);
            }
            let body = crate::session::session_prompt_elided(
                &store, &goals, &loaded, &skills, &pb, &seen, protocol,
            );
            instructions = format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/mcp-lifecycle/skills-not-inlined-the-reply-would-pass-cf6f3.md"
                )),
                inline_skills.join(", "),
                body
            );
        }
        let delivered_skills = skills.rendered_names();
        let delivered_kinds = crate::session::contract_keys(&store, &goals, protocol);
        let contract = crate::session::Contract::of(&store, &goals, protocol);
        let scope = WorkScope::for_batch(&batch.id, &goals);
        let kinds = scope.kinds();
        let write_tools = write_tools(&kinds);
        let mut reply = if self.bridge.packaged {
            // The bridge already delivered the contract as the session prompt.
            json!({
                "batch": batch.id,
                "goals": goals.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
                "note": include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-lifecycle/changeset-open-stage-findings-with-the-write-a81e7.md")),
            })
        } else {
            // Where `instructions` hold the evidence, a row only names its goal.
            let told = |goal: &Goal| small || (conversation && goal.kind == "place-anchors");
            let rows = goals.iter().map(|goal| match told(goal) {
                true => goal_row(goal),
                false => opening_goal_row(goal, &store),
            });
            let mut reply = json!({
                "batch": batch.id,
                "goals": rows.collect::<Vec<_>>(),
                "instructions": instructions,
                "writeTools": write_tools,
            });
            // The instructions of a conversation say the rest.
            if !conversation {
                let pinned: BTreeSet<String> = goals.iter().map(|g| g.target.clone()).collect();
                let (index, chars) = (skills.index_line(), skills.rendered_chars());
                reply["package"] = json!(loaded.render_status(&index, chars, &pinned));
                reply["readTools"] = json!(crate::tools::READ_TOOLS);
                reply["goalTools"] = json!(crate::tools::GOAL_TOOLS);
                reply["finishTool"] = json!("done");
                reply["next"] = json!(SERVING.get("begin-goals-next"));
            }
            reply
        };
        let mut session = ToolSession::new(store, scope, self.mutation_limit, self.context_budget);
        session.loaded = loaded;
        session.skills = skills;
        session.gen = self.current_gen_settings();
        session.lint = self.project.linting.clone();
        session.caller = self.caller(&kinds.join("+"), &batch.id);
        let mut opening = OpenBatch {
            work: None,
            heartbeat: None,
            config_hash: project.config_hash.clone(),
            id: batch.id,
            goals,
            records,
            known_open,
            unread: board.waiting_to_read(),
            opened,
            session,
            rounds: 0,
        };
        if let Some(review) = review {
            let work_lock = match crate::open_work::Lock::acquire(&self.out) {
                Ok(lock) => lock,
                Err(error) => return json!({"error":{"rule":"open-work-busy","message":error}}),
            };
            let current = self.current_project();
            if !inputs.is_some_and(|(generation, hashes)| {
                current.config_hash == project.config_hash
                    && current.config_error == project.config_error
                    && crate::control::Control::load(&current, &self.out) == control
                    && crate::control::current_doc_hashes(&current) == hashes
                    && Store::matches_committed_generation(&self.out, generation)
            }) {
                return json!({"error":{"rule":"review-snapshot-moved","message":"graph, release, or source inputs changed during exact selection; retry the same reviewScope to check each fingerprint again"}});
            }
            let worker = self.worker_id();
            if let Err(why) =
                crate::control::claim_goals(&self.out, &opening.id, &worker, &batch.goals)
            {
                return json!({"error":{"rule":"open-work-persistence","message":why}});
            }
            let record = match self.create_work_record(&opening) {
                Ok(record) => record,
                Err(error) => {
                    crate::control::release_lease(&self.out, &opening.id, &worker);
                    return json!({"error":{"rule":"open-work-persistence","message":error}});
                }
            };
            self.journal_pending_docs(&pending_docs);
            drop(work_lock);
            reply["reviewScope"] = json!(review.scope);
            reply["reviewEndpoints"] = json!(review.endpoints);
            reply["workId"] = json!(record.receipt.id);
            reply["ownerToken"] = json!(record.receipt.owner);
            reply["epoch"] = json!(record.receipt.epoch);
            reply["warnings"] = json!([]);
            reply["conflictNotices"] = json!([]);
            opening.work = Some(record.receipt);
            self.work_heartbeat(&mut opening);
            self.note_opening(&opening.id);
            // Preserve the previous active batch until the new one is durable.
            let mut open = self.open.lock().unwrap();
            if let Some(previous) = open.replace(opening) {
                self.parked
                    .lock()
                    .unwrap()
                    .insert(previous.id.clone(), previous);
            }
        } else {
            *self.open.lock().unwrap() = Some(opening);
        }
        let mut delivered = self.delivered.lock().unwrap();
        delivered.read(contract);
        delivered.skills.extend(delivered_skills);
        delivered.kinds.extend(delivered_kinds);
        reply
    }

    fn note_opening(&self, batch: &str) {
        // The graph as this batch sees it, for replays (docs/compiler/sessions.md#snapshots).
        crate::store::snapshot_graph(&self.out, batch);
        if let Some(h) = self.worker.lock().unwrap().as_mut() {
            h.refresh(Some(batch));
        }
    }

    // The `stage` tool: several writes of the open batch in one call. Each entry faces the
    // gates of a call of its own, and a refused one leaves the others staged.
    // Mirrors docs/compiler/tools.md#compilation-tools.
    pub(super) fn stage(&self, args: &Value) -> Value {
        let mut open = self.open.lock().unwrap();
        let Some(o) = open.as_mut() else {
            return self.session_complete_closed().unwrap_or_else(|| {
                json!({"error": {"rule": "no-open-batch", "message": "no batch is open; begin_goals first"}})
            });
        };
        self.stage_into(o, &args["edits"])
    }

    fn stage_into(&self, o: &mut OpenBatch, edits: &Value) -> Value {
        let Some(edits) = edits.as_array().filter(|edits| !edits.is_empty()) else {
            return json!({"error": {"rule": "bad-args", "message": "edits must be a non-empty list of {tool, arguments} or of entries for a section"}});
        };
        o.rounds += 1;
        crate::control::refresh_lease(&self.out, &o.id, &self.worker_id());
        let mut staging = Staging {
            conversation: self.conversational_graph_writer(),
            ..Default::default()
        };
        for (index, edit) in edits.iter().enumerate() {
            if crate::tools::is_section(edit) {
                staging.section(&mut o.session, index, edit);
                continue;
            }
            let tool = edit["tool"].as_str().unwrap_or_default();
            let arguments = &edit["arguments"];
            match staging.write(&mut o.session, tool, arguments) {
                Ok(reply) => staging.results.push(reply),
                Err(why) => staging.refuse(index, "", tool, arguments, why),
            }
        }
        staging.claim_all(&mut o.session);
        let mut reply = staging.reply();
        self.note_newer_text(o, &mut reply);
        reply
    }

    // The `done` tool: run the batch gates, commit atomically, re-derive the board,
    // and run the deterministic tail when the board empties.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    pub(super) fn done_batch(&self, params: &Value) -> Value {
        let _trace = crate::sys::CheckpointTrace::start();
        if let Some(v) = self.session_complete() {
            return v;
        }
        let mut open = self.open.lock().unwrap();
        let Some(mut o) = open.take() else {
            return json!({"error": {"rule": "no-open-batch", "message": "no batch is open; begin_goals first"}});
        };
        // The last writes can come with the finish. A refused one commits nothing.
        // Mirrors docs/compiler/tools.md#compilation-tools.
        let mut arguments = params["arguments"].clone();
        let edits = arguments
            .as_object_mut()
            .and_then(|arguments| arguments.remove("edits"))
            .filter(|edits| !edits.is_null() && edits.as_array().is_none_or(|e| !e.is_empty()));
        let mut staged = edits.map(|edits| self.stage_into(&mut o, &edits));
        if let Some(staged) = staged.as_mut() {
            let refused = refused_in(staged);
            if !staged["error"].is_null() {
                *open = Some(o);
                return staged.take();
            }
            if refused > 0 {
                *open = Some(o);
                let fields = [
                    ("count", refused.to_string()),
                    ("staged", staged["accepted"].to_string()),
                ];
                let fields = fields
                    .each_ref()
                    .map(|(name, value)| (*name, value.as_str()));
                let why = SERVING.fill("done-edits-refused", &fields);
                return json!({
                    "error": {"rule": "edits-refused", "message": why},
                    "staged": staged.take(),
                });
            }
        }
        // The same batch gates an in-process session faces: every goal resolved or
        // failed, coverage contract, stale anchors, undecided proposals.
        if let Err(e) = o.session.dispatch("done", &arguments) {
            let mut v = e.to_value();
            if let Some(staged) = staged {
                v["staged"] = staged;
            }
            crate::control::refresh_lease(&self.out, &o.id, &self.worker_id());
            *open = Some(o); // the changeset stays open; repair and finish again
            return v;
        }
        let batch_id = o.id.clone();
        let read_sections = o.goals.iter().any(|g| crate::goals::is_extraction(&g.kind));
        let mut post_commit_board = None;
        let reuse_pair_scoring = o.session.staged.is_empty()
            && !o.goals.is_empty()
            && o.goals.iter().all(|goal| goal.kind == "rejudge-pair")
            && o.session.failed_goals().is_empty();
        let mut commit = || self.commit_open(&mut o, &mut post_commit_board);
        let mut reply = if reuse_pair_scoring {
            crate::store::with_pair_scoring_reuse(commit)
        } else {
            commit()
        };
        let landed = reply["error"].is_null();
        if let Some(mut staged) = staged {
            // The loaded set went with the batch.
            if let Some(staged) = staged.as_object_mut().filter(|_| landed) {
                staged.remove("status");
            }
            reply["staged"] = staged;
        }
        if !landed {
            *open = Some(o);
            return reply;
        }
        let conversation = self.conversational_graph_writer();
        if conversation {
            drop_empty(&mut reply, &["overwrites", "conflictNotices"]);
        }
        *self.finished.lock().unwrap() = Some(batch_id);
        drop(open);
        // The consumer that reads the last changed section, or empties the board of
        // mandatory work, runs the deterministic tail; optional goals stand aside, as
        // blocked ones do. A build runs the tail of its own sessions.
        // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
        let graph_kinds = crate::board::Board::graph_kinds();
        let ends = read_sections && self.bridge.only.is_none();
        let mandatory_ready = |b: &crate::board::Board| {
            b.ready_goals()
                .iter()
                .filter(|g| g.mandatory && graph_kinds.contains(&g.kind.as_str()))
                .filter(|g| !ends || crate::goals::is_extraction(&g.kind))
                .count()
        };
        // While other changed sections wait for a reader, the rest of the project keeps the
        // state it has. Mirrors docs/frontends/mcp.md#what-a-commit-writes.
        let reads_on = |b: &crate::board::Board| conversation && !b.waiting_to_read().is_empty();
        let project = self.current_project();
        let next_board = || {
            let _phase = crate::sys::CheckpointTrace::phase("next_board");
            self.own_board(&project)
        };
        let (unchecked, beside) = post_commit_board
            .as_mut()
            .map(|b| (std::mem::take(&mut b.unchecked), b.beside.take()))
            .unwrap_or_default();
        let tell = |now: &Store, reply: &mut Value| {
            if let Some(beside) = &beside {
                beside.tell(now, reply);
            }
        };
        let mut board = post_commit_board
            .filter(|snapshot| {
                params["arguments"]["beginNext"].as_bool() != Some(true)
                    && (conversation || mandatory_ready(&snapshot.board) > 0)
                    && snapshot.inputs_match(&project, &self.out)
            })
            .map(|snapshot| snapshot.board)
            .unwrap_or_else(next_board);
        let waits = reads_on(&board);
        if waits && !unchecked.is_empty() {
            let mut s = Store::load(&self.out);
            if self.check_written(&mut s, &mut reply, &unchecked) {
                board = next_board();
            }
            tell(&s, &mut reply);
        }
        if !waits && mandatory_ready(&board) == 0 {
            let mut s2 = Store::load(&self.out);
            if conversation {
                // The last commit left alone what others changed while its batch was open.
                let committed = s2.status.generation;
                s2.sync_docs(&crate::reconcile::parse_all(&project).0);
                if s2.status.generation != committed {
                    s2.sweep();
                }
            }
            let quiet = crate::session::Trace::stderr(crate::session::TraceLevel::Quiet);
            let report = crate::reconcile::finalize(
                &mut s2,
                &self.current_project(),
                Vec::new(),
                None,
                &quiet,
            );
            tell(&s2, &mut reply);
            // The counts are the project's, and an agent took them for its own.
            // Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
            reply["verdict"] = match conversation {
                true => json!(s2.status.verdict.state),
                false => json!(report.verdict),
            };
            if let Some(why) = &report.unsaved {
                reply["unsaved"] = json!(why);
            }
            if !conversation {
                reply["coveragePct"] = json!(report.coverage_pct);
            }
            // The verdict never travels alone (docs/compiler/compilation.md#convergence).
            let counts = match conversation {
                true => s2.open_rules(|_| true),
                false => s2.open_diag_counts(),
            };
            if !counts.is_empty() {
                reply["openDiagnostics"] = json!(counts);
            }
            if !counts.is_empty() && !conversation {
                reply["diagnosticsNote"] = json!(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/mcp-lifecycle/open-diagnostics-stand-in-the-graph-the-f6b3c.md"
                )));
            }
            let board2 = self.own_board(&self.current_project());
            if report.blocked > 0 && !conversation {
                // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
                let note = include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/mcp-lifecycle/blocked-goals.md.mustache"
                ));
                let (release, person) = board2.blocked_on();
                let some = |n: usize| (n > 0).then_some(n);
                let counts = json!({"release": some(release), "person": some(person)});
                let note = crate::payload::render_mustache(note, &counts);
                reply["verdictNote"] = json!(note.expect("valid embedded note").trim_end());
            }
            if mandatory_ready(&board2) == 0 {
                // The generation rows that became ready ride under `ready`
                // (docs/frontends/mcp.md#compilation-over-mcp).
                let generate: Vec<String> = board2
                    .ready_goals()
                    .iter()
                    .filter(|g| g.kind == "generate")
                    .map(|g| g.target.clone())
                    .collect();
                // Optional goals stand aside for the verdict but stay claimable:
                // say so, or "nothing pending" contradicts the next goals reply.
                let optional_ready = board2
                    .ready_goals()
                    .iter()
                    .filter(|g| !g.mandatory && graph_kinds.contains(&g.kind.as_str()))
                    .count();
                // Failed goals and unread sections stand between the board and
                // convergence: say so instead of "converged"
                // (docs/frontends/mcp.md#compilation-over-mcp).
                let failed = s2.status.failed.len();
                let gated = board2.compile_gated();
                let counts = board2.counts();
                let waiting = counts.open - counts.backlog - counts.unread;
                let converged = failed == 0 && waiting == 0 && gated.is_none();
                let mut parts: Vec<String> = Vec::new();
                if failed > 0 {
                    parts.push(
                        SERVING.fill("compile-incomplete", &[("failed", &failed.to_string())]),
                    );
                } else if waiting > 0 {
                    parts.push(SERVING.fill("compile-waiting", &[("count", &waiting.to_string())]));
                } else if converged {
                    let state = match conversation {
                        true => "conversation-converged",
                        false => "compile-converged",
                    };
                    parts.push(SERVING.get(state).to_string());
                }
                parts.extend(gated.clone());
                if conversation {
                    // What judges the graph starts when somebody asks for it.
                    if converged && counts.backlog > 0 {
                        parts.push(SERVING.get("conversation-backlog").to_string());
                    }
                } else if converged && counts.backlog > 0 {
                    parts.push(
                        SERVING.fill("backlog-left", &[("count", &counts.backlog.to_string())]),
                    );
                } else if optional_ready > 0 {
                    parts.push(
                        SERVING.fill("optional-ready", &[("count", &optional_ready.to_string())]),
                    );
                }
                if !generate.is_empty() {
                    parts.push(SERVING.fill(
                        "generation-ready",
                        &[("count", &generate.len().to_string())],
                    ));
                }
                if parts.len() == 1 && gated.is_none() && waiting == 0 && !conversation {
                    parts.push(SERVING.get("nothing-pending").to_string());
                }
                reply["next"] = json!(parts.join("; "));
                if !conversation || !generate.is_empty() {
                    reply["ready"] = json!({"generate": generate});
                }
                // beginNext stops at convergence: an agent told to converge once held
                // an optional batch it had not asked for, and the note above says how
                // to take it (docs/frontends/mcp.md#compilation-over-mcp).
                return reply;
            }
            // The checks can surface new work (rare); name its first batch, never the
            // whole board (a novel's board of 205 bind goals once came back as a
            // 508k-character reply the agent could not read).
            reply["next"] = self.batch_after(&board2);
            return reply;
        }
        // beginNext claims the next ready batch in the same call, saving a round
        // trip per batch. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
        if params["arguments"]["beginNext"].as_bool() == Some(true) {
            let began = self.begin_goals(&json!({"arguments": {}}));
            if began["error"].is_null() {
                reply["began"] = began;
                // A session that reached its own stopping point after the claim
                // releases the batch untouched (docs/frontends/mcp.md#compilation-over-mcp).
                reply["beganNote"] = json!(SERVING.get("began-note"));
                return reply;
            }
        }
        // `next` names the next ready batch by id with its goals, never the whole
        // board: a board reply carries every open goal with its contract paragraph
        // and once ran to 169k characters. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
        reply["next"] = self.batch_after(&board);
        reply
    }

    // What `done` says about the work after it.
    fn batch_after(&self, board: &crate::board::Board) -> Value {
        match board.next_batch(&self.held_goals()) {
            Some(b) => {
                let mut v = board.batch_json(b);
                v["note"] = json!(SERVING.fill("next-batch", &[("batch", &b.id)]));
                v
            }
            None => {
                let held = self.holds_all(board).then(|| self.batches_held());
                let waits = held.or_else(|| board.compile_gated());
                let waits = waits.or_else(|| board.selection_read());
                let note = waits.unwrap_or_else(|| SERVING.get("no-batch-ready").to_string());
                match self.conversational_graph_writer() {
                    true => json!(note),
                    false => json!({"note": note}),
                }
            }
        }
    }

    // Whether the open batches of this serving hold every goal that is ready.
    fn holds_all(&self, board: &crate::board::Board) -> bool {
        let held = self.held_goals();
        let mut ready = board.batches.iter().flat_map(|b| &b.goals);
        !board.batches.is_empty() && ready.all(|g| held.contains(g))
    }

    fn batches_held(&self) -> String {
        SERVING.fill(
            "batches-held",
            &[("batches", &self.open_batches().join(", "))],
        )
    }

    // The refusal of a commit that no release covers. One for the text the batch read does,
    // also when the document changed since.
    // Mirrors docs/compiler/graph.md#a-document-that-changes-while-a-batch-is-open.
    fn unreleased(&self, o: &OpenBatch) -> Option<Value> {
        use crate::board::Board;
        if self.bridge.build_token.is_some() {
            return None;
        }
        let project = self.current_project();
        let control = crate::control::Control::load(&project, &self.out);
        let read = &o.session.snapshot;
        let mut left = (o.goals.iter()).filter(|g| Board::awaits_release(read, &control, g));
        left.clone().next()?;
        let _phase = crate::sys::CheckpointTrace::phase("release_check");
        let board = Board::compute(&project, &self.out);
        left.clone().find(|g| board.gated.contains(&g.id))?;
        let stage = left.find_map(|g| Board::release_stage(&g.kind))?;
        let gated = o.goals.iter().filter(|g| board.gated.contains(&g.id));
        let gated: Vec<&String> = gated.map(|g| &g.id).collect();
        let why = format!(
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/open-work/approval-required.md"
            )),
            stage
        );
        Some(json!({"error": {"rule": "awaiting-release", "message": why, "goals": gated}}))
    }

    // Land a batch whose gates passed: release the lease, apply the staged work with
    // the resolutions on the journal entry, clear the resolved goals' records,
    // persist the failed goals, un-park, and record the goals the commit opened.
    // Shared by `done` and the ephemeral end-of-input finish.
    fn commit_open(
        &self,
        o: &mut OpenBatch,
        post_commit_board: &mut Option<CheckpointBoard>,
    ) -> Value {
        let initial_load = crate::sys::CheckpointTrace::phase("initial_store_load");
        let current = Store::load(&self.out);
        drop(initial_load);
        if !current.load_errors.is_empty() {
            return json!({"error":{"rule":"store-unreadable","message":current.load_errors.join("; ")}});
        }
        let lock_wait = crate::sys::CheckpointTrace::phase("open_lock_wait");
        let work_lock = crate::open_work::Lock::acquire(&self.out);
        drop(lock_wait);
        let _work_lock = match work_lock {
            Ok(lock) => lock,
            Err(error) => return json!({"error":{"rule":"open-work-busy","message":error}}),
        };
        let _lock_held = crate::sys::CheckpointTrace::phase("open_lock_held");
        if let Some(receipt) = &o.work {
            match crate::open_work::read(&self.out, &receipt.id) {
                Ok(record)
                    if record.state == "committed"
                        && record.receipt.owner == receipt.owner
                        && record.receipt.epoch == receipt.epoch =>
                {
                    return record.result
                }
                Ok(record) => {
                    if let Err(error) = record.check(receipt) {
                        return json!({"error":{"rule":"open-work-owner","message":error}});
                    }
                }
                Err(error) => return json!({"error":{"rule":"open-work-owner","message":error}}),
            }
        }
        // A configuration write since the batch opened: refuse once, so the agent checks
        // its work against the new document sets; the next finish commits.
        let config = self.current_project().config_hash;
        if !o.config_hash.is_empty() && o.config_hash != config {
            o.config_hash = config;
            return json!({"error": {"rule": "config-moved", "message": include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-lifecycle/config-moved-4b2d9.md"))}});
        }
        // What the store was when the batch opened. One that opened in memory read ahead of it.
        let snapshot = o.session.snapshot.status.generation;
        let since = o.opened.as_ref().map_or(snapshot, |o| o.generation);
        if let Some(receipt) = &o.work {
            let generation = crate::store::read_generation(&self.out);
            for g in since + 1..=generation {
                if let Some(e) =
                    crate::goals::read_journal_entry(&crate::layout::journal_file(&self.out, g), g)
                {
                    if e.work_id.as_deref() == Some(&receipt.id) {
                        return json!({"committed":true,"workId":receipt.id,"generation":g,"overwrites":e.overwrites,"replayed":true});
                    }
                }
            }
        }
        if let Some(refused) = self.unreleased(o) {
            return refused;
        }
        let staged = o.session.staged.clone();
        let beside = self
            .conversational_graph_writer()
            .then(|| super::beside::Beside::new(current, &o.goals, &staged));
        let mut commit = o.session.commit(o.rounds, None);
        commit.work_id = o.work.as_ref().map(|r| r.id.clone());
        commit.actor = o
            .work
            .as_ref()
            .and_then(|r| crate::open_work::read(&self.out, &r.id).ok())
            .map(|r| r.identity);
        commit.validation = serde_json::to_value(&o.session).ok();
        commit.intake = self.intake(o);
        let resolved_ids: Vec<String> = commit.resolved.iter().map(|r| r.goal.clone()).collect();
        let failed = o.session.failed_goals();
        commit.progress = Some(crate::store::CommitProgress {
            clear_records: resolved_ids
                .iter()
                .flat_map(|id| o.records.get(id).cloned().unwrap_or_default())
                .collect(),
            failed: failed
                .iter()
                .filter_map(|(id, reason)| {
                    o.goals
                        .iter()
                        .find(|g| g.id == *id)
                        .map(|g| crate::model::FailedGoal {
                            goal: g.clone(),
                            reason: reason.clone(),
                        })
                })
                .collect(),
            finished: o.goals.iter().map(|g| g.id.clone()).collect(),
        });
        // Nobody reads the documents again: the commit takes in what the batch read, and newer
        // text is the next change.
        // Mirrors docs/compiler/graph.md#a-document-that-changes-while-a-batch-is-open.
        commit.all_or_nothing = true;
        let mut wrote = BTreeSet::new();
        let mut reply = json!({"committed": true, "batch": o.id, "applied": 0});
        let mut generation = None;
        // Commits are the only synchronization: a changeset staged against an older
        // generation rebases onto what landed since, or reports the conflicts and
        // stays open on the current generation. A writer landing between the check
        // and the commit makes the store refuse `store-moved`, and the check runs
        // again. Mirrors docs/compiler/graph.md#commit-conflicts.
        let pre_apply_load = crate::sys::CheckpointTrace::phase("pre_apply_store_load");
        let mut s = Store::load(&self.out);
        drop(pre_apply_load);
        for attempt in 0.. {
            if s.status.generation != since {
                commit.rebased_from = Some(since);
            }
            // A zero-mutation batch with resolutions still commits: the journal is where
            // a resolution's justification lives (docs/compiler/graph.md#journal).
            if staged.is_empty() && commit.resolved.is_empty() && failed.is_empty() {
                break;
            }
            let apply = crate::sys::CheckpointTrace::phase("apply");
            let report = s.apply(staged.clone(), &commit);
            drop(apply);
            if report.skipped.len() == 1
                && report.skipped[0].starts_with("store-moved")
                && attempt < 4
            {
                s = Store::load(&self.out);
                continue;
            }
            if !report.skipped.is_empty() {
                return json!({"error":{"rule":"commit-skipped","message":report.skipped.join("; ")}});
            }
            generation = Some(report.generation);
            reply["applied"] = json!(report.applied);
            reply["generation"] = json!(report.generation);
            crate::followups::name_swept(&mut reply, &report);
            let own = o
                .goals
                .iter()
                .filter_map(|g| crate::board::target_doc(&g.target));
            let own: BTreeSet<String> = own.collect();
            let brought: Vec<&String> = report.took_in.difference(&own).collect();
            if !brought.is_empty() {
                let docs = super::beside::first_names(brought.into_iter().cloned());
                reply["tookIn"] = json!(docs);
            }
            wrote.extend(report.took_in);
            wrote.extend(report.wrote);
            if let Some(from) = commit.rebased_from {
                reply["rebasedFrom"] = json!(from);
            }
            break;
        }
        if let Some(g) = generation {
            if let Some(entry) =
                crate::goals::read_journal_entry(&crate::layout::journal_file(&self.out, g), g)
            {
                reply["overwrites"] = json!(entry.overwrites);
            }
        }
        if let Some(receipt) = &o.work {
            match crate::open_work::read(&self.out, &receipt.id) {
                Ok(mut record) => {
                    reply["workId"] = json!(receipt.id);
                    reply["conflictNotices"] = json!(self.work_notices(&record));
                    record.state = "committed".into();
                    record.result = reply.clone();
                    record.payload = Value::Null;
                    record.mutations.clear();
                    #[cfg(not(target_arch = "wasm32"))]
                    if crate::vfs::is_scoped() && crate::hosted::has_execution() {
                        record.payload = serde_json::to_value(&*o).unwrap_or(Value::Null);
                        crate::open_work::update_targets(&mut record);
                    }
                    let seq = record.sequence;
                    if let Err(error) = crate::open_work::save(&self.out, &mut record, Some(seq)) {
                        reply["recoveryWarning"] = json!(error);
                    }
                }
                Err(error) => reply["recoveryWarning"] = json!(error),
            }
        }
        o.session.staged.clear();
        crate::control::release_lease(&self.out, &o.id, &self.worker_id());
        if let Some(h) = self.worker.lock().unwrap().as_mut() {
            h.refresh(Some(""));
        }
        // The counter rides every done reply, mutations or not
        // (docs/frontends/mcp.md#compilation-over-mcp).
        if generation.is_none() {
            reply["generation"] = json!(s.status.generation);
        }
        if !resolved_ids.is_empty() {
            reply["resolved"] = json!(resolved_ids);
        }
        if !failed.is_empty() {
            reply["failed"] = json!(failed.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>());
        }
        // The checks about a part run before the board reads what they found.
        let part = commit.intake.as_ref().is_some_and(|i| i.about.is_some());
        if part && generation.is_some() {
            self.check_written(&mut s, &mut reply, &std::mem::take(&mut wrote));
        }
        if let Some(beside) = &beside {
            beside.tell(&s, &mut reply);
        }
        let post_commit = crate::sys::CheckpointTrace::phase("post_commit_board");
        let project = self.current_project();
        // `done` holds the batch it commits, and its goals are no longer held.
        let held = self
            .conversational_graph_writer()
            .then(|| self.parked_goals());
        let _selected = self.enter_selection();
        let (board, (doc_hashes, control)) = crate::board::Board::compute_for(
            &project,
            &self.out,
            held.as_ref(),
            |_, parsed, control| {
                let doc_hashes = parsed
                    .iter()
                    .map(|(doc, (hash, _))| (doc.clone(), hash.clone()))
                    .collect();
                (doc_hashes, control.clone())
            },
        );
        drop(post_commit);
        // Derived facts this commit landed carry ratification proposals: the ratify goals
        // they open wait on a human and swell the blocked count, so the reply says so
        // (docs/frontends/mcp.md#compilation-over-mcp). Only the store that applied the
        // commit knows which proposals are new.
        let proposed = generation.map_or(0, |generation| {
            let build = format!("g{generation}");
            let proposals = s.graph.diagnostics.values();
            proposals
                .filter(|d| d.rule == crate::answer::RATIFICATION)
                .filter(|d| d.created.as_ref() == Some(&build))
                .count()
        });
        if proposed > 0 {
            let count = proposed.to_string();
            reply["ratificationNote"] = json!(SERVING.fill("derived-wait", &[("count", &count)]));
        }
        let new: Vec<&Goal> = (board.open_goals().into_iter())
            .filter(|g| !o.known_open.contains(&g.id))
            .collect();
        // A conversation reads the ones it goes on with. The journal keeps them all.
        // Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
        let told: Vec<&&Goal> = (new.iter())
            .filter(|g| held.is_none() || comes_before_backlog(&g.kind))
            .collect();
        if told.len() > crate::limits::OPENED_IN_REPLY {
            let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
            for goal in &told {
                *kinds.entry(goal.kind.as_str()).or_default() += 1;
            }
            reply["openedByKind"] = json!(kinds);
        } else if !told.is_empty() {
            reply["opened"] = json!(told.iter().map(|g| &g.id).collect::<Vec<_>>());
        }
        if let Some(newer) = self.newer_text(o, &board, &doc_hashes) {
            reply["changedSince"] = json!(newer);
        }
        if let Some(g) = generation.filter(|_| !new.is_empty()) {
            let opened = new.iter().map(|goal| OpenedGoal {
                goal: goal.id.clone(),
                cause: goal.cause.clone().unwrap_or_default(),
            });
            s.record_opened_goals(g, opened.collect());
        }
        *post_commit_board = Some(CheckpointBoard {
            unchecked: wrote,
            beside,
            board,
            config_hash: project.config_hash,
            doc_hashes,
            control,
        });
        reply
    }

    // End of input with an open batch: the agent's session ended without the
    // finishing call. Valid staged work still lands, under the same gates the budget
    // path uses. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
    pub(super) fn eof_finish(&self) {
        // Every open batch finishes, the parked ones first.
        let parked: Vec<String> = self.parked.lock().unwrap().keys().cloned().collect();
        for id in parked {
            let batch = self.parked.lock().unwrap().remove(&id);
            if let Some(batch) = batch {
                let previous = self.open.lock().unwrap().replace(batch);
                self.eof_finish_active();
                if let Some(previous) = previous {
                    *self.open.lock().unwrap() = Some(previous);
                }
            }
        }
        self.eof_finish_active();
    }

    fn eof_finish_active(&self) {
        if let Some(o) = self.open.lock().unwrap().take() {
            crate::control::release_lease(&self.out, &o.id, &self.worker_id());
            // Accepted calls are already durable. Dropping the heartbeat unlocks
            // this retained work after its TTL without committing it.
        }
    }

    pub(super) fn abandon_goals(&self, params: &Value) -> Value {
        if let Some(v) = self.session_complete() {
            return v;
        }
        let mut open = self.open.lock().unwrap();
        let Some(o) = open.take() else {
            return json!({"error": {"rule": "no-open-batch", "message": "no batch is open"}});
        };
        if let Some(receipt) = &o.work {
            let saved = (|| -> Result<(), String> {
                let mut r = crate::open_work::read(&self.out, &receipt.id)?;
                r.check(receipt)?;
                let seq = r.sequence;
                r.state = "discarded".into();
                r.payload = Value::Null;
                r.mutations.clear();
                r.targets.clear();
                crate::open_work::save(&self.out, &mut r, Some(seq))
            })();
            if let Err(error) = saved {
                *open = Some(o);
                return json!({"error":{"rule":"open-work","message":error}});
            }
        }
        crate::control::release_lease(&self.out, &o.id, &self.worker_id());
        if let Some(h) = self.worker.lock().unwrap().as_mut() {
            h.refresh(Some(""));
        }
        let reason = params["arguments"]["reason"].as_str().unwrap_or("");
        json!({
            "abandoned": o.id,
            "goals": o.goals.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
            "dropped": o.session.staged.len(),
            "reason": reason,
            "note": "the staged changeset is gone; the goals return to open",
        })
    }
}
