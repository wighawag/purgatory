#!/usr/bin/env bash
# Check the npm packaging end to end on this machine (Linux x86_64 only):
# pack target/release/purgatory as a cargo-dist archive would, assemble the
# packages with scripts/npm-packages.mjs, install them into a temp project
# with npm, and check that `purgatory` runs the native binary IN PLACE of
# Node (same process, no Node left) and stops on SIGTERM.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [ "$(uname -s) $(uname -m)" != "Linux x86_64" ]; then
  echo "skipped: only checked on Linux x86_64"
  exit 0
fi
bin="$root/target/release/purgatory"
[ -x "$bin" ] || { echo "no $bin (run: pnpm build)" >&2; exit 1; }

work="$(mktemp -d)"
pid=""
cleanup() {
  [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

version="$("$bin" --version | awk '{print $2}')"
mkdir -p "$work/artifacts/purgatory-x86_64-unknown-linux-gnu"
cp "$bin" "$work/artifacts/purgatory-x86_64-unknown-linux-gnu/"
tar -cJf "$work/artifacts/purgatory-x86_64-unknown-linux-gnu.tar.xz" -C "$work/artifacts" purgatory-x86_64-unknown-linux-gnu

node "$root/scripts/npm-packages.mjs" --version "$version" --artifacts "$work/artifacts" --out "$work/out" --targets x86_64-unknown-linux-gnu >/dev/null
for dir in "$work/out"/*; do (cd "$dir" && npm pack --silent --pack-destination "$work" >/dev/null); done

mkdir "$work/project"
cd "$work/project"
npm init -y >/dev/null
npm install --silent --no-audit --no-fund "$work/purgatory-linux-x64-$version.tgz" "$work/purgatory-$version.tgz"

out="$(./node_modules/.bin/purgatory --version)"
[ "$out" = "purgatory $version" ] || { echo "unexpected --version output: $out" >&2; exit 1; }

port=$(node -e 'const s=require("net").createServer().listen(0,()=>{console.log(s.address().port);s.close()})')
./node_modules/.bin/purgatory --port "$port" --rpc-url http://127.0.0.1:9 >"$work/log" 2>&1 &
pid=$!
for _ in $(seq 100); do curl -sf "http://127.0.0.1:$port/health" >/dev/null 2>&1 && break; sleep 0.05; done
curl -sf "http://127.0.0.1:$port/health" >/dev/null
comm="$(cat "/proc/$pid/comm")"
children="$( (pgrep -P "$pid" || true) | wc -l)"
rss="$(awk '/^VmRSS/ {printf "%.1f MB", $2/1024}' "/proc/$pid/status")"
[ "$comm" = "purgatory" ] || { echo "the command runs as '$comm', not the native binary" >&2; exit 1; }
[ "$children" = "0" ] || { echo "unexpected child processes" >&2; exit 1; }
kill -TERM "$pid"
for _ in $(seq 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
if kill -0 "$pid" 2>/dev/null; then echo "purgatory did not stop on SIGTERM" >&2; exit 1; fi
pid=""
echo "npm packages OK: \`purgatory\` runs the native binary in place of Node ($rss), stops on SIGTERM"
