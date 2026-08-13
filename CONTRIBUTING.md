# Contributing to Prutah--contracts

This repo is small on purpose. Everything inside `__check_auth` runs on every
payment made by every agent on every account this contract governs, and is
security-critical. Feature ideas that can live off-chain belong in
`payer-sdk` or `backend`, not here.

## Before you open a PR

Run `make check`. It does what CI does, in the order that fails fastest:
formatting, clippy with warnings denied, the full workspace suite, and a
Wasm build against a 64 KiB size budget.

Finding out from CI eight minutes later that a line was too long is a waste
of everyone's afternoon, including yours.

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

Eight of them, each with the code that enforces it and the test that would
fail if it stopped: **[`docs/INVARIANTS.md`](docs/INVARIANTS.md)**. Read it
before writing an invariant-impact note — the note is structured around
that list, and "unaffected" for all eight is a perfectly good answer when
it is true.

Where the tests live:

| File | Layer |
| --- | --- |
| `policy/src/*.rs` | The rules, unit-tested without a ledger |
| `contracts/prutah-account/src/auth_test.rs` | The rules applied at the enforcement point |
| `contracts/prutah-account/src/owner_test.rs` | Owner threshold arithmetic |
| `contracts/prutah-account/src/e2e_test.rs` | Real token, real signed authorization entry |
| `contracts/prutah-account/src/test.rs` | Admin API behind `mock_all_auths` |

Run `e2e_test` first after an SDK upgrade. If the account stops being wired
into the protocol's auth path correctly, every rule in `policy` becomes
decoration and no other test notices.

## Testnet walkthrough

1. Install `stellar-cli`: `cargo install --locked stellar-cli`.
2. `cargo test` to sanity-check locally first.
3. Run `./scripts/deploy-testnet.sh`. It builds the Wasm, funds an owner
   identity via Friendbot, deploys `prutah_account`, calls `initialize`, and
   writes a record to `deploy/testnet.env` that the other scripts read — so
   you never paste a contract id between commands.
4. Register something to poke at:
   `ASSET=<token> ./scripts/register-agent.sh <agent-pubkey-hex>`. Deploying
   and granting spend authority are separate steps on purpose; a starter
   policy invented by a deploy script is how an agent reaches production
   with limits nobody chose.
5. `./scripts/inspect-account.sh` prints the owner set, any rotation in
   flight, and every agent's policy and remaining headroom.
6. Watch a policed `transfer` succeed or fail as you change the policy, and
   use `can_spend` to ask why without paying a fee to find out.
7. Tear down by letting the testnet identities expire — there is nothing
   else to clean up.

## Scope reminders

- x402 message handling and payment construction → `core`
- The agent-facing SDK that builds and submits transactions → `payer-sdk`
- Indexing and alerting on the events this contract emits → `backend`
- Policy-management UI → `dashboard`

If your change belongs in one of those repos instead, it's out of scope
here even if it would be convenient to bundle it with a contract change.
