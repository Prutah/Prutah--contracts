#!/usr/bin/env bash
# Shared helpers for the scripts in this directory. Source, do not run.
#
# Every script here talks to a live network with a funded key. They read
# configuration from the environment rather than taking it as arguments, so
# a copy-pasted command cannot silently target the wrong contract.

set -euo pipefail

NETWORK="${NETWORK:-testnet}"
OWNER_IDENTITY="${OWNER_IDENTITY:-prutah-owner}"
WASM_PATH="target/wasm32-unknown-unknown/release/prutah_account.wasm"

# Where deploy-testnet.sh records what it deployed, so the other scripts do
# not need the id pasted in by hand.
DEPLOY_RECORD="${DEPLOY_RECORD:-deploy/${NETWORK}.env}"

die() {
  echo "error: $*" >&2
  exit 1
}

note() {
  echo "==> $*"
}

require_cli() {
  command -v stellar >/dev/null 2>&1 ||
    die "stellar-cli not found. Install it with: cargo install --locked stellar-cli"
}

# Resolve the contract id from $CONTRACT_ID, or from the last deploy record.
resolve_contract() {
  if [[ -n "${CONTRACT_ID:-}" ]]; then
    return
  fi

  [[ -f "$DEPLOY_RECORD" ]] ||
    die "set CONTRACT_ID, or deploy first (no record at $DEPLOY_RECORD)"

  # shellcheck disable=SC1090
  source "$DEPLOY_RECORD"

  [[ -n "${CONTRACT_ID:-}" ]] || die "$DEPLOY_RECORD has no CONTRACT_ID"
}

require_owner_identity() {
  stellar keys address "$OWNER_IDENTITY" >/dev/null 2>&1 ||
    die "no such identity: $OWNER_IDENTITY (generate one with: stellar keys generate $OWNER_IDENTITY --network $NETWORK --fund)"
}

# A 32-byte ed25519 public key, hex, as the contract stores agent keys.
require_agent_key() {
  local key="${1:-}"
  [[ -n "$key" ]] || die "usage: $(basename "$0") <agent-pubkey-hex>"
  [[ "$key" =~ ^[0-9a-fA-F]{64}$ ]] ||
    die "agent key must be 64 hex characters (32 bytes), got: $key"
}

# Owner-authorized call against the account contract.
invoke_as_owner() {
  stellar contract invoke \
    --id "$CONTRACT_ID" \
    --source "$OWNER_IDENTITY" \
    --network "$NETWORK" \
    -- "$@"
}

# Read-only call. No source key, so it cannot change anything by accident.
invoke_read() {
  stellar contract invoke \
    --id "$CONTRACT_ID" \
    --network "$NETWORK" \
    -- "$@"
}

confirm() {
  local prompt="$1"
  if [[ "${ASSUME_YES:-}" == "1" ]]; then
    return 0
  fi
  read -r -p "$prompt [y/N] " reply
  [[ "$reply" == "y" || "$reply" == "Y" ]] || die "aborted"
}
