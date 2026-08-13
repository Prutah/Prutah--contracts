#![no_std]

//! Structured events emitted by `prutah_account`. `backend` indexes these
//! topics into the queryable audit trail — the contract emits, it never
//! stores history beyond current budget state.
//!
//! Two rules hold across this crate. Every event carries the agent key, so
//! an operator can filter one agent's activity out of an account shared by
//! several. And every refusal is emitted, not only every success: an audit
//! trail that records what happened cannot answer "what did this agent try
//! to do", which is the question that matters after an incident.

pub mod topics;

use policy::{Budget, RejectReason};
use soroban_sdk::{Address, BytesN, Env, Vec};

/// Payment authorized.
///
/// Carries the budget state *after* the charge, so an indexer can show
/// remaining headroom without replaying every prior spend.
pub fn spend(
    env: &Env,
    agent: &BytesN<32>,
    payee: &Address,
    asset: &Address,
    amount: i128,
    budget_state: &Vec<Budget>,
) {
    env.events().publish(
        (topics::namespace(), topics::name(env, topics::SPEND)),
        (
            agent.clone(),
            payee.clone(),
            asset.clone(),
            amount,
            budget_state.clone(),
        ),
    );
}

/// Payment refused.
///
/// Emitted on the path that then fails the whole authorization. The typed
/// reason is what lets an operator tell "this agent is misconfigured" from
/// "this agent is out of budget" without reading contract source.
pub fn reject(
    env: &Env,
    agent: &BytesN<32>,
    payee: &Address,
    asset: &Address,
    amount: i128,
    reason: RejectReason,
) {
    env.events().publish(
        (topics::namespace(), topics::name(env, topics::REJECT)),
        (agent.clone(), payee.clone(), asset.clone(), amount, reason),
    );
}

/// Policy replaced for an agent.
///
/// Hashes rather than the policies themselves: the full struct is readable
/// from `get_policy`, and an event log is not the place to keep a second
/// copy of state that can be queried directly.
pub fn policy_updated(env: &Env, agent: &BytesN<32>, old_hash: &BytesN<32>, new_hash: &BytesN<32>) {
    env.events().publish(
        (topics::namespace(), topics::name(env, topics::POLICY)),
        (agent.clone(), old_hash.clone(), new_hash.clone()),
    );
}

/// Agent registered with a policy.
pub fn agent_added(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (topics::namespace(), topics::name(env, topics::AGENT_ADDED)),
        agent.clone(),
    );
}

/// Agent revoked — dead on the next ledger.
pub fn agent_removed(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (
            topics::namespace(),
            topics::name(env, topics::AGENT_REMOVED),
        ),
        agent.clone(),
    );
}

/// Emergency stop without deleting policy state.
pub fn paused(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (topics::namespace(), topics::name(env, topics::PAUSED)),
        agent.clone(),
    );
}

/// Emergency stop lifted.
pub fn unpaused(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (topics::namespace(), topics::name(env, topics::UNPAUSED)),
        agent.clone(),
    );
}
