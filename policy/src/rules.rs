//! The `Policy` struct: what an agent is allowed to do, as data.

use soroban_sdk::{contracttype, xdr::ToXdr, Address, Bytes, Env, Vec};

use crate::{Allowlist, Budget};

/// Most budget windows one policy may compose.
///
/// Every budget is walked on every payment inside `__check_auth`, so this
/// is an instruction-budget ceiling, not a matter of taste. Eight covers
/// hourly-through-monthly stacking with room to spare.
pub const MAX_BUDGETS: u32 = 8;

/// Most payees one allowlist may pin, for the same reason.
pub const MAX_PAYEES: u32 = 64;

/// Most distinct tokens one agent may be permitted to spend.
pub const MAX_ASSETS: u32 = 8;

/// Why a policy was refused at registration time.
///
/// These are configuration errors caught when the owner writes the policy,
/// not spend refusals — see [`crate::RejectReason`] for the latter. Catching
/// them here means an operator learns about a malformed policy immediately
/// instead of discovering it when an agent's payment fails at 3am.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyError {
    /// A per-transaction cap below zero, which would refuse every payment.
    NegativePerTxCap,
    /// A budget cap below zero, likewise.
    NegativeBudgetCap,
    /// Pre-credited spend: `spent` must start at or above zero, or the
    /// agent begins with more headroom than its cap allows.
    NegativeSpend,
    /// More budgets than `__check_auth` will walk.
    TooManyBudgets,
    /// More payees than `__check_auth` will walk.
    TooManyPayees,
    /// More assets than `__check_auth` will walk.
    TooManyAssets,
    /// An expiry already in the past — the policy would be dead on arrival.
    AlreadyExpired,
}

/// An agent's complete spend mandate.
///
/// Deliberately a declarative struct rather than code: a dashboard, an
/// auditor, or the agent itself can read exactly what it may do without
/// executing anything. Everything here is enforced inside `__check_auth`;
/// nothing here is advisory.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Budget windows, composed with AND — a payment must fit every one.
    /// An empty vector means no budget limit; the per-transaction cap and
    /// the allowlist are then the only constraints.
    pub budgets: Vec<Budget>,
    /// Which payees the agent may send to.
    pub allowlist: Allowlist,
    /// Largest single payment, in the token's smallest unit.
    pub per_tx_cap: i128,
    /// Tokens the agent may spend. Empty means none — deny by default
    /// applies to assets as much as to payees.
    pub assets: Vec<Address>,
    /// Hard expiry in ledger time. `None` never expires.
    pub valid_until: Option<u64>,
    /// Master switch. `false` rejects everything without discarding the
    /// budget accounting, so an agent can be stopped and resumed.
    pub active: bool,
}

impl Policy {
    /// Whether the agent may spend this token at all.
    pub fn allows_asset(&self, asset: &Address) -> bool {
        self.assets.contains(asset)
    }

    /// Whether the policy's hard expiry has passed at `now`.
    ///
    /// The boundary is inclusive of the last valid second: a policy valid
    /// until T authorizes at T and refuses at T+1.
    pub fn is_expired(&self, now: u64) -> bool {
        match self.valid_until {
            Some(valid_until) => now > valid_until,
            None => false,
        }
    }

    /// Whether the policy authorizes anything at all at `now`, ignoring the
    /// specifics of a particular payment.
    pub fn is_live(&self, now: u64) -> bool {
        self.active && !self.is_expired(now)
    }

    /// A deterministic fingerprint of the fields that define spend
    /// authority, for diffing policy changes off-chain.
    ///
    /// Not consumed by evaluation — `policy_updated` carries the hash of
    /// this so an indexer can tell "the owner tightened the cap" from "the
    /// owner replaced the allowlist" without storing every policy version.
    /// Covers the numeric mandate and the counterparty set; two policies
    /// with the same fingerprint permit the same spending.
    pub fn fingerprint(&self, env: &Env) -> Bytes {
        let mut bytes = Bytes::new(env);
        bytes.extend_from_array(&self.per_tx_cap.to_be_bytes());
        bytes.extend_from_array(&[self.active as u8]);
        bytes.extend_from_array(&self.valid_until.unwrap_or(0).to_be_bytes());

        for budget in self.budgets.iter() {
            bytes.extend_from_array(&budget.cap.to_be_bytes());
            bytes.extend_from_array(&budget.window.seconds().to_be_bytes());
        }

        for asset in self.assets.iter() {
            bytes.append(&asset.to_xdr(env));
        }

        match &self.allowlist {
            Allowlist::Any => bytes.extend_from_array(&[0u8]),
            Allowlist::List(payees) => {
                bytes.extend_from_array(&[1u8]);
                for payee in payees.iter() {
                    bytes.append(&payee.to_xdr(env));
                }
            }
        }

        bytes
    }

