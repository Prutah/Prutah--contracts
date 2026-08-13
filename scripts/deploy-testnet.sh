#!/usr/bin/env bash
# Builds prutah_account, deploys it to Stellar testnet, and records what it
# deployed so the other scripts do not need the contract id pasted in.
#
# Deliberately does not register an agent. Registering one needs a token
# address and a policy, and a starter policy invented by a deploy script is
# how an agent ends up in production with limits nobody chose. Use
# scripts/register-agent.sh, after reading docs/POLICY.md.
#
# Requires: stellar-cli (`cargo install --locked stellar-cli`) and a funded
# testnet identity. See CONTRIBUTING.md for the full walkthrough.
source "$(dirname "$0")/lib.sh"

require_cli

note "Building prutah_account"
stellar contract build

if ! stellar keys address "$OWNER_IDENTITY" >/dev/null 2>&1; then
  note "Generating owner identity: $OWNER_IDENTITY"
  stellar keys generate "$OWNER_IDENTITY" --network "$NETWORK" --fund
fi

OWNER_PUBKEY=$(stellar keys address "$OWNER_IDENTITY")

note "Deploying prutah_account"
CONTRACT_ID=$(stellar contract deploy \
  --wasm "$WASM_PATH" \
  --source "$OWNER_IDENTITY" \
  --network "$NETWORK")

# The owner is stored as a raw ed25519 public key, not a G... strkey: the
# contract verifies signatures itself and never resolves account addresses.
OWNER_HEX=$(stellar keys public-key "$OWNER_IDENTITY" --hex 2>/dev/null ||
  die "could not read $OWNER_IDENTITY as hex; upgrade stellar-cli")

note "Initializing owner ($OWNER_PUBKEY)"
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source "$OWNER_IDENTITY" \
  --network "$NETWORK" \
  -- initialize --owner "$OWNER_HEX"

mkdir -p "$(dirname "$DEPLOY_RECORD")"
cat > "$DEPLOY_RECORD" <<RECORD
# Written by scripts/deploy-testnet.sh. Sourced by scripts/lib.sh.
CONTRACT_ID=$CONTRACT_ID
OWNER_IDENTITY=$OWNER_IDENTITY
OWNER_PUBKEY=$OWNER_PUBKEY
NETWORK=$NETWORK
RECORD

note "Done"
echo "    contract: $CONTRACT_ID"
echo "    owner:    $OWNER_PUBKEY"
echo "    recorded: $DEPLOY_RECORD"
echo
echo "Next:"
echo "    ASSET=<token> ./scripts/register-agent.sh <agent-pubkey-hex>"
echo "    ./scripts/inspect-account.sh"
echo
# A single-key owner set is fine for testnet and wrong for anything holding
# real money.
echo "Before mainnet, move to a threshold owner set — see docs/OPERATIONS.md."
