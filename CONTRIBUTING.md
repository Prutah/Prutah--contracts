# Contributing to Prutah--contracts

This repo is small on purpose. Everything inside `__check_auth` runs on every
payment made by every agent on every account this contract governs, and is
security-critical. Feature ideas that can live off-chain belong in
`payer-sdk` or `backend`, not here.

## Before you open a PR

1. `cargo test` — unit tests in `policy`, `events`, and `contracts/prutah-account` (including the invariant suite).
2. `cargo fmt` / `cargo clippy --all-targets` — clean.
3. `stellar contract build` — the Wasm actually builds.

## Labels

- 🟢 **good-first-issue** — test cases for policy edge conditions (window rollover at boundaries, zero-amount payments, multi-asset), docs, error-message clarity. No invariant note required.
- 🟡 **help-wanted** — gas/instruction budget profiling of `__check_auth`, policy template helpers, fuzzing harnesses. Invariant note recommended if you're touching evaluation order.
- 🔴 **security-critical** — anything touching `__check_auth`, budget accounting, or signer classification. Invariant note **required**, and the PR needs two reviews before merge.

## The invariant-impact note

Any PR labeled 🔴 security-critical must include a note in the PR description with this shape:

```markdown
### Invariant impact

**Invariants touched:** (e.g. "no path allows spend > budget", "revoked means rejected", "no agent self-administration")

**What changes and why:** one paragraph — what the diff does to the
enforcement path, and why the change is necessary.

**How this was verified:**
- [ ] Existing invariant tests still pass unmodified
- [ ] New test(s) added that would fail without this change
- [ ] Manually reasoned through: owner-only paths, agent-only paths, and
      the deny-by-default fallback for unrecognized contexts

**Blast radius if this is wrong:** what an attacker or a buggy agent could
do if this change contains a bug — be concrete about dollar amounts /
what "worst case" means for this specific diff.
```

Reviewers should treat a missing or hand-wavy note as a request-changes,
independent of whether the code itself looks correct.

## Invariants the test suite hammers

These are asserted directly in `policy`'s unit tests and should stay true
across every change:

- No sequence of authorized payments can push any budget's `spent` above its
  `cap` within a window.
- An agent key can never modify its own policy, pause state, or the agent
  set — only owner signatures reach the admin functions.
- A removed agent is rejected on the very next `__check_auth` call — there
  is no grace period.
- A paused agent, an expired policy, or an agent with no registered policy
  signs nothing (deny by default).
- Loosening a policy (e.g. raising `per_tx_cap`) never happens implicitly;
  every field change goes through `update_policy` under an owner signature.

## Testnet walkthrough

1. Install `stellar-cli`: `cargo install --locked stellar-cli`.
2. `cargo test` to sanity-check locally first.
3. Run `./scripts/deploy-testnet.sh`. It builds the Wasm, funds/generates an
   owner and a demo agent identity via Friendbot, deploys `prutah_account`,
   calls `initialize`, and registers the demo agent with a small open
   policy so you have something to invoke against.
4. Use `stellar contract invoke` against the printed contract ID to try
   `add_agent`, `update_policy`, `pause`, and `remove_agent` as the owner
   identity, and watch a policed token `transfer` succeed or fail as the
   agent identity depending on the policy you set.
5. Tear down by simply letting the testnet identities expire — there is
   nothing else to clean up.

## Scope reminders

- x402 message handling and payment construction → `core`
- The agent-facing SDK that builds and submits transactions → `payer-sdk`
- Indexing and alerting on the events this contract emits → `backend`
- Policy-management UI → `dashboard`

If your change belongs in one of those repos instead, it's out of scope
here even if it would be convenient to bundle it with a contract change.
