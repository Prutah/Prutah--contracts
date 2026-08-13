#!/usr/bin/env bash
# Prints everything the account will tell you about itself: the owner set,
# any rotation in flight, and each agent's policy and remaining headroom.
#
# Read-only — invoked without a source key, so it cannot change anything.
source "$(dirname "$0")/lib.sh"

require_cli
resolve_contract

echo "contract: $CONTRACT_ID  (network: $NETWORK)"
echo

note "Owner set"
invoke_read get_owners

PENDING=$(invoke_read get_pending_owner)
if [[ "$PENDING" != "null" ]]; then
  # A rotation nobody initiated means the owner key is compromised, and the
  # window to cancel is however long is left on the timelock.
  echo
  echo "!!  ROTATION PENDING — if you did not start this, cancel it now:"
  echo "!!  $PENDING"
  echo "!!  stellar contract invoke --id $CONTRACT_ID --source $OWNER_IDENTITY --network $NETWORK -- cancel_rotate_owner"
fi

echo
note "Agents"
AGENTS=$(invoke_read list_agents)
echo "$AGENTS"

# Budget state is reported with windows already rolled to now, so this is
# the headroom the next payment would actually see.
for AGENT in $(echo "$AGENTS" | tr -d '[]"' | tr ',' ' '); do
  [[ -n "$AGENT" ]] || continue
  echo
  echo "--- $AGENT"
  invoke_read get_policy --agent "$AGENT"
  invoke_read get_budget_state --agent "$AGENT"
done
