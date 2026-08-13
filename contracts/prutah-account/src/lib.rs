#![no_std]
// The workspace denies unwrap, expect, panic and loose arithmetic because
// each is a way to write a silent wrong answer in budget accounting. In
// tests every one of them is the point: a panic *is* the assertion.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation
    )
)]

//! `prutah_account` — the custom Soroban account contract.
//!
//! This is the enforcement point of the whole suite: `__check_auth` is the
//! function the Stellar network calls to decide whether a signature
//! authorizes a transaction. For owner signatures that's a plain ed25519
//! check. For agent signatures, every `Context` in the transaction is
//! matched against a token `transfer` call and run through
//! `policy::evaluate` — any context that isn't an allowed transfer, or a
//! transfer that fails policy, fails the whole authorization. Deny by
//! default is enforced here, not just documented.

use policy::{Policy, PolicyError, RejectReason};
use soroban_sdk::{
    auth::{Context, CustomAccountInterface},
    contract, contracterror, contractimpl, contracttype,
    crypto::Hash,
    symbol_short, Address, Bytes, BytesN, Env, TryFromVal, Vec,
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    AgentNotFound = 4,
    AgentAlreadyExists = 5,
    UnsupportedContext = 6,
    RotationNotReady = 7,
    TooManyAgents = 8,
    NoPendingRotation = 9,
    NoContexts = 17,
    // 30-series: the owner set, and meeting its threshold.
    OwnerSetEmpty = 30,
    TooManyOwners = 31,
    ThresholdTooLow = 32,
    ThresholdUnreachable = 33,
    DuplicateOwnerKey = 34,
    UnknownOwnerKey = 35,
    DuplicateOwnerSignature = 36,
    ThresholdNotMet = 37,
    RejectOverBudget = 10,
    RejectNotAllowlisted = 11,
    RejectOverCap = 12,
    RejectExpired = 13,
    RejectPaused = 14,
    RejectBadAsset = 15,
    RejectInvalidAmount = 16,
    // 20-series: the policy the owner supplied is malformed. Distinct codes
    // because "your policy was refused" is useless without saying which
    // field is wrong.
    PolicyNegativePerTxCap = 20,
    PolicyNegativeBudgetCap = 21,
    PolicyNegativeSpend = 22,
    PolicyTooManyBudgets = 23,
    PolicyTooManyPayees = 24,
    PolicyTooManyAssets = 25,
    PolicyAlreadyExpired = 26,
}

impl From<PolicyError> for Error {
    fn from(error: PolicyError) -> Self {
        match error {
            PolicyError::NegativePerTxCap => Error::PolicyNegativePerTxCap,
            PolicyError::NegativeBudgetCap => Error::PolicyNegativeBudgetCap,
            PolicyError::NegativeSpend => Error::PolicyNegativeSpend,
            PolicyError::TooManyBudgets => Error::PolicyTooManyBudgets,
            PolicyError::TooManyPayees => Error::PolicyTooManyPayees,
            PolicyError::TooManyAssets => Error::PolicyTooManyAssets,
            PolicyError::AlreadyExpired => Error::PolicyAlreadyExpired,
        }
    }
}

impl From<RejectReason> for Error {
    fn from(reason: RejectReason) -> Self {
        match reason {
            RejectReason::OverBudget => Error::RejectOverBudget,
            RejectReason::NotAllowlisted => Error::RejectNotAllowlisted,
            RejectReason::OverCap => Error::RejectOverCap,
            RejectReason::Expired => Error::RejectExpired,
            RejectReason::Paused => Error::RejectPaused,
            RejectReason::BadAsset => Error::RejectBadAsset,
            RejectReason::InvalidAmount => Error::RejectInvalidAmount,
            RejectReason::NotRegistered => Error::AgentNotFound,
        }
    }
}

/// Owner rotation is timelocked so a compromised owner key can't be
/// replaced faster than the legitimate owner can notice and react.
const ROTATION_TIMELOCK_SECONDS: u64 = 48 * 60 * 60;

/// Ledgers close roughly every five seconds.
const DAY_IN_LEDGERS: u32 = 17_280;

