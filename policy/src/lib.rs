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

//! Declarative spend policy evaluated inside `prutah_account::__check_auth`.
//!
//! This crate holds no storage and makes no cross-contract calls — it is
//! pure evaluation logic over a `Policy` snapshot, kept separate from the
//! account contract so the rules can be unit-tested without a ledger.

mod allowlist;
mod budget;
mod reject;
mod rules;
pub mod templates;
mod window;

pub use allowlist::Allowlist;
pub use budget::Budget;
pub use reject::RejectReason;
pub use rules::{Policy, PolicyError, MAX_ASSETS, MAX_BUDGETS, MAX_PAYEES};
pub use window::Window;

use soroban_sdk::{Address, Env, Vec};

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
    // Checked first, because a negative amount subverts every rule below
    // it: `amount > per_tx_cap` is trivially false, and charging it to a
    // budget would *reduce* `spent` and hand the agent back headroom it had
    // already used. The token contract would reject the transfer itself,
    // but policy does not get to rely on something downstream catching it.
    if amount <= 0 {
        return Err(RejectReason::InvalidAmount);
    }

    if !policy.active {
        return Err(RejectReason::Paused);
    }

    if policy.is_expired(now) {
        return Err(RejectReason::Expired);
    }

    if !policy.allows_asset(asset) {
        return Err(RejectReason::BadAsset);
    }

    if !policy.allowlist.allows(payee) {
        return Err(RejectReason::NotAllowlisted);
    }

    if amount > policy.per_tx_cap {
        return Err(RejectReason::OverCap);
    }

    // Multiple budgets compose with AND semantics: every window must have
    // headroom, or the whole payment is rejected. Nothing is committed
    // until every budget has passed — `rolled` is a candidate the caller
    // persists only on Ok.
    let mut rolled = Vec::new(policy.budgets.env());
    for budget in policy.budgets.iter() {
        let charged = budget
            .try_spend(now, amount)
            .ok_or(RejectReason::OverBudget)?;
        rolled.push_back(charged);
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
    fn negative_amount_cannot_refund_a_budget() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 500);
        p.assets.push_back(asset.clone());
        p.budgets.set(
            0,
            Budget {
                spent: 900,
                ..Budget::new(1_000, Window::Daily)
            },
        );

        // Without the guard this would charge -400 and leave the agent with
        // 500 of headroom it had already spent.
        assert_eq!(
            evaluate(&env, &p, 0, &payee, &asset, -400),
            Err(RejectReason::InvalidAmount)
        );
    }

    #[test]
    fn zero_amount_rejects() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        let mut p = policy(&env, 1_000, 500);
        p.assets.push_back(asset.clone());

        assert_eq!(
            evaluate(&env, &p, 0, &payee, &asset, 0),
            Err(RejectReason::InvalidAmount)
        );
    }

    #[test]
    fn amount_is_checked_before_every_other_rule() {
        let env = Env::default();
        let payee = Address::generate(&env);
        let asset = Address::generate(&env);
        // Paused, expired, wrong asset — and still InvalidAmount, because a
        // nonsense amount is the most specific thing to tell the caller.
        let mut p = policy(&env, 1_000, 500);
        p.active = false;
        p.valid_until = Some(0);

        assert_eq!(
            evaluate(&env, &p, 100, &payee, &asset, -1),
            Err(RejectReason::InvalidAmount)
        );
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
