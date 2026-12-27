// The writes of one `stage` call, and the ones that wait for an entity the batch refused.
// Mirrors docs/compiler/tools.md#compilation-tools.
use super::lifecycle::{not_of_batch, write_tools};
use super::*;
use crate::tools::{SectionWrite, ToolError};

// A write that names an entity the batch refused. It goes in as it was sent once the entity
// is there.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Kept {
    entity: String,
    tool: String,
    // The section of the entry it was a part of. Without one it was an entry of its own.
    section: Option<String>,
    // The part as its entry held it, or the arguments.
    write: Value,
    // The claim of its entry, when the entry lacks nothing but entities.
    justification: Option<String>,
}

impl Kept {
    // Whether a call sends this write again: the same statement, name, or arguments.
    fn is_sent_by(&self, tool: &str, arguments: &Value) -> bool {
        let same = |field: &str| {
            let text = |value: &Value| value[field].as_str().map(crate::store::normalize);
            text(arguments).is_some_and(|sent| text(&self.write) == Some(sent))
        };
        self.tool == tool && (same("statement") || same("name") || self.write == *arguments)
    }
}

// How many writes wait for which entity.
pub(super) fn waiting(kept: &[Kept]) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for write in kept {
        *counts.entry(write.entity.as_str()).or_default() += 1;
    }
    counts
}

// What was accepted, what was refused, what waits, and what the batch says once for all of
// it.
#[derive(Default)]
pub(super) struct Staging {
    // An agent in a conversation reads neither the status block nor the backlog.
    conversation: bool,
    accepted: usize,
    results: Vec<Value>,
    rejected: Vec<Value>,
    kept: Vec<Kept>,
    // What a write can call an entity that was refused, or one that waits for it.
    missing: Vec<([String; 2], String)>,
    opens: Vec<Value>,
    status: Value,
    claims: Vec<Claim>,
    // The entry at hand waited since an earlier call.
    waited: bool,
}

// The claim an entry for a section makes, and the result that names its goal.
struct Claim {
    place: Value,
    result: usize,
    section: String,
    why: String,
}

impl Staging {
    // What waits from the calls before stays kept until its entity comes.
    pub(super) fn new(conversation: bool, kept: Vec<Kept>) -> Staging {
        let mut staging = Staging {
            conversation,
            ..Default::default()
        };
        for write in &kept {
            staging.miss(&write.entity, &write.entity);
            if write.tool == "upsert_entity" {
                staging.miss(
                    write.write["name"].as_str().unwrap_or_default(),
                    &write.entity,
                );
            }
        }
        staging.kept = kept;
        staging
    }

    // The entries of the call, and then what waited for an entity they brought.
    pub(super) fn run(&mut self, session: &mut ToolSession, edits: &[Value]) {
        for (index, edit) in edits.iter().enumerate() {
            let place = json!({"edit": index});
            if crate::tools::is_section(edit) {
                self.section(session, place, edit, false);
            } else {
                let tool = edit["tool"].as_str().unwrap_or_default();
                self.entry(session, place, tool, &edit["arguments"]);
            }
        }
        self.resume(session);
        self.claim_all(session);
    }

    fn resume(&mut self, session: &mut ToolSession) {
        self.waited = true;
        let kept = std::mem::take(&mut self.kept);
        let of_one_entry = |a: &Kept, b: &Kept| a.section.is_some() && a.section == b.section;
        for entry in kept.chunk_by(of_one_entry) {
            let there = |write: &Kept| session.knows_entity(&write.entity);
            let (ready, mut rest): (Vec<Kept>, Vec<Kept>) = entry.iter().cloned().partition(there);
            let place = json!({"waited": true});
            match ready.first() {
                None => {}
                Some(Kept { section: None, .. }) => {
                    for write in &ready {
                        self.entry(session, place.clone(), &write.tool, &write.write);
                    }
                }
                Some(first) => {
                    // A section can have come in over several calls. What was said last counts.
                    let why = ready.iter().rev().find_map(|w| w.justification.as_ref());
                    let mut edit = json!({"section": first.section, "justification": why});
                    for write in &ready {
                        push(&mut edit[list_of(&write.tool)], write.write.clone());
                    }
                    if !self.section(session, place, &edit, !rest.is_empty()) {
                        rest.iter_mut().for_each(|write| write.justification = None);
                    }
                }
            }
            self.kept.extend(rest);
        }
    }