/// How far ahead the account's own instance entry is kept alive, and how
/// close to expiry it has to get before a write bothers extending it.
const INSTANCE_TTL: u32 = 90 * DAY_IN_LEDGERS;
const INSTANCE_TTL_THRESHOLD: u32 = INSTANCE_TTL - 30 * DAY_IN_LEDGERS;

/// Same, for a single agent's state.
///
/// Letting an agent entry lapse fails closed — the lookup misses and the
/// signature is refused — so this is an availability control, not a
/// security one. It still matters: an agent whose entry expired mid-run
/// looks exactly like an agent that was revoked, and the operator has no
/// way to tell those apart from the failure alone.
const AGENT_TTL: u32 = 90 * DAY_IN_LEDGERS;
const AGENT_TTL_THRESHOLD: u32 = AGENT_TTL - 30 * DAY_IN_LEDGERS;

/// Most agents one account may carry.
///
/// The registry is a single instance-storage entry read on every
/// registration, so it has to stay small. Accounts needing more than this
/// should be separate accounts — which is also better blast-radius
/// hygiene than one account funding fifty agents.
const MAX_AGENTS: u32 = 32;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentState {
    pub policy: Policy,
    pub paused: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingOwner {
    pub new_owners: OwnerSet,
    pub unlock_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Owner,
    PendingOwner,
    /// The registry of agent keys. Agent *state* lives under
    /// `Agent(key)`; this is only the index, so an operator can enumerate
    /// what they have registered without knowing the keys in advance.
    Agents,
    Agent(BytesN<32>),
}

/// One owner's contribution to an administrative signature.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnerSignature {
    pub key: BytesN<32>,
    pub signature: BytesN<64>,
}

/// The signature payload `__check_auth` receives: which key class signed,
/// and its raw ed25519 signature over the transaction hash.
///
/// The owner variant carries a list because an owner set can require
/// several signatures. A single-key account sends a list of one.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Signature {
    Owner(Vec<OwnerSignature>),
    Agent(BytesN<32>, BytesN<64>),
}

#[contract]
#[derive(Debug)]
pub struct PrutahAccount;

#[contractimpl]
impl PrutahAccount {
    /// Sets the account's first owner. Callable exactly once, by anyone —
    /// the deployer races nobody in practice, because a deploy and its
    /// initialize go out in the same transaction.
    pub fn initialize(env: Env, owner: BytesN<32>) -> Result<(), Error> {
        let owners = OwnerSet::single(&env, owner);
        Self::initialize_multisig(env, owners.keys, owners.threshold)
    }

