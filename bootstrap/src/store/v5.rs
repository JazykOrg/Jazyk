// The committed set holds the current graph, decisions, and pending anchor evidence.
// What one machine knows beyond that (open change records, parked goals) is its local build
// progress. Mirrors docs/compiler/graph.md#what-needs-building and
// docs/compiler/jazyk-folder.md.
use super::*;
use crate::layout;

// ---- headers ----

// The two fixed comment lines a file of a given kind starts with: what it is, and the
// schema an editor follows. Chosen by the file's path, so every writer gets them.
// Mirrors docs/compiler/jazyk-folder.md#every-file-begins-with-what-it-is.
pub(super) fn header_for(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    let n = parts.len();
    let name = parts.last()?.as_str();
    let parent = if n >= 2 { parts[n - 2].as_str() } else { "" };
    let grand = if n >= 3 { parts[n - 3].as_str() } else { "" };
    const EDIT: &str = " Written by jazyk: edit the docs, not this file.";
    const LOCAL: &str = " Written by jazyk, never committed.";
    const PLAIN: &str = " Written by jazyk.";
    let (sentence, tail, schema): (&str, &str, Option<&str>) = match (grand, parent, name) {
        (_, _, "store.yaml") => ("Jazyk store: the version of this set's files.", PLAIN, Some("store")),
        (_, "graph", "alignment.yaml") => (
            "Jazyk alignment: pending source evidence that protects anchors during the sweep.",
            EDIT,
            None,
        ),
        ("local", _, "build.yaml") | (_, "local", "build.yaml") => (
            "Jazyk build state: this machine's commit counter, last verdict, and costs.",
            LOCAL,
            Some("build"),
        ),
        (_, "local", "run.yaml") => (
            "Jazyk build progress: open work this machine knows of, parked goals, pending anchor moves.",
            LOCAL,
            None,
        ),
        ("local", "runs", _) => (
            "Jazyk build run: one running build's sessions in flight, spend, and parked goals.",
            LOCAL,
            None,
        ),
        (_, "journal", _) if grand == "local" => (
            "Jazyk journal entry: one commit to the graph and why it happened.",
            LOCAL,
            Some("journal"),
        ),
        ("graph", "entities", _) => ("Jazyk entity: one concept your docs name.", EDIT, Some("entity")),
        ("graph", "requirements", _) => (
            "Jazyk requirement: one obligation stated in your docs.",
            EDIT,
            Some("requirement"),
        ),
        ("graph", "criteria", _) => (
            "Jazyk criterion: how one would observe a requirement is met.",
            EDIT,
            Some("criterion"),
        ),
        ("graph", "views", _) => ("Jazyk view: what one diagram shows, curated.", EDIT, Some("view")),
        ("graph", "diagnostics", _) => (
            "Jazyk diagnostic: a finding or question about your docs.",
            EDIT,
            Some("diagnostic"),
        ),
        ("graph", "redirects", _) => ("Jazyk redirect: an id merged into another.", EDIT, Some("redirect")),
        ("graph", "tombstones", _) => (
            "Jazyk tombstone: what a deleted node was.",
            PLAIN,
            Some("tombstone"),
        ),
        ("graph", "default-views", _) => (
            "Jazyk default view: what one diagram shows, by rule.",
            LOCAL,
            Some("view"),
        ),
        ("graph", "relationships", _) => (
            "Jazyk relationship: connections between two entities, derived from requirements.",
            LOCAL,
            Some("relationship"),
        ),
        ("graph", "state-machines", _) => (
            "Jazyk state machine: one entity's states, derived from requirements.",
            LOCAL,
            Some("state-machine"),
        ),
        ("decisions", "inputs", _) => (
            "Input processing decision.",
            PLAIN,
            Some("input"),
        ),
        ("decisions", "lookalikes", _) => (
            "Jazyk decision: two similar entities judged to be different things.",
            PLAIN,
            Some("lookalike"),
        ),
        ("decisions", "pairs", _) => (
            "Jazyk decision: two requirements judged against each other.",
            PLAIN,
            Some("pair"),
        ),
        ("decisions", "reviews", _) => (
            "Jazyk decision: an entity reviewed against its requirements.",
            PLAIN,
            Some("review"),
        ),
        ("decisions", "conformance", _) => (
            "Jazyk decision: an instance checked against its type.",
            PLAIN,
            Some("conformance"),
        ),
        ("decisions", "structure", _) => (
            "Jazyk decision: a requirement that states no structural link between its entities.",
            PLAIN,
            Some("structure"),
        ),
        ("decisions", "curation", _) => (
            "Jazyk decision: the nodes a curated view's query matched, reviewed.",
            PLAIN,
            Some("curation"),
        ),
        ("decisions", "dismissed", _) => (
            "Jazyk decision: a follow-up accepted as it is.",
            PLAIN,
            Some("dismissed"),
        ),
        ("gen", "links", _) => (
            "Jazyk link: one piece of your docs and the files and tests that carry it.",
            PLAIN,
            Some("link"),
        ),
        ("gen", "components", _) => (
            "Jazyk component: the source paths one component of your design owns.",
            PLAIN,
            Some("component"),
        ),
        (_, "local", "sync.yaml") => (
            "Jazyk baseline: the documents and source files as the last sync left them.",
            LOCAL,
            None,
        ),
        ("local", "undo", _) => (
            "Jazyk undo: the nodes one conversational edit changed, as they were before it.",
            LOCAL,
            None,
        ),
        _ if parts.iter().any(|p| p == "sources") && name.ends_with(".yaml") => (
            "Jazyk source: a document as the graph last reflected it, used to spot edits.",
            PLAIN,
            Some("source"),
        ),
        _ => return None,
    };
    let mut h = format!("# {}{}\n", sentence, tail);
    if let Some(s) = schema {
        h.push_str(&format!(
            "# yaml-language-server: $schema=https://jazyk.org/schemas/{}.json\n",
            s
        ));
    }
    Some(h)
}

