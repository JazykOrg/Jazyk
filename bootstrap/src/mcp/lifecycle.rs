use super::staging::{comes_before_backlog, waiting, Staging};
use super::*;
use crate::tools::ToolError;
use std::path::Path;

struct CheckpointBoard {
    // The store that the board was derived from, as the files held it.
    store: Store,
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
            && self.store.run_file_stands()
            && Store::matches_committed_generation(out, committed)
    }
}

// A batch as its opening says it.
struct Opening<'a> {
    batch: &'a str,
    store: &'a Store,
    goals: &'a [Goal],
    loaded: &'a crate::context::LoadedSet,
    block: &'a crate::session::ProjectBlock,
    protocol: crate::session::Protocol,
}

impl Opening<'_> {
    // The reply of `begin_goals`, without the texts that its agent has `seen`. A skill that it
    // leaves to `load_skill` takes no place in `skills`.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    fn reply(&self, skills: &mut crate::session::SkillState, seen: &Delivered) -> Value {
        use crate::session::Protocol;
        let Opening {
            store,
            goals,
            loaded,
            ..
        } = *self;
        let small = self.protocol == Protocol::SmallBatch;
        let conversation = small || self.protocol == Protocol::Conversation;
        let prompt = |skills: &crate::session::SkillState| {
            crate::session::session_prompt_elided(
                store,
                goals,
                loaded,
                skills,
                self.block,
                seen,
                self.protocol,
            )
        };
        let mut instructions = prompt(skills);
        // A first reply over the client's inline limit ships the skills as pointers.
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
            instructions = format!(
                include_str!(concat!(
                    env!("OUT_DIR"),
                    "/payloads/goals/prompts/inline/mcp-lifecycle/skills-not-inlined-the-reply-would-pass-cf6f3.md"
                )),
                inline_skills.join(", "),
                prompt(skills)
            );
        }
        // Where `instructions` hold the evidence, a row only names its goal.
        let told = |goal: &Goal| small || (conversation && goal.kind == "place-anchors");
        let rows = goals.iter().map(|goal| match told(goal) {
            true => goal_row(goal),
            false => opening_goal_row(goal, store),
        });
        let mut reply = json!({
            "batch": self.batch,
            "goals": rows.collect::<Vec<_>>(),
            "instructions": instructions,
        });
        // The contract of a small batch names the ones it needs.
        if !small {
            let kinds = WorkScope::for_batch(self.batch, goals).kinds();
            reply["writeTools"] = json!(write_tools(&kinds));
        }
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
    }
}

// The write tools of a batch: its goal kinds' toolset without the reads and the goal
// tools.
pub(super) fn write_tools(kinds: &[String]) -> Vec<&'static str> {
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

