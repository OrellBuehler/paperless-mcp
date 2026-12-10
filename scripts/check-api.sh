#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
export PAPERLESS_ENDPOINT_LOG="$PWD/target/api/requests.log"
rm -f "$PAPERLESS_ENDPOINT_LOG"
cargo test --quiet
node scripts/api-contract.mjs "$@"
