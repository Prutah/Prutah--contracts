#![no_std]

//! Declarative spend policy evaluated inside `prutah_account::__check_auth`.
//!
//! This crate holds no storage and makes no cross-contract calls — it is
//! pure evaluation logic over a `Policy` snapshot, kept separate from the
//! account contract so the rules can be unit-tested without a ledger.

use soroban_sdk::{contracttype, Address, Env, Vec};

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Window {
    Daily,
    Weekly,
    Monthly,
}

impl Window {
    /// Window length in ledger seconds.
    pub fn seconds(&self) -> u64 {
        match self {
            Window::Daily => 24 * 60 * 60,
            Window::Weekly => 7 * 24 * 60 * 60,
            Window::Monthly => 30 * 24 * 60 * 60,
        }
    }
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Budget {
    pub cap: i128,
    pub window: Window,
    pub spent: i128,
    pub window_start: u64,
}

impl Budget {
    /// Roll the window forward if it has elapsed, resetting `spent`.
    /// Lazy — called at evaluation time, no keeper required.
    pub fn rolled(&self, now: u64) -> Budget {
        if now.saturating_sub(self.window_start) >= self.window.seconds() {
            Budget {
                cap: self.cap,
                window: self.window,
                spent: 0,
                window_start: now,
            }
        } else {
            self.clone()
        }
    }
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Allowlist {
    Any,
    List(Vec<Address>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Policy {
    pub budgets: Vec<Budget>,
    pub allowlist: Allowlist,
    pub per_tx_cap: i128,
    pub assets: Vec<Address>,
    pub valid_until: Option<u64>,
    pub active: bool,
}

/// Typed reasons a payment can be refused — mirrored by `events::reject`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RejectReason {
    OverBudget,
    NotAllowlisted,
    OverCap,
    Expired,
    Paused,
    BadAsset,
}

/// Evaluate whether `amount` of `asset` paid to `payee` is authorized under
/// `policy` at ledger time `now`. Returns the budgets as they should be
/// persisted (with lazily-rolled windows and the new spend accounted) on
/// success, or the first violated rule on failure.
///
/// Deny by default: every branch that isn't an explicit pass is a reject.
pub fn evaluate(
    _env: &Env,
    policy: &Policy,
    now: u64,
    payee: &Address,
    asset: &Address,
    amount: i128,
) -> Result<Vec<Budget>, RejectReason> {
    if !policy.active {
        return Err(RejectReason::Paused);
    }

    if let Some(valid_until) = policy.valid_until {
        if now > valid_until {
            return Err(RejectReason::Expired);
        }
    }

    if !policy.assets.contains(asset) {
        return Err(RejectReason::BadAsset);
    }

    match &policy.allowlist {
        Allowlist::Any => {}
        Allowlist::List(payees) => {
            if !payees.contains(payee) {
                return Err(RejectReason::NotAllowlisted);
            }
        }
    }

    if amount > policy.per_tx_cap {
        return Err(RejectReason::OverCap);
    }

    // Multiple budgets compose with AND semantics: every window must have
    // headroom, or the whole payment is rejected.
    let mut rolled = Vec::new(policy.budgets.env());
    for budget in policy.budgets.iter() {
        let next = budget.rolled(now);
        if next.spent + amount > next.cap {
            return Err(RejectReason::OverBudget);
        }
        rolled.push_back(Budget {
            cap: next.cap,
            window: next.window,
            spent: next.spent + amount,
            window_start: next.window_start,
        });
    }

    Ok(rolled)
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::testutils::Address as _;

    fn policy(env: &Env, cap: i128, per_tx_cap: i128) -> Policy {
        Policy {
            budgets: Vec::from_array(
                env,
                [Budget {
                    cap,
                    window: Window::Daily,
                    spent: 0,
                    window_start: 0,
                }],
            ),
            allowlist: Allowlist::Any,
            per_tx_cap,
            assets: Vec::new(env),
            valid_until: None,
            active: true,
        }
    }

    #[test]
    fn within_budget_and_cap_authorizes() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 500);
        p.assets.push_back(asset.clone());

        let result = evaluate(&env, &p, 0, &payee, &asset, 100);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().get(0).unwrap().spent, 100);
    }

    #[test]
    fn over_per_tx_cap_rejects() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 50);
        p.assets.push_back(asset.clone());

        assert_eq!(
            evaluate(&env, &p, 0, &payee, &asset, 100),
            Err(RejectReason::OverCap)
        );
    }

    #[test]
    fn over_budget_rejects() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 100, 1_000);
        p.assets.push_back(asset.clone());

        assert_eq!(
            evaluate(&env, &p, 0, &payee, &asset, 150),
            Err(RejectReason::OverBudget)
        );
    }

    #[test]
    fn unlisted_payee_rejects() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let other = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 1_000);
        p.assets.push_back(asset.clone());
        p.allowlist = Allowlist::List(Vec::from_array(&env, [other]));

        assert_eq!(
            evaluate(&env, &p, 0, &payee, &asset, 10),
            Err(RejectReason::NotAllowlisted)
        );
    }

    #[test]
    fn paused_policy_rejects() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 1_000);
        p.assets.push_back(asset.clone());
        p.active = false;

        assert_eq!(
            evaluate(&env, &p, 0, &payee, &asset, 10),
            Err(RejectReason::Paused)
        );
    }

    #[test]
    fn expired_policy_rejects() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 1_000);
        p.assets.push_back(asset.clone());
        p.valid_until = Some(50);

        assert_eq!(
            evaluate(&env, &p, 100, &payee, &asset, 10),
            Err(RejectReason::Expired)
        );
    }

    #[test]
    fn window_rolls_over_and_resets_spent() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 100, 1_000);
        p.assets.push_back(asset.clone());
        p.budgets.set(
            0,
            Budget {
                cap: 100,
                window: Window::Daily,
                spent: 100,
                window_start: 0,
            },
        );

        // Same window: no headroom left.
        assert_eq!(
            evaluate(&env, &p, 1_000, &payee, &asset, 10),
            Err(RejectReason::OverBudget)
        );

        // Past the window boundary: spend resets.
        let result = evaluate(&env, &p, Window::Daily.seconds() + 1, &payee, &asset, 10);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().get(0).unwrap().spent, 10);
    }
}