    /// Sets the account's owner set. Callable exactly once.
    ///
    /// `threshold` of `keys.len()` is unanimity; 1 is any-of. Neither is
    /// recommended above about five keys — every signature is verified
    /// inside `__check_auth` on every administrative call.
    pub fn initialize_multisig(
        env: Env,
        keys: Vec<BytesN<32>>,
        threshold: u32,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Owner) {
            return Err(Error::AlreadyInitialized);
        }
        let owners = OwnerSet { keys, threshold };
        owners.validate()?;
        env.storage().instance().set(&DataKey::Owner, &owners);
        events::initialized(&env, &owners.keys, owners.threshold);
        Ok(())
    }

    /// The keys with full authority over this account, and how many of them
    /// have to sign.
    pub fn get_owners(env: Env) -> Result<OwnerSet, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Owner)
            .ok_or(Error::NotInitialized)
    }

    /// The rotation waiting out its timelock, if any.
    ///
    /// Public so an operator — or an alerting rule — can see a pending
    /// rotation without watching the event stream from genesis.
    pub fn get_pending_owner(env: Env) -> Option<PendingOwner> {
        env.storage().instance().get(&DataKey::PendingOwner)
    }

    /// Registers an agent key with its policy. Owner-only.
    pub fn add_agent(env: Env, agent: BytesN<32>, policy: Policy) -> Result<(), Error> {
        Self::require_owner(&env)?;
        policy.validate(env.ledger().timestamp())?;
        let key = DataKey::Agent(agent.clone());
        if env.storage().persistent().has(&key) {
            return Err(Error::AgentAlreadyExists);
        }
        let mut agents = Self::agent_index(&env);
        if agents.len() >= MAX_AGENTS {
            return Err(Error::TooManyAgents);
        }
        agents.push_back(agent.clone());

        env.storage().persistent().set(
            &key,
            &AgentState {
                policy,
                paused: false,
            },
        );
        env.storage().instance().set(&DataKey::Agents, &agents);
        Self::extend_agent_ttl(&env, &key);
        Self::extend_instance_ttl(&env);
        events::agent_added(&env, &agent);
        Ok(())
    }

    /// Instant revocation — the key is dead on the next ledger. Owner-only.
    pub fn remove_agent(env: Env, agent: BytesN<32>) -> Result<(), Error> {
        Self::require_owner(&env)?;
        let key = DataKey::Agent(agent.clone());
        if !env.storage().persistent().has(&key) {
            return Err(Error::AgentNotFound);
        }
        env.storage().persistent().remove(&key);

        let agents = Self::agent_index(&env);
        if let Some(at) = agents.first_index_of(agent.clone()) {
            let mut agents = agents;
            agents.remove(at);
            env.storage().instance().set(&DataKey::Agents, &agents);
        }

        events::agent_removed(&env, &agent);
        Ok(())
    }

    /// Replaces an agent's policy. Tightening applies immediately — there
    /// is no delay mechanism here for an attacker to race. Owner-only.
    pub fn update_policy(env: Env, agent: BytesN<32>, policy: Policy) -> Result<(), Error> {
        Self::require_owner(&env)?;
        policy.validate(env.ledger().timestamp())?;
        let key = DataKey::Agent(agent.clone());
        let mut state: AgentState = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::AgentNotFound)?;
        let old_hash = env.crypto().sha256(&state.policy.fingerprint(&env));
        state.policy = policy;
        let new_hash = env.crypto().sha256(&state.policy.fingerprint(&env));
        env.storage().persistent().set(&key, &state);
        Self::extend_agent_ttl(&env, &key);
        Self::extend_instance_ttl(&env);
        events::policy_updated(&env, &agent, &old_hash.into(), &new_hash.into());
        Ok(())
    }

    /// Emergency stop without deleting policy state. Owner-only.
    pub fn pause(env: Env, agent: BytesN<32>) -> Result<(), Error> {
        Self::set_paused(env, agent, true)
    }

    /// Lifts an emergency stop. Owner-only.
    pub fn unpause(env: Env, agent: BytesN<32>) -> Result<(), Error> {
        Self::set_paused(env, agent, false)
    }

    fn set_paused(env: Env, agent: BytesN<32>, paused: bool) -> Result<(), Error> {
        Self::require_owner(&env)?;
        let key = DataKey::Agent(agent.clone());
        let mut state: AgentState = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::AgentNotFound)?;
        state.paused = paused;
        env.storage().persistent().set(&key, &state);
        Self::extend_agent_ttl(&env, &key);
        Self::extend_instance_ttl(&env);
        if paused {
            events::paused(&env, &agent);
        } else {
            events::unpaused(&env, &agent);
        }
        Ok(())
    }

    /// Begins owner rotation. Takes effect after the timelock via
    /// `finalize_rotate_owner` — governance-style delay so a compromised
    /// owner key can't be swapped out before anyone notices.
    pub fn rotate_owner(env: Env, new_owner: BytesN<32>) -> Result<(), Error> {
        let owners = OwnerSet::single(&env, new_owner);
        Self::rotate_owners(env, owners.keys, owners.threshold)
    }

    /// Begins rotation to a whole new owner set — including changing the
    /// threshold of the existing keys. Owner-only, timelocked.
    pub fn rotate_owners(env: Env, keys: Vec<BytesN<32>>, threshold: u32) -> Result<(), Error> {
        Self::require_owner(&env)?;
        let new_owners = OwnerSet { keys, threshold };
        new_owners.validate()?;

        let unlock_at = env
            .ledger()
            .timestamp()
            .saturating_add(ROTATION_TIMELOCK_SECONDS);
        env.storage().instance().set(
            &DataKey::PendingOwner,
            &PendingOwner {
                new_owners: new_owners.clone(),
                unlock_at,
            },
        );
        Self::extend_instance_ttl(&env);
        events::rotation_started(&env, &new_owners.keys, new_owners.threshold, unlock_at);
        Ok(())
    }

    /// Withdraws a pending rotation. Owner-only.
    ///
    /// This is what the timelock is *for*. Seeing a `rotation_started` you
    /// did not initiate means the owner key is compromised; cancelling buys
    /// no safety on its own, since the attacker can propose again, but it
    /// holds the account still while you move funds out or rotate to a key
    /// they do not have.
    pub fn cancel_rotate_owner(env: Env) -> Result<(), Error> {
        Self::require_owner(&env)?;
        let pending: PendingOwner = env
            .storage()
            .instance()
            .get(&DataKey::PendingOwner)
            .ok_or(Error::NoPendingRotation)?;
        env.storage().instance().remove(&DataKey::PendingOwner);
        Self::extend_instance_ttl(&env);
        events::rotation_cancelled(&env, &pending.new_owners.keys);
        Ok(())
    }

    /// Completes a rotation whose timelock has elapsed.
    ///
    /// Deliberately callable by anyone: the rotation was already authorized
    /// by the owner and has served its delay, so gating this on a signature
    /// would only add a way for the handover to get stuck.
    pub fn finalize_rotate_owner(env: Env) -> Result<(), Error> {
        let pending: PendingOwner = env
            .storage()
            .instance()
            .get(&DataKey::PendingOwner)
            .ok_or(Error::NoPendingRotation)?;
        if env.ledger().timestamp() < pending.unlock_at {
            return Err(Error::RotationNotReady);
        }
        let old_owners: OwnerSet = env
            .storage()
            .instance()
            .get(&DataKey::Owner)
            .ok_or(Error::NotInitialized)?;
        env.storage()
            .instance()
            .set(&DataKey::Owner, &pending.new_owners);
        env.storage().instance().remove(&DataKey::PendingOwner);
        Self::extend_instance_ttl(&env);
        events::owner_rotated(&env, &old_owners.keys, &pending.new_owners.keys);
        Ok(())
    }

    /// Every agent key registered on this account.
    pub fn list_agents(env: Env) -> Vec<BytesN<32>> {
        Self::agent_index(&env)
    }

    /// How many agents are registered.
    pub fn agent_count(env: Env) -> u32 {
        Self::agent_index(&env).len()
    }

    /// Push the account's instance entry further from expiry.
    ///
    /// Called on every state-changing entry point rather than on reads, so
    /// an account in active use never lapses, and one nobody is using does
    /// not cost rent forever.
    fn extend_instance_ttl(env: &Env) {
        env.storage()
            .instance()
            .extend_ttl(INSTANCE_TTL_THRESHOLD, INSTANCE_TTL);
    }

    /// Same, for one agent's state entry.
    fn extend_agent_ttl(env: &Env, key: &DataKey) {
        env.storage()
            .persistent()
            .extend_ttl(key, AGENT_TTL_THRESHOLD, AGENT_TTL);
    }

    fn agent_index(env: &Env) -> Vec<BytesN<32>> {
        env.storage()
            .instance()
            .get(&DataKey::Agents)
            .unwrap_or_else(|| Vec::new(env))
    }

    pub fn get_policy(env: Env, agent: BytesN<32>) -> Option<Policy> {
        env.storage()
            .persistent()
            .get::<_, AgentState>(&DataKey::Agent(agent))
            .map(|state| state.policy)
    }

    /// Budget headroom as a payment right now would see it.
    ///
    /// Windows are rolled to the current ledger time before returning, so a
    /// caller pre-checking off-chain gets the same numbers `__check_auth`
    /// would use. Returning the stored budgets instead would report a full
    /// window as exhausted for as long as nobody had transacted since it
    /// rolled — the pre-check would refuse payments the chain would accept.
    pub fn get_budget_state(env: Env, agent: BytesN<32>) -> Vec<policy::Budget> {
        let now = env.ledger().timestamp();
        let stored = env
            .storage()
            .persistent()
            .get::<_, AgentState>(&DataKey::Agent(agent))
            .map(|state| state.policy.budgets)
            .unwrap_or(Vec::new(&env));

        let mut rolled = Vec::new(&env);
        for budget in stored.iter() {
            rolled.push_back(budget.rolled(now));
        }
        rolled
    }

    /// Ask whether a payment would be authorized, without making it.
    ///
    /// `None` means it would go through; `Some(reason)` is the rule that
    /// would refuse it. This is the pre-check `payer-sdk` should run before
    /// building a transaction — failing here costs nothing, while learning
    /// the same thing from `__check_auth` costs a failed transaction's fee
    /// and, for an x402 call, a wasted round trip to the API.
    ///
    /// It reads the same policy through the same evaluator, so its answer
    /// matches enforcement at the moment it is asked. It is still a
    /// forecast: budgets move, windows roll, and an owner can tighten a
    /// policy between this call and the payment.
    pub fn can_spend(
        env: Env,
        agent: BytesN<32>,
        payee: Address,
        asset: Address,
        amount: i128,
    ) -> Option<RejectReason> {
        let state: AgentState = match env.storage().persistent().get(&DataKey::Agent(agent)) {
            Some(state) => state,
            None => return Some(RejectReason::NotRegistered),
        };

        let mut effective = state.policy;
        effective.active = effective.active && !state.paused;

        policy::evaluate(
            &env,
            &effective,
            env.ledger().timestamp(),
            &payee,
            &asset,
            amount,
        )
        .err()
    }

    /// Requires the account's own `__check_auth` to have accepted this
    /// invocation under `Signature::Owner` — agent signatures fail here
    /// because every admin function is a non-transfer context, which the
    /// agent branch of `__check_auth` always rejects.
    fn require_owner(env: &Env) -> Result<(), Error> {
        if !env.storage().instance().has(&DataKey::Owner) {
            return Err(Error::NotInitialized);
        }
        env.current_contract_address().require_auth();
        Ok(())
    }
}

