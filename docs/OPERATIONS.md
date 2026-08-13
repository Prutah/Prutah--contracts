# Operations runbook

What to do, in order, when something needs doing. Every command assumes
`stellar-cli` and a funded identity; see `CONTRIBUTING.md` for setup.

Set these once per shell:

```bash
export CONTRACT_ID=C...         # the account contract
export OWNER=prutah-owner       # a stellar-cli identity in the owner set
export NETWORK=testnet
```

---

## An agent is misbehaving right now

**Pause it.** Reversible, keeps the accounting, takes effect on the next
ledger.

```bash
./scripts/pause-agent.sh $AGENT_PUBKEY
```

Pausing does not reset budgets. Unpausing resumes into the same window with
the same `spent`, so an agent cannot be pause-cycled into a fresh budget.

**If the key is compromised rather than merely wrong, revoke instead.**

```bash
./scripts/revoke-agent.sh $AGENT_PUBKEY
```

Revocation is permanent for that key. There are no outstanding approvals to
clean up — nothing was ever approved in advance, which is the point of
enforcing at the signature.

Re-registering the same key later starts it from a fresh policy and fresh
accounting. If you are revoking because a key leaked, register a new key
rather than re-registering the old one.

## An agent is out of budget

Check whether it is really out, or whether the window has rolled:

```bash
./scripts/inspect-account.sh
```

`get_budget_state` reports headroom with windows already rolled to now, so
what you see is what the next payment would see.

If it genuinely needs more, raise the cap — but read the next section
first, because the obvious way to do it also refills the budget.

## Raising or lowering a cap without refilling the budget

`update_policy` replaces the whole struct, **including the accounting**.
Passing a fresh `Budget::new(...)` sets `spent` back to zero and hands the
agent a full window immediately.

To change a cap and keep the accounting, read the current budgets and carry
`spent` and `window_start` across:

```bash
stellar contract invoke --id $CONTRACT_ID --source $OWNER --network $NETWORK \
  -- get_budget_state --agent $AGENT_PUBKEY
```

Then build the replacement with the same `spent` and `window_start` and only
`cap` changed. Tightening below what has already been spent is fine: it
reads as zero headroom, not negative.

## The owner key is compromised

Time matters here; the rotation timelock is 48 hours.

1. **Check for a rotation you did not start.**

   ```bash
   stellar contract invoke --id $CONTRACT_ID --network $NETWORK \
     -- get_pending_owner
   ```

   If there is one, `cancel_rotate_owner` immediately. This does not stop an
   attacker proposing again — it buys you the wall-clock time to do steps 2
   and 3.

2. **Revoke every agent.** `list_agents` then `remove_agent` each. This
   stops outflow while you sort out ownership.

3. **Move the balance** to an account the attacker does not control. The
   contract holds tokens; nothing about it prevents the owner set from
   moving them, which is exactly why step 1 buys the time.

4. **Rotate to a key they do not have**, and wait out the timelock. If they
   propose a competing rotation, the last proposal wins and restarts the
   clock — so whoever can keep proposing longest wins. That is a real
   limitation of a timelock with a single compromised owner set, and the
   answer is a threshold above one.

## Setting up a multisig owner set

For anything holding real money, do not run a 1-of-1:

```bash
stellar contract invoke --id $CONTRACT_ID --source $OWNER --network $NETWORK \
  -- initialize_multisig --keys '["<key1>","<key2>","<key3>"]' --threshold 2
```

A 2-of-3 means one stolen key cannot rotate ownership, revoke your agents,
or rewrite a policy. It also means losing one key is survivable — a 3-of-3
turns any lost key into a permanently locked account, because there is no
recovery path from a threshold nothing can meet.

Existing accounts can move to a threshold with `rotate_owners`, which is
timelocked like any other ownership change.

## Adding a new agent

```bash
./scripts/register-agent.sh $AGENT_PUBKEY
```

The script registers a deliberately small starter policy. Edit it before
using it for anything real — read `docs/POLICY.md` first, particularly the
part about empty collections.

Sanity-check the registration before handing the key to anything:

```bash
stellar contract invoke --id $CONTRACT_ID --network $NETWORK \
  -- can_spend --agent $AGENT_PUBKEY --payee $PAYEE --asset $ASSET --amount 1
```

`null` means it would go through. Anything else is the rule that would
refuse — `BadAsset` here almost always means an empty `assets` list.

## Reading the audit trail

The contract emits; it stores no history. For "what has this agent spent",
query `backend`. For "what did it *try* to spend", you need the reject
events, which live in failed transactions' diagnostic events — see
`docs/EVENTS.md`.

## Before a mainnet deploy

- Owner set is a threshold above one, and the keys are held by different
  people on different hardware.
- Every agent policy has an expiry, unless there is a reason it should
  outlive whoever set it up.
- `rotation_started` is wired to an alert that pages someone.
- The Wasm hash you deployed matches a CI build of a reviewed commit.
