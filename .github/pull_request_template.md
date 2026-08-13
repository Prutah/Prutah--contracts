## What this changes

<!-- One paragraph. What behaviour is different after this PR? -->

## Why

<!-- Link the issue. If this is a policy change, say what an operator can
     now express that they could not before. -->

## Risk tier

- [ ] 🟢 Docs, tests, tooling — no contract behaviour change
- [ ] 🟡 Contract change outside `__check_auth` (admin API, events, views)
- [ ] 🔴 Security-critical — touches `__check_auth`, budget accounting, or
      signer classification

## Invariant-impact note

<!-- REQUIRED for 🔴. Delete for 🟢. For each invariant in
     docs/INVARIANTS.md, state: unaffected / newly enforced / weakened.
     A weakened invariant needs an explicit argument for why that is safe. -->

| Invariant | Impact | Argument |
| --- | --- | --- |
| I1 — no spend exceeds any budget window | unaffected | |
| I2 — an agent cannot administer itself | unaffected | |
| I3 — revoked means rejected on the next ledger | unaffected | |
| I4 — unknown auth contexts fail closed | unaffected | |

## Checklist

- [ ] `make check` passes locally
- [ ] Tests cover the new branch, including the rejecting path
- [ ] Events emitted for anything an indexer needs to see
- [ ] `CHANGELOG.md` updated, marked **(policy-affecting)** if applicable
- [ ] 🔴 changes have two reviewers requested
