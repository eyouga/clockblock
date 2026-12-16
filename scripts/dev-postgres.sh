#!/bin/sh
# A local PostgreSQL for running clockblock-server by hand. Data in
# .dev/postgres (git-ignored), Unix socket only, no password.
# Needs the dev shell's PostgreSQL:
#   nix develop -c scripts/dev-postgres.sh [start|stop|status|url|reset]
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
dir="$root/.dev/postgres"
url="host=$dir user=postgres dbname=clockblock"

case "${1:-start}" in
start)
    if [ ! -d "$dir/data" ]; then
        mkdir -p "$dir"
        initdb -D "$dir/data" -U postgres -A trust -E UTF8 --locale=C \
            --no-instructions >/dev/null
    fi
    if ! pg_ctl -D "$dir/data" status >/dev/null 2>&1; then
        pg_ctl -D "$dir/data" -l "$dir/log" -w \
            -o "-k '$dir' -c listen_addresses=''" start >/dev/null
    fi
    createdb -h "$dir" -U postgres clockblock 2>/dev/null || true
    echo "PostgreSQL running. For the server:"
    echo "  export CLOCKBLOCK_DATABASE_URL='$url'"
    ;;
stop)
    pg_ctl -D "$dir/data" -m fast stop
    ;;
status)
    pg_ctl -D "$dir/data" status
    ;;
url)
    echo "$url"
    ;;
reset)
    pg_ctl -D "$dir/data" -m fast stop 2>/dev/null || true
    rm -rf "$dir"
    echo "Removed $dir"
    ;;
*)
    echo "usage: $0 [start|stop|status|url|reset]" >&2
    exit 2
    ;;
esac
