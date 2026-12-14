#!/bin/sh
# Type-check the oh-my-pi extension against the omp release pinned in
# omp/package.json. Installs into a temporary folder; needs node and npm.
set -eu
repo=$(cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/lore-omp-types.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp "$repo/omp/package.json" "$repo/omp/tsconfig.json" "$repo/omp/lore.ts" "$work/"
cd "$work"
npm install --ignore-scripts --no-audit --no-fund --loglevel=error >/dev/null
./node_modules/.bin/tsc -p tsconfig.json
echo "omp/lore.ts type-checks against $(node -p 'require("./node_modules/@oh-my-pi/pi-coding-agent/package.json").version')"
