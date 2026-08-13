//! Ready-made policies for the shapes operators actually ask for.
//!
//! These are helpers, not a second policy system: each one returns a plain
//! [`Policy`] that the contract evaluates exactly like a hand-written one.
//! They exist because the failure mode of hand-assembling a struct with six
//! fields is a policy that is *looser* than intended — an empty allowlist
//! typed as [`Allowlist::Any`], a budget accidentally pre-credited with
//! spend — and that failure is silent until it costs money.
//!
//! Every template is deny-by-default in the dimensions it does not name.

use soroban_sdk::{Address, Env, Vec};

use crate::{Allowlist, Budget, Policy, Window};

/// An agent that can spend nothing: inactive, no assets, no payees.
///
/// The starting point for building a policy up field by field, and a safe
/// thing to hand `update_policy` when you want an agent stopped but its
/// registration kept.
pub fn locked(env: &Env) -> Policy {
    Policy {
        budgets: Vec::new(env),
        allowlist: Allowlist::List(Vec::new(env)),
        per_tx_cap: 0,
        assets: Vec::new(env),
        valid_until: None,
        active: false,
    }
}

/// One asset, one daily budget, one per-transaction cap, any payee.
///
/// The common x402 shape: the agent pays whichever API it needs, and the
/// money is the limit rather than the counterparty list.
pub fn daily(env: &Env, asset: &Address, daily_cap: i128, per_tx_cap: i128) -> Policy {
    Policy {
        budgets: Vec::from_array(env, [Budget::new(daily_cap, Window::Daily)]),
        allowlist: Allowlist::Any,
        per_tx_cap,
        assets: Vec::from_array(env, [asset.clone()]),
        valid_until: None,
        active: true,
    }
}

/// An hourly cap stacked under a daily one.
///
/// Composed with AND, so this bounds both the burst an agent can produce in
/// a bad minute and the total it can reach in a bad day. A single daily cap
/// does not do that: an agent that has been prompt-injected will spend the
/// whole day's budget in one hour and be well within policy.
pub fn metered(
    env: &Env,
    asset: &Address,
    hourly_cap: i128,
    daily_cap: i128,
    per_tx_cap: i128,
) -> Policy {
    Policy {
        budgets: Vec::from_array(
            env,
            [
                Budget::new(hourly_cap, Window::Hourly),
                Budget::new(daily_cap, Window::Daily),
            ],
        ),
        allowlist: Allowlist::Any,
        per_tx_cap,
        assets: Vec::from_array(env, [asset.clone()]),
        valid_until: None,
        active: true,
    }
}

/// A monthly budget restricted to a fixed set of payees.
///
/// For agents with a known set of counterparties, where an unexpected payee
/// is itself the signal worth refusing on.
pub fn pinned(
    env: &Env,
    asset: &Address,
    payees: Vec<Address>,
    monthly_cap: i128,
    per_tx_cap: i128,
) -> Policy {
    Policy {
        budgets: Vec::from_array(env, [Budget::new(monthly_cap, Window::Monthly)]),
        allowlist: Allowlist::List(payees),
        per_tx_cap,
        assets: Vec::from_array(env, [asset.clone()]),
        valid_until: None,
        active: true,
    }
}

/// A policy that stops authorizing at `valid_until`, whatever else happens.
///
/// Wraps any other template. Useful for a trial, a contractor's agent, or
/// anything where the safe default is that the mandate lapses rather than
/// that someone remembers to revoke it.
pub fn expiring(policy: Policy, valid_until: u64) -> Policy {
    Policy {
        valid_until: Some(valid_until),
        ..policy
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::{evaluate, RejectReason};
    use soroban_sdk::testutils::Address as _;

    #[test]
    fn locked_authorizes_nothing_and_is_still_valid() {
        let env = Env::default();
        let policy = locked(&env);
        let anyone = Address::generate(&env);
        let anything = Address::generate(&env);

        assert_eq!(policy.validate(0), Ok(()));
        assert_eq!(
            evaluate(&env, &policy, 0, &anyone, &anything, 1),
            Err(RejectReason::Paused)
        );
    }

    #[test]
    fn daily_allows_a_payment_within_both_limits() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let payee = Address::generate(&env);
        let policy = daily(&env, &usdc, 500_000_000, 50_000_000);

        assert_eq!(policy.validate(0), Ok(()));
        assert!(evaluate(&env, &policy, 0, &payee, &usdc, 10_000_000).is_ok());
        assert_eq!(
            evaluate(&env, &policy, 0, &payee, &usdc, 60_000_000),
            Err(RejectReason::OverCap)
        );
    }

    #[test]
    fn daily_still_refuses_an_asset_it_does_not_name() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let eurc = Address::generate(&env);
        let payee = Address::generate(&env);
        let policy = daily(&env, &usdc, 500, 100);

        assert_eq!(
            evaluate(&env, &policy, 0, &payee, &eurc, 1),
            Err(RejectReason::BadAsset)
        );
    }

    #[test]
    fn metered_bounds_the_burst_as_well_as_the_day() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let payee = Address::generate(&env);
        let policy = metered(&env, &usdc, 100, 1_000, 100);

        // The hourly window binds first, even though the day has headroom.
        let mut p = policy.clone();
        let rolled = evaluate(&env, &p, 0, &payee, &usdc, 100).expect("first payment fits");
        p.budgets = rolled;

        assert_eq!(
            evaluate(&env, &p, 60, &payee, &usdc, 1),
            Err(RejectReason::OverBudget)
        );

        // An hour later the hourly window has rolled and the day has not.
        p.budgets = evaluate(&env, &p, 3_600, &payee, &usdc, 100).expect("next hour fits");
        assert_eq!(p.budgets.get(1).unwrap().spent, 200);
    }

    #[test]
    fn pinned_refuses_a_payee_it_does_not_list() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let known = Address::generate(&env);
        let stranger = Address::generate(&env);
        let policy = pinned(
            &env,
            &usdc,
            Vec::from_array(&env, [known.clone()]),
            1_000,
            100,
        );

        assert!(evaluate(&env, &policy, 0, &known, &usdc, 10).is_ok());
        assert_eq!(
            evaluate(&env, &policy, 0, &stranger, &usdc, 10),
            Err(RejectReason::NotAllowlisted)
        );
    }

    #[test]
    fn expiring_lapses_without_anyone_revoking_it() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let payee = Address::generate(&env);
        let policy = expiring(daily(&env, &usdc, 1_000, 100), 3_600);

        assert!(evaluate(&env, &policy, 3_600, &payee, &usdc, 10).is_ok());
        assert_eq!(
            evaluate(&env, &policy, 3_601, &payee, &usdc, 10),
            Err(RejectReason::Expired)
        );
    }

    #[test]
    fn every_template_passes_validation() {
        let env = Env::default();
        let usdc = Address::generate(&env);
        let payee = Address::generate(&env);

        assert_eq!(locked(&env).validate(0), Ok(()));
        assert_eq!(daily(&env, &usdc, 1_000, 100).validate(0), Ok(()));
        assert_eq!(metered(&env, &usdc, 10, 100, 10).validate(0), Ok(()));
        assert_eq!(
            pinned(&env, &usdc, Vec::from_array(&env, [payee]), 1_000, 100).validate(0),
            Ok(())
        );
    }
}