// ---- hashes ----

// A statement's hash: punctuation-insensitive, so a case or punctuation edit that
// writes no revision keeps its decisions.
pub fn statement_hash(statement: &str) -> String {
    hash_hex(&normalize_statement(statement))
}

// An entity's fact hash: what a review judges. Its own fields, its mentions, its
// children, the requirements naming it, and the edges touching it, order-insensitive,
// so nothing but a change a review would see moves it.
// Mirrors docs/compiler/goals/review-entity.md#created-when.
#[cfg(test)]
pub fn entity_fact_hash(store: &Store, id: &str) -> String {
    EntityFacts::of(store).hash(store, id)
}

// What the graph says about each entity, for a pass that hashes them all: the requirements
// naming it and those with an edge that touches it, by id, and its children.
#[derive(Default)]
struct EntityFacts<'a> {
    naming: std::collections::HashMap<&'a str, Vec<(&'a String, &'a Requirement)>>,
    touching: std::collections::HashMap<&'a str, Vec<&'a ReqEdge>>,
    children: std::collections::HashMap<&'a str, Vec<&'a String>>,
}

impl<'a> EntityFacts<'a> {
    fn of(store: &'a Store) -> EntityFacts<'a> {
        let mut facts = EntityFacts::default();
        for (rid, r) in &store.graph.requirements {
            let named: BTreeSet<&str> = r.entities.iter().map(String::as_str).collect();
            for id in named {
                facts.naming.entry(id).or_default().push((rid, r));
            }
            for edge in &r.edges {
                let ends: BTreeSet<&str> = [edge.a.as_str(), edge.b.as_str()].into();
                for id in ends {
                    facts.touching.entry(id).or_default().push(edge);
                }
            }
        }
        for (id, e) in &store.graph.entities {
            if let Some(parent) = e.parent.as_deref() {
                facts.children.entry(parent).or_default().push(id);
            }
        }
        facts
    }

    fn hash(&self, store: &Store, id: &str) -> String {
        let Some(e) = store.graph.entities.get(id) else {
            return String::new();
        };
        let naming = self.naming.get(id).map_or(&[][..], Vec::as_slice);
        let mut aliases = e.aliases.clone();
        aliases.sort();
        // Only the mentions the entity's file states: a mention that is the source of a
        // requirement naming the entity comes back at load, so it is covered by `reqs`.
        let by_place = |a: &SourceRef, b: &SourceRef| {
            (&a.doc, &a.section, &a.quote).cmp(&(&b.doc, &b.section, &b.quote))
        };
        let mut by_reference: Vec<&SourceRef> =
            naming.iter().flat_map(|(_, r)| r.sources.iter()).collect();
        by_reference.sort_by(|a, b| by_place(a, b));
        // As sources compare: any run of whitespace in a quote matches any other.
        let place = |s: &SourceRef| (s.doc.clone(), s.section.clone(), collapsed(&s.quote));
        let referenced: std::collections::HashSet<_> =
            by_reference.iter().map(|s| place(s)).collect();
        let mut mentions: Vec<String> = e
            .mentions
            .iter()
            .filter(|m| !referenced.contains(&place(m)))
            .map(|m| format!("{}#{}\n{}", m.doc, m.section, m.quote))
            .collect();
        mentions.sort();
        let children = self.children.get(id).cloned().unwrap_or_default();
        let reqs: Vec<serde_json::Value> = naming
            .iter()
            .map(|(rid, r)| {
                let mut sources = r.sources.clone();
                sources.sort_by(by_place);
                serde_json::json!({"id":rid,"statement": normalize_statement(&r.statement),"sources":sources,"provenance":r.provenance,"transition":r.transition})
            })
            .collect();
        let touching = self.touching.get(id).map_or(&[][..], Vec::as_slice);
        let edges = touching.iter().map(|edge| {
            let kind = edge.rel_type.as_deref().unwrap_or("");
            format!("{}>{}:{}", edge.a, edge.b, kind)
        });
        let mut edges: Vec<String> = edges.collect();
        edges.sort();
        let v = serde_json::json!({
            "name": e.name,
            "aliases": aliases,
            "definition": e.definition,
            "stereotype": e.stereotype,
            "parent": e.parent,
            "attributes": e.attributes,
            "mentions": mentions,
            "children": children,
            "requirements": reqs,
            "requirementSources": by_reference,
            "edges": edges,
        });
        hash_hex(&v.to_string())
    }
}

// The two ids of a pair, smaller first, joined by `~`.
pub fn pair_key(a: &str, b: &str) -> String {
    if a <= b {
        format!("{}~{}", a, b)
    } else {
        format!("{}~{}", b, a)
    }
}

// ---- decision files ----

fn decision_value<T: Serialize>(id: &str, body: &T) -> serde_norway::Value {
    let mut m = serde_norway::Mapping::new();
    m.insert("id".into(), id.into());
    if let Ok(serde_norway::Value::Mapping(fields)) = serde_norway::to_value(body) {
        for (k, v) in fields {
            if k.as_str() != Some("id") {
                m.insert(k, v);
            }
        }
    }
    serde_norway::Value::Mapping(m)
}

// Every decision file of one kind, `(id, value)`; the id is read from the file.
fn read_decision_files(dir: &Path, errors: &mut Vec<String>) -> Vec<(String, serde_json::Value)> {
    let mut files = Vec::new();
    collect_yaml(dir, &mut files);
    files.sort();
    files.retain(|p| {
        !p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
    });
    let mut out = Vec::new();
    for (p, read) in files.iter().zip(super::files::side_by_side(&files, |p| {
        yaml_read::<serde_json::Value>(p)
    })) {
        match read {
            Ok(Some(v)) => match v.get("id").and_then(|i| i.as_str()).map(String::from) {
                Some(id) => out.push((id, v)),
                None => errors.push(format!("{}: a decision carries no id", p.display())),
            },
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    out
}

pub(super) fn load_decisions(
    out: &Path,
    errors: &mut Vec<String>,
) -> (Decisions, Vec<LookalikeVerdict>) {
    let mut d = Decisions::default();
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "inputs"), errors) {
        match serde_json::from_value::<InputDecision>(v) {
            Ok(decision) => {
                d.inputs.insert(id, decision);
            }
            Err(e) => errors.push(format!("input decision {id}: {e}")),
        }
    }
    let mut lookalikes = Vec::new();
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "lookalikes"), errors) {
        lookalikes.push(LookalikeVerdict {
            pair: v
                .get("pair")
                .and_then(|x| x.as_str())
                .unwrap_or(&id)
                .to_string(),
            verdict: v
                .get("verdict")
                .and_then(|x| x.as_str())
                .unwrap_or(LOOKALIKE_SEPARATE)
                .to_string(),
            score: v.get("score").and_then(|x| x.as_f64()).unwrap_or(0.0),
            generation: 0,
        });
    }
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "pairs"), errors) {
        if let Ok(p) = serde_json::from_value::<PairDecision>(v) {
            d.pairs.insert(id, p);
        }
    }
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "reviews"), errors) {
        if let Some(h) = v.get("facts").and_then(|x| x.as_str()) {
            d.reviews.insert(id, h.to_string());
        }
    }
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "conformance"), errors) {
        if let Some(m) = v.get("facts").and_then(|x| x.as_object()) {
            d.conformance.insert(
                id,
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect(),
            );
        }
    }
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "structure"), errors) {
        if let Some(h) = v.get("statement").and_then(|x| x.as_str()) {
            d.structure.insert(id, h.to_string());
        }
    }
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "curation"), errors) {
        if let Some(a) = v.get("matched").and_then(|x| x.as_array()) {
            d.curation.insert(
                id,
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect(),
            );
        }
    }
    for (id, v) in read_decision_files(&layout::decisions_dir(out, "diagram-coverage"), errors) {
        d.diagram_coverage.insert(id, v);
    }
    (d, lookalikes)
}

