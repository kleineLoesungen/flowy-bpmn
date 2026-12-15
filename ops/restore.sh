#!/bin/sh
# Puts a backup back (ADR 23): stops flowy, restores the database and Pocket
# ID's data, starts flowy again. Everything changed since that backup is lost.
#   ops/restore.sh                 lists the backups
#   ops/restore.sh 2026-12-15_0200 restores that one, after asking
#   ops/restore.sh 2026-12-15_0200 --yes
set -eu
cd "$(dirname "$0")/.."

if [ $# -eq 0 ]; then
  echo "Backups (newest first):"
  docker compose run --rm backup list
  echo "Restore one with: ops/restore.sh <name>"
  exit 0
fi

name=$1
if [ "${2:-}" != "--yes" ]; then
  printf 'Replace all data of flowy with the backup %s? Type "yes": ' "$name"
  read -r answer
  [ "$answer" = "yes" ] || { echo "Nothing changed."; exit 1; }
fi

# Only the database and the backup service keep running, so nothing writes
# while the data goes back.
running=$(docker compose ps --services --status running | grep -vx -e postgres -e backup || true)
if [ -n "$running" ]; then
  # shellcheck disable=SC2086 # one service per word
  docker compose stop $running
fi
docker compose run --rm backup restore "$name"
if [ -n "$running" ]; then
  # shellcheck disable=SC2086
  docker compose start $running
fi
echo "Restored $name."
# Pocket ID keeps a lock of the running instance for about a minute; from a
# backup only minutes old it restarts until that lock ran out.
echo "If Pocket ID restarts at first, give it a minute."
