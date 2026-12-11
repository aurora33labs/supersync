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
  AWS_ACCESS_KEY_ID="$(cat "$AWS_ACCESS_KEY_ID_FILE")"
  AWS_SECRET_ACCESS_KEY="$(cat "$AWS_SECRET_ACCESS_KEY_FILE")"
  export AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY
fi
if [ "${SUPERSYNC_BACKUP_INIT:-false}" = "true" ] && ! restic cat config >/dev/null 2>&1; then
  restic init
fi
data="${SUPERSYNC_DATA_DIR:-/data}"
# A fixed folder inside the data volume: the blobs become hard links (no copy, no tmpfs), and
# restic finds the previous snapshot of the same path as its parent.
snapshot_dir="$data/.snapshot"
rm -rf "$snapshot_dir"
trap 'rm -rf "$snapshot_dir"' EXIT HUP INT TERM
supersync-server snapshot --out "$snapshot_dir"
# Linking and unlinking changes a file's ctime; size, mtime and inode still tell restic whether
# a blob changed.
restic backup --host supersync --tag supersync --ignore-ctime "$snapshot_dir"
# Older snapshots used random temp paths, so retention groups by host and tag only.
restic forget --tag supersync --group-by host,tags --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune
date -u +%FT%TZ > "$data/last-backup.txt"
# Once a week, read back a sample of the stored data. A failure is reported, not fatal: this
# backup already succeeded, and the check is tried again on the next run.
check_marker="$data/.restic-check"
if [ ! -f "$check_marker" ] || [ -z "$(find "$check_marker" -mtime -7)" ]; then
  if restic check --read-data-subset=5%; then
    touch "$check_marker"
  else
    echo "supersync-backup: restic check found problems in $RESTIC_REPOSITORY; look into it" >&2
  fi
fi
