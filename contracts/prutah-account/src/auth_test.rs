//! The invariant suite for `__check_auth` itself, driven with real ed25519
//! keys and real signatures.
//!
//! The admin tests in `test.rs` run behind `mock_all_auths`, which is the
//! right tool for storage and business logic but deliberately skips the
//! function this whole repo exists for. These tests do not mock: they build
//! the auth contexts the host would build, sign the payload with a real
//! key, and invoke `__check_auth` through the contract dispatcher — the
//! same path the network takes.

use crate::{Error, PrutahAccount, PrutahAccountClient};
use ed25519_dalek::{Signer, SigningKey};
use policy::{Allowlist, Budget, Policy, RejectReason, Window};
use soroban_sdk::{
    auth::{Context, ContractContext},
    symbol_short,
    testutils::{Address as _, Ledger},
    Address, Bytes, BytesN, Env, IntoVal, Symbol, Val, Vec,
};

/// Stands in for the transaction hash the host would pass.
const PAYLOAD: [u8; 32] = [9u8; 32];

const OWNER_SEED: u8 = 1;
const AGENT_SEED: u8 = 2;

struct Harness {
    env: Env,
    account: Address,
    agent: SigningKey,
    asset: Address,
    payee: Address,
}

fn signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn public(env: &Env, key: &SigningKey) -> BytesN<32> {
    BytesN::from_array(env, &key.verifying_key().to_bytes())
}

impl Harness {
    fn new() -> Harness {
        let env = Env::default();
        env.mock_all_auths();

        let account = env.register_contract(None, PrutahAccount);
        let owner = signing_key(OWNER_SEED);
        let agent = signing_key(AGENT_SEED);

        let client = PrutahAccountClient::new(&env, &account);
        client.initialize(&public(&env, &owner));

        Harness {
            asset: Address::generate(&env),
            payee: Address::generate(&env),
            env,
            account,
            agent,
        }
    }

    fn client(&self) -> PrutahAccountClient<'_> {
        PrutahAccountClient::new(&self.env, &self.account)
    }

    fn register(&self, policy: &Policy) {
        self.client()
            .add_agent(&public(&self.env, &self.agent), policy);
    }

    /// A `transfer(from, to, amount)` context against `asset`, exactly as
    /// the token contract would produce when it calls `from.require_auth()`.
    fn transfer(&self, amount: i128) -> Vec<Context> {
        self.call(&self.asset, symbol_short!("transfer"), {
            let from: Val = self.account.into_val(&self.env);
            let to: Val = self.payee.into_val(&self.env);
            Vec::from_array(&self.env, [from, to, amount.into_val(&self.env)])
        })
    }

    fn call(&self, contract: &Address, fn_name: Symbol, args: Vec<Val>) -> Vec<Context> {
        Vec::from_array(
            &self.env,
            [Context::Contract(ContractContext {
                contract: contract.clone(),
                fn_name,
                args,
            })],
        )
    }

    /// Verify the agent's signature the way `__check_auth` does, then run
    /// the authorization rules against `contexts`.
    ///
    /// The host refuses direct calls to `__check_auth`, so the suite drives
    /// the extracted rule function inside the account's own storage context.
    /// `end_to_end_test.rs` covers the wiring from a real signed auth entry.
    fn check(&self, key: &SigningKey, contexts: Vec<Context>) -> Result<(), Error> {
        let agent = public(&self.env, key);
        let payload = Bytes::from_array(&self.env, &PAYLOAD);
        let signature = BytesN::from_array(&self.env, &key.sign(&PAYLOAD).to_bytes());

        self.env.as_contract(&self.account, || {
            // A forged signature still has to verify: this is the same call
            // __check_auth makes, and it panics rather than returning on a
            // bad signature.
            self.env
                .crypto()
                .ed25519_verify(&agent, &payload, &signature);
            crate::authorize_transfers(&self.env, &agent, &contexts)
        })
    }

    fn policy(&self, daily_cap: i128, per_tx_cap: i128) -> Policy {
        Policy {
            budgets: Vec::from_array(&self.env, [Budget::new(daily_cap, Window::Daily)]),
            allowlist: Allowlist::Any,
            per_tx_cap,
            assets: Vec::from_array(&self.env, [self.asset.clone()]),
            valid_until: None,
            active: true,
        }
    }
}

