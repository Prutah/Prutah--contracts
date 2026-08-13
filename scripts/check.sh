#!/usr/bin/env bash
# Everything CI checks, in the order that fails fastest.
#
# Run this before pushing. The alternative is finding out from a CI run
# eight minutes later that a line was too long.
set -euo pipefail
cd "$(dirname "$0")/.."

step() { echo; echo "==> $*"; }

step "Formatting"
cargo fmt --all -- --check

step "Lints"
cargo clippy --workspace --all-targets --all-features -- -D warnings

step "Tests"
cargo test --workspace --all-features

step "Documentation links"
./scripts/check-links.sh

step "Wasm build"
cargo build --release --target wasm32-unknown-unknown -p prutah-account
SIZE=$(wc -c < target/wasm32-unknown-unknown/release/prutah_account.wasm)
echo "    prutah_account.wasm: $SIZE bytes"

# Every byte here is deployed and every instruction runs on every payment,
# so a sudden jump is worth noticing before review rather than after.
LIMIT=${WASM_SIZE_LIMIT:-65536}
if (( SIZE > LIMIT )); then
  echo "error: Wasm is $SIZE bytes, over the $LIMIT byte budget" >&2
  exit 1
fi

echo
echo "All checks passed."
