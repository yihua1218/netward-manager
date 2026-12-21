#!/usr/bin/env bash
set -euo pipefail
pg_bin="${NETWARD_TEST_PG_BIN:-$(pg_config --bindir)}"
cluster="$(mktemp -d /tmp/netward-pg.XXXXXX)"
cleanup() {
  if [[ -f "$cluster/data/postmaster.pid" ]]; then
    "$pg_bin/pg_ctl" -D "$cluster/data" -m immediate -w stop >/dev/null
  fi
  rm -rf "$cluster"
}
trap cleanup EXIT
"$pg_bin/initdb" -D "$cluster/data" -A trust -U netward_fixture --no-locale >/dev/null
"$pg_bin/pg_ctl" -D "$cluster/data" -l "$cluster/postgres.log" -o "-c listen_addresses='' -k $cluster -p 49437" -w start >/dev/null
NETWARD_TEST_LOCAL_POSTGRES_URL="postgresql://netward_fixture@localhost/postgres?host=$cluster&port=49437" \
  cargo test --locked postgres_mirror_restore_drill -- --ignored --nocapture
