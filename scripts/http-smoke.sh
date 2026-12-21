#!/usr/bin/env bash
set -euo pipefail
base="${1:?loopback server URL required}"
case "$base" in http://127.0.0.1:*) ;; *) echo 'smoke accepts a loopback URL only' >&2; exit 2 ;; esac
for ((tries=0; tries<30; tries++)); do
  if curl --silent --fail "$base/api/about" >/dev/null; then break; fi
  sleep 1
done
curl --silent --fail "$base/" | grep -q '<div id="root"></div>'
for asset in favicon.ico:image/x-icon favicon-32x32.png:image/png brand-icon.png:image/png site.webmanifest:application/manifest+json; do
  path="${asset%%:*}"
  expected_ct="${asset#*:}"
  ct="$(curl --silent --fail -o /dev/null -w '%{content_type}' "$base/$path")"
  [[ "$ct" == "$expected_ct"* ]] || { echo "unexpected content-type for /$path: $ct (expected $expected_ct)" >&2; exit 1; }
done
curl --silent --fail "$base/api/about" | grep -q 'Netward Manager'
curl --silent --fail "$base/api/summary" | grep -q '"hosts":0'
for endpoint in inventory networks ssh-hosts/probe-status; do
  [[ "$(curl --silent -o /dev/null -w '%{http_code}' "$base/api/$endpoint")" == 401 ]]
done
echo 'HTTP smoke passed (SPA, public metadata, empty guest summary, private inventory/networks/probe status).'
