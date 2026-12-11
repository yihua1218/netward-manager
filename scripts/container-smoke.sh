#!/usr/bin/env bash
set -euo pipefail
image="${1:?supply image built from this worktree}"
cid="$(docker run --detach --publish 127.0.0.1::4173 --env DATABASE_URL=sqlite:/tmp/netward-smoke.sqlite "$image")"
trap 'docker rm --force "$cid" >/dev/null' EXIT
host="$(docker port "$cid" 4173/tcp)"
"$(dirname "$0")/http-smoke.sh" "http://$host"
