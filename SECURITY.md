# Security Policy

The security claim of the whole Prutah suite reduces to this repo: **an
agent key cannot spend outside its policy, even if every line of off-chain
code is compromised.** A bug here is not a bug in a helper library — it is
a bug in the thing that holds the money.

## Reporting a vulnerability

Do **not** open a public issue for anything that could let a signer exceed
its mandate.

- Email `security@prutah.dev` with "prutah-contracts" in the subject.
- Include a reproduction — ideally a failing test against `main` — and the
  invariant you believe is broken (see `docs/INVARIANTS.md`).
- We acknowledge within 72 hours and aim to have a fix or a mitigation plan
  within 14 days.

Please give us 90 days before public disclosure, or less if the issue is
already being exploited.

## Scope

**In scope** — anything that lets a signature authorize a spend it should
not:

- `__check_auth` accepting a signature it should reject (wrong signer
  class, replayed payload, forged agent key)
- Budget accounting that undercounts, double-counts, overflows, or rolls a
  window early
- Contexts that move value but escape `extract_transfer` classification
- An agent key reaching any owner-only entry point
- Revocation, pause, or expiry that fails to take effect on the next ledger
- Storage entries that can be made to expire in a way that reopens spend
  authority

**Out of scope**:

- Off-chain components — report those to their own repos (`payer-sdk`,
  `backend`, `dashboard`)
- Denial of service via ledger fees, or griefing that costs the attacker
  more than the target
- Anything requiring the owner key, which is trusted by construction

## Supported versions

Pre-mainnet. Only `main` is supported; there is no released version to
back-port to yet. Deployment addresses will be published in the README once
the Audit Bank review completes.

## Our own controls

- Deny-by-default: every branch of policy evaluation that is not an explicit
  pass is a reject, and unknown auth contexts fail the whole authorization.
- Checked arithmetic in all spend accounting; overflow is a reject, not a
  wrap.
- The invariant suite in `contracts/prutah-account/src/test.rs` and
  `policy/src/lib.rs` runs on every PR and gates merge.
- Changes touching `__check_auth`, budget accounting, or signer
  classification require a written invariant-impact note and two reviews.
