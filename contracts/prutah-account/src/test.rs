//! Exercises the owner-facing admin API through storage and business logic.
//! `__check_auth` itself is signature-gated by the network and is better
//! covered by an integration test with real ed25519 keys (see
//! `scripts/deploy-testnet.sh` and the CONTRIBUTING.md walkthrough) — these
//! tests use `mock_all_auths` to isolate everything behind `require_auth`.

use crate::{Error, OwnerSet, PrutahAccount, PrutahAccountClient};
use policy::{Allowlist, Budget, Policy, Window};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, BytesN, Env, Vec,
};

/// Matches ROTATION_TIMELOCK_SECONDS in the contract.
const TIMELOCK: u64 = 48 * 60 * 60;

fn at(env: &Env, timestamp: u64) {
    env.ledger().with_mut(|ledger| ledger.timestamp = timestamp);
}

fn setup(env: &Env) -> PrutahAccountClient<'_> {
    let contract_id = env.register_contract(None, PrutahAccount);
    PrutahAccountClient::new(env, &contract_id)
}

fn owner_key(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}

fn agent_key(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

fn open_policy(env: &Env, asset: &Address) -> Policy {
    Policy {
        budgets: Vec::from_array(
            env,
            [Budget {
                cap: 1_000,
                window: Window::Daily,
                spent: 0,
                window_start: 0,
            }],
        ),
        allowlist: Allowlist::Any,
        per_tx_cap: 100,
        assets: Vec::from_array(env, [asset.clone()]),
        valid_until: None,
        active: true,
    }
}

#[test]
fn initialize_then_add_agent_persists_policy() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 1);

    client.initialize(&owner_key(&env));
    client.add_agent(&agent, &open_policy(&env, &asset));

    let stored = client.get_policy(&agent).expect("policy stored");
    assert_eq!(stored.per_tx_cap, 100);
}

#[test]
fn malformed_policy_is_refused_at_registration() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 9);

    client.initialize(&owner_key(&env));

    let mut bad = open_policy(&env, &asset);
    bad.per_tx_cap = -1;
    assert_eq!(
        client.try_add_agent(&agent, &bad),
        Err(Ok(Error::PolicyNegativePerTxCap))
    );

    // Nothing was stored: a refused registration leaves no half-agent.
    assert_eq!(client.get_policy(&agent), None);
}

#[test]
fn update_policy_refuses_a_malformed_replacement() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 10);

    client.initialize(&owner_key(&env));
    client.add_agent(&agent, &open_policy(&env, &asset));

    let mut bad = open_policy(&env, &asset);
    bad.budgets.set(
        0,
        Budget {
            spent: -1,
            ..Budget::new(1_000, Window::Daily)
        },
    );
    assert_eq!(
        client.try_update_policy(&agent, &bad),
        Err(Ok(Error::PolicyNegativeSpend))
    );

    // The good policy survives the failed replacement.
    assert_eq!(client.get_policy(&agent).unwrap().per_tx_cap, 100);
}

#[test]
fn double_initialize_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    client.initialize(&owner_key(&env));

    let result = client.try_initialize(&owner_key(&env));
    assert_eq!(result, Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn agents_can_be_enumerated_without_knowing_their_keys() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);

    client.initialize(&owner_key(&env));
    assert_eq!(client.agent_count(), 0);

    client.add_agent(&agent_key(&env, 11), &open_policy(&env, &asset));
    client.add_agent(&agent_key(&env, 12), &open_policy(&env, &asset));

    let agents = client.list_agents();
    assert_eq!(agents.len(), 2);
    assert!(agents.contains(agent_key(&env, 11)));
    assert!(agents.contains(agent_key(&env, 12)));

    client.remove_agent(&agent_key(&env, 11));
    let agents = client.list_agents();
    assert_eq!(agents.len(), 1);
    assert!(!agents.contains(agent_key(&env, 11)));
    assert!(agents.contains(agent_key(&env, 12)));
}

#[test]
fn re_registering_a_removed_agent_does_not_duplicate_the_index() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 13);

    client.initialize(&owner_key(&env));
    client.add_agent(&agent, &open_policy(&env, &asset));
    client.remove_agent(&agent);
    client.add_agent(&agent, &open_policy(&env, &asset));

    assert_eq!(client.agent_count(), 1);
}

#[test]
fn remove_agent_clears_policy() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 2);

    client.initialize(&owner_key(&env));
    client.add_agent(&agent, &open_policy(&env, &asset));
    client.remove_agent(&agent);

    assert_eq!(client.get_policy(&agent), None);
}

#[test]
fn pause_then_unpause_roundtrips() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 3);

    client.initialize(&owner_key(&env));
    client.add_agent(&agent, &open_policy(&env, &asset));

    client.pause(&agent);
    client.unpause(&agent);

    // No panic and the policy survives the round trip untouched.
    assert_eq!(client.get_policy(&agent).unwrap().per_tx_cap, 100);
}

#[test]
fn update_policy_replaces_budgets() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 4);

    client.initialize(&owner_key(&env));
    client.add_agent(&agent, &open_policy(&env, &asset));

    let mut tightened = open_policy(&env, &asset);
    tightened.per_tx_cap = 10;
    client.update_policy(&agent, &tightened);

    assert_eq!(client.get_policy(&agent).unwrap().per_tx_cap, 10);
}

