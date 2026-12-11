#!/usr/bin/env bash
set -euo pipefail

URL="${PAPERLESS_LIVE_URL:-http://localhost:8000}"

case "${1:-}" in
start)
	image="ghcr.io/paperless-ngx/paperless-ngx:${2:?usage: paperless-container.sh start <image tag>}"
	docker pull -q "$image" >&2
	docker rm -f paperless paperless-redis >/dev/null 2>&1 || true
	docker network create paperless-net >/dev/null 2>&1 || true
	docker run -d --name paperless-redis --network paperless-net redis:8 >/dev/null
	docker run -d --name paperless --network paperless-net -p 8000:8000 \
		-e PAPERLESS_REDIS=redis://paperless-redis:6379 \
		-e PAPERLESS_SECRET_KEY=api-drift-check \
		-e PAPERLESS_ADMIN_USER=admin \
		-e PAPERLESS_ADMIN_PASSWORD=api-drift-check \
		"$image" >/dev/null
	token=""
	for _ in $(seq 1 90); do
		token=$(curl -fsS -X POST -H "Content-Type: application/json" \
			-d '{"username":"admin","password":"api-drift-check"}' \
			"$URL/api/token/" 2>/dev/null | python3 -c 'import json, sys; print(json.load(sys.stdin).get("token", ""))') || true
		[ -n "$token" ] && break
		sleep 5
	done
	if [ -z "$token" ]; then
		echo "Paperless-ngx did not come up" >&2
		docker logs --tail 200 paperless >&2
		exit 1
	fi
	echo "$token"
	;;
version)
	docker inspect -f '{{ index .Config.Labels "org.opencontainers.image.version" }}' paperless
	;;
stop)
	docker rm -f paperless paperless-redis >/dev/null 2>&1 || true
	docker network rm paperless-net >/dev/null 2>&1 || true
	;;
*)
	echo "usage: paperless-container.sh <start <image tag> | version | stop>" >&2
	exit 2
	;;
esac