// Write every decision file and delete the files of decisions that lapsed.
pub(super) fn save_decisions(out: &Path, d: &Decisions, lookalikes: &[LookalikeVerdict]) {
    let mut written: BTreeSet<PathBuf> = BTreeSet::new();
    let mut put = |kind: &str, id: &str, value: serde_norway::Value| {
        let path = layout::decisions_dir(out, kind).join(format!("{}.yaml", node_stem(id).0));
        report_write(&path, write_yaml(&path, &value));
        written.insert(path);
    };
    for (id, decision) in &d.inputs {
        put("inputs", id, decision_value(id, decision));
    }
    for l in lookalikes {
        put(
            "lookalikes",
            &l.pair,
            decision_value(
                &l.pair,
                &serde_json::json!({"verdict": l.verdict, "score": l.score}),
            ),
        );
    }
    for (id, p) in &d.pairs {
        put("pairs", id, decision_value(id, p));
    }
    for (id, h) in &d.reviews {
        put(
            "reviews",
            id,
            decision_value(id, &serde_json::json!({ "facts": h })),
        );
    }
    for (id, m) in &d.conformance {
        put(
            "conformance",
            id,
            decision_value(id, &serde_json::json!({ "facts": m })),
        );
    }
    for (id, h) in &d.structure {
        put(
            "structure",
            id,
            decision_value(id, &serde_json::json!({ "statement": h })),
        );
    }
    for (id, m) in &d.curation {
        put(
            "curation",
            id,
            decision_value(id, &serde_json::json!({ "matched": m })),
        );
    }
    for (id, value) in &d.diagram_coverage {
        put("diagram-coverage", id, decision_value(id, value));
    }
    for kind in DECISION_KINDS {
        let mut files = Vec::new();
        collect_yaml(&layout::decisions_dir(out, kind), &mut files);
        for p in files {
            if !written.contains(&p) {
                if let Err(e) = crate::vfs::remove_file(&p) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        eprintln!("[jazyk] error: cannot remove {}: {}", p.display(), e);
                    }
                }
            }
        }
    }
}

