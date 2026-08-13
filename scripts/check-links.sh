#!/usr/bin/env bash
# Verifies that every relative link in the Markdown here points at a file
# that exists.
#
# Docs that reference a moved file are worse than docs that say nothing: a
# reader who follows a dead link concludes the document is stale and stops
# trusting the rest of it.
set -uo pipefail
cd "$(dirname "$0")/.."

broken=0

for doc in $(git ls-files '*.md'); do
  # Relative markdown links: [text](path). Skip URLs and bare anchors.
  for target in $(grep -oE '\]\([^)]+\)' "$doc" | sed 's/^](//; s/)$//'); do
    case "$target" in
      http*|mailto:*|'#'*) continue ;;
    esac

    target="${target%%#*}"
    [[ -n "$target" ]] || continue

    if [[ ! -e "$(dirname "$doc")/$target" ]]; then
      echo "broken link in $doc -> $target" >&2
      broken=$((broken + 1))
    fi
  done
done

if (( broken > 0 )); then
  echo "$broken broken link(s)" >&2
  exit 1
fi

echo "All relative links resolve."
