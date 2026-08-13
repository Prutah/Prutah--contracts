//! Who an agent is allowed to pay.

use soroban_sdk::{contracttype, Address, Vec};

/// The set of payees an agent may send to.
///
/// Addresses, not domains. Domain-level allowlisting ("api.example.com") is
/// an off-chain concept: `payer-sdk` resolves a domain to a payee address
/// before signing, and the chain enforces the address, because an address
/// is what the chain can verify. Do not expect this type to know what a URL
/// is.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Allowlist {
    /// Any payee. The budget and per-transaction cap are the only limits —
    /// appropriate when the agent's blast radius is bounded by money rather
    /// than by counterparty.
    Any,
    /// Only these payees. An empty list means the agent can pay nobody,
    /// which is a legitimate way to park an agent without deleting it.
    List(Vec<Address>),
}

impl Allowlist {
    /// Whether `payee` may be paid under this allowlist.
    pub fn allows(&self, payee: &Address) -> bool {
        match self {
            Allowlist::Any => true,
            Allowlist::List(payees) => payees.contains(payee),
        }
    }

    /// Number of payees the list pins, or `None` for [`Allowlist::Any`].
    ///
    /// `__check_auth` walks the list on every payment, so its length is an
    /// instruction-budget cost the caller may want to bound.
    pub fn len(&self) -> Option<u32> {
        match self {
            Allowlist::Any => None,
            Allowlist::List(payees) => Some(payees.len()),
        }
    }

    /// True when the allowlist permits nobody at all.
    pub fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Env};

    #[test]
    fn any_allows_everyone() {
        let env = Env::default();
        assert!(Allowlist::Any.allows(&Address::generate(&env)));
        assert_eq!(Allowlist::Any.len(), None);
        assert!(!Allowlist::Any.is_empty());
    }

    #[test]
    fn list_allows_only_its_members() {
        let env = Env::default();
        let listed = Address::generate(&env);
        let other = Address::generate(&env);
        let allowlist = Allowlist::List(Vec::from_array(&env, [listed.clone()]));

        assert!(allowlist.allows(&listed));
        assert!(!allowlist.allows(&other));
        assert_eq!(allowlist.len(), Some(1));
    }

    #[test]
    fn empty_list_allows_nobody() {
        let env = Env::default();
        let allowlist = Allowlist::List(Vec::new(&env));

        assert!(!allowlist.allows(&Address::generate(&env)));
        assert!(allowlist.is_empty());
    }
}
