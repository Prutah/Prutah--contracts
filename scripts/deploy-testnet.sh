#!/usr/bin/env bash
# Builds prutah_account, deploys it to Stellar testnet, and registers a
# demo agent with a small open policy so you have something to poke at.
#
# Requires: stellar-cli (`cargo install --locked stellar-cli`), a funded
# testnet identity. See CONTRIBUTING.md for the full walkthrough.
set -euo pipefail

NETWORK="testnet"
OWNER_IDENTITY="${OWNER_IDENTITY:-prutah-owner}"
AGENT_IDENTITY="${AGENT_IDENTITY:-prutah-agent-demo}"
WASM_PATH="target/wasm32-unknown-unknown/release/prutah_account.wasm"

echo "==> Building prutah_account"
stellar contract build

if ! stellar keys address "$OWNER_IDENTITY" >/dev/null 2>&1; then
  echo "==> Generating owner identity: $OWNER_IDENTITY"
  stellar keys generate "$OWNER_IDENTITY" --network "$NETWORK" --fund
fi

if ! stellar keys address "$AGENT_IDENTITY" >/dev/null 2>&1; then
  echo "==> Generating demo agent identity: $AGENT_IDENTITY"
  stellar keys generate "$AGENT_IDENTITY" --network "$NETWORK"
fi

OWNER_PUBKEY=$(stellar keys address "$OWNER_IDENTITY")
AGENT_PUBKEY=$(stellar keys address "$AGENT_IDENTITY")

echo "==> Deploying prutah_account"
CONTRACT_ID=$(stellar contract deploy \
  --wasm "$WASM_PATH" \
  --source "$OWNER_IDENTITY" \
  --network "$NETWORK")

echo "==> Initializing owner ($OWNER_PUBKEY)"
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source "$OWNER_IDENTITY" \
  --network "$NETWORK" \
  -- initialize --owner "$OWNER_PUBKEY"

echo "==> Registering demo agent ($AGENT_PUBKEY) with a starter policy"
echo "    (edit this script's --policy arg to try different budgets/allowlists)"
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source "$OWNER_IDENTITY" \
  --network "$NETWORK" \
  -- add_agent --agent "$AGENT_PUBKEY" --policy '{
    "budgets": [{"cap": "500000000", "window": "Daily", "spent": "0", "window_start": "0"}],
    "allowlist": {"Any": {}},
    "per_tx_cap": "50000000",
    "assets": [],
    "valid_until": null,
    "active": true
  }'

echo "==> Done"
echo "    contract: $CONTRACT_ID"
echo "    owner:    $OWNER_PUBKEY"
echo "    agent:    $AGENT_PUBKEY"
