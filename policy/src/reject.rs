//! Typed refusal reasons.

use soroban_sdk::contracttype;

/// Why a payment was refused — mirrored by `events::reject` so the indexer
/// can tell an operator *which* rule bit, not just that something did.
///
/// The distinction that matters downstream is whether waiting helps. An
/// agent that hits [`RejectReason::OverBudget`] should retry after the
/// window rolls; one that hits [`RejectReason::NotAllowlisted`] should give
/// up and surface the failure to a human. See [`RejectReason::is_transient`].
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RejectReason {
    /// The payment does not fit in at least one budget window.
    OverBudget,
    /// The payee is not on the agent's allowlist.
    NotAllowlisted,
    /// The payment exceeds the per-transaction cap.
    OverCap,
    /// The policy's `valid_until` is in the past.
    Expired,
    /// The agent is paused, or its policy is marked inactive.
    Paused,
    /// The token is not one this agent may spend.
    BadAsset,
    /// The amount is not a positive number.
    InvalidAmount,
    /// No policy is registered for this key.
    ///
    /// `evaluate` never returns this — it is handed a policy — but the
    /// contract's `can_spend` view does, so that "I have never heard of this
    /// agent" cannot be mistaken for "this payment is fine".
    NotRegistered,
}

impl RejectReason {
    /// Whether retrying later could succeed without an owner intervening.
    ///
    /// Only budget exhaustion clears on its own, when the window rolls.
    /// Everything else needs the owner to change something, so an agent
    /// that keeps retrying is just burning fees.
    pub fn is_transient(&self) -> bool {
        matches!(self, RejectReason::OverBudget)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn only_budget_exhaustion_clears_on_its_own() {
        assert!(RejectReason::OverBudget.is_transient());

        for reason in [
            RejectReason::NotAllowlisted,
            RejectReason::OverCap,
            RejectReason::Expired,
            RejectReason::Paused,
            RejectReason::BadAsset,
            RejectReason::InvalidAmount,
            RejectReason::NotRegistered,
        ] {
            assert!(!reason.is_transient(), "{reason:?} should need the owner");
        }
    }
}