// Which batches are open here, and what ends them.
pub(super) fn still_open(batches: &[String]) -> String {
    match batches {
        [batch] => SERVING.fill("open-batch", &[("batch", batch)]),
        several => SERVING.fill("open-batches", &[("batches", &several.join(", "))]),
    }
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

// A conversation reads no list that says nothing.
// Mirrors docs/frontends/mcp.md#a-batch-in-a-conversation.
fn drop_empty(reply: &mut Value, lists: &[&str]) {
    if let Some(reply) = reply.as_object_mut() {
        reply.retain(|key, value| {
            !lists.contains(&key.as_str()) || value.as_array().is_none_or(|list| !list.is_empty())
        });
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
        if self.takes_selection() {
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
        if board.open_mandatory() == 0
            && selection.is_none()
            && (!board.verdict.converged() || board.dangling_diags)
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
        let batches = self.open_batches();
        if !batches.is_empty() {
            v["openBatch"] = json!(still_open(&batches));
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

    // The board of this serving, as somebody derived it from a store. It is derived again when
    // the files say something else by now, or when this serving keeps to a part.
    fn board_of(&self, derived: crate::board::Board, store: &Store) -> crate::board::Board {
        let stands = self.held_selection().is_none()
            && Store::matches_committed_generation(&self.out, store.status.generation)
            && store.run_file_stands()
            && self.holds_documents(store);
        if !stands {
            return self.own_board(&self.current_project());
        }
        let mut board = derived;
        board.find_open_again(store, &self.current_project());
        if self.conversational_graph_writer() {
            board.join_small(store, &self.held_goals());
        }
        #[cfg(test)]
        self.assert_fresh(&board, store);
        board
    }

    // What a call goes on with is what the files say. In a test with several sessions another
    // one can write between the two looks, and then they say nothing about each other.
    #[cfg(test)]
    fn assert_fresh(&self, board: &crate::board::Board, store: &Store) {
        let fresh = self.own_board(&self.current_project());
        let open =
            |b: &crate::board::Board| format!("{:?}", (&b.open_by, &b.open_work, &b.held_batches));
        let committed = store.status.generation;
        if open(board) == open(&fresh)
            && store.run_file_stands()
            && Store::matches_committed_generation(&self.out, committed)
        {
            assert_eq!(format!("{board:?}"), format!("{fresh:?}"));
        }
    }

    // Whether a store has every document as it is on disk.
    fn holds_documents(&self, store: &Store) -> bool {
        let hashes = store.docs.iter().map(|(doc, r)| (doc, &r.content_hash));
        let now = crate::control::current_doc_hashes(&self.current_project());
        now.iter().eq(hashes)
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
    pub(super) fn open_batches(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.parked.lock().unwrap().keys().cloned().collect();
        ids.extend(self.open.lock().unwrap().as_ref().map(|o| o.id.clone()));
        ids.sort();
        ids
    }

    // Those of them that hold some goal.
    fn batches_with(&self, holds: impl Fn(&str) -> bool) -> Vec<String> {
        let some = |o: &OpenBatch| o.goals.iter().any(|goal| holds(&goal.id));
        let parked = self.parked.lock().unwrap();
        let open = self.open.lock().unwrap();
        let held = parked.values().chain(open.iter()).filter(|o| some(o));
        held.map(|o| o.id.clone()).collect()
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
        self.open_next(params, false, None)
    }

    // `goes_on` says that the call which ended the last batch opens this one, so its agent has
    // read what that one brought. `known` is the store it left, with its board, when the files
    // still say the same. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    fn open_next(
        &self,
        params: &Value,
        goes_on: bool,
        known: Option<(Store, crate::board::Board)>,
    ) -> Value {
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
        } else if let Some(again) = args["batch"]
            .as_str()
            .and_then(|id| self.opening_of(id, args["full"] == true))
        {
            return again;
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
        if self.takes_selection() && exact.is_none() {
            if let Err(refused) = self.hold_selection(args) {
                return refused;
            }
        }
        let _selected = exact.is_none().then(|| self.enter_selection());
        let wanted_goals = args["goals"].as_array().into_iter().flatten();
        let wanted_goals: Vec<String> = wanted_goals
            .filter_map(|id| Some(crate::webapi::sets::unqualify(id.as_str()?).1))
            .collect();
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
        } else if let Some((store, board)) = known {
            let project = self.current_project();
            super::review_scope::ReviewSnapshot {
                control: crate::control::Control::load(&project, &self.out),
                pending_docs: None,
                store,
                project,
                board,
                inputs: None,
            }
        } else {
            let mut store = Store::load(&self.out);
            let committed = store.status.generation;
            let project = self.current_project();
            let (parsed, _) = crate::reconcile::parse_all(&project);
            // The documents wait for the commit of a part.
            // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
            let part = self.opens_a_part(&wanted_goals);
            opened = part.then(|| store.opened(&parsed));
            store.sync_docs_in_memory(&parsed);
            let mut control = crate::control::Control::load(&project, &self.out);
            let named = wanted_goals.iter().chain(&self.bridge.only);
            control.named.extend(named.cloned());
            let given = self.given_board(&store, &project, &control);
            let board =
                given.unwrap_or_else(|| crate::board::Board::derive(&store, &project, &control));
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
        let part = conversation || board.selected;
        if part && review.is_none() && !named("batch") && !named("goals") {
            if let Some(reply) = self.take_in(&board) {
                return reply;
            }
            // Naming a part asks for its text. What judges it is another request.
            // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
            if board.selected && named("select") && board.to_read() == 0 {
                return self.nothing_to_read(&board);
            }
        }
        let wanted_batch = args["batch"].as_str();
        // A scoped serving takes what is left of its batch. The number of one that a build
        // gave can mean other goals on a later board, so it is never looked up there.
        // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
        let scope =
            (self.bridge.only.as_ref()).filter(|only| wanted_batch.is_none_or(|b| b == *only));
        let given = scope
            .and_then(|_| self.registered_goals())
            .unwrap_or_default();
        let registered = self.own_batch(&given, &board, &project);
        let nothing_left = registered.is_none();
        let by_build = self.bridge.build_token.is_some();
        let over = nothing_left && by_build && scope.is_some_and(|b| crate::board::is_batch_id(b));
        let registered = registered.filter(|_| wanted_goals.iter().all(|g| given.contains(g)));
        let selected = if let Some(review) = &review {
            Some(&review.batch)
        } else if over {
            None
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
            // The serving of one batch opens no other, so a list of them leads nowhere.
            // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
            if let Some(only) = scope.filter(|_| nothing_left) {
                return json!({"error": {"rule": "session-complete", "message": format!(
                    include_str!(concat!(
                        env!("OUT_DIR"),
                        "/payloads/goals/prompts/inline/mcp-lifecycle/session-goals-resolved.md"
                    )),
                    only
                )}});
            }
            let unnamed = wanted_batch.is_none() && wanted_goals.is_empty();
            if unnamed && board.selection_read().is_some() {
                return self.nothing_to_read(&board);
            }
            let mut v = board.answer_compact();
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
                    v["error"] = json!({
                        "rule": "named-goals-unavailable",
                        "message": "some named goals are unavailable; review their state and blockers, then pick ready goals from the current batches",
                        "unavailableGoals": unavailable,
                    });
                    return v;
                }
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
        // A gated batch of the generate stage awaits its release; a serving carrying the
        // build's own token is approved by the build's command. Nothing else refuses:
        // another worker's open batch or a running build never blocks opening work, and
        // commits synchronize them.
        // Mirrors docs/compiler/control-plane.md#workers-and-open-work.
        if self.bridge.build_token.is_none()
            && batch.goals.iter().any(|id| board.gated.contains(id))
        {
            return json!({"error": {"rule": "awaiting-release", "message": format!(
                "batch `{}` is awaiting release: `jazyk release generate` (or the GUI) approves it", batch.id)}});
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
        let seen = match full || (conversation && !goes_on) {
            true => Delivered::default(),
            false => self.delivered.lock().unwrap().clone(),
        };
        let opening = Opening {
            batch: &batch.id,
            store: &store,
            goals: &goals,
            loaded: &loaded,
            block: &pb,
            protocol,
        };
        // An agent that asks for the opening again may have lost what this one leaves out.
        let whole = (goes_on && !full && !self.bridge.packaged)
            .then(|| opening.reply(&mut skills.clone(), &Delivered::default()));
        let told = opening.reply(&mut skills, &seen);
        let delivered_skills = skills.rendered_names();
        let delivered_kinds = crate::session::contract_keys(&store, &goals, protocol);
        let contract = crate::session::Contract::of(&store, &goals, protocol);
        let scope = WorkScope::for_batch(&batch.id, &goals);
        let kinds = scope.kinds();
        let mut reply = if self.bridge.packaged {
            // The bridge already delivered the contract as the session prompt.
            json!({
                "batch": batch.id,
                "goals": goals.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
                "note": include_str!(concat!(env!("OUT_DIR"), "/payloads/goals/prompts/inline/mcp-lifecycle/changeset-open-stage-findings-with-the-write-a81e7.md")),
            })
        } else {
            told
        };
        let mut session = ToolSession::new(store, scope, self.mutation_limit, self.context_budget);
        session.loaded = loaded;
        session.skills = skills;
        session.loaded_shown();
        session.gen = self.current_gen_settings();
        session.lint = self.project.linting.clone();
        session.caller = self.caller(&kinds.join("+"), &batch.id);
        session.conversation = conversation;
        let mut opening = OpenBatch {
            work: None,
            heartbeat: None,
            config_hash: project.config_hash.clone(),
            id: batch.id,
            goals,
            records,
            known_open: Arc::new(known_open),
            unread: Arc::new(board.waiting_to_read()),
            opened,
            session,
            waiting: Vec::new(),
            rounds: 0,
            opening: Arc::new(match conversation {
                true => whole.unwrap_or_else(|| reply.clone()),
                false => Value::Null,
            }),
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
            reply["reviewScope"] = json!(review.scope);
            reply["reviewEndpoints"] = json!(review.endpoints);
            if conversation {
                opening.opening = Arc::new(reply.clone());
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
            reply["workId"] = json!(record.receipt.id);
            reply["ownerToken"] = json!(record.receipt.owner);
            reply["epoch"] = json!(record.receipt.epoch);
            reply["warnings"] = json!([]);
            reply["conflictNotices"] = json!([]);
            if conversation {
                opening.opening = Arc::new(reply.clone());
            }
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

    // The opening of a batch that is open here already, which becomes the active one. In
    // `full` a small batch gets the longer form.
    // Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    fn opening_of(&self, id: &str, full: bool) -> Option<Value> {
        let mut open = self.open.lock().unwrap();
        let mut parked = self.parked.lock().unwrap();
        if let Some(batch) = parked.remove(id) {
            if let Some(active) = open.replace(batch) {
                parked.insert(active.id.clone(), active);
            }
        }
        let batch = open
            .as_ref()
            .filter(|o| o.id == id && !o.opening.is_null())?;
        let mut again = Value::clone(&batch.opening);
        let store = &batch.session.snapshot;
        if full && crate::session::is_small(store, &batch.goals) {
            let (loaded, mut skills) = crate::session::initial_loaded(store, &batch.goals);
            let mode = crate::control::Control::load(&self.project, &self.out).compile;
            let block = crate::session::ProjectBlock::compute(store, &batch.goals, &mode);
            let mut block = block.with_lint(&self.project.linting);
            block.batch = batch.id.clone();
            let opening = Opening {
                batch: &batch.id,
                store,
                goals: &batch.goals,
                loaded: &loaded,
                block: &block,
                protocol: crate::session::Protocol::Conversation,
            };
            again = opening.reply(&mut skills, &Delivered::default());
        }
        let staged = batch.session.staged.len().to_string();
        again["note"] = json!(SERVING.fill("batch-again", &[("staged", &staged)]));
        Some(again)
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
        self.stage_all(o, edits)
    }

    // The writes of a call, and the ones of earlier calls whose entity is there by now.
    fn stage_all(&self, o: &mut OpenBatch, edits: &[Value]) -> Value {
        o.rounds += 1;
        crate::control::refresh_lease(&self.out, &o.id, &self.worker_id());
        let kept = std::mem::take(&mut o.waiting);
        let mut staging = Staging::new(self.conversational_graph_writer(), kept);
        staging.run(&mut o.session, edits);
        let (mut reply, kept) = staging.reply();
        o.waiting = kept;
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
        let leave_out = arguments
            .as_object_mut()
            .and_then(|arguments| arguments.remove("leaveOut"))
            .is_some_and(|leave_out| leave_out == true);
        let mut staged = edits.map(|edits| self.stage_into(&mut o, &edits));
        // The entity that others wait for can have come by a call of its own.
        if staged.is_none() && !o.waiting.is_empty() {
            staged = Some(self.stage_all(&mut o, &[]));
        }
        if let Some(staged) = staged.as_mut() {
            let refused = staged["rejected"].as_array().map_or(0, Vec::len);
            if !staged["error"].is_null() {
                o.session.keep_claims(&arguments["goals"]);
                *open = Some(o);
                return staged.take();
            }
            if refused > 0 {
                let claims_kept = o.session.keep_claims(&arguments["goals"]);
                let kept = match o.waiting.len() {
                    0 => String::new(),
                    n => SERVING.fill("done-edits-kept", &[("count", &n.to_string())]),
                };
                *open = Some(o);
                let fields = [
                    ("count", refused.to_string()),
                    ("staged", staged["accepted"].to_string()),
                    ("waiting", kept),
                ];
                let fields = fields
                    .each_ref()
                    .map(|(name, value)| (*name, value.as_str()));
                let mut why = SERVING.fill("done-edits-refused", &fields);
                if claims_kept {
                    why = format!("{why} {}", SERVING.get("done-claims-kept"));
                }
                return json!({
                    "error": {"rule": "edits-refused", "message": why},
                    "staged": staged.take(),
                });
            }
            if !o.waiting.is_empty() && !leave_out {
                let waits = waiting(&o.waiting).into_iter();
                let waits: Vec<String> = waits.map(|(name, n)| format!("{name} ({n})")).collect();
                let fields = [("waiting", waits.join(", "))];
                let fields = fields
                    .each_ref()
                    .map(|(name, value)| (*name, value.as_str()));
                let why = SERVING.fill("done-edits-waiting", &fields);
                if let Some(staged) = staged.as_object_mut() {
                    staged.remove("note");
                }
                o.session.keep_claims(&arguments["goals"]);
                *open = Some(o);
                return json!({
                    "error": {"rule": "edits-waiting", "message": why},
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
        let control = crate::control::Control::load(&self.current_project(), &self.out);
        let is_asked = |goal| crate::board::Board::is_asked(&o.session.snapshot, &control, goal);
        let asked = o.goals.iter().any(is_asked);
        let part = self.opens_a_part(&[]) || o.opened.is_some();
        let mut post_commit_board = None;
        let mut reply = self.commit_open(&mut o, &mut post_commit_board);
        let landed = reply["error"].is_null();
        if let Some(mut staged) = staged {
            // The loaded set went with the batch, and what waited is left out.
            if let Some(staged) = staged.as_object_mut().filter(|_| landed) {
                staged.remove("status");
                staged.remove("waiting");
                staged.remove("note");
            }
            reply["staged"] = staged;
        }
        if landed && !o.waiting.is_empty() {
            reply["leftOut"] = json!(waiting(&o.waiting));
        }
        if !landed {
            *open = Some(o);
            return reply;
        }
        let conversation = self.conversational_graph_writer();
        if conversation {
            drop_empty(&mut reply, &["overwrites", "conflictNotices"]);
        }
        if !self.leaves_a_rest(&o) {
            *self.finished.lock().unwrap() = Some(batch_id);
        }
        drop(open);
        if self.ends_for_a_build(&o) {
            reply["next"] = json!({"note": SERVING.get("session-over")});
            return reply;
        }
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
        let reads_on = |b: &crate::board::Board| part && !b.waiting_to_read().is_empty();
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
        // Nothing is read or derived again while the files are as the commit left them.
        let stands = |snapshot: &CheckpointBoard| snapshot.inputs_match(&project, &self.out);
        let (mut board, mut store) = match post_commit_board.filter(stands) {
            Some(mut snapshot) => {
                snapshot.board.find_open_again(&snapshot.store, &project);
                #[cfg(test)]
                {
                    self.assert_fresh(&snapshot.board, &snapshot.store);
                    let fresh = Store::load(&self.out);
                    if snapshot.inputs_match(&project, &self.out) {
                        assert_eq!(json!(snapshot.store), json!(fresh));
                    }
                }
                (snapshot.board, Some(snapshot.store))
            }
            None => (next_board(), None),
        };
        let waits = reads_on(&board);
        if waits && !unchecked.is_empty() {
            let mut s = store.take().unwrap_or_else(|| Store::load(&self.out));
            if self.check_written(&mut s, &mut reply, &unchecked) {
                board = next_board();
            }
            tell(&s, &mut reply);
        }
        if !waits && mandatory_ready(&board) == 0 {
            let mut s2 = store.take().unwrap_or_else(|| Store::load(&self.out));
            if part {
                // The last commit left alone what others changed while its batch was open.
                let committed = s2.status.generation;
                s2.sync_docs(&crate::reconcile::parse_all(&project).0);
                if s2.status.generation != committed {
                    s2.sweep();
                }
            }
            let quiet = crate::session::Trace::stderr(crate::session::TraceLevel::Quiet);
            let tail = crate::sys::CheckpointTrace::phase("tail");
            let (report, tail_board) = crate::reconcile::finalize_with_board(
                &mut s2,
                &self.current_project(),
                Vec::new(),
                None,
                &quiet,
            );
            drop(tail);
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
            let board2 = match tail_board {
                Some(board) => self.board_of(board, &s2),
                None => next_board(),
            };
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
                let counts = board2.counts();
                let waiting = counts.open - counts.backlog;
                let converged = failed == 0 && waiting == 0;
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
                if conversation {
                    // What judges the graph starts when somebody asks for it.
                    if converged && counts.backlog > 0 {
                        parts.push(SERVING.get("conversation-backlog").to_string());
                    }
                } else if self.bridge.only.is_some() {
                    parts.push(match self.rest_of_batch(&board2) {
                        Some(rest) => SERVING.fill("rest-of-batch", &[("batch", &rest.id)]),
                        None => SERVING.get("session-over").to_string(),
                    });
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
                if parts.len() == 1 && waiting == 0 && !conversation {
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
            reply["next"] = self.batch_after(&board2, asked);
            return reply;
        }
        // beginNext claims the next ready batch in the same call, saving a round
        // trip per batch. Mirrors docs/frontends/mcp.md#compilation-over-mcp.
        let goes_on = self.request_read(&board, asked).is_none();
        if params["arguments"]["beginNext"].as_bool() == Some(true) && goes_on {
            // Work on a part reads the documents with its opening.
            let known = store.filter(|_| !part).map(|s| (s, board.clone()));
            let known = known.filter(|(store, _)| self.holds_documents(store));
            let began = self.open_next(&json!({"arguments": {}}), true, known);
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
        reply["next"] = self.batch_after(&board, asked);
        reply
    }

    // What `done` says once the text that somebody `asked` for is read and other text is not.
    // Who reads everything goes on with it, and nobody else has to.
    // Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    fn request_read(&self, board: &crate::board::Board, asked: bool) -> Option<String> {
        let next = board.next_batch(&self.held_goals()).filter(|_| asked)?;
        if !board.is_unasked(next) {
            return None;
        }
        let requested = |goal: &str| board.is_requested(goal);
        let held: Vec<String> = self.batches_with(requested);
        if !held.is_empty() {
            return Some(SERVING.fill("asked-text-open", &[("batches", &held.join(", "))]));
        }
        let except = match board.requests_failed.is_empty() {
            true => String::new(),
            false => {
                let sections = board.requests_failed.join(", ");
                SERVING.fill("asked-text-failed", &[("sections", &sections)])
            }
        };
        let count = board.unasked.len().to_string();
        let fields = [("except", except.as_str()), ("count", &count)];
        Some(SERVING.fill("asked-text-read", &fields))
    }

    // What `done` says about the work after it.
    fn batch_after(&self, board: &crate::board::Board, asked: bool) -> Value {
        let said = |note: String| match self.conversational_graph_writer() {
            true => json!(note),
            false => json!({"note": note}),
        };
        // The other batches belong to other sessions.
        // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
        if self.bridge.only.is_some() {
            let Some(rest) = self.rest_of_batch(board) else {
                return said(SERVING.get("session-over").to_string());
            };
            let mut v = board.batch_json(&rest);
            v["note"] = json!(SERVING.fill("rest-of-batch", &[("batch", &rest.id)]));
            return v;
        }
        if let Some(note) = self.request_read(board, asked) {
            return said(note);
        }
        match board.next_batch(&self.held_goals()) {
            Some(b) => {
                let mut v = board.batch_json(b);
                v["note"] = json!(SERVING.fill("next-batch", &[("batch", &b.id)]));
                v
            }
            None => {
                let held = self.holds_all(board).then(|| self.batches_held());
                let waits = held.or_else(|| board.selection_read());
                said(waits.unwrap_or_else(|| SERVING.get("no-batch-ready").to_string()))
            }
        }
    }

    // The goals that are registered for the one batch of this session. Two builds can number
    // their batches alike. Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
    fn registered_goals(&self) -> Option<Vec<String>> {
        let only = self.bridge.only.as_ref()?;
        let entries = crate::control::leases(&self.out).into_iter();
        let named = entries.filter(|l| &l.task == only && !l.goals.is_empty());
        let worker = self.worker_id();
        named.min_by_key(|l| l.worker != worker).map(|l| l.goals)
    }

    // Whether this session only does graph work that a build gave it. The build derives the
    // board before the session and after it.
    // Mirrors docs/frontends/mcp.md#mcp-into-acp-sessions.
    fn works_for_a_build<'a>(&self, goals: impl IntoIterator<Item = &'a String>) -> bool {
        let of_graph = |id: &String| {
            crate::goals::parse_goal_id(id)
                .is_some_and(|(kind, _)| !crate::board::LEDGER_KINDS.contains(&kind))
        };
        self.bridge.packaged
            && self.bridge.only.is_some()
            && self.bridge.build_token.is_some()
            && goals.into_iter().all(of_graph)
    }

    // The board of the goals that a build gave this session, while one of them is open.
    fn given_board(
        &self,
        store: &Store,
        project: &crate::project::Project,
        control: &crate::control::Control,
    ) -> Option<crate::board::Board> {
        let given = self.registered_goals()?;
        if !self.works_for_a_build(&given) {
            return None;
        }
        let kinds = given
            .iter()
            .filter_map(|id| crate::goals::parse_goal_id(id));
        let kinds: BTreeSet<&str> = kinds.map(|(kind, _)| kind).collect();
        let board = crate::board::Board::derive_kinds(store, project, control, &kinds);
        self.own_batch(&given, &board, project).map(|_| board)
    }

    // The ones of them that are still open, under the number of that batch.
    fn own_batch(
        &self,
        given: &[String],
        board: &crate::board::Board,
        project: &crate::project::Project,
    ) -> Option<crate::board::Batch> {
        let id = self.bridge.only.clone()?;
        // The build's command is the approval its sessions work under.
        let approved = |g: &String| self.bridge.build_token.is_some() && board.gated.contains(g);
        let open = given.iter().filter(|g| board.open(g) || approved(g));
        let goals: Vec<String> = open.cloned().collect();
        let first = board.goal(goals.first()?)?;
        let executor = project.executors.resolve(&first.kind, &first.class);
        Some(crate::board::Batch {
            id,
            class: crate::goals::Class::parse(&first.class),
            tier: crate::goals::tier(&first.kind),
            executor: executor.map(String::from),
            locality: String::new(),
            goals,
        })
    }

    // Whether a commit leaves goals of its batch to this session, as a checkpoint does.
    fn leaves_a_rest(&self, o: &OpenBatch) -> bool {
        let unfinished = || !o.session.unfinished_goals().is_empty();
        self.bridge.only.is_some() && o.session.checkpoint && unfinished()
    }

    // Whether a commit ends the session of a build, which records the goals that it opened.
    fn ends_for_a_build(&self, o: &OpenBatch) -> bool {
        self.works_for_a_build(o.goals.iter().map(|g| &g.id)) && !self.leaves_a_rest(o)
    }

    // What the last commit left of the one batch that this session works on.
    fn rest_of_batch(&self, board: &crate::board::Board) -> Option<crate::board::Batch> {
        if self.finished.lock().unwrap().is_some() {
            return None;
        }
        let only = self.bridge.only.as_ref()?;
        let given = self.registered_goals().unwrap_or_default();
        let rest = self.own_batch(&given, board, &self.current_project());
        let holds = |batch: &&crate::board::Batch| batch.goals.contains(only);
        rest.or_else(|| board.batches.iter().find(holds).cloned())
    }

    // Closes the entry of a batch. A build closes the ones of its sessions.
    // Mirrors docs/compiler/reconciler.md#scheduling.
    pub(super) fn close_entry(&self, batch: &str) {
        if self.bridge.only.is_none() || self.bridge.build_token.is_none() {
            crate::control::release_lease(&self.out, batch, &self.worker_id());
        }
    }

    // Whether the open batches of this serving hold every goal that is ready and comes next.
    fn holds_all(&self, board: &crate::board::Board) -> bool {
        let held = self.held_goals();
        let later = board.left_for_later();
        let later = |id: &String| board.goal(id).is_some_and(|g| later(&g.kind));
        let ready = board.batches.iter().flat_map(|b| &b.goals);
        let mut next = ready.filter(|id| !later(id)).peekable();
        next.peek().is_some() && next.all(|g| held.contains(g))
    }

    // The answer of an opening whose selection has no text left to read. An agent asks at
    // the end of every piece of work, so it is no refusal.
    // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
    fn nothing_to_read(&self, board: &crate::board::Board) -> Value {
        let read = || SERVING.get("selection-has-all").to_string();
        let next = board.selection_read().unwrap_or_else(read);
        json!({"generation": board.generation, "next": next})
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
        left.find(|g| board.gated.contains(&g.id))?;
        let gated = o.goals.iter().filter(|g| board.gated.contains(&g.id));
        let gated: Vec<&String> = gated.map(|g| &g.id).collect();
        let why = format!(
            include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/open-work/approval-required.md"
            )),
            "generate"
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
            .then(|| super::beside::Beside::new(current.clone(), &o.goals, &staged));
        let mut commit = o.session.commit(o.rounds, None);
        commit.work_id = o.work.as_ref().map(|r| r.id.clone());
        commit.actor = o
            .work
            .as_ref()
            .and_then(|r| crate::open_work::read(&self.out, &r.id).ok())
            .map(|r| r.identity);
        commit.validation = Some(Box::new(o.session.clone()));
        commit.intake = self.intake(o);
        let resolved_ids: Vec<String> = commit.resolved.iter().map(|r| r.goal.clone()).collect();
        let failed = o.session.failed_goals();
        commit.progress = Some(crate::store::CommitProgress {
            clear_records: resolved_ids
                .iter()
                .flat_map(|id| o.records.get(id).cloned().unwrap_or_default())
                .collect(),
            // One that asked for a part of a section says nothing about the section.
            failed: failed
                .iter()
                .filter_map(|(id, reason)| {
                    o.goals
                        .iter()
                        .find(|g| g.id == *id)
                        .filter(|g| crate::goals::part_of(&g.change).is_none())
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
        let mut s = current;
        let mut loaded = None;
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
            let mut report = s.apply(staged.clone(), &commit);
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
            loaded = report.take_loaded();
            reply["applied"] = json!(report.applied);
            reply["generation"] = json!(report.generation);
            crate::followups::name_swept(&mut reply, &report);
            let own = o
                .goals
                .iter()
                .filter_map(|g| crate::board::target_doc(&g.target));
            let own: BTreeSet<String> = own.collect();
            let mut brought = report.took_in.documents();
            brought.retain(|doc| !own.contains(doc));
            if !brought.is_empty() {
                let docs = super::beside::first_names(brought.into_iter());
                reply["tookIn"] = json!(docs);
            }
            wrote.extend(report.took_in.sections);
            wrote.extend(report.took_in.docs);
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
                    let touched = std::mem::take(&mut record.targets);
                    record.clear();
                    record.targets = touched;
                    // A host may lose this commit, and then replays the changeset.
                    if crate::open_work::keeps_one_record() {
                        if let Err(error) = self.put_batch(&mut record, o) {
                            reply["recoveryWarning"] = json!(error);
                        }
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
        if !self.leaves_a_rest(o) {
            self.close_entry(&o.id);
        }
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
        self.end_parts(o, &s, &mut reply);
        // The checks about a part run before the board reads what they found.
        let part = commit.intake.as_ref().is_some_and(|i| i.about.is_some());
        if part && generation.is_some() {
            self.check_written(&mut s, &mut reply, &std::mem::take(&mut wrote));
        }
        if let Some(beside) = &beside {
            beside.tell(&s, &mut reply);
        }
        if self.ends_for_a_build(o) {
            return reply;
        }
        let post_commit = crate::sys::CheckpointTrace::phase("post_commit_board");
        let project = self.current_project();
        // `done` holds the batch it commits, and its goals are no longer held.
        let held = self
            .conversational_graph_writer()
            .then(|| self.parked_goals());
        let _selected = self.enter_selection();
        // The commit read its files back, and the checks about a part can have written since.
        let store = loaded
            .filter(|store| store.status.generation == s.status.generation)
            .unwrap_or_else(|| Store::load(&self.out));
        let (board, (doc_hashes, control)) =
            crate::board::Board::over(&store, &project, held.as_ref(), |_, parsed, control| {
                let doc_hashes = parsed
                    .iter()
                    .map(|(doc, (hash, _))| (doc.clone(), hash.clone()))
                    .collect();
                (doc_hashes, control.clone())
            });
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
        // A build records what its sessions opened, and they know a part of the board alone.
        let for_a_build = self.works_for_a_build(o.goals.iter().map(|g| &g.id));
        let new: Vec<&Goal> = (board.open_goals().into_iter())
            .filter(|g| !for_a_build && !o.known_open.contains(&g.id))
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
            store,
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
            self.close_entry(&o.id);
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
                r.clear();
                crate::open_work::save(&self.out, &mut r, Some(seq))
            })();
            if let Err(error) = saved {
                *open = Some(o);
                return json!({"error":{"rule":"open-work","message":error}});
            }
        }
        self.close_entry(&o.id);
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
