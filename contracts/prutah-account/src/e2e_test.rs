//! One test that proves the wiring, not the rules.
//!
//! `auth_test.rs` drives the authorization rules directly. This file does
//! the thing the README claims: a real Stellar asset contract, a real
//! `transfer` that calls `from.require_auth()` on the account, and a real
//! signed authorization entry carrying an agent's ed25519 signature. If the
//! account is not wired into the protocol's auth path correctly, every rule
//! in `policy` is decoration — so this is the test that says the claim is
//! true, and the one to run first when the SDK is upgraded.

extern crate std;

use crate::{PrutahAccount, PrutahAccountClient, Signature};
use ed25519_dalek::{Signer, SigningKey};
use policy::{Allowlist, Budget, Policy, Window};
use soroban_sdk::{
    testutils::Address as _,
    token,
    xdr::{
        HashIdPreimage, HashIdPreimageSorobanAuthorization, InvokeContractArgs, Limits, ScAddress,
        ScSymbol, ScVal, SorobanAddressCredentials, SorobanAuthorizationEntry,
        SorobanAuthorizedFunction, SorobanAuthorizedInvocation, VecM, WriteXdr,
    },
    Address, Bytes, BytesN, Env, IntoVal, TryFromVal, Val, Vec,
};

const AGENT_SEED: u8 = 5;
const DAILY_CAP: i128 = 1_000;
const PER_TX_CAP: i128 = 400;

fn sc_address(env: &Env, address: &Address) -> ScAddress {
    match ScVal::try_from_val(env, &address.to_val()).unwrap() {
        ScVal::Address(a) => a,
        other => panic!("not an address: {other:?}"),
    }
}

/// Build the authorization entry the host expects for
/// `token.transfer(account, payee, amount)`, signed by `key` as an agent.
///
/// This mirrors what `payer-sdk` has to produce off-chain, which is the
/// other reason to keep the test: it pins the payload an agent signs.
fn signed_entry(
    env: &Env,
    account: &Address,
    token_id: &Address,
    payee: &Address,
    amount: i128,
    key: &SigningKey,
    nonce: i64,
) -> SorobanAuthorizationEntry {
    let expiration = env.ledger().sequence() + 100;

    let invocation = SorobanAuthorizedInvocation {
        function: SorobanAuthorizedFunction::ContractFn(InvokeContractArgs {
            contract_address: sc_address(env, token_id),
            function_name: ScSymbol("transfer".try_into().unwrap()),
            args: <_ as TryInto<VecM<ScVal>>>::try_into(std::vec![
                ScVal::try_from_val(env, &account.to_val()).unwrap(),
                ScVal::try_from_val(env, &payee.to_val()).unwrap(),
                ScVal::try_from_val(env, &IntoVal::<Env, Val>::into_val(&amount, env)).unwrap(),
            ])
            .unwrap(),
        }),
        sub_invocations: VecM::default(),
    };

    // The payload is a hash over the network id, the nonce, the expiry and
    // the invocation — so a signature is bound to one call, on one network,
    // once. Signing anything less would make agent signatures replayable.
    let preimage = HashIdPreimage::SorobanAuthorization(HashIdPreimageSorobanAuthorization {
        network_id: env.ledger().network_id().to_array().into(),
        nonce,
        signature_expiration_ledger: expiration,
        invocation: invocation.clone(),
    });
    let payload = env.crypto().sha256(&Bytes::from_slice(
        env,
        &preimage.to_xdr(Limits::none()).unwrap(),
    ));

    let signature = Signature::Agent(
        BytesN::from_array(env, &key.verifying_key().to_bytes()),
        BytesN::from_array(env, &key.sign(&payload.to_array()).to_bytes()),
    );

    SorobanAuthorizationEntry {
        credentials: soroban_sdk::xdr::SorobanCredentials::Address(SorobanAddressCredentials {
            address: sc_address(env, account),
            nonce,
            signature_expiration_ledger: expiration,
            signature: ScVal::try_from_val(env, &IntoVal::<Env, Val>::into_val(&signature, env))
                .unwrap(),
        }),
        root_invocation: invocation,
    }
}

struct World {
    env: Env,
    account: Address,
    token: Address,
    payee: Address,
    agent: SigningKey,
}

fn setup() -> World {
    let env = Env::default();
    env.mock_all_auths();

    let account = env.register_contract(None, PrutahAccount);
    let agent = SigningKey::from_bytes(&[AGENT_SEED; 32]);
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();

    // Fund the account, so a refused payment is refused by policy rather
    // than by an empty balance.
    token::StellarAssetClient::new(&env, &token).mint(&account, &1_000_000);

    let client = PrutahAccountClient::new(&env, &account);
    client.initialize(&BytesN::from_array(&env, &[1u8; 32]));
    client.add_agent(
        &BytesN::from_array(&env, &agent.verifying_key().to_bytes()),
        &Policy {
            budgets: Vec::from_array(&env, [Budget::new(DAILY_CAP, Window::Daily)]),
            allowlist: Allowlist::Any,
            per_tx_cap: PER_TX_CAP,
            assets: Vec::from_array(&env, [token.clone()]),
            valid_until: None,
            active: true,
        },
    );

    World {
        payee: Address::generate(&env),
        env,
        account,
        token,
        agent,
    }
}

impl World {
    /// Attempt a transfer authorized only by the agent's signature.
    fn pay(&self, amount: i128, nonce: i64) -> Result<(), ()> {
        let entry = signed_entry(
            &self.env,
            &self.account,
            &self.token,
            &self.payee,
            amount,
            &self.agent,
            nonce,
        );
        self.env.set_auths(&[entry]);

        token::TokenClient::new(&self.env, &self.token)
            .try_transfer(&self.account, &self.payee, &amount)
            .map(|_| ())
            .map_err(|_| ())
    }

    fn balance(&self, of: &Address) -> i128 {
        token::TokenClient::new(&self.env, &self.token).balance(of)
    }
}

#[test]
fn an_agent_signature_moves_real_tokens_and_a_policy_breach_does_not() {
    let w = setup();

    // Within policy: the protocol accepts the agent's signature and the
    // tokens actually move.
    assert_eq!(w.pay(PER_TX_CAP, 1), Ok(()));
    assert_eq!(w.balance(&w.payee), PER_TX_CAP);

    // Over the per-transaction cap: refused at the signature. Not by our
    // SDK, not by a server — the transfer does not happen.
    assert_eq!(w.pay(PER_TX_CAP + 1, 2), Err(()));
    assert_eq!(w.balance(&w.payee), PER_TX_CAP);

    // Spending down the daily budget, then past it.
    assert_eq!(w.pay(PER_TX_CAP, 3), Ok(()));
    assert_eq!(w.pay(200, 4), Ok(()));
    assert_eq!(w.balance(&w.payee), DAILY_CAP);

    assert_eq!(w.pay(1, 5), Err(()));
    assert_eq!(
        w.balance(&w.payee),
        DAILY_CAP,
        "the account holds a million; only policy stopped this"
    );
}

#[test]
fn a_revoked_agent_cannot_move_tokens() {
    let w = setup();
    assert_eq!(w.pay(100, 1), Ok(()));

    w.env.mock_all_auths();
    PrutahAccountClient::new(&w.env, &w.account).remove_agent(&BytesN::from_array(
        &w.env,
        &w.agent.verifying_key().to_bytes(),
    ));

    assert_eq!(w.pay(100, 2), Err(()));
    assert_eq!(w.balance(&w.payee), 100);
}
