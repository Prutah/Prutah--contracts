//! The owner half of `__check_auth`: threshold arithmetic, and the ways a
//! threshold can be made to mean less than it says.

use crate::{Error, OwnerSet, OwnerSignature, PrutahAccount, PrutahAccountClient, MAX_OWNERS};
use ed25519_dalek::{Signer, SigningKey};
use soroban_sdk::{testutils::Ledger, Address, Bytes, BytesN, Env, Vec};

const PAYLOAD: [u8; 32] = [4u8; 32];

fn signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn public(env: &Env, key: &SigningKey) -> BytesN<32> {
    BytesN::from_array(env, &key.verifying_key().to_bytes())
}

fn signature(env: &Env, key: &SigningKey) -> OwnerSignature {
    OwnerSignature {
        key: public(env, key),
        signature: BytesN::from_array(env, &key.sign(&PAYLOAD).to_bytes()),
    }
}

struct Account {
    env: Env,
    id: Address,
}

fn account_with(threshold: u32, seeds: &[u8]) -> Account {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, PrutahAccount);

    let mut keys = Vec::new(&env);
    for seed in seeds {
        keys.push_back(public(&env, &signing_key(*seed)));
    }
    PrutahAccountClient::new(&env, &id).initialize_multisig(&keys, &threshold);

    Account { env, id }
}

impl Account {
    fn verify(&self, signatures: &[OwnerSignature]) -> Result<(), Error> {
        let mut list = Vec::new(&self.env);
        for signature in signatures {
            list.push_back(signature.clone());
        }
        let payload = Bytes::from_array(&self.env, &PAYLOAD);
        self.env.as_contract(&self.id, || {
            crate::verify_owner_signatures(&self.env, &payload, &list)
        })
    }
}

#[test]
fn a_single_owner_account_needs_one_signature() {
    let a = account_with(1, &[1]);
    assert_eq!(a.verify(&[signature(&a.env, &signing_key(1))]), Ok(()));
    assert_eq!(a.verify(&[]), Err(Error::ThresholdNotMet));
}

#[test]
fn two_of_three_needs_two_distinct_owners() {
    let a = account_with(2, &[1, 2, 3]);

    assert_eq!(
        a.verify(&[signature(&a.env, &signing_key(1))]),
        Err(Error::ThresholdNotMet)
    );
    assert_eq!(
        a.verify(&[
            signature(&a.env, &signing_key(1)),
            signature(&a.env, &signing_key(2)),
        ]),
        Ok(())
    );

    // More than the threshold is fine — the rule is a floor, not an exact
    // count, or a third owner co-signing would break the transaction.
    assert_eq!(
        a.verify(&[
            signature(&a.env, &signing_key(1)),
            signature(&a.env, &signing_key(2)),
            signature(&a.env, &signing_key(3)),
        ]),
        Ok(())
    );
}

#[test]
fn one_owner_cannot_meet_a_threshold_of_two_by_signing_twice() {
    let a = account_with(2, &[1, 2, 3]);

    // The whole value of a 2-of-3 is that one stolen key is not enough.
    assert_eq!(
        a.verify(&[
            signature(&a.env, &signing_key(1)),
            signature(&a.env, &signing_key(1)),
        ]),
        Err(Error::DuplicateOwnerSignature)
    );
}

#[test]
fn a_key_outside_the_set_cannot_pad_the_count() {
    let a = account_with(2, &[1, 2]);

    assert_eq!(
        a.verify(&[
            signature(&a.env, &signing_key(1)),
            signature(&a.env, &signing_key(99)),
        ]),
        Err(Error::UnknownOwnerKey)
    );
}

