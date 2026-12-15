#!/bin/sh
# Makes a backup now (ADR 23), besides the nightly ones of the backup service.
#   ops/backup.sh
# Run it in the folder with compose.yml and .env; the backup lands in
# $BACKUP_DIR (default ./backups).
set -eu
cd "$(dirname "$0")/.."
docker compose run --rm backup once
