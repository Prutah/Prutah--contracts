# Invariants

The properties this contract exists to hold. Every one is enforced in code
and pinned by a named test; a change that weakens one needs an explicit
argument in the PR's invariant-impact note.

These are stated as things that are true *no matter what the off-chain
world does*. Assume the agent's key is stolen, `payer-sdk` is patched out,
the backend is lying, and the transaction is hand-built by an attacker.
What is left is what these say.

---

## I1 — No spend exceeds any budget window

No sequence of authorized payments can push a budget's `spent` above its
`cap` within one window.

**Where:** `policy::evaluate` → `Budget::try_spend`
**Pinned by:** `spend_accumulates_across_transactions_until_the_budget_is_gone`,
`try_spend_allows_exactly_the_remaining_headroom`,
`try_spend_refuses_instead_of_overflowing`

Corners that make this less obvious than it sounds:

- **Multiple contexts in one transaction.** Each transfer is charged before
  the next is evaluated, so splitting a payment across two contexts does not
  get two budgets' worth. (`several_transfers_in_one_transaction_are_all_charged`)
- **Partial failure.** If any context fails, nothing is persisted — a
  rejected authorization leaves no spend behind and grants none.
  (`a_rejected_context_rolls_back_the_whole_authorization`)
- **Overflow.** `spent + amount` is checked. A cap near `i128::MAX` with a
  large amount refuses rather than wrapping `spent` negative, which would
  refill the budget instead of exhausting it.
- **Negative amounts.** Refused before any other rule, because charging one
  would subtract from `spent`.
- **Window rollover.** The window advances by whole windows from its
  original anchor, so headroom returns on a fixed grid and not on a schedule
  the agent's own traffic determines.

## I2 — An agent cannot administer anything

An agent key cannot change its own policy, its pause state, the agent set,
or the owner set.

**Where:** `authorize_transfers` — every administrative entry point is a
non-transfer context, and the agent branch refuses anything that is not a
three-argument `transfer`.
**Pinned by:** `an_agent_cannot_administer_itself`

This falls out of classification rather than being enforced by a list of
forbidden function names, which is the point: a new admin function added
tomorrow is covered without anyone remembering to add it to a denylist.

## I3 — Revoked means rejected, on the next ledger

After `remove_agent`, the key authorizes nothing. There are no outstanding
approvals to hunt down and no grace period.

**Where:** `authorize_transfers` — the state lookup misses and the
authorization fails.
**Pinned by:** `a_revoked_key_is_dead_immediately`, `a_revoked_agent_cannot_move_tokens`

`pause` is the reversible form of the same thing, and keeps the budget
accounting so unpausing does not hand back a fresh window.

## I4 — Unknown contexts fail closed

Any auth context that is not a token `transfer(from, to, amount)` fails the
whole authorization.

**Where:** `extract_transfer`
**Pinned by:** `an_agent_cannot_hand_out_an_allowance`,
`a_transfer_shaped_call_with_the_wrong_arity_is_refused`,
`a_signature_authorizing_nothing_is_refused`

The two that would otherwise be holes:

- `approve` would create a standing allowance that no later payment ever
  runs past policy. One approve converts a budgeted agent into an
  unbudgeted one.
- A four-argument function also called `transfer`, on some other contract,
  would have its arguments read out of the wrong slots. Matching the name
  alone does not identify a function.

## I5 — Deny by default, in every dimension

An empty asset list permits no assets. An empty allowlist permits no
payees. An agent with no registered policy signs nothing. A policy that has
expired or been paused authorizes nothing.

**Where:** `policy::evaluate`, `Allowlist::allows`, `Policy::allows_asset`
**Pinned by:** `assets_deny_by_default`, `empty_list_allows_nobody`,
`an_unregistered_key_authorizes_nothing`

The reverse — `budgets` being empty meaning *no budget limit* — is the one
place an empty collection is permissive, and it is deliberate: the
per-transaction cap and the allowlist still apply, and an operator who
wants no budget should not have to invent one.

## I6 — A threshold means distinct owners

An owner set requiring N signatures cannot be satisfied by fewer than N
distinct keys from that set.

**Where:** `verify_owner_signatures`, `OwnerSet::validate`
**Pinned by:** `one_owner_cannot_meet_a_threshold_of_two_by_signing_twice`,
`a_key_outside_the_set_cannot_pad_the_count`,
`a_repeated_key_cannot_inflate_an_owner_set`

Both directions matter. A repeated signature must not count twice, and a
repeated *key in the set* must not be configurable, or the set is smaller
than it looks.

## I7 — Rotation cannot outrun the timelock

A new owner set takes effect no earlier than `ROTATION_TIMELOCK_SECONDS`
after it was proposed, and a proposal is visible from the moment it is made.

**Where:** `rotate_owners`, `finalize_rotate_owner`
**Pinned by:** `rotation_does_not_take_effect_before_its_timelock`,
`a_second_rotation_proposal_replaces_the_first_and_restarts_the_clock`

The timelock exists so a compromised owner key cannot lock the legitimate
owner out before they notice. It is only worth anything if somebody is
watching, which is why `rotation_started` carries `unlock_at` and is the
event to alert on.

## I8 — Enforcement is at the signature, not in software

A payment the agent's key signs is policed regardless of what built it.
There is no unpoliced code path.

**Where:** `__check_auth`
**Pinned by:** `an_agent_signature_moves_real_tokens_and_a_policy_breach_does_not`

This is the one that cannot be checked by reading the policy crate, because
it is a claim about wiring: a real token, a real `require_auth`, a real
signed authorization entry. If it were false, every other invariant here
would be decoration.

---

## Writing an invariant-impact note

For each invariant above, state one of:

- **unaffected** — the change cannot influence it
- **newly enforced** — the change adds a check that strengthens it
- **weakened** — the change makes it conditional, narrower, or removes it

A weakened invariant needs an argument for why that is acceptable and what
now bounds the blast radius instead. "The SDK does that for us" is not an
argument unless you can name the check.