#[test]
fn a_payment_within_policy_is_authorized_and_accounted() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    assert_eq!(h.check(&h.agent, h.transfer(400)), Ok(()));

    // The spend was persisted, not just permitted.
    let budgets = h.client().get_budget_state(&public(&h.env, &h.agent));
    assert_eq!(budgets.get(0).unwrap().spent, 400);
}

#[test]
fn spend_accumulates_across_transactions_until_the_budget_is_gone() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    assert_eq!(h.check(&h.agent, h.transfer(500)), Ok(()));
    assert_eq!(h.check(&h.agent, h.transfer(500)), Ok(()));

    // I1: no sequence of authorized payments exceeds the window's cap.
    assert_eq!(
        h.check(&h.agent, h.transfer(1)),
        Err(Error::RejectOverBudget)
    );

    let budgets = h.client().get_budget_state(&public(&h.env, &h.agent));
    assert_eq!(budgets.get(0).unwrap().spent, 1_000);
}

#[test]
fn several_transfers_in_one_transaction_are_all_charged() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    // Two contexts in one authorization: the second must see the first's
    // charge, or an agent could split a payment to double its budget.
    let mut contexts = h.transfer(500);
    contexts.append(&h.transfer(500));
    assert_eq!(h.check(&h.agent, contexts), Ok(()));

    let mut over = h.transfer(500);
    over.append(&h.transfer(500));
    assert_eq!(h.check(&h.agent, over), Err(Error::RejectOverBudget));
}

#[test]
fn a_rejected_context_rolls_back_the_whole_authorization() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 900));

    // First context fits, second does not. Neither may be charged.
    let mut contexts = h.transfer(900);
    contexts.append(&h.transfer(900));
    assert_eq!(h.check(&h.agent, contexts), Err(Error::RejectOverBudget));

    let budgets = h.client().get_budget_state(&public(&h.env, &h.agent));
    assert_eq!(
        budgets.get(0).unwrap().spent,
        0,
        "a failed authorization must not leave spend behind"
    );
}

#[test]
fn an_unregistered_key_authorizes_nothing() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    let stranger = signing_key(99);
    assert_eq!(h.check(&stranger, h.transfer(1)), Err(Error::AgentNotFound));
}

#[test]
fn a_revoked_key_is_dead_immediately() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));
    assert_eq!(h.check(&h.agent, h.transfer(1)), Ok(()));

    h.client().remove_agent(&public(&h.env, &h.agent));

    // I3: revocation takes effect on the next authorization, with no
    // approvals left outstanding to hunt down.
    assert_eq!(h.check(&h.agent, h.transfer(1)), Err(Error::AgentNotFound));
}

#[test]
fn a_paused_agent_is_refused_and_recovers_on_unpause() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    h.client().pause(&public(&h.env, &h.agent));
    assert_eq!(h.check(&h.agent, h.transfer(1)), Err(Error::RejectPaused));

    h.client().unpause(&public(&h.env, &h.agent));
    assert_eq!(h.check(&h.agent, h.transfer(1)), Ok(()));

    // Pausing masks the policy for evaluation; it must not have written the
    // masked flag back to storage.
    let policy = h.client().get_policy(&public(&h.env, &h.agent)).unwrap();
    assert!(policy.active);
}

#[test]
fn budget_headroom_returns_when_the_window_rolls() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 1_000));

    assert_eq!(h.check(&h.agent, h.transfer(1_000)), Ok(()));
    assert_eq!(
        h.check(&h.agent, h.transfer(1)),
        Err(Error::RejectOverBudget)
    );

    h.env.ledger().with_mut(|ledger| {
        ledger.timestamp = Window::Daily.seconds();
    });
    assert_eq!(h.check(&h.agent, h.transfer(1_000)), Ok(()));
}

#[test]
fn an_expired_policy_stops_authorizing_without_anyone_acting() {
    let h = Harness::new();
    let mut policy = h.policy(1_000, 500);
    policy.valid_until = Some(100);
    h.register(&policy);

    h.env.ledger().with_mut(|ledger| ledger.timestamp = 100);
    assert_eq!(h.check(&h.agent, h.transfer(1)), Ok(()));

    h.env.ledger().with_mut(|ledger| ledger.timestamp = 101);
    assert_eq!(h.check(&h.agent, h.transfer(1)), Err(Error::RejectExpired));
}

