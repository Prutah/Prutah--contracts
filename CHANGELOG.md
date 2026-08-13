# Changelog

All notable changes to the Prutah contracts are recorded here. The format
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Because this repo is the enforcement point of the suite, every entry that
changes what a signature may authorize is marked **(policy-affecting)** —
downstream repos must re-read the interface when they see one.

## [Unreleased]

Completes M1–M3: the policy rules, the enforcement point, owner multisig
with timelocked rotation, and policy templates. Not audited; not on mainnet.

### Added

- **Owner multisig** (policy-affecting). `OwnerSet` holds a key list and a
  signing threshold. `Signature::Owner` now carries `(key, signature)` pairs;
  a single-key account sends a list of one. `initialize_multisig`,
  `rotate_owners`, `get_owners`.
- **`cancel_rotate_owner`** — withdraw a rotation inside its timelock, and
  `get_pending_owner` to see one without replaying the event stream.
- **`can_spend(agent, payee, asset, amount)`** — dry run against the real
  evaluator. `None` means the payment would be authorized.
- **`list_agents` / `agent_count`** — an account can now be asked which
  agents it carries.
- **Hourly budget window** (policy-affecting), so a burst can be bounded
  under a daily cap.
- **`policy::templates`** — `locked`, `daily`, `metered`, `pinned`,
  `expiring`, each deny-by-default in the dimensions it does not name.
- **`Policy::validate`** (policy-affecting) — malformed policies are refused
  at registration with a distinct error per field, rather than surfacing as
  a payment failure later.
- **`Policy::fingerprint`** — covers everything that decides spend
  authority and ignores accounting.
- **`RejectReason::is_transient`** — whether retrying could help.
- **Storage TTL extension** on every write and on agent spend.
- **The invariant suite**: `auth_test`, `owner_test` and an end-to-end test
  moving real tokens through a real signed authorization entry.
- Documentation: `docs/INVARIANTS.md`, `POLICY.md`, `ARCHITECTURE.md`,
  `EVENTS.md`, `OPERATIONS.md`.
- Operational scripts: `register-agent`, `revoke-agent`, `pause-agent`,
  `inspect-account`, `check`.
- CI: tests, formatting, clippy, Wasm build with a size budget, advisories,
  licenses, a lockfile freshness check, and documentation link checking.
- A tagged release publishes the Wasm with its sha256, so a deployed
  contract can be tied back to a reviewed commit.
- Workspace lints: `unsafe_code` forbidden; wrapping arithmetic, truncating
  casts, slice indexing, `unwrap`, `expect` and `panic` warned, because each
  is a way to turn a budget miscalculation into a silent wrong answer.

### Changed

- **`get_budget_state` rolls windows before returning** (policy-affecting in
  effect). It reported stored accounting, so an agent that emptied its
  budget and went quiet across a window boundary read as broke until
  somebody transacted.
- **Budget rollover snaps to the window grid** (policy-affecting). The new
  window starts at the original anchor plus whole windows rather than at the
  moment of the payment, so a daily budget refills at the same time each day
  instead of drifting with the agent's traffic.
- **Paused agents emit `reject` events.** Refusing before the evaluation
  loop left a paused agent's attempts with no trace at all.
- Lifecycle events carry owner sets and the threshold; `rotation_started`
  carries `unlock_at`.
- `deploy-testnet.sh` no longer registers a demo agent. Deploying and
  granting spend authority are separate steps.
- Toolchain pinned to 1.97.1 and `Cargo.lock` checked in — the dependency
  tree is part of the trusted computing base for `__check_auth`.

### Fixed

- **Non-positive amounts are refused** (policy-affecting). A negative amount
  passed every check — trivially under the per-transaction cap — and
  charging it to a budget subtracted from `spent`, handing the agent back
  headroom it had already used.
- **Budget accounting is checked, not wrapping** (policy-affecting).
  Overflow near `i128::MAX` would have driven `spent` negative and refilled
  the budget rather than exhausting it.
- **`transfer` is matched by argument count as well as name**
  (policy-affecting). Any contract can expose a function called `transfer`
  taking whatever it likes; reading slots 1 and 2 of an unknown
  four-argument function charges the wrong payee the wrong amount.
- **Empty context lists are refused.** An agent signature authorizing
  nothing fell through the evaluation loop as success.
- **The policy fingerprint covers the allowlist, assets and window lengths.**
  Swapping an allowlist, or turning a daily cap into a monthly one, produced
  a `policy_updated` event whose before and after hashes were identical.
- The crate did not compile: `Hash<32>` was imported from the wrong module
  and the test module used an SDK 22 registration API.

## [0.1.0] — unreleased

Initial scaffold: `prutah_account` custom account contract, the `policy`
evaluation crate, and the `events` audit surface.

[Unreleased]: https://github.com/Prutah/Prutah--contracts/compare/main...HEAD
