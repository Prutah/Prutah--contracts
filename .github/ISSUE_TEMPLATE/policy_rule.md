---
name: Policy rule proposal
about: Propose a new rule an operator could express in a policy
title: ''
labels: enhancement, policy
---

## The rule

What can an operator express that they cannot today? Write it as the struct
field you would add:

```rust
pub struct Policy {
    // ...
    pub your_new_field: T,
}
```

## Why it cannot live off-chain

This repo is small on purpose. Every rule added here runs inside
`__check_auth` on every payment. A rule belongs on-chain only if an agent
that bypasses `payer-sdk` entirely could otherwise violate it.

If `payer-sdk` refusing to build the payment would be enough, this belongs
in `payer-sdk`.

## Enforcement cost

- What does the check add to the instruction budget of `__check_auth`?
- Does it need new storage, and does that storage need TTL management?

## Failure mode

- Which `RejectReason` does a violation produce?
- What does the rule do when its inputs are missing or zero? (Deny by
  default — say so explicitly.)
