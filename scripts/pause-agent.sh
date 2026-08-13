#!/usr/bin/env bash
# Stops an agent without discarding its policy or budget accounting.
#
# Use this when an agent is behaving wrongly. Use revoke-agent.sh when its
# key is compromised — pausing is reversible, which is the point, and also
# the reason it is the wrong tool for a leaked key.
source "$(dirname "$0")/lib.sh"

require_cli
require_agent_key "${1:-}"
require_owner_identity
resolve_contract

AGENT="$1"

note "Pausing agent $AGENT on $CONTRACT_ID"
invoke_as_owner pause --agent "$AGENT"

# Unpausing resumes into the same window with the same spend, so an agent
# cannot be pause-cycled into a fresh budget.
note "Paused. Budget accounting is preserved; unpause with:"
echo "    stellar contract invoke --id $CONTRACT_ID --source $OWNER_IDENTITY --network $NETWORK -- unpause --agent $AGENT"
