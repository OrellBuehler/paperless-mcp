#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
crate_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)
package_version=$(node -p "require('$root/package.json').version")
if [ "$crate_version" != "$package_version" ]; then
  echo "version mismatch: Cargo.toml $crate_version, package.json $package_version" >&2
  exit 1
fi
node -e '
const [pkg, server] = process.argv.slice(1).map((file) => JSON.parse(require("fs").readFileSync(file, "utf8")));
if (server.name !== pkg.mcpName || server.packages[0].identifier !== pkg.name) {
  console.error("server.json does not match mcpName and name in package.json");
  process.exit(1);
}
' "$root/package.json" "$root/server.json"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$root" && npm pack --silent --pack-destination "$work")
mkdir "$work/app"
cd "$work/app"
npm init -y >/dev/null
npm install --no-audit --no-fund "$work"/*.tgz >/dev/null

export PAPERLESS_URL=http://127.0.0.1:9
export PAPERLESS_TOKEN=check-only
export PAPERLESS_MCP_DATA="$work/data"

request='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check","version":"0"}}}'
response=$( (echo "$request"; sleep 2) | timeout 20 ./node_modules/.bin/paperless-mcp | head -1)

node -e '
const response = JSON.parse(process.argv[1]);
const info = response.result && response.result.serverInfo;
if (response.id !== 1 || !info || info.name !== "paperless-mcp" || info.version !== process.argv[2]) {
  console.error("unexpected initialize response: " + process.argv[1]);
  process.exit(1);
}
console.log("initialize ok: " + info.name + " " + info.version);
' "$response" "$package_version"