#[test]
fn rotation_does_not_take_effect_before_its_timelock() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let old_owner = owner_key(&env);
    let new_owner = BytesN::from_array(&env, &[42u8; 32]);

    client.initialize(&old_owner);
    at(&env, 1_000);
    client.rotate_owner(&new_owner);

    // Pending, visible, and not yet in force.
    let pending = client.get_pending_owner().expect("rotation is pending");
    assert_eq!(
        pending.new_owners,
        OwnerSet::single(&env, new_owner.clone())
    );
    assert_eq!(pending.unlock_at, 1_000 + TIMELOCK);
    assert_eq!(
        client.get_owners(),
        OwnerSet::single(&env, old_owner.clone())
    );

    // One second short.
    at(&env, 1_000 + TIMELOCK - 1);
    assert_eq!(
        client.try_finalize_rotate_owner(),
        Err(Ok(Error::RotationNotReady))
    );
    assert_eq!(
        client.get_owners(),
        OwnerSet::single(&env, old_owner.clone())
    );

    // Exactly at the unlock time it goes through.
    at(&env, 1_000 + TIMELOCK);
    client.finalize_rotate_owner();
    assert_eq!(
        client.get_owners(),
        OwnerSet::single(&env, new_owner.clone())
    );
    assert_eq!(client.get_pending_owner(), None);
}

#[test]
fn cancelling_a_rotation_leaves_the_owner_alone() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let old_owner = owner_key(&env);

    client.initialize(&old_owner);
    client.rotate_owner(&BytesN::from_array(&env, &[42u8; 32]));
    client.cancel_rotate_owner();

    assert_eq!(client.get_pending_owner(), None);
    assert_eq!(
        client.get_owners(),
        OwnerSet::single(&env, old_owner.clone())
    );

    // And the cancelled rotation cannot be finalized afterwards.
    at(&env, TIMELOCK * 10);
    assert_eq!(
        client.try_finalize_rotate_owner(),
        Err(Ok(Error::NoPendingRotation))
    );
    assert_eq!(
        client.get_owners(),
        OwnerSet::single(&env, old_owner.clone())
    );
}

#[test]
fn cancelling_with_nothing_pending_is_an_error_not_a_no_op() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    client.initialize(&owner_key(&env));

    assert_eq!(
        client.try_cancel_rotate_owner(),
        Err(Ok(Error::NoPendingRotation))
    );
}

#[test]
fn a_second_rotation_proposal_replaces_the_first_and_restarts_the_clock() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let first = BytesN::from_array(&env, &[1u8; 32]);
    let second = BytesN::from_array(&env, &[2u8; 32]);

    client.initialize(&owner_key(&env));
    at(&env, 100);
    client.rotate_owner(&first);

    at(&env, 200);
    client.rotate_owner(&second);

    let pending = client.get_pending_owner().unwrap();
    assert_eq!(pending.new_owners, OwnerSet::single(&env, second.clone()));
    assert_eq!(pending.unlock_at, 200 + TIMELOCK);

    // The first proposal's deadline no longer buys anything.
    at(&env, 100 + TIMELOCK);
    assert_eq!(
        client.try_finalize_rotate_owner(),
        Err(Ok(Error::RotationNotReady))
    );
}

#[test]
fn the_agent_registry_has_a_ceiling() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);

    client.initialize(&owner_key(&env));
    for seed in 0..32u8 {
        client.add_agent(&agent_key(&env, seed), &open_policy(&env, &asset));
    }
    assert_eq!(client.agent_count(), 32);

    // The index is one instance-storage entry read whole on every
    // registration, so it cannot grow without bound.
    assert_eq!(
        client.try_add_agent(&agent_key(&env, 200), &open_policy(&env, &asset)),
        Err(Ok(Error::TooManyAgents))
    );
}

#[test]
fn replacing_a_policy_replaces_the_accounting_with_it() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 21);

    client.initialize(&owner_key(&env));

    let mut spent = open_policy(&env, &asset);
    spent.budgets.set(
        0,
        Budget {
            spent: 900,
            ..Budget::new(1_000, Window::Daily)
        },
    );
    client.add_agent(&agent, &spent);
    assert_eq!(
        client.get_budget_state(&agent).get(0).unwrap().remaining(),
        100
    );

    // A replacement built with Budget::new resets spend to zero and hands
    // the agent a full window back. This is documented rather than
    // prevented — an owner replacing a policy wholesale may well mean it —
    // but it is the trap in docs/OPERATIONS.md, so it is pinned here.
    client.update_policy(&agent, &open_policy(&env, &asset));
    assert_eq!(
        client.get_budget_state(&agent).get(0).unwrap().remaining(),
        1_000
    );
}

#[test]
fn tightening_a_cap_below_what_was_spent_reads_as_no_headroom() {
    let env = Env::default();
    env.mock_all_auths();
    let client = setup(&env);
    let asset = Address::generate(&env);
    let agent = agent_key(&env, 22);

    client.initialize(&owner_key(&env));

    let mut tightened = open_policy(&env, &asset);
    tightened.budgets.set(
        0,
        Budget {
            spent: 900,
            ..Budget::new(100, Window::Daily)
        },
    );
    client.add_agent(&agent, &tightened);

    // Never negative headroom that a later rollover could hand back.
    assert_eq!(
        client.get_budget_state(&agent).get(0).unwrap().remaining(),
        0
    );
}
