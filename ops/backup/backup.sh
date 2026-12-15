#!/bin/sh
# Backups of flowy's data (ADR 23): the database with pg_dump and, if present,
# Pocket ID's data. Each backup is a folder /backups/<YYYY-MM-DD_HHMM>.
#
#   flowy-backup daemon          one backup a day from BACKUP_HOUR on, then prune
#   flowy-backup once            one backup now, then prune
#   flowy-backup list            the backups there are
#   flowy-backup restore <name>  puts a backup back; the services must be stopped
#
# Settings: DATABASE_URL, BACKUP_HOUR (0-23, default 2), BACKUP_KEEP_DAYS
# (default 7), BACKUP_KEEP_WEEKS (default 4), TZ for the hour and the names.
set -eu

BACKUPS=${BACKUPS:-/backups}
POCKET_ID=${POCKET_ID:-/pocket-id}
HOUR=${BACKUP_HOUR:-2}
KEEP_DAYS=${BACKUP_KEEP_DAYS:-7}
KEEP_WEEKS=${BACKUP_KEEP_WEEKS:-4}

log() { echo "$(date '+%Y-%m-%dT%H:%M:%S%z') backup: $*"; }
fail() { log "error: $*" >&2; exit 1; }

require_database() {
  [ -n "${DATABASE_URL:-}" ] || fail "DATABASE_URL is not set"
}

# One backup now. Written to a hidden folder first, so an interrupted backup
# never looks like a complete one.
backup_once() {
  require_database
  name=$(date '+%Y-%m-%d_%H%M')
  target="$BACKUPS/$name"
  work="$BACKUPS/.$name.partial"
  rm -rf "$work"
  mkdir -p "$work"
  pg_dump --format=custom --no-owner --file="$work/flowy.dump" "$DATABASE_URL"
  if [ -f "$POCKET_ID/pocket-id.db" ]; then
    # A consistent copy of the SQLite file even while Pocket ID writes to it.
    snapshot="$work/pocket-id"
    mkdir -p "$snapshot"
    sqlite3 "$POCKET_ID/pocket-id.db" ".backup '$snapshot/pocket-id.db'"
    tar -C "$POCKET_ID" --exclude='./pocket-id.db*' -cf - . | tar -C "$snapshot" -xf -
    tar -C "$snapshot" -czf "$work/pocket-id.tar.gz" .
    rm -rf "$snapshot"
  fi
  (cd "$work" && sha256sum -- * > SHA256SUMS)
  rm -rf "$target"
  mv "$work" "$target"
  log "saved $name"
}

# Keeps the newest backup of each of the last KEEP_DAYS days and of each of
# the last KEEP_WEEKS weeks; removes the rest.
prune() {
  keep=$(mktemp)
  backups | awk -v days="$KEEP_DAYS" '
    { day = substr($0, 1, 10) }
    !(day in seen) && kept < days { seen[day] = 1; kept++; print }
  ' > "$keep"
  for name in $(backups); do
    week=$(date -d "$(echo "$name" | cut -c1-10)" '+%G-%V')
    echo "$week $name"
  done | awk -v weeks="$KEEP_WEEKS" '
    !($1 in seen) && kept < weeks { seen[$1] = 1; kept++; print $2 }
  ' >> "$keep"
  for name in $(backups); do
    if ! grep -qx "$name" "$keep"; then
      rm -rf "${BACKUPS:?}/$name"
      log "removed $name"
    fi
  done
  rm -f "$keep"
  # Left over from a backup that was interrupted.
  find "$BACKUPS" -mindepth 1 -maxdepth 1 -name '.*.partial' -exec rm -rf {} +
}

# Names of the complete backups, newest first.
backups() {
  for path in "$BACKUPS"/????-??-??_????; do
    [ -d "$path" ] && basename "$path"
  done | sort -r
}

restore() {
  require_database
  name=${1:-}
  echo "$name" | grep -Eq '^[0-9]{4}-[0-9]{2}-[0-9]{2}_[0-9]{4}$' || fail "name a backup, e.g. $(backups | head -n 1)"
  source="$BACKUPS/$name"
  [ -f "$source/flowy.dump" ] || fail "no backup $name"
  (cd "$source" && sha256sum -c --quiet SHA256SUMS) || fail "backup $name is damaged"
  pg_restore --clean --if-exists --no-owner --single-transaction \
    --dbname="$DATABASE_URL" "$source/flowy.dump"
  log "database restored from $name"
  if [ -f "$source/pocket-id.tar.gz" ]; then
    find "$POCKET_ID" -mindepth 1 -delete
    tar -C "$POCKET_ID" -xzf "$source/pocket-id.tar.gz"
    log "Pocket ID data restored from $name"
  fi
}

# Waits until the next BACKUP_HOUR, so backups happen at night.
daemon() {
  log "daily backups at $HOUR o'clock, keeping $KEEP_DAYS days and $KEEP_WEEKS weeks"
  last=""
  while true; do
    today=$(date '+%Y-%m-%d')
    if [ "$(date '+%H' | sed 's/^0//')" -ge "$HOUR" ] && [ "$last" != "$today" ]; then
      if backup_once && prune; then
        last=$today
      else
        log "error: backup failed; trying again in ten minutes" >&2
      fi
    fi
    sleep 600
  done
}

case "${1:-}" in
  daemon) daemon ;;
  once) backup_once && prune ;;
  list) backups ;;
  restore) restore "${2:-}" ;;
  *) fail "usage: flowy-backup daemon | once | list | restore <name>" ;;
esac