#[contractimpl]
impl CustomAccountInterface for PrutahAccount {
    type Signature = Signature;
    type Error = Error;

    /// The enforcement point. Rejection here is a failed transaction, full
    /// stop — not an application-layer decision that code elsewhere could
    /// route around.
    fn __check_auth(
        env: Env,
        signature_payload: Hash<32>,
        signature: Signature,
        auth_contexts: Vec<Context>,
    ) -> Result<(), Error> {
        let payload = Bytes::from_array(&env, &signature_payload.to_array());
        match signature {
            Signature::Owner(signatures) => verify_owner_signatures(&env, &payload, &signatures),
            Signature::Agent(agent_pubkey, sig) => {
                env.crypto().ed25519_verify(&agent_pubkey, &payload, &sig);
                authorize_transfers(&env, &agent_pubkey, &auth_contexts)
            }
        }
    }
}

/// The agent half of `__check_auth`, with the signature already verified.
///
/// Split out so the invariant suite can drive it directly: the host refuses
/// direct calls to `__check_auth`, and going through a real signed auth
/// entry for every case would test the SDK's auth plumbing rather than
/// these rules. The end-to-end path is covered separately.
fn authorize_transfers(
    env: &Env,
    agent_pubkey: &BytesN<32>,
    auth_contexts: &Vec<Context>,
) -> Result<(), Error> {
    let key = DataKey::Agent(agent_pubkey.clone());
    let mut state: AgentState = env
        .storage()
        .persistent()
        .get(&key)
        .ok_or(Error::AgentNotFound)?;

    // A signature that authorizes nothing is refused rather than trivially
    // accepted. The loop below would return Ok over an empty list, and
    // "this key signed, but for no stated purpose" is not something to wave
    // through at the enforcement point.
    if auth_contexts.is_empty() {
        return Err(Error::NoContexts);
    }

    // Pause is folded into the policy for evaluation rather than
    // short-circuiting above it. Refusing early skipped the reject event, so
    // a paused agent's attempts left no trace — exactly the attempts an
    // operator most wants in the audit trail.
    //
    // Only `budgets` is carried back to `state`; the masked `active` flag
    // must never be persisted, or pausing an agent once would deactivate its
    // policy for good.
    let mut effective = state.policy.clone();
    effective.active = effective.active && !state.paused;

    let now = env.ledger().timestamp();
    for ctx in auth_contexts.iter() {
        let (payee, asset, amount) =
            extract_transfer(env, &ctx).ok_or(Error::UnsupportedContext)?;

        match policy::evaluate(env, &effective, now, &payee, &asset, amount) {
            Ok(rolled) => {
                effective.budgets = rolled;
                events::spend(
                    env,
                    agent_pubkey,
                    &payee,
                    &asset,
                    amount,
                    &effective.budgets,
                );
            }
            Err(reason) => {
                events::reject(env, agent_pubkey, &payee, &asset, amount, reason);
                return Err(reason.into());
            }
        }
    }

    state.policy.budgets = effective.budgets;
    env.storage().persistent().set(&key, &state);
    // A spending agent keeps its own entry alive. Without this a busy agent
    // could still lapse, and a lapsed entry is indistinguishable from a
    // revoked one.
    env.storage()
        .persistent()
        .extend_ttl(&key, AGENT_TTL_THRESHOLD, AGENT_TTL);
    Ok(())
}

