#!/usr/bin/env bash
# Update only the crates in Cargo.lock that cargo audit reports as vulnerable, plus what the fixed
# versions need. Prints the advisories; leaves Cargo.lock unchanged when there is nothing to fix.
#
# Usage: scripts/update-vulnerable-crates.sh
# Needs cargo-audit and jq.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

# cargo audit exits with 1 when it finds vulnerabilities, so judge the run by its report instead.
report="$(cargo audit --json || true)"
if ! jq -e '.vulnerabilities.list | type == "array"' <<< "$report" > /dev/null; then
  echo "error: cargo audit did not produce a report" >&2
  exit 1
fi

jq -r '.vulnerabilities.list[] | "- \(.advisory.id): \(.package.name) \(.package.version)"' <<< "$report"

args=()
while IFS= read -r spec; do
  args+=(-p "$spec")
done < <(jq -r '[.vulnerabilities.list[].package | "\(.name)@\(.version)"] | unique[]' <<< "$report")

if [ "${#args[@]}" -gt 0 ]; then
  cargo update "${args[@]}"
fi
