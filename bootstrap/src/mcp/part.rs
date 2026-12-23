// Work on a part of the documents: the selection a conversation holds, and the documents
// its commits take in. Mirrors docs/frontends/mcp.md#a-part-of-the-documents.
use super::*;
use crate::selection::{under, Item};
use crate::store::Intake;

// The items of a selection, as a call spells them.
pub(super) fn labels(items: &[crate::selection::Item]) -> Value {
    json!(items.iter().map(|item| item.label()).collect::<Vec<_>>())
}

// Whether the items name something in a document.
fn names(items: &[Item], doc: &str) -> bool {
    items.iter().any(|item| under(doc, &item.path))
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
            if let Err(refused) = self.hold_selection(&json!({"select": select})) {
                return Ok(Err(refused));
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

    // The part of the documents this conversation works on.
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

    // Take the `select` of a call over. The names are read once, here.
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
            Some(items)
        };
        *self.selection.lock().unwrap() = items;
        Ok(())
    }

    // What the commit of a batch takes in: the documents it worked on, and all of them once
    // it read the last changed section. The last one of a selection ends the work on its
    // documents. Mirrors docs/compiler/graph.md#the-documents-a-commit-takes-in.
    pub(super) fn intake(&self, o: &OpenBatch) -> Option<Intake> {
        let opened = o.opened.clone()?;
        let left: Vec<&str> = (o.unread.iter().map(String::as_str))
            .filter(|id| !o.session.settled(id))
            .filter_map(|id| Some(crate::goals::parse_goal_id(id)?.1))
            .collect();
        if left.is_empty() {
            let opened = Some(opened);
            return Some(Intake {
                about: None,
                opened,
            });
        }
        let read = &o.session.snapshot;
        let mut about = crate::store::documents_of(&o.session.staged, read);
        let goals = o.goals.iter().filter(|goal| o.session.settled(&goal.id));
        about.extend(goals.filter_map(|goal| crate::board::target_doc(&goal.target)));
        if let Some(items) = self.held_selection() {
            let part = crate::selection::Resolved::new(read, &items);
            if !left.iter().any(|target| part.holds_target(target)) {
                let behind = opened.behind.keys().filter(|doc| names(&items, doc));
                about.extend(behind.cloned());
            }
        }
        Some(Intake {
            about: Some(about),
            opened: Some(opened),
        })
    }

    // A change can leave nothing to read, e.g. when it only deleted a section. Taking its
    // documents in is the whole work then, and no batch opens for it.
    // Mirrors docs/frontends/mcp.md#what-a-commit-writes.
    pub(super) fn take_in(&self, board: &crate::board::Board) -> Option<Value> {
        let items = self.held_selection();
        if board.to_read() > 0 || (items.is_none() && board.elsewhere() > 0) {
            return None;
        }
        let (parsed, _) = crate::reconcile::parse_all(&self.current_project());
        let mut s = Store::load(&self.out);
        let beside = super::beside::Beside::new(s.clone(), &[], &[]);
        let behind = s.opened(&parsed).behind.into_keys();
        let named = |doc: &String| items.as_ref().is_none_or(|items| names(items, doc));
        let docs: BTreeSet<String> = behind.filter(named).collect();
        if docs.is_empty() {
            return None;
        }
        s.sync_part(&parsed, Some(&docs), true);
        let report = crate::store::CommitReport {
            swept: s.sweep_part(Some(&docs)),
            ..Default::default()
        };
        let mut reply = json!({"committed": true, "generation": s.status.generation});
        reply["tookIn"] = json!(super::beside::first_names(docs.into_iter()));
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
        let mut counts = crate::reconcile::check_written(s, &self.current_project(), wrote);
        counts.remove("info");
        if !counts.is_empty() {
            reply["openDiagnostics"] = json!(counts);
        }
        s.status.generation != before
    }
}
