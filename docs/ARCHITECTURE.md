# Architecture

Three crates, one job: decide on-chain whether a spend is authorized.

```
contracts/prutah-account/   the custom account contract (cdylib → Wasm)
  src/lib.rs                __check_auth, the admin API, storage
  src/owners.rs             owner key set and threshold
  src/auth_test.rs          invariant suite over the authorization rules
  src/owner_test.rs         threshold arithmetic
  src/e2e_test.rs           real token, real signed auth entry
  src/test.rs               admin API through mock_all_auths

policy/                     pure evaluation logic (rlib, no storage)
  src/lib.rs                evaluate()
  src/rules.rs              Policy, validation, fingerprint
  src/budget.rs             windows and checked spend accounting
  src/allowlist.rs          payee sets
  src/window.rs             window lengths
  src/reject.rs             typed refusal reasons
  src/templates.rs          ready-made policy shapes

events/                     the audit surface (rlib)
  src/lib.rs                emit functions
  src/topics.rs             topic names, in one place
```

## Why `policy` is a separate crate

It holds no storage and makes no cross-contract calls. Given a `Policy`
snapshot, a clock, and a payment, it returns a decision — nothing else.

That buys two things. The rules are unit-testable without a ledger, so the
budget arithmetic has forty-odd tests that run in milliseconds. And the
boundary is a forcing function: anything needing storage cannot quietly end
up in the evaluator, where it would run on every payment inside the
instruction budget.

## The two signer classes

```
                   owner keys (N-of-M)
                          │ administers
                          ▼
┌────────────────────────────────────────────────────┐
│ prutah_account                                     │
│                                                    │
│  __check_auth(payload, signature, contexts)        │
│    ├─ Signature::Owner(sigs)                       │
│    │    verify_owner_signatures → threshold met?   │
│    │                                               │
│    └─ Signature::Agent(key, sig)                   │
│         ed25519_verify                             │
│         authorize_transfers                        │
│           ├─ agent registered?                     │
│           ├─ contexts non-empty?                   │
│           ├─ each context a 3-arg transfer?        │
│           └─ policy::evaluate per transfer         │
│                → charge budgets, emit spend        │
│                → or emit reject and fail           │
└────────────────────────────────────────────────────┘
```

Owner keys administer and never spend through policy. Agent keys spend
under policy and can administer nothing. That separation is not enforced by
a permission table — it falls out of context classification, so an admin
function added tomorrow is covered without anyone updating a denylist.

## Storage

| Key | Storage | Holds |
| --- | --- | --- |
| `Owner` | instance | `OwnerSet` — keys and threshold |
| `PendingOwner` | instance | proposed set and its unlock time |
| `Agents` | instance | the index of registered agent keys |
| `Agent(key)` | persistent | that agent's `Policy` and pause flag |

Agent state is persistent and per-key, so one agent's spending never
contends with another's. The index is instance storage and bounded at
`MAX_AGENTS`, because it is read whole on every registration.

TTLs are extended on every write, and inside `__check_auth` for the
spending agent's own entry. Expiry fails closed — a missing entry is a
refused signature — so this is availability rather than security. It still
matters: an entry that lapsed mid-run is indistinguishable from a
revocation, and the operator cannot tell those apart from the failure.

## The evaluation order

`policy::evaluate` checks in this order, and the order is load-bearing:

1. `amount > 0` — a negative amount subverts every check below it
2. `active` — pause folded in by the caller
3. `valid_until`
4. asset permitted
5. payee allowlisted
6. per-transaction cap
7. every budget window, charged as it goes

The first five are cheap and reject the common misconfigurations before any
arithmetic runs. Budgets go last because they are the only step that
produces state to persist.

## What the contract deliberately does not do

- **Store history.** It emits events; indexing them is `backend`'s job.
- **Know about domains, URLs, or x402.** It enforces addresses, because an
  address is what the chain can verify.
- **Expose a `spend()` function.** There is no bespoke payment path to
  forget to police — enforcement is at the signature, so any transfer the
  agent key signs is evaluated, including ones built by other tooling.

## Testing layers

| Layer | What it proves | Cost |
| --- | --- | --- |
| `policy` unit tests | the rules are right | microseconds |
| `auth_test` | the rules are applied at the enforcement point | milliseconds |
| `owner_test` | the threshold cannot be hollowed out | milliseconds |
| `e2e_test` | the account is wired into the protocol's auth path | ~100ms |

`e2e_test` is the one to run first after an SDK upgrade. If the wiring
breaks, every rule in `policy` becomes decoration and no other test notices.
