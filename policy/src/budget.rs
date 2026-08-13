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