// ---- build progress ----

// What one machine knows beyond the committed state: the open change records it holds,
// the goals a build parked and the anchors placed for re-evaluation. The local
// alignment mirror also supports checkouts written before canonical alignment.
// Mirrors docs/compiler/graph.md#a-builds-progress.
#[derive(Deserialize, Default)]
pub(super) struct RunFile {
    #[serde(default)]
    pub(super) changes: Vec<ChangeRecord>,
    #[serde(default)]
    pub(super) parked: Vec<ParkedGoal>,
    #[serde(default)]
    pub(super) alignment: Vec<DocAlignment>,
    #[serde(default)]
    pub(super) reevaluate: Vec<String>,
    #[serde(default)]
    pub(super) reevaluate_sources: Vec<SourceReevaluation>,
    #[serde(default)]
    pub(super) roots: Vec<String>,
}

// The same file for a write.
#[derive(Serialize)]
struct RunFileOf<'a> {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    changes: Vec<&'a ChangeRecord>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    parked: &'a [ParkedGoal],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    alignment: &'a [DocAlignment],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    reevaluate: &'a [String],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    reevaluate_sources: &'a [SourceReevaluation],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    roots: &'a [String],
}

// A finding (generation 0, never caused by a commit here) stays out: the next load
// derives it again from the committed files.
fn run_of(status: &Status) -> RunFileOf<'_> {
    RunFileOf {
        changes: (status.changes.iter())
            .filter(|c| c.generation != 0)
            .collect(),
        parked: &status.parked,
        alignment: &status.alignment,
        reevaluate: &status.reevaluate,
        reevaluate_sources: &status.reevaluate_sources,
        roots: &status.roots,
    }
}

pub(super) fn save_run(out: &Path, status: &Status) {
    let run = run_of(status);
    let path = layout::run_file(out);
    let floor = highest(run.changes.iter().copied());
    super::files::write_tracked(&path, "run", &run, || &run);
    written::set_floor(&path, written::identity(&path), floor);
}

fn highest<'a>(changes: impl Iterator<Item = &'a ChangeRecord>) -> u64 {
    changes.map(|c| c.generation).max().unwrap_or(0)
}

pub(super) fn load_run(out: &Path, errors: &mut Vec<String>) -> RunFile {
    let path = layout::run_file(out);
    let file = written::identity(&path);
    let before = errors.len();
    let mut run: RunFile = shard(&path, errors);
    if errors.len() == before {
        written::set_floor(&path, file, highest(run.changes.iter()));
    }
    run.parked.retain(|p| !p.left_by_a_stop());
    run
}

