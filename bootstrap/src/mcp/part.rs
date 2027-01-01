// Work on a part of the documents: the selection a serving holds, and the text its commits
// take in. Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
use super::*;
use crate::selection::{under, Item};
use crate::store::{Intake, Opened};

// The items of a selection, as a call spells them.
pub(super) fn labels(items: &[crate::selection::Item]) -> Value {
    json!(items.iter().map(|item| item.label()).collect::<Vec<_>>())
}

// The sections of which a batch settled a part, with the sentences it asked for.
fn parts_read(o: &OpenBatch) -> Vec<(String, Vec<String>)> {
    let settled = o.goals.iter().filter(|goal| o.session.settled(&goal.id));
    let parts = settled
        .filter_map(|goal| Some((goal.target.clone(), crate::goals::part_of(&goal.change)?)));
    parts.collect()
}

// What some items name of the text that moved on: sections, and documents as a whole. The
// sections of a range of lines are the ones of `read`.
fn behind(items: &[Item], opened: &Opened, read: &Store) -> BTreeSet<String> {
    let whole = |doc: &String| (items.iter()).any(|i| i.is_whole() && under(doc, &i.path));
    let docs = opened.behind.keys().filter(|doc| whole(doc));
    let mut places: BTreeSet<String> = docs.cloned().collect();
    let lines = items.iter().filter(|item| item.lines.is_some());
    let lines: Vec<Item> = lines.cloned().collect();
    places.extend(crate::selection::Resolved::new(read, &lines).sections);
    let named = |at: &&String| {
        let (doc, section) = at.split_once('#').unwrap_or((at, ""));
        let mut named = items.iter().filter(|item| item.path == doc);
        named.any(|item| {
            let above = item.section.as_deref();
            above.is_some_and(|above| {
                above == section || (!item.alone && crate::trace::is_under(section, above))
            })
        })
    };
    places.extend(opened.sections.keys().filter(named).cloned());
    places
}

// The text that a goal reads: its section, or the places that a document's placements name.
fn text_read(goal: &Goal, read: &Store) -> Vec<String> {
    if crate::model::split_section_ref(&goal.target).is_some() {
        return vec![goal.target.clone()];
    }
    let blocks = read.status.alignment.iter();
    let asked = blocks.filter(|block| block.doc == goal.target);
    let places = asked.flat_map(|block| &block.proposals).flat_map(|p| {
        let candidates = p.candidates.iter().map(|c| &c.section);
        candidates.chain([&p.from])
    });
    places.cloned().collect()
}