/// Verify that enough distinct owner keys signed `payload`.
///
/// Two properties do the work here. Every signing key must be in the owner
/// set, so an unknown key cannot pad the count. And no key may appear
/// twice: without that check one owner could satisfy a threshold of two by
/// signing the same payload twice, which turns every multisig account back
/// into a single-key account without anyone noticing.
///
/// A bad signature panics out of `ed25519_verify` rather than returning,
/// which is the SDK's behaviour and is the right one — a forged signature
/// is not a policy decision to report on.
fn verify_owner_signatures(
    env: &Env,
    payload: &Bytes,
    signatures: &Vec<OwnerSignature>,
) -> Result<(), Error> {
    let owners: OwnerSet = env
        .storage()
        .instance()
        .get(&DataKey::Owner)
        .ok_or(Error::NotInitialized)?;

    let mut seen: Vec<BytesN<32>> = Vec::new(env);
    for signed in signatures.iter() {
        if !owners.contains(&signed.key) {
            return Err(Error::UnknownOwnerKey);
        }
        if seen.contains(&signed.key) {
            return Err(Error::DuplicateOwnerSignature);
        }
        env.crypto()
            .ed25519_verify(&signed.key, payload, &signed.signature);
        seen.push_back(signed.key);
    }

    if seen.len() < owners.threshold {
        return Err(Error::ThresholdNotMet);
    }

    Ok(())
}

