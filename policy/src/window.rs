//! Budget windows.

use soroban_sdk::contracttype;

/// The period a [`crate::Budget`] cap applies over.
///
/// Windows are measured in ledger seconds and rolled lazily at evaluation
/// time — there is no keeper bot and no cron. A window is a fixed-length
/// span anchored at `window_start`, not a calendar month or a UTC midnight;
/// the chain has no calendar and pretending otherwise would put timezone
/// logic inside `__check_auth`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Window {
    Daily,
    Weekly,
    Monthly,
    /// Appended rather than inserted in length order: the discriminants are
    /// part of the stored representation, and reordering them would silently
    /// reinterpret every budget already on chain.
    Hourly,
}

impl Window {
    /// Window length in ledger seconds.
    pub const fn seconds(&self) -> u64 {
        match self {
            Window::Hourly => 60 * 60,
            Window::Daily => 24 * 60 * 60,
            Window::Weekly => 7 * 24 * 60 * 60,
            // 30 days, not "the length of the current calendar month".
            Window::Monthly => 30 * 24 * 60 * 60,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn window_lengths_are_exact_multiples_of_a_day() {
        let day = Window::Daily.seconds();
        assert_eq!(day, 86_400);
        assert_eq!(Window::Hourly.seconds(), 3_600);
        assert_eq!(Window::Weekly.seconds(), day * 7);
        assert_eq!(Window::Monthly.seconds(), day * 30);
    }

    #[test]
    fn windows_are_strictly_ordered_by_length() {
        assert!(Window::Hourly.seconds() < Window::Daily.seconds());
        assert!(Window::Daily.seconds() < Window::Weekly.seconds());
        assert!(Window::Weekly.seconds() < Window::Monthly.seconds());
    }

    #[test]
    fn every_window_divides_the_next_one_up() {
        // Stacking an hourly cap under a daily one is only intelligible if
        // the windows nest; a 90-minute window would make "3 per hour, 10
        // per day" mean something different every day.
        assert_eq!(Window::Daily.seconds() % Window::Hourly.seconds(), 0);
        assert_eq!(Window::Weekly.seconds() % Window::Daily.seconds(), 0);
        assert_eq!(Window::Monthly.seconds() % Window::Daily.seconds(), 0);
    }
}
