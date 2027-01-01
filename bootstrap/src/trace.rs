//! The trace: which files and tests carry which part of the documents, and which
//! component owns which code. It reads the documents, the links, and the files on disk,
//! so it works in a project nobody compiled. Mirrors docs/compiler/trace.md.
mod authority;
mod candidates;
mod change;
mod components;
mod edits;
mod files;
mod items;
mod links;
mod lists;
mod meters;
mod moves;
mod older;
mod prose;
mod query;
mod questions;
mod report;
mod resolve;
mod rewrites;
mod select;
mod settled;
#[cfg(not(target_arch = "wasm32"))]
mod surface;
mod sync;
mod topic;
mod unread;
mod waiting;
mod world;

pub use authority::{landed, suggest_edit, suggest_text, why, RULE as SUGGESTION};
pub use change::is_under;
pub use components::mapped_code;
pub use edits::replaced;
pub use items::{named_nodes, Link};
pub use links::{overlap, telling, version_of};
pub use lists::{all_follow_ups, dismiss, follow_ups};
pub use meters::meters;
pub use query::trace;
pub use questions::RULE as QUESTION;
pub use report::{only_points, orphans};
pub use settled::{linked_paths, settled, Linked, Settled};
#[cfg(not(target_arch = "wasm32"))]
pub use surface::{surface, Mark, ShownComponent, ShownLink, Spot, Surface};
pub use sync::{sync, wrote};
pub use topic::closest_first;
pub use unread::remember_read;
pub(crate) use world::own_text;
pub use world::{At, Refusal, World};

// Every sentence the trace says to an agent. Mirrors
// docs/compiler/goals/prompts/serving/trace.md.mustache.
pub(crate) const TEXT: crate::payload::Fragments =
    crate::payload::Fragments(include_str!(concat!(
        env!("OUT_DIR"),
        "/payloads/goals/prompts/serving/trace.md.mustache"
    )));

#[cfg(test)]
pub(crate) mod tests;
