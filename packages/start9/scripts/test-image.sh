#!/usr/bin/env bash
# Run the package's image the way StartOS does, on made-up data: beside a 0.4 leftover, first account,
# a change saved at every address, the import, a backup and a restore. Usage: test-image.sh [image]
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ZIP="$(cd "$HERE/../../.." && pwd)/server/tests/golden/export.zip"
IMAGE="${1:-start9/fiatlife/main:local}"
NAME="fiatlife-image-test-$$"
VOL="$NAME"
TMP="$(mktemp -d)"
PASSWORD="a made-up test password"
PORT=18099
docker() { "$HERE/docker.sh" "$@"; }
NET="$NAME"
trap 'docker rm -f "$NAME" "$NAME-mempool" >/dev/null 2>&1 || true; docker volume rm "$VOL" >/dev/null 2>&1 || true; docker network rm "$NET" >/dev/null 2>&1 || true; rm -rf "$TMP"' EXIT

ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1" >&2; docker logs --tail 20 "$NAME" >&2 2>/dev/null || true; exit 1; }
is() { [[ "$2" == "$3" ]] && ok "$1" || fail "$1: got '$2', want '$3'"; }

# The addresses a box has at once: .local, a LAN IP with a port, StartTunnel or a domain, Tor.
MAIN="https://box.local:49443"
OTHERS=("https://192.168.1.50:49443" "https://10.59.0.2:49443" "https://money.example.com" "http://abcdefexample.onion")
ALSO="$(IFS=,; echo "${OTHERS[*]}")"
ENV=(-e FIATLIFE_PUBLIC_URL="$MAIN" -e FIATLIFE_ALSO_URLS="$ALSO" -e FIATLIFE_TIMEZONE=America/New_York)
# What startos/main.ts adds when Mempool is installed.
ENV+=(-e FIATLIFE_MEMPOOL_URL=http://mempool.startos:8080 -e FIATLIFE_OUTBOUND_ALLOW=mempool.startos)

run() { docker run --rm -i -v "$VOL:/data" "${ENV[@]}" "$IMAGE" "$@"; }
shell() { docker run --rm -v "$VOL:/data" "${ENV[@]}" --entrypoint /bin/sh "$IMAGE" -c "$1"; }
start() {
  docker run -d --name "$NAME" --network "$NET" -v "$VOL:/data" -p "127.0.0.1:$PORT:3000" "${ENV[@]}" "$IMAGE" serve >/dev/null
  for _ in $(seq 60); do curl -fsS "http://127.0.0.1:$PORT/api/v1/health" >/dev/null 2>&1 && return; sleep 0.5; done
  fail "the server started"
}
stop() { docker stop -t 20 "$NAME" >/dev/null; docker rm "$NAME" >/dev/null; }
# call <address> <method> <path> [curl args…]: as a browser on that address, answering "<status> <body>".
call() {
  local at="$1" method="$2" path="$3"; shift 3
  curl -sS -X "$method" -b "$TMP/cookie" -H "Origin: $at" -w '\n%{http_code}' "$@" "http://127.0.0.1:$PORT/api/v1$path" > "$TMP/out"
  code="$(tail -1 "$TMP/out")"; body="$(sed '$d' "$TMP/out")"
}
login() {
  local status
  status="$(curl -sS -o /dev/null -D "$TMP/head" -w '%{http_code}' -H "Origin: $1" -H 'Content-Type: application/json' \
    -d "{\"username\":\"sam\",\"password\":\"$PASSWORD\",\"remember_device\":false}" "http://127.0.0.1:$PORT/api/v1/auth/login")"
  # The cookies are for https; pass them on by hand, as curl won't over http.
  sed -n 's/^[Ss]et-[Cc]ookie: \([^;]*\).*/\1/p' "$TMP/head" | paste -sd';' | sed 's/^/Cookie: /' > "$TMP/cookies"
  : > "$TMP/cookie"
  AUTH=(-H "@$TMP/cookies")
  is "sign in at $1" "$status" 200
}

docker volume create "$VOL" >/dev/null
# A pretend Mempool, at a private address as on StartOS.
docker network create "$NET" >/dev/null
docker run -d --name "$NAME-mempool" --network "$NET" --network-alias mempool.startos python:3.12-alpine sh -c \
  'mkdir -p /w/api/v1 && echo "{\"USD\": 12345}" > /w/api/v1/prices && cd /w && python3 -m http.server 8080' >/dev/null
shell 'echo "{\"old\":true}" > /data/state.json; echo old > /data/cookie.key'
key="$(unzip -p "$ZIP" manifest.json | jq -r .pubkey)"
echo "$PASSWORD" | run bootstrap --username sam --npub "$key" --password-stdin --household home --title Home >/dev/null
ok "create the first account"
start
is "the web app is served" "$(curl -s "http://127.0.0.1:$PORT/app" | grep -c '<div id="root"')" 1

n=0
for at in "$MAIN" "${OTHERS[@]}"; do
  login "$at"; n=$((n + 1))
  call "$at" POST /households/home/goals "${AUTH[@]}" -H 'Content-Type: application/json' -d "{\"name\":\"goal $n\"}"
  is "save a change at $at" "$code" 201
done
call "https://evil.example" POST /households/home/goals "${AUTH[@]}" -H 'Content-Type: application/json' -d '{"name":"no"}'
is "another website can't save" "$code" 403

call "$MAIN" POST "/households/home/import/export-zip?timezone=America/New_York" "${AUTH[@]}" -H 'Content-Type: application/zip' --data-binary "@$ZIP"
is "import the sample export" "$code $(jq -r .status <<< "$body")" "200 ok"
bills() { call "$MAIN" GET "/households/home/bills?limit=200" "${AUTH[@]}"; jq '.bills | length' <<< "$body"; }
before="$(bills)"; [[ "$before" -gt 0 ]] && ok "$before bills came in" || fail "bills came in"
for _ in $(seq 90); do call "$MAIN" GET /btc/price "${AUTH[@]}"; [[ "$code" == 200 ]] && break; sleep 1; done
is "the bitcoin price comes from Mempool" "$(jq -r '"\(.usd) \(.source)"' <<< "$body")" "12345.00 your mempool"
call "$MAIN" GET "/households/home/changes?limit=1" "${AUTH[@]}"; cursor="$(jq -r .next_cursor <<< "$body")"
stop

# The same commands as startos/backups.ts.
shell 'set -e; p=$(/usr/local/bin/fiatlife-run backup); mv -f "$p" /data/server/backups/startos-backup.db'
ok "back up"
start; login "$MAIN"
call "$MAIN" POST /households/home/goals "${AUTH[@]}" -H 'Content-Type: application/json' -d '{"name":"after the backup"}'
stop
run restore --from /data/server/backups/startos-backup.db >/dev/null
start; login "$MAIN"
is "the restore has every bill" "$(bills)" "$before"
call "$MAIN" GET "/households/home/goals?limit=200" "${AUTH[@]}"
is "and nothing from after it" "$(jq '[.goals[] | select(.name == "after the backup")] | length' <<< "$body")" 0
call "$MAIN" GET "/households/home/changes?limit=1&cursor=$cursor" "${AUTH[@]}"
is "devices are told to reload" "$code" 410
stop
is "0.4's files were left alone" "$(shell 'cat /data/state.json /data/cookie.key | tr -d "\n"')" '{"old":true}old'
is "the data folder is private" "$(shell 'stat -c %a /data/server')" 700
link="$(run reclaim sam | grep -o 'https://[^ ]*' | head -1)"
[[ "$link" == "$MAIN"/* ]] && ok "an account reset gives a link at the chosen address" || fail "reset link: $link"
start
status="$(curl -sS -o /dev/null -w '%{http_code}' -H "Origin: $MAIN" -H "@$TMP/cookies" "http://127.0.0.1:$PORT/api/v1/me/profile")"
is "and signs the account out" "$status" 401
stop
run check >/dev/null && ok "the server's own check passes"
echo "all ok"