// The highest generation that the records of the run file name. The file is long in a large
// project, so one that this process read or wrote already is not read again.
pub(super) fn run_floor(out: &Path) -> Result<Option<u64>, String> {
    let path = layout::run_file(out);
    if let Some(floor) = written::floor(&path) {
        return Ok(Some(floor));
    }
    let file = written::identity(&path);
    let Some(run) = super::files::yaml_read::<RunFile>(&path)? else {
        return Ok(None);
    };
    let floor = highest(run.changes.iter());
    written::set_floor(&path, file, floor);
    Ok(Some(floor))
}

impl Store {
    // Whether the run file still says what this store holds. Another worker can write it
    // without a commit. A tree in memory has one worker.
    pub(crate) fn run_file_stands(&self) -> bool {
        let fp = || written::fingerprint("run", &run_of(&self.status));
        !written::tracked()
            || fp().is_some_and(|fp| written::holds(&layout::run_file(&self.out), fp))
    }
}

// ---- the projection: decisions and failures from the state in memory ----

fn failure_subjects(graph: &Graph, goal: &Goal) -> Option<Vec<String>> {
    if goal.kind != "rejudge-pair" {
        return Some(vec![goal.target.clone()]);
    }
    let (a, b) = crate::goals::pair_members(&goal.target)?;
    let (survivor, deleted) = match (
        graph.requirements.contains_key(a),
        graph.requirements.contains_key(b),
    ) {
        (true, true) => return Some(vec![a.into(), b.into()]),
        (true, false) => (a, b),
        (false, true) => (b, a),
        (false, false) => return None,
    };
    // A failure of the live pair expires with either endpoint. A subsequent failure
    // of deleted-subject cleanup stands while the original judged finding is open.
    let carrier = goal.change["diagnostic"].as_str()?;
    (goal.change["survivor"].as_str() == Some(survivor)
        && goal.change["deleted"][0].as_str() == Some(deleted)
        && graph
            .diagnostics
            .get(carrier)
            .is_some_and(|d| d.lifecycle == "open" && JUDGED_RULES.contains(&d.rule.as_str())))
    .then(|| vec![survivor.into()])
}