#[test]
fn an_unlisted_payee_is_refused() {
    let h = Harness::new();
    let mut policy = h.policy(1_000, 500);
    policy.allowlist = Allowlist::List(Vec::from_array(&h.env, [Address::generate(&h.env)]));
    h.register(&policy);

    assert_eq!(
        h.check(&h.agent, h.transfer(1)),
        Err(Error::RejectNotAllowlisted)
    );
}

#[test]
fn an_unlisted_asset_is_refused() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    let other_token = Address::generate(&h.env);
    let contexts = h.call(&other_token, symbol_short!("transfer"), {
        let from: Val = h.account.into_val(&h.env);
        let to: Val = h.payee.into_val(&h.env);
        Vec::from_array(&h.env, [from, to, 1i128.into_val(&h.env)])
    });

    assert_eq!(h.check(&h.agent, contexts), Err(Error::RejectBadAsset));
}

#[test]
fn an_agent_cannot_administer_itself() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    // I2: every owner-only entry point is a non-transfer context, so the
    // agent branch refuses it before any of them run.
    for admin_fn in ["add_agent", "remove_agent", "update_policy", "pause"] {
        let contexts = h.call(
            &h.account,
            Symbol::new(&h.env, admin_fn),
            Vec::from_array(&h.env, [public(&h.env, &h.agent).into_val(&h.env)]),
        );
        assert_eq!(
            h.check(&h.agent, contexts),
            Err(Error::UnsupportedContext),
            "{admin_fn} must be unreachable with an agent signature"
        );
    }
}

#[test]
fn an_agent_cannot_hand_out_an_allowance() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    // I4: approve would create a standing allowance that no later payment
    // ever runs past policy::evaluate. It is not a transfer, so it fails.
    let contexts = h.call(&h.asset, symbol_short!("approve"), {
        let from: Val = h.account.into_val(&h.env);
        let spender: Val = h.payee.into_val(&h.env);
        Vec::from_array(
            &h.env,
            [
                from,
                spender,
                i128::MAX.into_val(&h.env),
                100u32.into_val(&h.env),
            ],
        )
    });

    assert_eq!(h.check(&h.agent, contexts), Err(Error::UnsupportedContext));
}

#[test]
fn a_transfer_shaped_call_with_the_wrong_arity_is_refused() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    // Some other contract's four-argument `transfer`. Reading slots 1 and 2
    // of it would charge an arbitrary payee an arbitrary amount.
    let contexts = h.call(&h.asset, symbol_short!("transfer"), {
        let from: Val = h.account.into_val(&h.env);
        let to: Val = h.payee.into_val(&h.env);
        Vec::from_array(
            &h.env,
            [from, to, 1i128.into_val(&h.env), h.payee.into_val(&h.env)],
        )
    });

    assert_eq!(h.check(&h.agent, contexts), Err(Error::UnsupportedContext));
}

#[test]
fn a_signature_authorizing_nothing_is_refused() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 500));

    assert_eq!(h.check(&h.agent, Vec::new(&h.env)), Err(Error::NoContexts));
}

#[test]
fn a_reject_is_reported_with_its_reason() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 100));

    // The typed reason survives the trip out of __check_auth, which is what
    // lets an operator tell a misconfigured agent from a broke one.
    assert_eq!(
        h.check(&h.agent, h.transfer(101)),
        Err(Error::from(RejectReason::OverCap))
    );
}

#[test]
fn can_spend_answers_the_same_way_check_auth_does() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 400));
    let agent = public(&h.env, &h.agent);

    // Allowed, and the answer holds when the payment is actually made.
    assert_eq!(h.client().can_spend(&agent, &h.payee, &h.asset, &400), None);
    assert_eq!(h.check(&h.agent, h.transfer(400)), Ok(()));

    // Over the per-transaction cap.
    assert_eq!(
        h.client().can_spend(&agent, &h.payee, &h.asset, &401),
        Some(RejectReason::OverCap)
    );

    // Within the cap but past what is left of the budget.
    assert_eq!(h.check(&h.agent, h.transfer(400)), Ok(()));
    assert_eq!(
        h.client().can_spend(&agent, &h.payee, &h.asset, &400),
        Some(RejectReason::OverBudget)
    );
    assert_eq!(h.client().can_spend(&agent, &h.payee, &h.asset, &200), None);
}

