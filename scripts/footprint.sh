#!/usr/bin/env bash
# Memory and size footprint of the release binary: RSS at idle, RSS after
# 10,000 requests to /ui/ and /api/mempool/pending, and the binary size.
# Starts purgatory on an in-memory db (no upstream needed) and stops it.
#
# usage: scripts/footprint.sh [binary] [port]
set -euo pipefail

BIN="${1:-target/release/purgatory}"
PORT="${2:-2999}"
REQUESTS=10000

if [ ! -x "$BIN" ]; then
  echo "no binary at $BIN (run: pnpm build)" >&2
  exit 1
fi
if (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then
  echo "port $PORT is in use; pass another one as the second argument" >&2
  exit 1
fi

work="$(mktemp -d)"
pid=""
cleanup() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT

# an upstream nobody listens on: the requests measured never reach it
(cd "$work" && exec "$OLDPWD/$BIN" --port "$PORT" --rpc-url http://127.0.0.1:9 >"$work/log" 2>&1) &
pid=$!

for _ in $(seq 100); do
  curl -sf "http://127.0.0.1:$PORT/health" >/dev/null 2>&1 && break
  sleep 0.05
done
curl -sf "http://127.0.0.1:$PORT/health" >/dev/null

rss_kb() { awk '/^VmRSS:/ {print $2}' "/proc/$pid/status"; }
mb() { awk -v kb="$1" 'BEGIN {printf "%.1f MB", kb / 1024}'; }

sleep 1
idle=$(rss_kb)

# 10,000 requests, half to the dashboard, half to the API, 32 in parallel
{
  for i in $(seq $((REQUESTS / 2))); do
    echo "url = \"http://127.0.0.1:$PORT/ui/\""
    echo "output = /dev/null"
    echo "url = \"http://127.0.0.1:$PORT/api/mempool/pending\""
    echo "output = /dev/null"
  done
} >"$work/urls"
curl -s --parallel --parallel-max 32 -K "$work/urls"

sleep 1
loaded=$(rss_kb)
size=$(stat -c %s "$BIN")

echo "binary:              $BIN ($(mb $((size / 1024))))"
echo "RSS idle:            $(mb "$idle")"
echo "RSS after $REQUESTS requests: $(mb "$loaded")"
