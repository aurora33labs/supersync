#!/bin/sh
# Start SuperSync as the unprivileged `supersync` user. Hosts such as Railway mount volumes owned
# by root, so when started as root the data directory is handed over once before dropping privileges.
set -eu
data="${SUPERSYNC_DATA_DIR:-/data}"
if [ "$(id -u)" = "0" ]; then
  mkdir -p "$data"
  if [ "$(stat -c %u "$data")" != "10001" ]; then
    chown -R 10001:10001 "$data"
  fi
  exec setpriv --reuid=10001 --regid=10001 --clear-groups --inh-caps=-all "$@"
fi
exec "$@"