impl McpServer {
    // The `release_work` tool. Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn release_work(
        &self,
        stage: &str,
        args: &Value,
    ) -> Result<Result<Value, Value>, (i64, String)> {
        let refused = match &args["select"] {
            Value::Null => None,
            _ if stage == "generate" => Some("select-with-generate"),
            // It reads like nothing, and a release without a selection is one of everything.
            Value::Array(names) if names.is_empty() => Some("select-nothing"),
            _ => None,
        };
        if let Some(why) = refused {
            let why = SERVING.get(why);
            return Ok(Err(
                json!({"error": {"rule": "bad-argument", "message": why}}),
            ));
        }
        if stage == "compile" {
            // A release of everything ends an earlier selection.
            let select = match &args["select"] {
                Value::Null => json!([]),
                select => select.clone(),
            };
            if let Err(reply) = self.hold_selection(&json!({"select": select})) {
                let empty = reply["error"].is_null();
                return Ok(match empty {
                    true => Ok(json!({"released": stage, "sections": 0, "next": reply["next"]})),
                    false => Err(reply),
                });
            }
        }
        let _lock = crate::document_sets::ProjectLock::acquire(&self.project.root, "project.lock")
            .map_err(|e| (-32602, e.1))?;
        let mut reply = json!({"released": stage});
        if stage == "compile" {
            let _selected = self.enter_selection();
            let sections = crate::control::release_compile(&self.project, &self.out);
            reply["sections"] = json!(sections);
        } else {
            crate::control::release_graph(&self.project, &self.out);
        }
        reply["next"] = json!(SERVING.get(match stage {
            "generate" => "released-generate",
            _ => "released-compile",
        }));
        if let Some(items) = self.held_selection().filter(|_| stage == "compile") {
            reply["selected"] = labels(&items);
        }
        Ok(Ok(reply))
    }

    // Whether this serving schedules batches itself, so that an agent can keep it to a part.
    // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
    pub(super) fn takes_selection(&self) -> bool {
        !self.bridge.reader && self.bridge.only.is_none() && self.bridge.build_token.is_none()
    }

    // Whether a batch leaves the text beside it alone: in a conversation, under a selection,
    // and when somebody names its goals.
    // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
    pub(super) fn opens_a_part(&self, named: &[String]) -> bool {
        let goal = |id: &String| crate::goals::parse_goal_id(id).is_some();
        let named = named.iter().chain(&self.bridge.only).any(goal);
        self.conversational_graph_writer()
            || self.held_selection().is_some()
            || (named && self.bridge.build_token.is_none())
    }

    // The part of the documents this serving works on.
    // Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
    pub(super) fn held_selection(&self) -> Option<Vec<Item>> {
        self.selection.lock().unwrap().clone()
    }

    // Every board derived while the guard lives keeps to it.
    pub(super) fn enter_selection(&self) -> Option<crate::selection::Guard> {
        let items = self.held_selection()?;
        Some(crate::selection::enter(crate::selection::Handle::new(
            Some(items),
        )))
    }

    // Take the `select` of a call over. The names are read once, here. An error is the reply
    // of the call: a refusal, or that a change without a section leaves nothing to select. An
    // earlier selection stands then.
    pub(super) fn hold_selection(&self, args: &Value) -> Result<(), Value> {
        let refused =
            |rule: &str, message: String| json!({"error": {"rule": rule, "message": message}});
        let names: Option<Vec<String>> = match &args["select"] {
            Value::Null => return Ok(()),
            Value::String(name) => Some(vec![name.clone()]),
            Value::Array(names) => (names.iter())
                .map(|name| name.as_str().map(str::to_string))
                .collect(),
            _ => None,
        };
        let names = names
            .ok_or_else(|| refused("bad-argument", "select is a list of names".to_string()))?;
        let items = if names.is_empty() {
            None
        } else {
            let at = crate::trace::At {
                root: &self.project.root,
                project: Some(&self.project),
                set: self.project.set_id.as_deref(),
                base: None,
                looks: false,
            };
            let world = crate::trace::World::load(&at).map_err(|why| why.to_value())?;
            let items = world.select(&names).map_err(|why| {
                let repair = why.repair.map(|repair| format!("; {repair}"));
                let message = format!("{}{}", why.error, repair.unwrap_or_default());
                refused("unknown-selection", message)
            })?;
            if items.is_empty() {
                return Err(json!({"next": world.empty_change()}));
            }
            Some(items)
        };
        *self.selection.lock().unwrap() = items;
        Ok(())
    }

    // What the commit of a batch takes in: the sections it worked on, and everything once it
    // read the last changed one. The last batch of a selection ends the work on all that the
    // selection names. Mirrors docs/compiler/graph.md#the-sections-a-commit-takes-in.
    pub(super) fn intake(&self, o: &OpenBatch) -> Option<Intake> {
        let opened = o.opened.clone()?;
        let left: Vec<&str> = (o.unread.iter().map(String::as_str))
            .filter(|id| !o.session.settled(id))
            .filter_map(|id| Some(crate::goals::parse_goal_id(id)?.1))
            .collect();
        // The rest of a section stays unread when its goal asked for a part.
        if left.is_empty() && parts_read(o).is_empty() {
            let opened = Some(opened);
            return Some(Intake {
                about: None,
                opened,
            });
        }
        let read = &o.session.snapshot;
        let mut about = crate::store::text_of(&o.session.staged, read);
        let goals = o.goals.iter().filter(|goal| o.session.settled(&goal.id));
        about.extend(goals.flat_map(|goal| text_read(goal, read)));
        if let Some(items) = self.held_selection() {
            let part = crate::selection::Resolved::new(read, &items);
            if !left.iter().any(|target| part.holds_target(target)) {
                about.extend(behind(&items, &opened, read));
            }
        }
        Some(Intake {
            about: Some(about),
            opened: Some(opened),
        })
    }

    // The goals of a batch that asked for a part of a section end with it: the selection asks
    // for these sentences no more, and the reply names the ones that no fact quotes.
    // Mirrors docs/compiler/goals/reconcile-section.md#a-part-of-a-section.
    pub(super) fn end_parts(&self, o: &OpenBatch, now: &Store, reply: &mut Value) {
        let parts = parts_read(o);
        if parts.is_empty() {
            return;
        }
        for item in self.selection.lock().unwrap().iter_mut().flatten() {
            if item.only.is_some() && parts.iter().any(|(at, _)| *at == item.label()) {
                item.only = Some(Vec::new());
            }
        }
        if let Err(why) = crate::trace::remember_read(&self.project.root, now, &parts) {
            reply["unsaved"] = json!(why);
        }
        let mut unrecorded = BTreeMap::new();
        for (at, only) in parts {
            let left = crate::goals::part_left(now, &at, &only);
            if let Some(left) = left.filter(|left| !left.is_empty()) {
                unrecorded.insert(at, left);
            }
        }
        if !unrecorded.is_empty() {
            let note = SERVING.get("part-unrecorded");
            reply["unrecorded"] = json!({"sentences": unrecorded, "note": note});
        }
    }

    // A change can leave nothing to read, e.g. when it only deleted a section. Taking that in
    // is the whole work then, and no batch opens for it.
    // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
    pub(super) fn take_in(&self, board: &crate::board::Board) -> Option<Value> {
        let items = self.held_selection();
        if board.to_read() > 0 || (items.is_none() && board.elsewhere().0 > 0) {
            return None;
        }
        let (parsed, _) = crate::reconcile::parse_all(&self.current_project());
        let mut s = Store::load(&self.out);
        let opened = s.opened(&parsed);
        if opened.sections.is_empty() {
            return None;
        }
        let beside = super::beside::Beside::new(s.clone(), &[], &[]);
        let mut about = match &items {
            Some(items) => {
                let mut read = s.clone();
                read.sync_docs_in_memory(&parsed);
                behind(items, &opened, &read)
            }
            None => opened.behind.into_keys().collect(),
        };
        let took_in = s.sync_part(&parsed, Some(&about), true);
        if took_in.sections.is_empty() {
            return None;
        }
        about.extend(took_in.sections.iter().cloned());
        let report = crate::store::CommitReport {
            swept: s.sweep_part(Some(&about)),
            ..Default::default()
        };
        let mut reply = json!({"committed": true, "generation": s.status.generation});
        let docs = took_in.documents().into_iter();
        reply["tookIn"] = json!(super::beside::first_names(docs));
        beside.tell(&s, &mut reply);
        crate::followups::name_swept(&mut reply, &report);
        let left = match board.selection_read() {
            Some(read) => Some(read),
            // What judges the graph starts when somebody asks for it.
            None if board.counts().backlog > 0 => {
                Some(SERVING.get("conversation-backlog").to_string())
            }
            None => None,
        };
        let note = SERVING.get("took-in").to_string();
        reply["next"] = json!(Vec::from_iter([Some(note), left].into_iter().flatten()).join("; "));
        Some(reply)
    }
}

impl McpServer {
    // Run the checks about what a commit wrote, and count the open findings about it.
    // Answers whether they wrote anything themselves.
    // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
    pub(super) fn check_written(
        &self,
        s: &mut Store,
        reply: &mut Value,
        wrote: &BTreeSet<String>,
    ) -> bool {
        let _phase = crate::sys::CheckpointTrace::phase("check_written");
        let before = s.status.generation;
        let counts = crate::reconcile::check_written(s, &self.current_project(), wrote);
        if !counts.is_empty() {
            reply["openDiagnostics"] = json!(counts);
        }
        s.status.generation != before
    }
}
