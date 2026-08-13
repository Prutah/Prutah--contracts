---
name: Bug report
about: Something the contract does that it should not
title: ''
labels: bug
---

> ⚠️ If the bug lets a signer spend outside its policy, **stop** and follow
> `SECURITY.md` instead. Do not file it here.

## What happened

## What should have happened

State it as an invariant if you can: "a payment of X against policy Y should
have been rejected with `NotAllowlisted`."

## Reproduction

A failing test is worth ten paragraphs:

```rust
#[test]
fn repro() {
    // ...
}
```

If it reproduces on testnet instead, give the contract id, the agent key,
and the transaction hash.

## Environment

- Commit / tag:
- `rustc --version`:
- Network (local test env / testnet):
