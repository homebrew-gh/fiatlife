#!/usr/bin/env bash
# Check that every part of a release has one version and that its tag is new, then print
# `version=` and `tag=` for the release workflow. Usage: release-version.sh <android: true|false>
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

server="$(sed -n 's/^version = "\(.*\)"/\1/p' server/Cargo.toml | head -1)"
web="$(sed -n 's/^  "version": "\(.*\)",/\1/p' apps/web/web/package.json | head -1)"
package="$(sed -n "s/^ *version: '\([0-9.]*\):[0-9]*'.*/\1/p" packages/start9/startos/versions/current.ts)"
api="$(sed -n 's/^    "version": "\(.*\)"/\1/p' docs/openapi.json | head -1)"
android="$(sed -n 's/^ *versionName = "\(.*\)"/\1/p' app/build.gradle.kts)"
echo "server $server, web $web, StartOS $package, openapi $api, Android $android" >&2

all=("$web" "$package" "$api")
[[ "${1:-true}" == "true" ]] && all+=("$android")
for v in "${all[@]}"; do
  if [[ -z "$server" || "$v" != "$server" ]]; then
    echo "::error::Versions differ: server $server, web $web, StartOS $package, openapi $api, Android $android. See docs/RELEASE_GUIDE.md." >&2
    exit 1
  fi
done
if git rev-parse -q --verify "refs/tags/v$server" >/dev/null; then
  echo "::error::Tag v$server already exists. Raise the version first." >&2
  exit 1
fi
echo "version=$server"
echo "tag=v$server"
