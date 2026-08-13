//! The owner side of the account: a key set and a signing threshold.

use soroban_sdk::{contracttype, BytesN, Env, Vec};

use crate::Error;

/// Most keys one owner set may hold.
///
/// Every owner signature on a transaction is verified inside
/// `__check_auth`, and ed25519 verification is not cheap, so the ceiling is
/// an instruction-budget bound as much as a governance one.
pub const MAX_OWNERS: u32 = 16;

/// Who administers this account, and how many of them have to agree.
///
/// A single key with a threshold of one is the ordinary case and stays the
/// default. The reason the type exists at all is that an account holding an
/// organisation's float should not have a single key that can rewrite every
/// agent's policy — the whole argument of this repo is that authority
/// should not sit in one place that can be stolen.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnerSet {
    pub keys: Vec<BytesN<32>>,
    pub threshold: u32,
}

impl OwnerSet {
    /// One key, one signature. The common case.
    pub fn single(env: &Env, key: BytesN<32>) -> OwnerSet {
        OwnerSet {
            keys: Vec::from_array(env, [key]),
            threshold: 1,
        }
    }

    /// Reject owner sets that cannot work.
    ///
    /// A threshold above the number of keys locks the account out of its own
    /// administration permanently: nothing could ever meet it, no agent
    /// could be revoked, and no rotation could be proposed. There is no
    /// recovery path from that, so it is refused here rather than
    /// discovered later.
    pub fn validate(&self) -> Result<(), Error> {
        if self.keys.is_empty() {
            return Err(Error::OwnerSetEmpty);
        }
        if self.keys.len() > MAX_OWNERS {
            return Err(Error::TooManyOwners);
        }
        if self.threshold == 0 {
            return Err(Error::ThresholdTooLow);
        }
        if self.threshold > self.keys.len() {
            return Err(Error::ThresholdUnreachable);
        }

        // Duplicate keys would inflate the apparent size of the set, so a
        // "2 of 3" made of the same key twice would really be a 2 of 2 that
        // one person can satisfy alone.
        for at in 0..self.keys.len() {
            let key = self.keys.get_unchecked(at);
            if self.keys.first_index_of(key) != Some(at) {
                return Err(Error::DuplicateOwnerKey);
            }
        }

        Ok(())
    }

    /// Whether `key` is one of this set's owners.
    pub fn contains(&self, key: &BytesN<32>) -> bool {
        self.keys.contains(key)
    }
}