    /// Reject configurations that are malformed rather than merely strict.
    ///
    /// Called when the owner registers or replaces a policy, so a mistake
    /// surfaces at that moment instead of as a mystery payment failure days
    /// later. A policy that permits nothing — no assets, an empty
    /// allowlist, a zero cap — is *valid*: refusing everything is a
    /// legitimate thing to want. What is rejected here is a policy whose
    /// numbers cannot mean anything, or one too large to evaluate.
    pub fn validate(&self, now: u64) -> Result<(), PolicyError> {
        if self.per_tx_cap < 0 {
            return Err(PolicyError::NegativePerTxCap);
        }

        if self.budgets.len() > MAX_BUDGETS {
            return Err(PolicyError::TooManyBudgets);
        }

        if let Some(payees) = self.allowlist.len() {
            if payees > MAX_PAYEES {
                return Err(PolicyError::TooManyPayees);
            }
        }

        if self.assets.len() > MAX_ASSETS {
            return Err(PolicyError::TooManyAssets);
        }

        for budget in self.budgets.iter() {
            if budget.cap < 0 {
                return Err(PolicyError::NegativeBudgetCap);
            }
            if budget.spent < 0 {
                return Err(PolicyError::NegativeSpend);
            }
        }

        if self.is_expired(now) {
            return Err(PolicyError::AlreadyExpired);
        }

        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Window;
    use soroban_sdk::{testutils::Address as _, Env};

    fn policy(env: &Env) -> Policy {
        Policy {
            budgets: Vec::new(env),
            allowlist: Allowlist::Any,
            per_tx_cap: 100,
            assets: Vec::new(env),
            valid_until: None,
            active: true,
        }
    }

    #[test]
    fn the_fingerprint_changes_when_spend_authority_changes() {
        let env = Env::default();
        let base = policy(&env);

        let mut tighter = base.clone();
        tighter.per_tx_cap = 50;
        assert_ne!(base.fingerprint(&env), tighter.fingerprint(&env));

        let mut with_budget = base.clone();
        with_budget.budgets = Vec::from_array(&env, [Budget::new(1_000, Window::Daily)]);
        assert_ne!(base.fingerprint(&env), with_budget.fingerprint(&env));

        let mut pinned = base.clone();
        pinned.allowlist = Allowlist::List(Vec::from_array(&env, [Address::generate(&env)]));
        assert_ne!(base.fingerprint(&env), pinned.fingerprint(&env));

        let mut with_asset = base.clone();
        with_asset.assets = Vec::from_array(&env, [Address::generate(&env)]);
        assert_ne!(base.fingerprint(&env), with_asset.fingerprint(&env));
    }

    #[test]
    fn the_fingerprint_ignores_accounting_state() {
        let env = Env::default();
        let mut p = policy(&env);
        p.budgets = Vec::from_array(&env, [Budget::new(1_000, Window::Daily)]);

        let mut spent = p.clone();
        spent.budgets.set(
            0,
            Budget {
                spent: 400,
                window_start: 86_400,
                ..Budget::new(1_000, Window::Daily)
            },
        );

        // Spending does not change what an agent is *allowed* to do, so it
        // must not read as a policy change in the audit trail.
        assert_eq!(p.fingerprint(&env), spent.fingerprint(&env));
    }

    #[test]
    fn windows_of_different_lengths_fingerprint_differently() {
        let env = Env::default();
        let mut daily = policy(&env);
        daily.budgets = Vec::from_array(&env, [Budget::new(1_000, Window::Daily)]);
        let mut monthly = policy(&env);
        monthly.budgets = Vec::from_array(&env, [Budget::new(1_000, Window::Monthly)]);

        // Same cap, wildly different mandate.
        assert_ne!(daily.fingerprint(&env), monthly.fingerprint(&env));
    }

    #[test]
    fn assets_deny_by_default() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let mut p = policy(&env);

        assert!(!p.allows_asset(&usdc), "empty asset list allows nothing");
        p.assets.push_back(usdc.clone());
        assert!(p.allows_asset(&usdc));
        assert!(!p.allows_asset(&Address::generate(&env)));
    }

