//! The trace: which files and tests carry which part of the documents, and which
//! component owns which code. It reads the documents, the links, and the files on disk,
//! so it works in a project nobody compiled. Mirrors docs/compiler/trace.md.
mod authority;
mod candidates;
mod change;
mod components;
mod files;
mod items;
mod links;
mod lists;
mod query;
mod report;
mod resolve;
mod sync;
mod world;

pub use authority::RULE as SUGGESTION;
pub use items::named_nodes;
pub use lists::{all_follow_ups, dismiss, follow_ups};
pub use query::trace;
pub use sync::sync;
pub use world::{At, Refusal, World};

// Every sentence the trace says to an agent. Mirrors
// docs/compiler/goals/prompts/serving/trace.md.mustache.
pub(crate) const TEXT: crate::payload::Fragments =
    crate::payload::Fragments(include_str!(concat!(
        env!("OUT_DIR"),
        "/payloads/goals/prompts/serving/trace.md.mustache"
    )));

#[cfg(test)]
mod tests;
