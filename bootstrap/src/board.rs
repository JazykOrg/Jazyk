// The goal board: derived from disk by any process (the documents, the graph, the
// ledger, the change records, the parked and failed lists), never stored. Cones,
// readiness by what a goal rests on, link levels, GC gating, locality batching under the
// context budget, escalation, release gating, leases, and the answer the MCP serving and the
// GUI render. Mirrors docs/compiler/reconciler.md#goal-derivation, #readiness,
// #batching, and docs/frontends/mcp.md#compilation-over-mcp.
use crate::control::Control;
use crate::gen::GenSettings;
use crate::goals::{self, Class, Ready, REGISTRY};
use crate::limits;
use crate::model::*;
use crate::project::Project;
use crate::store::Store;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

mod answer;
mod batching;
mod cones;
mod derivation;
mod explain;
mod readiness;
mod sources;

pub use batching::estimate;
pub use cones::{
    cone, cone_with, level_members, scope_root, scope_target, Cone, Refs, SCOPE_TARGET_PREFIX,
};
pub(crate) use derivation::is_batch_id;
pub use derivation::{doc_levels, target_doc};
pub use explain::{opened_by_change, recomputed_by_change, staged_opens};

use answer::{condense_change, state_word};
use cones::Reach;
use derivation::{is_open, target_exists};

#[cfg(test)]
use batching::locality_keys;
#[cfg(test)]
use cones::{referrers, referrers_scan};
#[cfg(test)]
use derivation::failure_stands;

// The kinds the ledger derives; every other kind works the graph.
pub const LEDGER_KINDS: [&str; 3] = ["bind", "generate", "verify"];

// Whether a goal's work starts on request: the criteria and the ledger. Compiling the
// documents leaves it open. Mirrors docs/compiler/goals/derive-criteria.md#readiness.
pub fn on_request(kind: &str) -> bool {
    kind == "derive-criteria" || LEDGER_KINDS.contains(&kind)
}

// One session's worth of goals: one class, one tier, one executor, one locality.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub id: String,
    pub class: Class,
    pub tier: Option<u8>,
    pub goals: Vec<String>,
    pub executor: Option<String>,
    pub locality: String,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Counts {
    // The open mandatory goals, the `unread` ones among them.
    pub open: usize,
    // The open mandatory goals that are not extraction (tiers 0 and 1).
    // Mirrors docs/compiler/compilation.md#convergence.
    pub backlog: usize,
    pub parked: usize,
    pub failed: usize,
    pub blocked: usize,
    pub optional: usize,
    pub ready: usize,
    // The ready goals of the backlog.
    pub backlog_ready: usize,
    pub gated: usize,
    // The goals that still have to read a changed section or document.
    pub unread: usize,
    pub claimed: usize,
    pub by_class: BTreeMap<String, usize>,
    pub by_kind: BTreeMap<String, usize>,
}

#[derive(Clone, Debug)]
pub struct Board {
    pub generation: u64,
    // A computed board retains the loaded store's generation before document sync.
    pub(crate) committed_generation: u64,
    pub goals: Vec<Goal>,
    pub readiness: BTreeMap<String, Ready>,
    // The goals of the generate stage that wait for a release in manual mode.
    pub gated: BTreeSet<String>,
    // The goals on changed text that nobody asked to have compiled in manual mode. Each is as
    // ready as any other and wakes no watcher.
    // Mirrors docs/compiler/control-plane.md#compiling-needs-no-approval.
    pub unasked: BTreeSet<String>,
    // The sections that somebody asked for in manual mode and whose goal failed.
    // Mirrors docs/frontends/mcp.md#the-control-plane-over-mcp.
    pub requests_failed: Vec<String>,
    // The workers with each goal open: information, never a block.
    // Mirrors docs/compiler/control-plane.md#workers-and-open-work.
    pub open_by: BTreeMap<String, Vec<String>>,
    pub open_work: BTreeMap<String, Vec<serde_json::Value>>,
    // Batch ids workers have open: form_batches numbers past them.
    // Mirrors docs/compiler/reconciler.md#batching.
    pub held_batches: BTreeSet<String>,
    // Goals the serving reading the board has open: rendered as `openBy: you`.
    // Mirrors docs/frontends/mcp.md#compilation-over-mcp.
    pub own: BTreeSet<String>,
    pub batches: Vec<Batch>,
    // Change records whose evidence lapsed at derivation: the reconciler clears them.
    pub lapsed: Vec<String>,
    // Failed entries whose subject changed again: the goal reopened.
    pub reopened: Vec<String>,
    // Parked entries whose target is gone or whose change moved on.
    pub dropped_parked: Vec<String>,
    // Failed ledger entries the ledger no longer derives.
    pub dropped_failed: Vec<String>,
    // Why each parked goal parked, by goal id, from its stored entry.
    // Mirrors docs/compiler/reconciler.md#parked-and-failed.
    pub parked_reasons: BTreeMap<String, String>,
    pub verdict: Verdict,
    pub open_diags: BTreeMap<String, u64>,
    pub dangling_diags: bool,
    pub alignment_pending: BTreeSet<String>,
    // The documents with an open alignment goal: a placement can move an anchor into any
    // document.
    placing: sources::Unread,
    // The documents with an open reconcile goal.
    reading: sources::Unread,
    // Goal id to the extraction goals its target rests on, for the goals that wait.
    // Mirrors docs/compiler/reconciler.md#sources-of-a-goal.
    held_by: BTreeMap<String, Vec<String>>,
    // Goal id to the newest generation its evidence is from.
    // Mirrors docs/compiler/reconciler.md#batch-order.
    ages: BTreeMap<String, u64>,
    doc_levels: BTreeMap<String, usize>,
    pub(crate) blob_inputs: BTreeMap<String, BTreeSet<String>>,
    // The documents the graph knows, and those with unfinished first extraction.
    // Mirrors docs/compiler/reconciler.md#link-levels.
    known_docs: BTreeSet<String>,
    never_read: sources::Unread,
    named: BTreeSet<String>,
    bind_open_by_entity: BTreeMap<String, usize>,
    cone_blockers: BTreeMap<String, Vec<String>>,
    // The level each split-view target belongs to (a level view's own target, a
    // lifted flow view's level), the input of the yield-to-fan-out rule.
    // Mirrors docs/compiler/reconciler.md#gc-gating.
    view_levels: BTreeMap<String, String>,
    records: BTreeMap<String, Vec<String>>,
    // Goal id to its position in `goals`, and the (kind, target) of every open goal:
    // the lookups batching and readiness make per goal, so a board of five thousand
    // ledger goals is not scanned once per goal. Built once the goals are final.
    by_id: BTreeMap<String, usize>,
    open_kinds: BTreeSet<(String, String)>,
    // The pairs the degree cap holds back, by goal id: they derive no goal until a
    // slot frees. Mirrors docs/compiler/reconciler.md#pairs.
    pub waiting: BTreeMap<String, goals::WaitingPair>,
    // The score of each open pair, by goal id: the order its batches come in.
    // Mirrors docs/compiler/reconciler.md#batch-order.
    closeness: BTreeMap<String, usize>,
    // The goals outside the selection of a selected build, or outside the work of a run
    // that has a part of the board: never ready, held by nothing.
    // Mirrors docs/compiler/reconciler.md#selection.
    pub outside: BTreeSet<String>,
    // The ones that read a section or place a fact, once `keep_selected` took them off the
    // board: how many there are, and how many of them read a section.
    read_elsewhere: (usize, usize),
    // Whether the board was derived for a selection.
    pub selected: bool,
}

#[cfg(test)]
pub(crate) mod tests;
