#!/usr/bin/env bash
# Permanently removes an agent key from the account.
#
# Takes effect on the next ledger. There are no outstanding approvals to
# clean up afterwards, because nothing is ever approved in advance.
source "$(dirname "$0")/lib.sh"

require_cli
require_agent_key "${1:-}"
require_owner_identity
resolve_contract

AGENT="$1"

note "Agent $AGENT will be removed from $CONTRACT_ID"
confirm "This cannot be undone for this key. Continue?"

invoke_as_owner remove_agent --agent "$AGENT"

note "Revoked."
# Re-registering a leaked key restores its ability to spend, which is
# rarely what someone reaching for this script wants.
echo "    If this key leaked, register a fresh key rather than re-adding this one."
