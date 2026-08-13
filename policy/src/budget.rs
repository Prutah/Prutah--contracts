//! Per-window spend caps and the accounting that keeps them honest.

use soroban_sdk::contracttype;

use crate::Window;

/// A cap on how much may be spent within one rolling [`Window`].
///
/// `spent` and `window_start` are accounting state, not configuration: the
/// contract persists them back after every authorized payment. An operator
/// writing a fresh policy sets `spent: 0` and `window_start: 0`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Budget {
    pub cap: i128,
    pub window: Window,
    pub spent: i128,
    pub window_start: u64,
}

impl Budget {
    /// A fresh budget with no spend recorded, anchored at `window_start`.
    ///
    /// Anchoring at ledger 0 is the normal case — the first payment rolls
    /// the window forward to the current grid slot anyway.
    pub const fn new(cap: i128, window: Window) -> Budget {
        Budget {
            cap,
            window,
            spent: 0,
            window_start: 0,
        }
    }

    /// Headroom left in the current window, floored at zero.
    ///
    /// This is a view over the budget *as stored*; it does not roll the
    /// window. Call `rolled(now).remaining()` for the headroom a payment at
    /// `now` would actually see — the two differ across a boundary, which
    /// is exactly the gap that makes an off-chain pre-check disagree with
    /// the chain.
    pub fn remaining(&self) -> i128 {
        self.cap.saturating_sub(self.spent).max(0)
    }

    /// True when the current window has no headroom left.
    pub fn is_exhausted(&self) -> bool {
        self.remaining() == 0
    }

    /// Roll the window forward if it has elapsed, resetting `spent`.
    /// Lazy — called at evaluation time, no keeper required.
    ///
    /// The new `window_start` snaps to the window grid anchored at the
    /// original start, rather than to `now`. Anchoring at `now` would let
    /// the boundary drift by however long the agent happened to be idle,
    /// so "50 USDC per day" would mean a different reset time every day and
    /// an operator watching the dashboard could never say when the budget
    /// refills. Skipping several windows at once collapses to one step.
    pub fn rolled(&self, now: u64) -> Budget {
        let len = self.window.seconds();
        let elapsed = now.saturating_sub(self.window_start);

        match elapsed.checked_div(len) {
            Some(windows) if windows > 0 => Budget {
                cap: self.cap,
                window: self.window,
                spent: 0,
                window_start: self
                    .window_start
                    .saturating_add(windows.saturating_mul(len)),
            },
            // Still inside the window — or, unreachably, a zero-length one.
            // Every `Window` is a positive number of seconds, but if that
            // ever stopped being true, not rolling is the conservative
            // answer: the budget stays spent rather than refilling on
            // every evaluation.
            _ => self.clone(),
        }
    }

    /// Roll the window to `now` and charge `amount` against it, returning
    /// the budget to persist — or `None` if the payment does not fit.
    ///
    /// The addition is checked, not wrapping. `spent + amount` is attacker-
    /// influenced on both sides: an owner can set a cap near `i128::MAX` and
    /// an agent chooses the amount, so an overflow that wrapped `spent`
    /// negative would refill the budget instead of exhausting it. Overflow
    /// is a refusal, in keeping with deny by default.
    pub fn try_spend(&self, now: u64, amount: i128) -> Option<Budget> {
        let rolled = self.rolled(now);
        let spent = rolled.spent.checked_add(amount)?;
        if spent > rolled.cap {
            return None;
        }
        Some(Budget { spent, ..rolled })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn new_starts_unspent_at_ledger_zero() {
        let budget = Budget::new(1_000, Window::Daily);
        assert_eq!(budget.spent, 0);
        assert_eq!(budget.window_start, 0);
        assert_eq!(budget.cap, 1_000);
    }

    #[test]
    fn remaining_is_cap_minus_spent() {
        let budget = Budget {
            spent: 250,
            ..Budget::new(1_000, Window::Daily)
        };
        assert_eq!(budget.remaining(), 750);
        assert!(!budget.is_exhausted());
    }

    #[test]
    fn remaining_floors_at_zero_when_a_cap_is_tightened_below_spend() {
        // An owner can tighten a cap mid-window to below what the agent has
        // already spent. That must read as "no headroom", never as negative
        // headroom that could later be added back.
        let budget = Budget {
            spent: 900,
            ..Budget::new(100, Window::Daily)
        };
        assert_eq!(budget.remaining(), 0);
        assert!(budget.is_exhausted());
    }

    #[test]
    fn window_holds_until_the_boundary() {
        let budget = Budget {
            spent: 400,
            ..Budget::new(1_000, Window::Daily)
        };
        let day = Window::Daily.seconds();

        assert_eq!(budget.rolled(day - 1).spent, 400);
        assert_eq!(budget.rolled(day).spent, 0);
    }

    #[test]
    fn rollover_snaps_to_the_grid_not_to_now() {
        let day = Window::Daily.seconds();
        let budget = Budget {
            spent: 900,
            ..Budget::new(1_000, Window::Daily)
        };

        // Halfway through the second day: the window started at `day`, not
        // at the moment the agent happened to transact.
        let rolled = budget.rolled(day + day / 2);
        assert_eq!(rolled.window_start, day);
        assert_eq!(rolled.spent, 0);
    }

    #[test]
    fn many_idle_windows_collapse_to_one_step() {
        let day = Window::Daily.seconds();
        let budget = Budget {
            spent: 1_000,
            ..Budget::new(1_000, Window::Daily)
        };

        // Idle for a year, then a payment: the grid is still aligned.
        let rolled = budget.rolled(day * 365 + 17);
        assert_eq!(rolled.window_start, day * 365);
        assert_eq!(rolled.spent, 0);
    }

    #[test]
    fn try_spend_charges_the_rolled_window() {
        let day = Window::Daily.seconds();
        let budget = Budget {
            spent: 900,
            ..Budget::new(1_000, Window::Daily)
        };

        // Same window: 200 does not fit in the 100 that is left.
        assert_eq!(budget.try_spend(day - 1, 200), None);

        // Next window: it fits, and the charge lands on a reset counter.
        let charged = budget.try_spend(day, 200).expect("fits after rollover");
        assert_eq!(charged.spent, 200);
        assert_eq!(charged.window_start, day);
    }

    #[test]
    fn try_spend_allows_exactly_the_remaining_headroom() {
        let budget = Budget {
            spent: 900,
            ..Budget::new(1_000, Window::Daily)
        };
        let charged = budget.try_spend(0, 100).expect("exact fit is allowed");
        assert_eq!(charged.spent, 1_000);
        assert!(charged.is_exhausted());

        // One more unit does not.
        assert_eq!(charged.try_spend(0, 1), None);
    }

    #[test]
    fn try_spend_refuses_instead_of_overflowing() {
        // A cap near i128::MAX is legal configuration. If the accounting
        // wrapped, `spent` would go negative and the budget would refill.
        let budget = Budget {
            spent: i128::MAX - 1,
            ..Budget::new(i128::MAX, Window::Daily)
        };

        assert_eq!(budget.try_spend(0, 10), None);
        assert_eq!(budget.try_spend(0, i128::MAX), None);
    }

    #[test]
    fn rolling_twice_in_one_window_is_idempotent() {
        let day = Window::Daily.seconds();
        let budget = Budget {
            spent: 500,
            ..Budget::new(1_000, Window::Daily)
        };

        let once = budget.rolled(day * 3 + 1);
        let twice = once.rolled(day * 3 + 2);
        assert_eq!(once, twice);
    }
}