    #[test]
    fn expiry_boundary_includes_the_last_valid_second() {
        let env = Env::default();
        let mut p = policy(&env);
        p.valid_until = Some(100);

        assert!(!p.is_expired(99));
        assert!(!p.is_expired(100));
        assert!(p.is_expired(101));
    }

    #[test]
    fn no_expiry_never_expires() {
        let env = Env::default();
        assert!(!policy(&env).is_expired(u64::MAX));
    }

    #[test]
    fn a_policy_that_permits_nothing_is_still_valid() {
        let env = Env::default();
        let mut p = policy(&env);
        p.per_tx_cap = 0;
        p.allowlist = Allowlist::List(Vec::new(&env));

        // Refusing everything is a legitimate configuration — parking an
        // agent without deleting its accounting.
        assert_eq!(p.validate(0), Ok(()));
    }

    #[test]
    fn negative_caps_are_rejected_at_registration() {
        let env = Env::default();
        let mut p = policy(&env);
        p.per_tx_cap = -1;
        assert_eq!(p.validate(0), Err(PolicyError::NegativePerTxCap));

        let mut p = policy(&env);
        p.budgets = Vec::from_array(&env, [Budget::new(-1, Window::Daily)]);
        assert_eq!(p.validate(0), Err(PolicyError::NegativeBudgetCap));
    }

    #[test]
    fn pre_credited_spend_is_rejected() {
        let env = Env::default();
        let mut p = policy(&env);
        p.budgets = Vec::from_array(
            &env,
            [Budget {
                spent: -500,
                ..Budget::new(1_000, Window::Daily)
            }],
        );

        // Negative spend would start the agent with 1_500 of headroom
        // against a cap of 1_000.
        assert_eq!(p.validate(0), Err(PolicyError::NegativeSpend));
    }

    #[test]
    fn oversized_policies_are_rejected() {
        let env = Env::default();

        let mut p = policy(&env);
        for _ in 0..=MAX_BUDGETS {
            p.budgets.push_back(Budget::new(1, Window::Daily));
        }
        assert_eq!(p.validate(0), Err(PolicyError::TooManyBudgets));

        let mut p = policy(&env);
        let mut payees = Vec::new(&env);
        for _ in 0..=MAX_PAYEES {
            payees.push_back(Address::generate(&env));
        }
        p.allowlist = Allowlist::List(payees);
        assert_eq!(p.validate(0), Err(PolicyError::TooManyPayees));

        let mut p = policy(&env);
        for _ in 0..=MAX_ASSETS {
            p.assets.push_back(Address::generate(&env));
        }
        assert_eq!(p.validate(0), Err(PolicyError::TooManyAssets));
    }

    #[test]
    fn a_policy_that_is_already_expired_is_rejected() {
        let env = Env::default();
        let mut p = policy(&env);
        p.valid_until = Some(50);

        assert_eq!(p.validate(0), Ok(()));
        assert_eq!(p.validate(50), Ok(()));
        assert_eq!(p.validate(51), Err(PolicyError::AlreadyExpired));
    }

    #[test]
    fn limits_are_inclusive() {
        let env = Env::default();
        let mut p = policy(&env);
        for _ in 0..MAX_BUDGETS {
            p.budgets.push_back(Budget::new(1, Window::Daily));
        }
        for _ in 0..MAX_ASSETS {
            p.assets.push_back(Address::generate(&env));
        }
        assert_eq!(p.validate(0), Ok(()));
    }

    #[test]
    fn is_live_needs_both_active_and_unexpired() {
        let env = Env::default();
        let mut p = policy(&env);
        assert!(p.is_live(0));

        p.active = false;
        assert!(!p.is_live(0));

        p.active = true;
        p.valid_until = Some(10);
        assert!(p.is_live(10));
        assert!(!p.is_live(11));
    }
}