    // One write, under the gates of a call of its own.
    fn write(
        &mut self,
        session: &mut ToolSession,
        tool: &str,
        arguments: &Value,
    ) -> Result<Value, ToolError> {
        if !self.waited {
            let sent = |write: &Kept| write.is_sent_by(tool, arguments);
            if let Some(index) = self.kept.iter().position(sent) {
                self.kept.remove(index);
            }
        }
        let kinds = session.scope.kinds();
        if !write_tools(&kinds).contains(&tool) {
            return Err(not_of_batch(tool, &kinds));
        }
        if !arguments.is_object() {
            let why = "arguments must be an object".into();
            return Err(ToolError::new("bad-args", why));
        }
        let reply = self.call(session, tool, arguments)?;
        self.accepted += 1;
        Ok(reply)
    }

    fn call(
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

    fn miss(&mut self, name: &str, entity: &str) {
        let id = format!("ent:{}", crate::ids::slug(name));
        let names = [name.trim().to_lowercase(), id];
        self.missing.push((names, entity.to_string()));
    }

    // The entity a refused write waits for: one that was refused itself and is not there yet.
    // What names an entity that waits waits for the same one. An entity does not wait for its
    // own name, so its refusal is told each time.
    fn awaited(
        &mut self,
        session: &ToolSession,
        tool: &str,
        arguments: &Value,
        why: &ToolError,
    ) -> Option<String> {
        if why.rule != "unknown-id" {
            return None;
        }
        let mut named = arguments.clone();
        if let Some(fields) = named.as_object_mut().filter(|_| tool == "upsert_entity") {
            fields.retain(|field, _| !["name", "aliases"].contains(&field.as_str()));
        }
        let missing = |(names, entity): &&([String; 2], String)| {
            uses(&named, names) && !session.knows_entity(entity)
        };
        let entity = self.missing.iter().find(missing)?.1.clone();
        if let Some(name) = arguments["name"].as_str() {
            if tool == "upsert_entity" {
                self.miss(name, &entity);
            }
        }
        Some(entity)
    }

    fn refuse(&mut self, place: Value, tool: &str, arguments: &Value, why: ToolError) {
        if let Some(name) = arguments["name"].as_str() {
            if tool == "upsert_entity" {
                self.miss(name, name.trim());
            }
        }
        let mut entry = why.to_value();
        if let (Some(entry), Value::Object(place)) = (entry.as_object_mut(), place) {
            entry.extend(place);
            if !tool.is_empty() {
                entry.insert("tool".into(), json!(tool));
            }
            // An index of an earlier call says nothing by now.
            let told = ["section", "name", "statement"]
                .iter()
                .filter(|_| self.waited);
            for field in told.filter(|field| arguments[**field].is_string()) {
                entry.insert(field.to_string(), arguments[*field].clone());
            }
        }
        self.rejected.push(entry);
    }

    // An entry that is one write.
    fn entry(&mut self, session: &mut ToolSession, place: Value, tool: &str, arguments: &Value) {
        let why = match self.write(session, tool, arguments) {
            Ok(mut reply) => {
                if self.waited {
                    reply["waited"] = json!(true);
                }
                return self.results.push(reply);
            }
            Err(why) => why,
        };
        match self.awaited(session, tool, arguments, &why) {
            Some(entity) => self.kept.push(Kept {
                entity,
                tool: tool.to_string(),
                section: None,
                write: arguments.clone(),
                justification: None,
            }),
            None => self.refuse(place, tool, arguments, why),
        }
    }

    // Everything one section states. The claim of its goal comes after the other entries, and
    // waits while a part of it does. The answer is whether the claim still stands: an entity
    // that was refused takes nothing from it.
    // Mirrors docs/compiler/tools.md#an-entry-for-a-section.
    fn section(
        &mut self,
        session: &mut ToolSession,
        place: Value,
        entry: &Value,
        rest: bool,
    ) -> bool {
        let writes = match crate::tools::section_writes(entry) {
            Ok(writes) => writes,
            Err(unknown) => {
                let known = crate::tools::SECTION_FIELDS.join(", ");
                let fields = [("known", known.as_str()), ("unknown", &unknown)];
                let why = SERVING.fill("stage-section-fields", &fields);
                self.refuse(place, "", entry, ToolError::new("bad-args", why));
                return false;
            }
        };
        let (accepted, refused) = (self.accepted, self.rejected.len());
        let mut result = json!({"section": entry["section"]});
        if self.waited {
            result["waited"] = json!(true);
        }
        let mut waits: Vec<Kept> = Vec::new();
        let mut ids: Vec<Value> = Vec::new();
        for write in writes {
            let mut arguments = write.arguments.clone();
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
                    ids.push(Value::Null);
                    match self.awaited(session, write.tool, &arguments, &why) {
                        Some(entity) => waits.push(Kept {
                            entity,
                            tool: write.tool.to_string(),
                            section: entry["section"].as_str().map(str::to_string),
                            write: part(entry, &write).clone(),
                            justification: None,
                        }),
                        None => {
                            let mut place = place.clone();
                            if !self.waited {
                                place["at"] = json!(write.at);
                            }
                            self.refuse(place, write.tool, &arguments, why);
                        }
                    }
                    continue;
                }
            };
            ids.push(reply["id"].clone());
            if write.list == "coverage" {
                if reply["leftOut"].is_null() {
                    result["coverage"] = arguments["state"].clone();
                }
            } else {
                push(&mut result[write.list], reply["id"].clone());
            }
            if let Some(more) = reply.as_object_mut() {
                // An entry that comes again with its repair repeats what was staged.
                const TOLD: [&str; 5] = ["id", "created", "updated", "set", "repeat"];
                more.retain(|key, _| !TOLD.contains(&key.as_str()));
                if !more.is_empty() {
                    more.insert("at".into(), json!(write.at));
                    push(&mut result["notes"], reply);
                }
            }
        }
        let mut lost = self.rejected[refused..].iter();
        let stands = lost.all(|refusal| refusal["tool"] == "upsert_entity");
        let why = entry["justification"].as_str().map_or("", str::trim);
        let why = Some(why).filter(|why| stands && !why.is_empty());
        let claims = why.filter(|_| waits.is_empty() && !rest);
        if let Some(why) = claims {
            self.claims.push(Claim {
                place,
                result: self.results.len(),
                section: entry["section"].as_str().unwrap_or_default().to_string(),
                why: why.to_string(),
            });
        }
        for mut write in waits {
            write.justification = why.map(str::to_string);
            self.kept.push(write);
        }
        if claims.is_some() || self.accepted > accepted {
            self.results.push(result);
        }
        stands
    }

    // The claims come after every write of the call, so an entry can rest on a later one.
    fn claim_all(&mut self, session: &mut ToolSession) {
        for claim in std::mem::take(&mut self.claims) {
            let goal = self.claim(session, &claim);
            let why = match goal {
                Ok(goal) => {
                    self.results[claim.result]["goal"] = json!(goal);
                    continue;
                }
                Err(why) => why,
            };
            let mut place = claim.place;
            self.waited = place.get("waited").is_some();
            if !self.waited {
                place["at"] = json!("justification");
            }
            let section = json!({"section": claim.section});
            self.refuse(place, "mark_goal_done", &section, why);
        }
        // An entry that held a claim alone and lost it did nothing.
        let did = |result: &Value| {
            let fields = result.as_object().into_iter().flatten();
            let mut fields = fields.map(|(key, _)| key.as_str());
            result.get("section").is_none()
                || fields.any(|key| !["section", "waited"].contains(&key))
        };
        self.results.retain(did);
    }

    fn claim(&mut self, session: &mut ToolSession, claim: &Claim) -> Result<String, ToolError> {
        let Some(goal) = session.section_goal(&claim.section)? else {
            let goals = session.scope.goal_ids().join(", ");
            let fields = [("section", claim.section.as_str()), ("goals", &goals)];
            let why = SERVING.fill("stage-section-goal", &fields);
            return Err(ToolError::new("unknown-goal", why));
        };
        let arguments = json!({"goal": goal, "justification": claim.why});
        self.call(session, "mark_goal_done", &arguments)?;
        Ok(goal)
    }

    // The reply starts with what is left to do. The batch keeps what waits.
    pub(super) fn reply(self) -> (Value, Vec<Kept>) {
        let mut reply = json!({"accepted": self.accepted});
        if !self.rejected.is_empty() {
            reply["rejected"] = json!(self.rejected);
        }
        if !self.kept.is_empty() {
            reply["waiting"] = json!(waiting(&self.kept));
            reply["note"] = json!(SERVING.get("stage-waiting"));
        }
        reply["results"] = json!(self.results);
        if !self.opens.is_empty() {
            reply["opens"] = json!(self.opens);
        }
        if !self.status.is_null() {
            reply["status"] = self.status;
        }
        (reply, self.kept)
    }
}

// The goals an agent goes on with, or tells a person about. The others are backlog, or start
// on request.
pub(super) fn comes_before_backlog(kind: &str) -> bool {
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

// The part of an entry that a write comes from, as the entry holds it.
fn part<'a>(entry: &'a Value, write: &SectionWrite) -> &'a Value {
    let list = &entry[write.list];
    let index = write.at.strip_prefix(write.list);
    let index = index.and_then(|at| at.strip_prefix('[')?.strip_suffix(']')?.parse().ok());
    match index {
        Some(index) => list.get::<usize>(index).unwrap_or(list),
        None => list,
    }
}

// The list of an entry that a write of this tool stands in.
fn list_of(tool: &str) -> &'static str {
    match tool {
        "upsert_entity" => "entities",
        _ => "requirements",
    }
}

fn push(list: &mut Value, item: Value) {
    match list {
        Value::Array(items) => items.push(item),
        list => *list = json!([item]),
    }
}
