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
        let elapsed = now.saturating_sub(self.window_start);
        let len = self.window.seconds();
        if elapsed >= len {
            Budget {
                cap: self.cap,
                window: self.window,
                spent: 0,
                window_start: self.window_start.saturating_add((elapsed / len) * len),
            }
        } else {
            self.clone()
        }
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