/// Matches a `Context` against a standard token `transfer(from, to, amount)`
/// call, returning `(payee, asset, amount)`.
///
/// Everything else returns `None` and fails the whole authorization. That
/// includes the two calls an agent would reach for to get around policy:
///
/// - `approve(from, spender, amount, expiration_ledger)` would hand a third
///   party a standing allowance that no later payment ever runs past
///   `policy::evaluate`. One approve would convert a budgeted agent into an
///   unbudgeted one.
/// - `transfer_from(spender, from, to, amount)` moves value with the payee
///   and amount at different argument positions, so reading slots 1 and 2
///   would charge the wrong payee for the wrong number.
///
/// Neither is special-cased; both fall out of matching only `transfer` with
/// exactly its three arguments. The argument count is checked because
/// `fn_name` alone does not pin a signature — any contract may expose a
/// function called `transfer` taking whatever it likes, and this runs
/// against whatever contract the agent names.
fn extract_transfer(env: &Env, ctx: &Context) -> Option<(Address, Address, i128)> {
    match ctx {
        Context::Contract(c) => {
            if c.fn_name != symbol_short!("transfer") || c.args.len() != 3 {
                return None;
            }
            let to = Address::try_from_val(env, &c.args.get(1)?).ok()?;
            let amount = i128::try_from_val(env, &c.args.get(2)?).ok()?;
            Some((to, c.contract.clone(), amount))
        }
        _ => None,
    }
}

mod owners;

pub use owners::{OwnerSet, MAX_OWNERS};

#[cfg(test)]
mod auth_test;
#[cfg(test)]
mod e2e_test;
#[cfg(test)]
mod owner_test;
#[cfg(test)]
mod test;