impl Store {
    // Bring the decisions and the `goal-failed` diagnostics in line with what is open
    // in memory: whatever has no open record was judged, so its decision holds the
    // hashes it was judged under; whatever has one is pending, so its decision goes. A
    // failed goal is a `goal-failed` diagnostic; one no longer failed is removed.
    // Runs before every save. Mirrors docs/compiler/graph.md#what-needs-building.
    pub(super) fn project_decisions(&mut self) {
        let targets: std::collections::BTreeSet<String> = self
            .graph
            .entities
            .keys()
            .cloned()
            .chain(
                self.graph
                    .entities
                    .values()
                    .map(|e| crate::store::scope_root_target(&e.scope)),
            )
            .collect();
        self.decisions
            .diagram_coverage
            .retain(|_, d| d["target"].as_str().is_some_and(|id| targets.contains(id)));

        let recorded: std::collections::HashSet<(String, String)> = (self.status.changes.iter())
            .map(|c| (c.kind.clone(), c.subject.clone()))
            .collect();
        let open =
            |kind: &str, subject: &str| recorded.contains(&(kind.to_string(), subject.to_string()));

        let hashes: BTreeMap<_, _> = self
            .graph
            .requirements
            .iter()
            .map(|(id, requirement)| (id.as_str(), statement_hash(&requirement.statement)))
            .collect();
        let redirects = &self.graph.redirects;
        self.decisions.pairs.retain(|key, decision| {
            let Some((left, right)) = crate::goals::pair_members(key) else {
                return false;
            };
            left < right
                && decision.statements.len() == 2
                && !redirects.contains_key(left)
                && !redirects.contains_key(right)
                && hashes
                    .get(left)
                    .is_some_and(|hash| decision.statements.get(left) == Some(hash))
                && hashes
                    .get(right)
                    .is_some_and(|hash| decision.statements.get(right) == Some(hash))
        });

        // Reviews: an entity with no open entity-changed record was reviewed as it is.
        let facts = EntityFacts::of(self);
        let mut reviews = BTreeMap::new();
        for id in self.graph.entities.keys() {
            if !open(CHANGE_ENTITY, id) {
                reviews.insert(id.clone(), facts.hash(self, id));
            }
        }

        // Conformance: an instance with no open instance-changed record conforms.
        let mut conformance = BTreeMap::new();
        for (inst, ty) in crate::derive::instance_types(self) {
            if !open(CHANGE_INSTANCE, &inst) {
                conformance.insert(
                    inst.clone(),
                    BTreeMap::from([
                        (inst.clone(), facts.hash(self, &inst)),
                        (ty.clone(), facts.hash(self, &ty)),
                    ]),
                );
            }
        }
        self.decisions.reviews = reviews;
        self.decisions.conformance = conformance;

        // Structure: a requirement naming several entities with no edges and no open
        // edges-missing record was judged not structural.
        let mut structure = BTreeMap::new();
        for (rid, r) in &self.graph.requirements {
            if r.entities.len() >= 2 && r.edges.is_empty() && !open(CHANGE_EDGES_MISSING, rid) {
                structure.insert(rid.clone(), statement_hash(&r.statement));
            }
        }
        self.decisions.structure = structure;

        // Curation: a curated view's query matches, reviewed unless a query-match
        // record is open on the view.
        let instances = crate::derive::instance_types(self);
        let mut curation = BTreeMap::new();
        for (vid, v) in &self.graph.views {
            if v.default {
                continue;
            }
            let Some(q) = &v.query else { continue };
            if open(CHANGE_QUERY_MATCH, vid) {
                if let Some(prev) = self.decisions.curation.get(vid) {
                    curation.insert(vid.clone(), prev.clone());
                }
                continue;
            }
            let matched = crate::derive::query_matches(self, q, &v.excluded, &instances);
            curation.insert(vid.clone(), matched);
        }
        self.decisions.curation = curation;

        // Failures: one open goal-failed diagnostic per failed goal.
        let mut keep: BTreeSet<String> = BTreeSet::new();
        let graph = &mut self.graph;
        self.status.failed.retain(|f| {
            let Some(subjects) = failure_subjects(graph, &f.goal) else {
                return false;
            };
            let did = format!("diag:goal-failed-{}", crate::ids::hash_full(&f.goal.id));
            keep.insert(did.clone());
            let mut goal = f.goal.clone();
            goal.cause = None;
            goal.hints.clear();
            goal.state = GoalState::default();
            let diagnostic = Diagnostic {
                rule: RULE_GOAL_FAILED.to_string(),
                severity: "warning".to_string(),
                subjects,
                message: format!("{} on {} failed: {}", goal.kind, goal.target, f.reason),
                reasoning: Some(f.reason.clone()),
                lifecycle: "open".to_string(),
                triage: None,
                prompt: None,
                answer: None,
                goal: Some(Box::new(goal)),
                created: None,
                updated: None,
            };
            let unchanged = graph.diagnostics.get_mut(&did).filter(|d| {
                d.lifecycle == "open"
                    && d.goal == diagnostic.goal
                    && d.reasoning == diagnostic.reasoning
            });
            if let Some(d) = unchanged {
                if f.goal.kind == "rejudge-pair" && d.subjects != diagnostic.subjects {
                    d.subjects = diagnostic.subjects;
                }
            } else {
                graph.diagnostics.insert(did, diagnostic);
            }
            true
        });
        self.graph
            .diagnostics
            .retain(|id, d| d.rule != RULE_GOAL_FAILED || keep.contains(id));
    }

    // ---- findings: the work the committed state shows ----

