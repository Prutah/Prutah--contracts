//! Event topic names, in one place.
//!
//! `backend` subscribes to these strings. Changing one is a breaking change
//! for the indexer and silently drops history on the dashboard, so they are
//! constants rather than literals scattered through the emit functions —
//! a typo in a literal produces an event nobody is listening for, and
//! nothing anywhere fails.

use soroban_sdk::{symbol_short, Env, Symbol};

/// First topic on every event this contract emits, so an indexer can filter
/// the whole suite with one subscription.
pub fn namespace() -> Symbol {
    symbol_short!("prutah")
}

/// Payment authorized.
pub const SPEND: &str = "spend";
/// Payment refused, with a typed reason.
pub const REJECT: &str = "reject";
/// An agent's policy was replaced.
pub const POLICY: &str = "policy";
/// An agent key was registered.
pub const AGENT_ADDED: &str = "agent_added";
/// An agent key was revoked.
pub const AGENT_REMOVED: &str = "agent_removed";
/// An agent was stopped without losing its accounting.
pub const PAUSED: &str = "paused";
/// A stop was lifted.
pub const UNPAUSED: &str = "unpaused";

/// Build the second topic of an event.
pub fn name(env: &Env, topic: &str) -> Symbol {
    Symbol::new(env, topic)
}
