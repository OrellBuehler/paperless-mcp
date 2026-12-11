#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
VERSION="$(tr -d '[:space:]' < paperless-openapi.version)"
SCHEMA="$(mktemp)"
trap 'rm -f "$SCHEMA"; scripts/paperless-container.sh stop' EXIT

token="$(scripts/paperless-container.sh start "$VERSION")"
echo "::add-mask::$token"
curl -fsSL -H "Authorization: Token $token" "${PAPERLESS_LIVE_URL:-http://localhost:8000}/api/schema/" -o "$SCHEMA"

if ! cmp -s "$SCHEMA" paperless-openapi.yaml; then
	echo "::error::paperless-openapi.yaml is not the schema of Paperless-ngx $VERSION. Run scripts/update-openapi.sh $VERSION instead of editing it."
	diff "$SCHEMA" paperless-openapi.yaml | head -40 >&2 || true
	exit 1
fi
echo "paperless-openapi.yaml is the schema of Paperless-ngx $VERSION."
