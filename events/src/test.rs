//! Events are the only thing this crate produces, so the tests assert on
//! what an indexer would actually receive: the topic pair and the payload.
//! `backend` builds against these shapes; a change that breaks one of these
//! assertions breaks the audit trail.

use crate::topics;
use policy::{Budget, RejectReason, Window};
use soroban_sdk::{
    contract,
    testutils::{Address as _, Events},
    Address, BytesN, Env, IntoVal, Symbol, Val, Vec,
};

#[contract]
struct Emitter;

/// Events can only be published from inside a contract's context.
fn emitting<F: FnOnce(&Env)>(env: &Env, emit: F) -> Vec<(Address, Vec<Val>, Val)> {
    let id = env.register_contract(None, Emitter);
    env.as_contract(&id, || emit(env));
    env.events().all()
}

fn agent(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[3u8; 32])
}

/// `Val` has no `PartialEq` — the host does the comparing — so payloads are
/// compared one element deep inside a `Vec`.
fn expect_data(env: &Env, published: &(Address, Vec<Val>, Val), want: Val) {
    assert_eq!(
        Vec::from_array(env, [published.2]),
        Vec::from_array(env, [want])
    );
}

fn expect_topics(env: &Env, published: &(Address, Vec<Val>, Val), name: &str) {
    let expected: Vec<Val> = Vec::from_array(
        env,
        [
            topics::namespace().into_val(env),
            Symbol::new(env, name).into_val(env),
        ],
    );
    assert_eq!(published.1, expected, "unexpected topics for {name}");
}

#[test]
fn spend_carries_the_budget_state_after_the_charge() {
    let env = Env::default();
    let payee = Address::generate(&env);
    let asset = Address::generate(&env);
    let budgets = Vec::from_array(
        &env,
        [Budget {
            spent: 250,
            ..Budget::new(1_000, Window::Daily)
        }],
    );

    let events = emitting(&env, |env| {
        crate::spend(env, &agent(env), &payee, &asset, 250, &budgets)
    });

    assert_eq!(events.len(), 1);
    let published = events.get(0).unwrap();
    expect_topics(&env, &published, topics::SPEND);
    expect_data(
        &env,
        &published,
        (agent(&env), payee, asset, 250i128, budgets).into_val(&env),
    );
}

#[test]
fn reject_carries_the_typed_reason() {
    let env = Env::default();
    let payee = Address::generate(&env);
    let asset = Address::generate(&env);

    let events = emitting(&env, |env| {
        crate::reject(
            env,
            &agent(env),
            &payee,
            &asset,
            9_000,
            RejectReason::OverBudget,
        )
    });

    let published = events.get(0).unwrap();
    expect_topics(&env, &published, topics::REJECT);
    expect_data(
        &env,
        &published,
        (
            agent(&env),
            payee,
            asset,
            9_000i128,
            RejectReason::OverBudget,
        )
            .into_val(&env),
    );
}

#[test]
fn lifecycle_events_carry_the_agent_key() {
    let env = Env::default();

    for (name, events) in [
        (
            topics::AGENT_ADDED,
            emitting(&env, |env| crate::agent_added(env, &agent(env))),
        ),
        (
            topics::AGENT_REMOVED,
            emitting(&env, |env| crate::agent_removed(env, &agent(env))),
        ),
        (
            topics::PAUSED,
            emitting(&env, |env| crate::paused(env, &agent(env))),
        ),
        (
            topics::UNPAUSED,
            emitting(&env, |env| crate::unpaused(env, &agent(env))),
        ),
    ] {
        let published = events.get(events.len() - 1).unwrap();
        expect_topics(&env, &published, name);
        expect_data(&env, &published, agent(&env).into_val(&env));
    }
}

#[test]
fn rotation_started_carries_the_threshold_and_the_unlock_time() {
    let env = Env::default();
    let new_owners = Vec::from_array(&env, [BytesN::from_array(&env, &[8u8; 32])]);

    let events = emitting(&env, |env| {
        crate::rotation_started(env, &new_owners, 1, 172_800)
    });

    let published = events.get(0).unwrap();
    expect_topics(&env, &published, topics::ROTATION_STARTED);
    // The threshold rides along because rotating from a 2-of-3 to a 1-of-3
    // is a loosening an alerting rule should catch, and the key list alone
    // would not show it.
    expect_data(
        &env,
        &published,
        (new_owners, 1u32, 172_800u64).into_val(&env),
    );
}

#[test]
fn owner_rotated_names_both_key_sets() {
    let env = Env::default();
    let old_owners = Vec::from_array(&env, [BytesN::from_array(&env, &[1u8; 32])]);
    let new_owners = Vec::from_array(&env, [BytesN::from_array(&env, &[2u8; 32])]);

    let events = emitting(&env, |env| {
        crate::owner_rotated(env, &old_owners, &new_owners)
    });

    let published = events.get(0).unwrap();
    expect_topics(&env, &published, topics::OWNER_ROTATED);
    // Both sets, so an auditor reading the log alone can chain ownership
    // without having to reconstruct who the previous owners were.
    expect_data(&env, &published, (old_owners, new_owners).into_val(&env));
}
