# Event reference

What `prutah_account` emits, and what an indexer should do with it. This is
the contract `backend` builds against; the shapes here are pinned by tests
in `events/src/test.rs`.

Every event's first topic is `prutah`, so one subscription catches the
whole suite.

## Topics

| Topics | Payload |
| --- | --- |
| `("prutah", "spend")` | `(agent, payee, asset, amount, budgets)` |
| `("prutah", "reject")` | `(agent, payee, asset, amount, reason)` |
| `("prutah", "policy")` | `(agent, old_hash, new_hash)` |
| `("prutah", "agent_added")` | `agent` |
| `("prutah", "agent_removed")` | `agent` |
| `("prutah", "paused")` | `agent` |
| `("prutah", "unpaused")` | `agent` |
| `("prutah", "initialized")` | `(owner_keys, threshold)` |
| `("prutah", "rotation_started")` | `(new_owner_keys, threshold, unlock_at)` |
| `("prutah", "rotation_cancelled")` | `new_owner_keys` |
| `("prutah", "owner_rotated")` | `(old_owner_keys, new_owner_keys)` |

`agent` is always a 32-byte ed25519 public key. Every event carries it (or
the owner set, for account-level events), so one agent's activity can be
filtered out of an account shared by several.

## spend

Emitted once per authorized transfer, *inside* the authorization. A
transaction with three transfers emits three.

`budgets` is the state **after** the charge, so remaining headroom is
`cap - spent` per entry without replaying history. The contract stores no
history of its own; that is the indexer's job.

Note that a `spend` event means the payment was *authorized*, and the
authorization is part of the transaction. If the transaction fails for an
unrelated reason afterwards, the event is rolled back with it — you will
not see a spend for a payment that did not happen.

## reject

Emitted on the refusal path, immediately before the authorization fails.
`reason` is one of:

| Reason | Meaning | Retry helps? |
| --- | --- | --- |
| `OverBudget` | Does not fit some window | **Yes**, after the window rolls |
| `OverCap` | Exceeds the per-transaction cap | No |
| `NotAllowlisted` | Payee is not permitted | No |
| `BadAsset` | Token is not permitted | No |
| `Expired` | Policy's `valid_until` has passed | No |
| `Paused` | Agent paused, or policy inactive | No |
| `InvalidAmount` | Amount is zero or negative | No |
| `NotRegistered` | No policy for this key (`can_spend` only) | No |

Only `OverBudget` clears on its own. An agent retrying anything else is
burning fees, which is worth an alert in itself.

Because a rejected authorization fails the transaction, a `reject` event is
only observable in the failed transaction's diagnostic events — not in the
ledger's applied event stream. Index them from transaction metadata if you
want the "what did this agent try" trail, which is the trail that matters
after an incident.

## policy

`old_hash` and `new_hash` are sha256 over `Policy::fingerprint`, which
covers everything that decides what an agent may spend — caps, window
lengths, assets, the allowlist, expiry, the active flag — and deliberately
ignores accounting. Spending is not a policy change and must not read as
one.

Equal hashes across an update mean the mandate did not change. To show
*what* changed, read the policy: `get_policy(agent)` returns the whole
struct, and events are not the place to keep a second copy of queryable
state.

## Ownership events

`rotation_started` is the one to alert on. The 48-hour timelock only buys
time if somebody is watching — a rotation nobody initiated means the owner
key is compromised, and the window to cancel and move funds is exactly
`unlock_at - now`.

`rotation_started` carries the threshold as well as the keys, because
rotating a 2-of-3 to a 1-of-3 is a loosening that the key list alone would
not reveal.

## Alerts worth building

- **`rotation_started` at all.** Always. Page someone.
- **`reject` with a non-transient reason, repeatedly.** A misconfigured
  agent, or one being probed.
- **`spend` crossing a fraction of a window cap** — 80% of monthly is the
  usual one. Computable from the `budgets` payload with no state of your own.
- **`agent_added`.** New spend authority on the account.
- **A `spend` from an agent with no recent traffic.** Not suspicious on its
  own; useful joined against whatever runs the agent.
