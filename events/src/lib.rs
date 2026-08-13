#![no_std]

//! Structured events emitted by `prutah_account`. `backend` indexes these
//! topics into the queryable audit trail — the contract emits, it never
//! stores history beyond current budget state.

use policy::{Budget, RejectReason};
use soroban_sdk::{symbol_short, Address, BytesN, Env, Symbol, Vec};

fn topic(env: &Env, name: &str) -> Symbol {
    Symbol::new(env, name)
}

/// Payment authorized.
pub fn spend(
    env: &Env,
    agent: &BytesN<32>,
    payee: &Address,
    asset: &Address,
    amount: i128,
    budget_state: &Vec<Budget>,
) {
    env.events().publish(
        (symbol_short!("prutah"), symbol_short!("spend")),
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
pub fn reject(
    env: &Env,
    agent: &BytesN<32>,
    payee: &Address,
    asset: &Address,
    amount: i128,
    reason: RejectReason,
) {
    env.events().publish(
        (symbol_short!("prutah"), symbol_short!("reject")),
        (agent.clone(), payee.clone(), asset.clone(), amount, reason),
    );
}

/// Policy replaced for an agent.
pub fn policy_updated(env: &Env, agent: &BytesN<32>, old_hash: &BytesN<32>, new_hash: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("prutah"), symbol_short!("policy")),
        (agent.clone(), old_hash.clone(), new_hash.clone()),
    );
}

/// Agent registered with a policy.
pub fn agent_added(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("prutah"), topic(env, "agent_added")),
        agent.clone(),
    );
}

/// Agent revoked — dead on the next ledger.
pub fn agent_removed(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("prutah"), topic(env, "agent_removed")),
        agent.clone(),
    );
}

/// Emergency stop without deleting policy state.
pub fn paused(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("prutah"), symbol_short!("paused")),
        agent.clone(),
    );
}

/// Emergency stop lifted.
pub fn unpaused(env: &Env, agent: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("prutah"), symbol_short!("unpaused")),
        agent.clone(),
    );
}
