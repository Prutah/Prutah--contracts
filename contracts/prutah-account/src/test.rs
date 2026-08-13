//! Exercises the owner-facing admin API through storage and business logic.
//! `__check_auth` itself is signature-gated by the network and is better
//! covered by an integration test with real ed25519 keys (see
//! `scripts/deploy-testnet.sh` and the CONTRIBUTING.md walkthrough) — these
//! tests use `mock_all_auths` to isolate everything behind `require_auth`.

use crate::{Error, PrutahAccount, PrutahAccountClient};
use policy::{Allowlist, Budget, Policy, Window};
use soroban_sdk::{testutils::Address as _, Address, BytesN, Env, Vec};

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
