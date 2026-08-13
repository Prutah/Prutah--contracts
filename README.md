# Prutah--contracts

The on-chain policy engine of the Prutah suite — Soroban smart-account policies that make it cryptographically impossible for an AI agent to spend outside its mandate: per-period budgets, merchant allowlists, per-transaction caps, and instant revocation.

![License](https://img.shields.io/badge/license-Apache--2.0-blue)
[![CI](https://github.com/Prutah/Prutah--contracts/actions/workflows/ci.yml/badge.svg)](https://github.com/Prutah/Prutah--contracts/actions/workflows/ci.yml)
![Network](https://img.shields.io/badge/stellar-soroban-brightgreen)
![Status](https://img.shields.io/badge/status-pre--audit-orange)

Part of **Prutah** — the full-stack x402 agent-payments suite for Stellar. Prutah (פרוטה) is the Hebrew word for a small coin — historically the smallest unit of currency in circulation, minted for amounts too small to matter to anyone but the ledger. This repo is where that accounting lives: the rules that decide, down to the last prutah, whether a spend is authorized. See the umbrella repo for the big picture; `payer-sdk` is this repo's primary consumer.

## The Problem This Repo Solves

x402 lets AI agents pay for APIs autonomously with stablecoin micropayments. That immediately raises the question every operator asks before giving an agent a funded key: "What stops it from draining the wallet?"

Application-layer guardrails — a budget check inside the agent's code — are not an answer. Agents get prompt-injected, SDKs get bypassed, code has bugs, and a raw Stellar keypair can sign anything. If policy lives in software the agent runs, the agent (or whoever hijacks it) can route around it.

Prutah's answer: policy lives in the account itself. Stellar's smart-account architecture lets a Soroban contract be the account, with authorization decided by the contract's own `__check_auth` logic. The agent's key becomes a scoped signer on a policy-governed account. When the agent tries to sign a payment that exceeds its budget, pays an unlisted merchant, or breaches its per-transaction cap, the signature is rejected at the protocol level — not by our SDK, not by a server, by the network's authorization check itself.

The security claim of the entire Prutah suite reduces to this repo: the agent's key cannot spend outside policy, even if every line of off-chain code is compromised.

## What Lives Here / What Doesn't

**Here:** the smart-account contract, the policy modules (budget, allowlist, caps, time rules), spend accounting, revocation, and the events that make audit trails possible.

**Not here:** x402 message handling and payment construction (→ `core`), the agent-facing SDK that builds and submits transactions (→ `payer-sdk`), indexing and alerting (→ `backend`), and the policy-management UI (→ `dashboard`). This repo has one job: decide, on-chain, whether a spend is authorized.

## Architecture

```
                       owner key (human / org multisig)
                                   │ administers
                                   ▼
┌─────────────────────────────────────────────────────────────┐
│  prutah_account            (custom account contract)         │
│  __check_auth(payload, signatures, auth_context)             │
│     │ owner signature?  → full authority                     │
│     │ agent signature?  → consult policy for that agent      │
│     ▼                                                        │
│  policy evaluation:                                          │
│    budget window ✓   allowlist ✓   per-tx cap ✓   active ✓   │
│    → authorize + record spend        else → REJECT           │
└─────────────────────────────────────────────────────────────┘
          ▲ holds                         │ emits
   USDC / EURC balances            spend / policy events → backend indexer
          ▲ spends via
   x402 payments built by payer-sdk, signed by the agent key
```

One account, two classes of signer: owner keys (human or org multisig, full authority, manage policies) and agent keys (can only trigger payments that pass their attached policy). Multiple agents, each with an independent policy, can share one funded account.

## The Contracts

### 1. `prutah_account` — the custom account

The Soroban custom-account contract that is the agent's wallet. Implements `__check_auth`, the function the Stellar network invokes to decide whether a signature authorizes a transaction.

| Function | Auth | Purpose |
| --- | --- | --- |
| `__check_auth(signature_payload, signatures, auth_contexts)` | protocol | The enforcement point: verifies the signature, identifies the signer class, and — for agent keys — evaluates the attached policy against the payment in `auth_contexts`. Rejection here is a failed transaction, full stop. |
| `initialize(owner)` / `initialize_multisig(keys, threshold)` | once | Sets the owner set. One key with a threshold of one is the ordinary case |
| `add_agent(agent_pubkey, policy)` | owner | Registers an agent key with its policy |
| `remove_agent(agent_pubkey)` | owner | Instant revocation — the key is dead on the next ledger |
| `update_policy(agent_pubkey, policy)` | owner | Replace an agent's policy (tightening applies immediately; see design notes) |
| `pause(agent_pubkey)` / `unpause(agent_pubkey)` | owner | Emergency stop without deleting policy state |
| `rotate_owner(new_owner)` / `rotate_owners(keys, threshold)` | owner (timelocked) | Propose a new owner set |
| `cancel_rotate_owner()` | owner | Withdraw a rotation still inside its timelock |
| `finalize_rotate_owner()` | anyone | Complete a rotation whose timelock has elapsed |
| `get_owners()` / `get_pending_owner()` | — | Read the owner set, and any rotation in flight |
| `list_agents()` / `agent_count()` | — | Enumerate registered agents |
| `get_policy(agent)` / `get_budget_state(agent)` | — | Read a policy, and headroom with windows already rolled |
| `can_spend(agent, payee, asset, amount)` | — | Dry run: `None` would go through, `Some(reason)` is the rule that refuses |

Owner keys administer and never spend through policy. Agent keys spend
under policy and administer nothing — not because a permission table says
so, but because every administrative call is a non-transfer context, which
the agent branch of `__check_auth` refuses by construction.

### 2. `policy` — the rule set (library crate, evaluated inside `__check_auth`)

A policy is a declarative struct, not code — agents and dashboards can read exactly what an agent may do:

```rust
pub struct Policy {
    pub budgets: Vec<Budget>,        // e.g. 50 USDC / day AND 500 USDC / month
    pub allowlist: Allowlist,        // payee addresses; Any | List
    pub per_tx_cap: i128,            // max single payment
    pub assets: Vec<Address>,        // which tokens the agent may spend (USDC, EURC)
    pub valid_until: Option<u64>,    // hard expiry (ledger time)
    pub active: bool,
}

pub struct Budget {
    pub cap: i128,
    pub window: Window,              // Hourly | Daily | Weekly | Monthly (ledger-time based)
    pub spent: i128,                 // accounted on every authorized payment
    pub window_start: u64,
}
```

Hand-assembling that struct fails *loose* — an empty allowlist typed as
`Any`, a budget accidentally pre-credited with spend — so `policy::templates`
covers the shapes people actually ask for:

```rust
templates::daily(&env, &usdc, 500_0000000, 50_0000000);   // one cap, any payee
templates::metered(&env, &usdc, 50_0000000, 500_0000000, 10_0000000);
templates::pinned(&env, &usdc, payees, 5_000_0000000, 50_0000000);
templates::expiring(policy, valid_until);
templates::locked(&env);                                  // spends nothing
```

`metered` stacks an hourly cap under a daily one, because a single daily
cap does not bound a burst: an agent that has been prompt-injected spends
the whole day's budget in the first hour and never leaves policy. See
`docs/POLICY.md`.

Evaluation rules worth knowing:

- Budgets are windows over ledger time, rolled over lazily at evaluation — no keeper bots, no cron. Multiple budgets compose with AND semantics (a payment must fit every window).
- Allowlists match payee addresses on-chain. Domain-level allowlisting ("api.example.com") is an off-chain concept — `payer-sdk` maps domains to payee addresses before signing, but the chain enforces addresses, because that's what the chain can verify. The README of `payer-sdk` documents this split honestly; do not expect the contract to know what a URL is.
- Deny by default. An agent with no policy, an expired policy, or a paused policy signs nothing. An empty asset list permits no assets and an empty allowlist permits no payees — the one collection where empty means *permissive* is `budgets`, and that is deliberate.
- Amounts must be positive. A zero or negative amount is refused before any other rule, because charging a negative amount would subtract from `spent` and hand back headroom the agent had already used.
- Budget arithmetic is checked, not wrapping. Overflow is a refusal.
- Policies are validated when the owner writes them, so a malformed one fails at registration rather than as a payment failure days later.

### 3. `events` — the audit surface

Every decision emits a structured event, because an audit trail you can't index is a diary, not an audit:

| Event | Emitted when |
| --- | --- |
| `spend(agent, payee, asset, amount, budget_state)` | Payment authorized |
| `reject(agent, payee, asset, amount, reason)` | Payment refused — reason is a typed enum (`OverBudget`, `NotAllowlisted`, `OverCap`, `Expired`, `Paused`, `BadAsset`, `InvalidAmount`) |
| `policy_updated(agent, old_hash, new_hash)` | Policy change — hashes cover everything that decides spend authority and ignore accounting, so spending never reads as a policy change |
| `agent_added` / `agent_removed` / `paused` / `unpaused` | Agent lifecycle |
| `initialized` / `rotation_started` / `rotation_cancelled` / `owner_rotated` | Account ownership |

`rotation_started` carries `unlock_at` and the new threshold, and is the
event to alert on: a 48-hour timelock only buys time if somebody is
watching. Full reference in `docs/EVENTS.md`.

`backend` indexes these into the queryable audit trail and alerting ("agent hit 80% of monthly budget") that `dashboard` displays. The contract emits; it never stores history beyond current budget state — history is the indexer's job.

## Interface for Downstream Repos

The exact surface `payer-sdk` and `backend` build against (copied into their READMEs per the org's interface-mirroring rule):

```rust
// payer-sdk (via core) — read before building a payment:
fn get_policy(agent: BytesN<32>) -> Option<Policy>;      // the whole mandate
fn get_budget_state(agent: BytesN<32>) -> Vec<Budget>;   // headroom, windows already rolled

// the pre-check that answers the actual question — None means the payment
// would be authorized, Some(reason) is the rule that would refuse it. Same
// evaluator, same policy, so the answer matches enforcement at the moment
// it is asked. Failing here costs nothing; learning the same thing from
// __check_auth costs a transaction fee and a wasted x402 round trip.
fn can_spend(agent: BytesN<32>, payee: Address, asset: Address, amount: i128)
    -> Option<RejectReason>;

// the payment itself: a standard token transfer authorized by the
// smart account — enforcement happens inside __check_auth, invisibly
// to the caller. There is no "spend()" function to call; the policy
// gates the signature, not a bespoke payment path.

// backend — index these event topics:
//   ("prutah", "spend"), ("prutah", "reject"), ("prutah", "policy")
```

That design point matters: because enforcement lives in `__check_auth`, any payment the agent key signs is policed — including ones constructed by tools other than our SDK. There is no unpoliced code path to forget about.

## Security Model

- Enforcement at the signature, not in software. A fully compromised agent, SDK, or server cannot exceed policy; the worst it can do is spend up to policy — which is exactly the blast radius the owner chose when setting the budget.
- Revocation is one owner transaction and takes effect network-wide on the next ledger. No token approvals to hunt down.
- Owner keys never touch agent runtime. The owner administers; the agent spends. The contract enforces that separation — an agent key cannot modify its own policy, pause state, or the agent set. (Obvious, but stated because it's the invariant every test hammers.)
- Loosening vs. tightening: policy tightening applies immediately; the contract has no delay mechanism an attacker could race. Governance-style timelocks apply only to `rotate_owner`.
- Audited via the Soroban Audit Bank before mainnet; the invariant test suite (no path allows spend > budget, no agent self-administration, revoked means rejected) runs in CI on every PR and gates merge.

## Roadmap

| Milestone | Scope | Status |
| --- | --- | --- |
| M1 | `prutah_account` + budget/cap/allowlist policy, testnet, invariant suite | ✅ Done |
| M2 | Multi-budget composition, expiry, pause/unpause, typed reject events | ✅ Done |
| M3 | Owner multisig + timelocked rotation; policy templates (read-only helpers) | ✅ Done |
| M4 | Approval escalation: payments above a threshold park as pending until an owner co-signs | Planned |
| M5 | Audit Bank review, mainnet deployment, deployment addresses published here | Planned |

M1–M3 are complete and covered by the suite in `docs/INVARIANTS.md`: the
policy rules, the enforcement point, the owner threshold, and one
end-to-end test that moves real tokens through a real signed authorization
entry. Not yet audited, not yet on mainnet — see M5.

## Contributing

The rule of this repo: it is small on purpose. Every line inside `__check_auth` runs on every payment and is security-critical; feature ideas that can live off-chain belong in `payer-sdk` or `backend`.

- 🟢 **good-first-issue** — test cases for policy edge conditions (window rollover at boundaries, zero-amount payments, multi-asset), docs, error-message clarity
- 🟡 **help-wanted** — gas/instruction budget profiling of `__check_auth`, policy template helpers, fuzzing harnesses
- 🔴 **security-critical** — anything touching `__check_auth`, budget accounting, or signer classification: requires a written invariant-impact note and two reviews

```bash
git clone https://github.com/Prutah/Prutah--contracts && cd Prutah--contracts
make check                       # fmt, clippy, tests, Wasm size budget
make build                       # build Wasm
./scripts/deploy-testnet.sh      # deploy and record the deployment
ASSET=<token> ./scripts/register-agent.sh <agent-pubkey-hex>
./scripts/inspect-account.sh     # owner set, agents, remaining headroom
```

## Documentation

| Document | For |
| --- | --- |
| [`docs/INVARIANTS.md`](docs/INVARIANTS.md) | What is true no matter what the off-chain world does, and the test pinning each one |
| [`docs/POLICY.md`](docs/POLICY.md) | Writing a policy without accidentally writing a looser one |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Crate layout, storage model, evaluation order |
| [`docs/EVENTS.md`](docs/EVENTS.md) | The audit surface `backend` indexes |
| [`docs/OPERATIONS.md`](docs/OPERATIONS.md) | Runbook: revoke, pause, rotate, respond to a compromise |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | Invariant-note format and testnet walkthrough |
| [`SECURITY.md`](SECURITY.md) | Reporting anything that lets a signer exceed its mandate |

## Ecosystem Alignment

- Built on Stellar's smart-account / custom-account architecture (`__check_auth`) — the chain-native capability that makes signature-level policy possible, and a core reason this suite is built on Stellar rather than elsewhere
- Serves the x402 agent-payments economy, named by SDF as a 2026 agent-tooling priority
- Spends the stablecoins the ecosystem runs on (USDC, EURC) through standard token interfaces — no bespoke assets, full composability

## License

Apache-2.0

---

*Prutah contracts: the agent holds a key, not authority. Authority lives here.*
