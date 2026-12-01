#!/usr/bin/env bash
# ONE-TIME, run by a maintainer: create the per-platform npm packages
# (`purgatory-linux-x64`, ...) as empty 0.0.0 placeholders, so that a trusted
# publisher (OIDC) can be registered for each of them on npmjs.com before the
# first release. Needs `npm login` with publish rights. Already existing
# packages are skipped. Nothing else is published.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

for name in $(node -p "require('$root/npm/platforms.json').filter(p => p.npm !== false).map(p => p.package).join(' ')"); do
  if npm view "$name" version >/dev/null 2>&1; then
    echo "$name exists, skipping"
    continue
  fi
  mkdir -p "$work/$name"
  cat >"$work/$name/package.json" <<JSON
{
  "name": "$name",
  "version": "0.0.0",
  "description": "Placeholder: the purgatory binary package, published by the release workflow",
  "license": "MIT",
  "repository": {"type": "git", "url": "git+https://github.com/wighawag/purgatory.git"}
}
JSON
  echo "# $name" >"$work/$name/README.md"
  npm publish --access public "$work/$name"
done

echo
echo "Now add a trusted publisher on npmjs.com for each package (purgatory and the ones above):"
echo "  GitHub Actions, wighawag/purgatory, workflow release.yml (and publish-npm.yml if npm asks for the called workflow)."
