#!/bin/bash
# Builds the download page (web/) in WSL, away from the project folder, because npm is slow on a Windows drive.
#   wsl -d Ubuntu -- bash tools/site-build.sh        the result is web/dist
set -eu
here=$(cd "$(dirname "$0")/../web" && pwd)
node=$(ls -d "$HOME"/.nvm/versions/node/v*/bin 2>/dev/null | sort -V | tail -1 || true)
[ -z "$node" ] || PATH="$node:$PATH"
export PATH ASTRO_TELEMETRY_DISABLED=1
work="$HOME/.cache/leaguecloser-web"
mkdir -p "$work"
find "$work" -mindepth 1 -maxdepth 1 ! -name node_modules -exec rm -rf {} +
(cd "$here" && tar --exclude=node_modules --exclude=dist --exclude=.astro -cf - .) | tar -xf - -C "$work"
cd "$work"
if [ -f package-lock.json ]; then npm ci --no-audit --no-fund; else npm install --no-audit --no-fund; cp package-lock.json "$here/"; fi
npm audit --omit=dev || true
nice -n 19 npm run build
rm -rf "$here/dist"
cp -r dist "$here/dist"