    // Compute the open work the graph, its decisions, and its sources show, and add
    // every finding this machine's records do not already hold. Runs at every load.
    // Mirrors docs/compiler/graph.md#change-records.
    pub(super) fn add_findings(&mut self) {
        let mut found: Vec<ChangeRecord> = Vec::new();
        let rec = |kind: &str, subject: &str, via: &str, detail: serde_json::Value| {
            let mut r = ChangeRecord::new(0, 0, 0, kind, subject, via);
            r.detail = detail;
            r
        };

        for block in &self.status.alignment {
            let anchors: BTreeSet<_> = block.proposals.iter().map(|p| &p.anchor).collect();
            found.push(rec(
                CHANGE_ALIGNMENT_PENDING,
                &block.doc,
                "alignment",
                serde_json::json!({"proposals": anchors}),
            ));
        }

        // Sections the graph does not reflect yet: no coverage mark.
        for (doc, d) in &self.docs {
            for (r, sec) in &d.sections {
                if d.coverage.contains_key(r) {
                    continue;
                }
                let mut detail = serde_json::json!({ "doc": doc, "section": r });
                if let Some(prev) = &sec.reflected {
                    detail = section_diff_detail(
                        &Section {
                            raw: prev.clone(),
                            ..sec.clone()
                        },
                        &sec.raw,
                    );
                    detail["doc"] = serde_json::json!(doc);
                    detail["section"] = serde_json::json!(r);
                }
                found.push(rec(
                    CHANGE_SECTION_DIRTY,
                    &format!("{}#{}", doc, r),
                    "section",
                    detail,
                ));
            }
        }

        // Anchors whose quote no longer locates in its section.
        let quotes = QuoteChecks::new(&self.docs);
        let mut stale: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (rid, r) in &self.graph.requirements {
            for src in &r.sources {
                if self.docs.contains_key(&src.doc) && !quotes.holds(src) {
                    stale
                        .entry(self.surviving_section(&src.doc, &src.section))
                        .or_default()
                        .push(rid.clone());
                }
            }
        }
        for (eid, e) in &self.graph.entities {
            for m in &e.mentions {
                if self.docs.contains_key(&m.doc) && !quotes.holds(m) {
                    let at = self.surviving_section(&m.doc, &m.section);
                    let list = stale.entry(at).or_default();
                    if !list.contains(eid) {
                        list.push(eid.clone());
                    }
                }
            }
        }
        for (at, anchors) in stale {
            found.push(rec(
                CHANGE_ANCHOR_STALE,
                &at,
                "section",
                serde_json::json!({ "anchors": anchors }),
            ));
        }

        // Requirement pairs without a decision that matches both statements now.
        let scoring = self.pair_scoring();
        let hashes: BTreeMap<&str, String> = (self.graph.requirements.iter())
            .map(|(rid, r)| (rid.as_str(), statement_hash(&r.statement)))
            .collect();
        let rids: Vec<&String> = self.graph.requirements.keys().collect();
        let neighbors = self.pair_sets(&rids, &scoring);
        for (rid, nbrs) in rids.into_iter().zip(neighbors) {
            if nbrs.is_empty() {
                continue;
            }
            let judged: Vec<String> = nbrs
                .iter()
                .filter(|o| {
                    let current = |id: &String, d: &PairDecision| {
                        let now = hashes.get(id.as_str());
                        now.is_some() && d.statements.get(id) == now
                    };
                    self.decisions
                        .pairs
                        .get(&pair_key(rid, o))
                        .is_some_and(|d| current(rid, d) && current(o, d))
                })
                .cloned()
                .collect();
            if judged.len() < nbrs.len() {
                found.push(rec(
                    CHANGE_REQ_REVISED,
                    rid,
                    "decision",
                    serde_json::json!({ "judged": judged }),
                ));
            }
        }

        // Entities whose facts differ from their review.
        let facts = EntityFacts::of(self);
        for id in self.graph.entities.keys() {
            if self.decisions.reviews.get(id) != Some(&facts.hash(self, id)) {
                found.push(rec(CHANGE_ENTITY, id, "decision", serde_json::Value::Null));
            }
        }

        // Instances whose or whose type's facts differ from their conformance check.
        for (inst, ty) in crate::derive::instance_types(self) {
            let now = BTreeMap::from([
                (inst.clone(), facts.hash(self, &inst)),
                (ty.clone(), facts.hash(self, &ty)),
            ]);
            if self.decisions.conformance.get(&inst) != Some(&now) {
                found.push(rec(
                    CHANGE_INSTANCE,
                    &inst,
                    "decision",
                    serde_json::json!({ "type": ty }),
                ));
            }
        }

        // Requirements naming several entities with no edges and no structure decision.
        for (rid, r) in &self.graph.requirements {
            if r.entities.len() >= 2
                && r.edges.is_empty()
                && self.decisions.structure.get(rid) != Some(&statement_hash(&r.statement))
            {
                found.push(rec(
                    CHANGE_EDGES_MISSING,
                    rid,
                    "entities",
                    serde_json::Value::Null,
                ));
            }
        }

        // Curated views whose query matches a node the curation decision does not list.
        let instances = crate::derive::instance_types(self);
        for (vid, v) in &self.graph.views {
            let (false, Some(q)) = (v.default, &v.query) else {
                continue;
            };
            let seen = self
                .decisions
                .curation
                .get(vid)
                .cloned()
                .unwrap_or_default();
            let added: Vec<String> = crate::derive::query_matches(self, q, &v.excluded, &instances)
                .into_iter()
                .filter(|m| !seen.contains(m))
                .collect();
            if !added.is_empty() {
                found.push(rec(
                    CHANGE_QUERY_MATCH,
                    vid,
                    "query",
                    serde_json::json!({ "added": added }),
                ));
            }
        }

        // Curated views naming a node that is gone.
        for (vid, v) in &self.graph.views {
            if v.default {
                continue;
            }
            let dead = |id: &String| {
                let r = self.resolve_id(id);
                !(self.graph.entities.contains_key(r) || self.graph.requirements.contains_key(r))
            };
            for (list, ids) in [
                ("members", v.members.iter().collect::<Vec<_>>()),
                ("collapse", v.collapse.iter().collect()),
                ("excluded", v.excluded.iter().map(|e| &e.id).collect()),
            ] {
                let gone: Vec<&String> = ids.into_iter().filter(|i| dead(i)).collect();
                if !gone.is_empty() {
                    found.push(rec(
                        CHANGE_VIEW_MEMBER_GONE,
                        vid,
                        list,
                        serde_json::json!({ "gone": gone }),
                    ));
                }
            }
        }

        // Requirements naming an entity that is gone: a conversational deletion or a
        // merge of two branches left them. Mirrors docs/compiler/goals/retrace.md#created-when.
        for (holder, dead) in self.dead_references() {
            let owner = match self.graph.criteria.get(&holder) {
                Some(c) => c.requirement.clone(),
                None => holder,
            };
            let gone: Vec<String> = dead
                .into_iter()
                .filter(|d| matches!(d.field, "entities" | "edges" | "transition"))
                .map(|d| d.id)
                .collect();
            if gone.is_empty() || !self.graph.requirements.contains_key(&owner) {
                continue;
            }
            found.push(rec(
                CHANGE_NODE_DELETED,
                &owner,
                "entities",
                serde_json::json!({ "deleted": gone }),
            ));
        }

        for (id, view) in &self.graph.views {
            let gone: Vec<String> = crate::diagrams::authored_references(view)
                .into_iter()
                .filter(|r| !crate::diagrams::reference_exists(self, r))
                .collect();
            if !gone.is_empty() {
                found.push(rec(
                    CHANGE_VIEW_MEMBER_GONE,
                    id,
                    "authored",
                    serde_json::json!({"gone":gone}),
                ));
            }
        }

        // Questions with no answer, and facts no document states yet.
        for (did, d) in &self.graph.diagnostics {
            if d.lifecycle == "open"
                && d.prompt.is_some()
                && d.answer.is_none()
                && !matches!(d.triage.as_deref(), Some("suppressed") | Some("wontfix"))
            {
                found.push(rec(
                    CHANGE_PROMPT_UNANSWERED,
                    did,
                    "prompt",
                    serde_json::Value::Null,
                ));
            }
        }
        for (id, p) in self
            .graph
            .requirements
            .iter()
            .filter_map(|(id, r)| r.provenance.as_ref().map(|p| (id, p)))
            .chain(
                self.graph
                    .entities
                    .iter()
                    .filter_map(|(id, e)| e.provenance.as_ref().map(|p| (id, p))),
            )
            .chain(
                self.graph
                    .criteria
                    .iter()
                    .filter_map(|(id, c)| c.provenance.as_ref().map(|p| (id, p))),
            )
        {
            if provenance_is_pending(p) {
                found.push(rec(
                    CHANGE_PROVENANCE_PENDING,
                    id,
                    "provenance",
                    serde_json::json!({ "provenance": p.kind() }),
                ));
            }
        }

        let mut held: std::collections::HashSet<(String, String)> = (self.status.changes.iter())
            .map(|c| (c.kind.clone(), c.subject.clone()))
            .collect();
        for f in found {
            if held.insert((f.kind.clone(), f.subject.clone())) {
                self.status.changes.push(f);
            }
        }

        // Failed goals: every open goal-failed diagnostic carrying its goal.
        self.status
            .failed
            .retain(|f| failure_subjects(&self.graph, &f.goal).is_some());
        for d in self.graph.diagnostics.values() {
            if d.rule != RULE_GOAL_FAILED || d.lifecycle != "open" {
                continue;
            }
            let Some(goal) = &d.goal else { continue };
            if !self.status.failed.iter().any(|f| f.goal.id == goal.id)
                && failure_subjects(&self.graph, goal).is_some()
            {
                self.status.failed.push(FailedGoal {
                    goal: (**goal).clone(),
                    reason: d.reasoning.clone().unwrap_or_else(|| d.message.clone()),
                });
            }
        }
    }

    // The section an anchor sits in, or its nearest surviving ancestor, or the
    // document's first section when none survives.
    pub(crate) fn surviving_section(&self, doc: &str, section: &str) -> String {
        let Some(d) = self.docs.get(doc) else {
            return format!("{}#{}", doc, section);
        };
        let mut at = section.to_string();
        loop {
            if d.sections.contains_key(&at) {
                return format!("{}#{}", doc, at);
            }
            match at.rfind('/') {
                Some(0) | None => break,
                Some(i) => at.truncate(i),
            }
        }
        let first = d
            .sections
            .iter()
            .min_by_key(|(_, s)| s.lines[0])
            .map(|(r, _)| r.clone())
            .unwrap_or_else(|| "/".to_string());
        format!("{}#{}", doc, first)
    }
}