#[test]
fn an_owner_set_that_could_never_sign_is_refused() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, PrutahAccount);
    let client = PrutahAccountClient::new(&env, &id);

    let one = Vec::from_array(&env, [public(&env, &signing_key(1))]);

    // A threshold nothing can reach locks the account out of its own
    // administration forever: no revocation, no rotation, no recovery.
    assert_eq!(
        client.try_initialize_multisig(&one, &2),
        Err(Ok(Error::ThresholdUnreachable))
    );
    assert_eq!(
        client.try_initialize_multisig(&one, &0),
        Err(Ok(Error::ThresholdTooLow))
    );
    assert_eq!(
        client.try_initialize_multisig(&Vec::new(&env), &1),
        Err(Ok(Error::OwnerSetEmpty))
    );
}

#[test]
fn a_repeated_key_cannot_inflate_an_owner_set() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, PrutahAccount);
    let key = public(&env, &signing_key(1));

    // "2 of 3" built from the same key twice is a 2 of 2 that one person
    // satisfies alone — which is exactly what the duplicate-signature check
    // is there to prevent, so it must not be reachable by configuration.
    assert_eq!(
        PrutahAccountClient::new(&env, &id).try_initialize_multisig(
            &Vec::from_array(&env, [key.clone(), key, public(&env, &signing_key(2))]),
            &2,
        ),
        Err(Ok(Error::DuplicateOwnerKey))
    );
}

#[test]
fn an_owner_set_larger_than_the_ceiling_is_refused() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, PrutahAccount);

    let mut keys = Vec::new(&env);
    for seed in 0..=MAX_OWNERS {
        keys.push_back(public(&env, &signing_key(seed as u8)));
    }

    assert_eq!(
        PrutahAccountClient::new(&env, &id).try_initialize_multisig(&keys, &1),
        Err(Ok(Error::TooManyOwners))
    );
}

#[test]
fn rotation_can_change_the_threshold_of_the_same_keys() {
    let a = account_with(1, &[1, 2, 3]);
    let client = PrutahAccountClient::new(&a.env, &a.id);

    let keys = client.get_owners().keys;
    client.rotate_owners(&keys, &3);

    a.env
        .ledger()
        .with_mut(|ledger| ledger.timestamp = 48 * 60 * 60);
    client.finalize_rotate_owner();

    assert_eq!(client.get_owners(), OwnerSet { keys, threshold: 3 });
}

#[test]
fn an_account_can_only_be_initialized_once_by_either_door() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, PrutahAccount);
    let client = PrutahAccountClient::new(&env, &id);

    client.initialize(&public(&env, &signing_key(1)));

    // Both entry points write the same storage key, so neither can be used
    // to take over an account the other already claimed.
    assert_eq!(
        client.try_initialize(&public(&env, &signing_key(2))),
        Err(Ok(Error::AlreadyInitialized))
    );
    assert_eq!(
        client
            .try_initialize_multisig(&Vec::from_array(&env, [public(&env, &signing_key(2))]), &1,),
        Err(Ok(Error::AlreadyInitialized))
    );

    assert_eq!(
        client.get_owners(),
        OwnerSet::single(&env, public(&env, &signing_key(1)))
    );
}

#[test]
fn initialize_is_the_single_key_form_of_initialize_multisig() {
    let single = account_with(1, &[1]);
    let env = Env::default();
    env.mock_all_auths();
    let sugar = env.register_contract(None, PrutahAccount);
    let sugar_client = PrutahAccountClient::new(&env, &sugar);
    sugar_client.initialize(&public(&env, &signing_key(1)));

    // The sugar must not quietly produce a different owner set from the
    // explicit call — it is the path the deploy script takes.
    assert_eq!(
        PrutahAccountClient::new(&single.env, &single.id)
            .get_owners()
            .threshold,
        sugar_client.get_owners().threshold
    );
    assert_eq!(sugar_client.get_owners().keys.len(), 1);
}

#[test]
fn an_uninitialized_account_administers_nothing() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, PrutahAccount);
    let client = PrutahAccountClient::new(&env, &id);

    // No owner set means no signature can meet a threshold, so there is no
    // window between deploy and initialize in which anything is spendable.
    assert_eq!(client.try_get_owners(), Err(Ok(Error::NotInitialized)));
    assert_eq!(client.get_pending_owner(), None);
    assert_eq!(client.agent_count(), 0);
}
