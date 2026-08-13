#!/usr/bin/env bash
# Registers an agent key with a deliberately small starter policy.
#
# The policy below is a starting point, not a recommendation: 5 USDC per
# call, 50 per hour, 500 per day, any payee, expiring in 30 days. Read
# docs/POLICY.md and edit it before using this for anything real.
source "$(dirname "$0")/lib.sh"

require_cli
require_agent_key "${1:-}"
require_owner_identity
resolve_contract

AGENT="$1"

# USDC on this network. Deploy scripts record it; override to use another
# token. An empty asset list would register an agent that looks configured
# and refuses every payment with BadAsset, so this is required.
ASSET="${ASSET:-${USDC_ADDRESS:-}}"
[[ -n "$ASSET" ]] ||
  die "set ASSET to the token contract this agent may spend (there is no safe default)"

# Ledger time, not wall time, but close enough on a live network.
EXPIRES_AT=$(( $(date +%s) + 30 * 24 * 60 * 60 ))

note "Registering $AGENT on $CONTRACT_ID"
note "  asset:   $ASSET"
note "  expires: $EXPIRES_AT (30 days)"

invoke_as_owner add_agent --agent "$AGENT" --policy "{
  \"budgets\": [
    {\"cap\": \"500000000\", \"window\": \"Hourly\", \"spent\": \"0\", \"window_start\": \"0\"},
    {\"cap\": \"5000000000\", \"window\": \"Daily\", \"spent\": \"0\", \"window_start\": \"0\"}
  ],
  \"allowlist\": {\"Any\": {}},
  \"per_tx_cap\": \"50000000\",
  \"assets\": [\"$ASSET\"],
  \"valid_until\": $EXPIRES_AT,
  \"active\": true
}"

note "Registered. Confirm it can actually pay before handing over the key:"
echo "    stellar contract invoke --id $CONTRACT_ID --network $NETWORK \\"
echo "      -- can_spend --agent $AGENT --payee <payee> --asset $ASSET --amount 1"
echo "    (null means the payment would go through)"
