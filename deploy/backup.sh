#!/bin/sh
# Consistent SuperSync backup with restic. Configure with restic's own variables:
#   RESTIC_REPOSITORY  local path, s3:..., b2:..., rest:... (https://restic.readthedocs.io)
#   RESTIC_PASSWORD or RESTIC_PASSWORD_FILE
#   AWS_ACCESS_KEY_ID/AWS_SECRET_ACCESS_KEY (or the *_FILE variants) for S3-compatible storage
#   SUPERSYNC_BACKUP_INIT=true to create the repository on first use
set -eu
: "${RESTIC_REPOSITORY:?Configure RESTIC_REPOSITORY}"
if [ -z "${RESTIC_PASSWORD:-}" ] && [ -z "${RESTIC_PASSWORD_FILE:-}" ]; then
  echo "Configure RESTIC_PASSWORD or RESTIC_PASSWORD_FILE" >&2
  exit 1
fi
if [ -n "${AWS_ACCESS_KEY_ID_FILE:-}" ]; then
  export AWS_ACCESS_KEY_ID="$(cat "$AWS_ACCESS_KEY_ID_FILE")"
  export AWS_SECRET_ACCESS_KEY="$(cat "$AWS_SECRET_ACCESS_KEY_FILE")"
fi
if [ "${SUPERSYNC_BACKUP_INIT:-false}" = "true" ] && ! restic cat config >/dev/null 2>&1; then
  restic init
fi
snapshot_dir=$(mktemp -d /tmp/supersync-snapshot.XXXXXX)
trap 'rm -rf "$snapshot_dir"' EXIT HUP INT TERM
supersync-server snapshot --out "$snapshot_dir"
restic backup --host supersync --tag supersync "$snapshot_dir"
# Snapshot paths are random temp dirs, so retention groups by host and tag only.
restic forget --tag supersync --group-by host,tags --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune
date -u +%FT%TZ > "${SUPERSYNC_DATA_DIR:-/data}/last-backup.txt"
