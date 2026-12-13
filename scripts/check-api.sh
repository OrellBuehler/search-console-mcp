#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
export SEARCH_CONSOLE_ENDPOINT_LOG="$PWD/coverage/api/requests.log"
rm -f "$SEARCH_CONSOLE_ENDPOINT_LOG"
cargo test --quiet
node scripts/api-contract.mjs --log "$SEARCH_CONSOLE_ENDPOINT_LOG" "$@"
