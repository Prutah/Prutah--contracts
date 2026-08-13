# Writing a policy

A policy is data, not code. This is what each field means, what happens
when you leave it empty, and the mistakes that produce a policy looser than
the one you meant to write.

## The struct

```rust
pub struct Policy {
    pub budgets: Vec<Budget>,      // per-window caps, composed with AND
    pub allowlist: Allowlist,      // Any | List(payees)
    pub per_tx_cap: i128,          // largest single payment
    pub assets: Vec<Address>,      // tokens this agent may spend
    pub valid_until: Option<u64>,  // hard expiry, ledger time
    pub active: bool,              // master switch
}

pub struct Budget {
    pub cap: i128,
    pub window: Window,            // Hourly | Daily | Weekly | Monthly
    pub spent: i128,               // accounting — set 0 on a new policy
    pub window_start: u64,         // accounting — set 0 on a new policy
}
```

`spent` and `window_start` are accounting state the contract writes back.
You set them to zero and never touch them again.

## Empty collections

This is the part people get wrong, because the two cases read in opposite
directions:

| Field | Empty means |
| --- | --- |
| `assets` | **Nothing.** The agent can spend no token at all. |
| `allowlist: List([])` | **Nobody.** The agent can pay no one. |
| `budgets` | **No budget limit.** The per-tx cap and allowlist still apply. |

`assets: []` is the single most common mistake in a hand-written policy: it
registers an agent that looks configured and refuses every payment with
`BadAsset`.

Empty `budgets` being permissive is deliberate. An operator who wants "no
monthly ceiling, just 5 USDC a call" should not have to invent a number,
and the per-transaction cap is still a real bound.

## Use the templates

`policy::templates` covers the shapes people actually ask for, and each one
is deny-by-default in the dimensions it does not name:

```rust
use policy::templates;

templates::locked(&env);                                  // spends nothing
templates::daily(&env, &usdc, 500_000_000, 50_000_000);   // one cap, any payee
templates::metered(&env, &usdc, 50_000_000, 500_000_000, 10_000_000);
templates::pinned(&env, &usdc, payees, 5_000_000_000, 50_000_000);
templates::expiring(templates::daily(...), valid_until);
```

Hand-assembling the struct fails *loose* — an empty allowlist typed as
`Any`, a budget accidentally pre-credited — and that failure is silent
until it costs money.

## Composing budgets

Budgets are ANDed. A payment must fit every window.

```rust
budgets: vec![
    Budget::new(50_000_000, Window::Hourly),
    Budget::new(500_000_000, Window::Daily),
]
```

A single daily cap does not bound a burst. An agent that has been
prompt-injected spends the entire day's budget in the first hour and never
leaves policy. Stacking an hourly cap under the daily one is what makes
"how much can this go wrong in the next ten minutes" a bounded question.
That is what `templates::metered` builds.

Windows nest — hourly divides daily divides weekly and monthly — so a stack
means something stable rather than drifting relative to itself.

## Window semantics

A window is a fixed-length span anchored at `window_start`, not a calendar
day. There are no timezones on chain and adding them would put date logic
inside `__check_auth`.

Rollover is lazy: nothing runs on a schedule. The first payment after a
boundary rolls the window, and the new start snaps to the grid anchored at
the original start rather than to the moment of the payment — so a daily
budget refills at the same time every day, whether or not the agent has
been busy.

Consequence worth knowing: an agent can spend a full window's cap at
23:59 and another full cap at 00:01. Every fixed-window scheme has this
edge; the fix, if you care, is a shorter window stacked underneath.

## Allowlists are addresses

`Allowlist::List` holds payee **addresses**. Domain allowlisting
("api.example.com") is off-chain: `payer-sdk` resolves the domain to an
address before signing, and the chain enforces the address, because an
address is what the chain can verify.

`Allowlist::Any` is not reckless by itself — with a per-transaction cap and
a budget, the blast radius is money rather than counterparty, which is
often exactly the right trade for an agent that shops around APIs.

## Expiry

`valid_until` is inclusive of its last second: a policy valid until T
authorizes at T and refuses at T+1.

Prefer an expiry over a reminder to revoke. A mandate that lapses on its
own is safe when everyone forgets about it; a mandate that requires someone
to remember is not.

## Validation

`Policy::validate(now)` runs on `add_agent` and `update_policy`. It refuses
policies whose numbers cannot mean anything — negative caps, pre-credited
spend — and policies too large to evaluate within the instruction budget
(`MAX_BUDGETS` 8, `MAX_PAYEES` 64, `MAX_ASSETS` 8).

It deliberately does **not** refuse a policy that permits nothing. A zero
cap, an empty allowlist and `active: false` are all legitimate: parking an
agent without discarding its accounting is a thing operators want.

## Changing a policy

`update_policy` replaces the whole struct and takes effect on the next
authorization. Tightening is immediate — there is no delay for an attacker
to race.

Two things to know:

- Replacing `budgets` replaces the accounting with it. Passing
  `Budget::new(...)` resets `spent` to zero and hands the agent a fresh
  window. To tighten a cap without refilling, carry the existing `spent`
  and `window_start` across from `get_budget_state`.
- Tightening a cap below what has already been spent is allowed and reads
  as zero headroom, never as negative headroom that could be given back.

## Checking before you pay

```rust
account.can_spend(&agent, &payee, &asset, &amount)  // None == would go through
account.get_budget_state(&agent)                    // headroom, windows already rolled
```

`can_spend` runs the same evaluator over the same policy, so its answer
matches enforcement at the moment you ask. It is still a forecast — budgets
move, windows roll, an owner can tighten a policy between the check and the
payment — so treat a rejection from `__check_auth` as the real answer and
this as the way to avoid paying a fee to learn it.
