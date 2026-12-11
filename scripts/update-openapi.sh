#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if [ -n "${PAPERLESS_URL:-}" ]; then
	: "${PAPERLESS_TOKEN:?Set PAPERLESS_TOKEN to your Paperless-ngx API token}"
	OUT="${1:-$ROOT/paperless-openapi.yaml}"
	curl -fsSL \
		-H "Authorization: Token ${PAPERLESS_TOKEN}" \
		"${PAPERLESS_URL%/}/api/schema/" \
		-o "$OUT"
	echo "Wrote $OUT (version $(grep -m1 '^  version:' "$OUT" | sed 's/^  version: //'))"
	exit 0
fi

VERSION="${1:-}"
if [ -z "$VERSION" ]; then
	VERSION="$(curl -fsSL "https://api.github.com/repos/paperless-ngx/paperless-ngx/releases/latest" | python3 -c 'import json, sys; print(json.load(sys.stdin)["tag_name"])')"
fi
VERSION="${VERSION#v}"
OLD="$(tr -d '[:space:]' < paperless-openapi.version)"
NEW="$(mktemp)"
trap 'rm -f "$NEW"; scripts/paperless-container.sh stop' EXIT

token="$(scripts/paperless-container.sh start "$VERSION")"
curl -fsSL -H "Authorization: Token $token" "${PAPERLESS_LIVE_URL:-http://localhost:8000}/api/schema/" -o "$NEW"

if [ -f paperless-openapi.yaml ]; then
	node scripts/api-drift.mjs --latest "$NEW" --label "$VERSION" || true
fi
cp "$NEW" paperless-openapi.yaml
echo "$VERSION" > paperless-openapi.version
echo "paperless-openapi.yaml is now Paperless-ngx $VERSION (was $OLD). Run scripts/check-api.sh next."