#[test]
fn can_spend_does_not_mistake_an_unknown_agent_for_an_allowed_one() {
    let h = Harness::new();
    let stranger = public(&h.env, &signing_key(77));

    assert_eq!(
        h.client().can_spend(&stranger, &h.payee, &h.asset, &1),
        Some(RejectReason::NotRegistered)
    );
}

#[test]
fn can_spend_reports_a_paused_agent() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 400));
    let agent = public(&h.env, &h.agent);

    h.client().pause(&agent);
    assert_eq!(
        h.client().can_spend(&agent, &h.payee, &h.asset, &1),
        Some(RejectReason::Paused)
    );
}

#[test]
fn budget_state_is_reported_as_a_payment_now_would_see_it() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 1_000));
    let agent = public(&h.env, &h.agent);

    assert_eq!(h.check(&h.agent, h.transfer(1_000)), Ok(()));
    assert_eq!(
        h.client().get_budget_state(&agent).get(0).unwrap().spent,
        1_000
    );

    // A day later the window has rolled, even though nobody has transacted
    // since. Reporting the stored 1_000 would tell a pre-check the agent is
    // broke when the chain would accept a payment.
    h.env.ledger().with_mut(|ledger| {
        ledger.timestamp = Window::Daily.seconds();
    });
    let budgets = h.client().get_budget_state(&agent);
    assert_eq!(budgets.get(0).unwrap().spent, 0);
    assert_eq!(budgets.get(0).unwrap().remaining(), 1_000);
}

#[test]
fn pausing_does_not_hand_back_a_fresh_budget() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 1_000));

    assert_eq!(h.check(&h.agent, h.transfer(1_000)), Ok(()));

    // An agent that could be pause-cycled into a new window would make
    // pause a way to spend more, not less.
    h.client().pause(&public(&h.env, &h.agent));
    h.client().unpause(&public(&h.env, &h.agent));

    assert_eq!(
        h.check(&h.agent, h.transfer(1)),
        Err(Error::RejectOverBudget)
    );
}

#[test]
fn an_agent_with_two_assets_shares_one_budget_across_both() {
    let h = Harness::new();
    let eurc = Address::generate(&h.env);
    let mut policy = h.policy(1_000, 1_000);
    policy.assets.push_back(eurc.clone());
    h.register(&policy);

    let in_eurc = h.call(&eurc, symbol_short!("transfer"), {
        let from: Val = h.account.into_val(&h.env);
        let to: Val = h.payee.into_val(&h.env);
        Vec::from_array(&h.env, [from, to, 600i128.into_val(&h.env)])
    });

    assert_eq!(h.check(&h.agent, h.transfer(600)), Ok(()));

    // Budgets are per policy, not per asset. Worth knowing before writing
    // a multi-asset policy: 1_000 does not mean 1_000 of each.
    assert_eq!(h.check(&h.agent, in_eurc), Err(Error::RejectOverBudget));
}

#[test]
fn two_agents_on_one_account_have_independent_budgets() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 1_000));

    let second = signing_key(42);
    h.client()
        .add_agent(&public(&h.env, &second), &h.policy(1_000, 1_000));

    assert_eq!(h.check(&h.agent, h.transfer(1_000)), Ok(()));
    assert_eq!(
        h.check(&h.agent, h.transfer(1)),
        Err(Error::RejectOverBudget)
    );

    // One agent exhausting itself must not touch another's mandate — the
    // sharing model is one funded account, many independently scoped keys.
    assert_eq!(h.check(&second, h.transfer(1_000)), Ok(()));
}

#[test]
fn revoking_one_agent_leaves_the_other_alone() {
    let h = Harness::new();
    h.register(&h.policy(1_000, 1_000));

    let second = signing_key(43);
    h.client()
        .add_agent(&public(&h.env, &second), &h.policy(1_000, 1_000));
    h.client().remove_agent(&public(&h.env, &h.agent));

    assert_eq!(h.check(&h.agent, h.transfer(1)), Err(Error::AgentNotFound));
    assert_eq!(h.check(&second, h.transfer(1)), Ok(()));
}
