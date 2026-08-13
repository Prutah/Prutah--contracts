//! The `Policy` struct: what an agent is allowed to do, as data.

use soroban_sdk::{contracttype, Address, Vec};

use crate::{Allowlist, Budget};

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
}

#[cfg(test)]
mod test {
    use super::*;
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
