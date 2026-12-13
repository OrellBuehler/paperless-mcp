#!/usr/bin/env bash
# shellcheck disable=SC2016
set -euo pipefail

version=${1:-}
if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "usage: set-version.sh X.Y.Z" >&2
  exit 1
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
name=$(sed -n 's/^name = "\(.*\)"$/\1/p' Cargo.toml | head -1)

rewrite() {
  local file=$1
  shift
  awk "$@" "$file" > "$file.tmp"
  mv "$file.tmp" "$file"
}

rewrite Cargo.toml -v v="$version" '!done && /^version = "/ { print "version = \"" v "\""; done = 1; next } { print }'
rewrite Cargo.lock -v v="$version" -v n="$name" '
  $0 == "name = \"" n "\"" { hit = 1; print; next }
  hit && /^version = "/ { print "version = \"" v "\""; hit = 0; next }
  { print }'
node -e '
const fs = require("fs");
const text = fs.readFileSync("package.json", "utf8");
fs.writeFileSync("package.json", text.replace(/("version":\s*")[^"]*"/, `$1${process.argv[1]}"`));
' "$version"

echo "version set to $version"
