# 23. Backups

Status: accepted (2026-12-15)

## Context

flowy keeps everything that matters in PostgreSQL: flows and their versions, instances, the event log, data, documents, roles and keys. With the bundled login provider, Pocket ID keeps its users, passkeys and OIDC clients in a SQLite file. Losing either means losing the work of everyone. Operators range from beginners on a single server to teams with their own database and backup systems (issue #37).

## Decision

- **A `backup` service in compose** makes one backup a night from `BACKUP_HOUR` (default 2) in `TIME_ZONE`: `pg_dump` in PostgreSQL's custom format of `DATABASE_URL`, so an external database is backed up too, and, if Pocket ID's data exists, a consistent copy of its SQLite file (`sqlite3 .backup`) plus its other files.
- **Each backup is a folder** `BACKUP_DIR/YYYY-MM-DD_HHMM` with `flowy.dump`, `pocket-id.tar.gz` and `SHA256SUMS`, written under a hidden name first, so an interrupted backup never looks complete.
- **Retention:** the newest backup of each of the last `BACKUP_KEEP_DAYS` (7) days and of each of the last `BACKUP_KEEP_WEEKS` (4) weeks stays; the rest is removed after every backup.
- **By hand:** `ops/backup.sh` makes one now; `ops/restore.sh <name>` stops everything but the database, checks the checksums, restores with `pg_restore --clean --single-transaction` and puts Pocket ID's data back, then starts flowy again.
- **Its own image** (`ops/backup/Dockerfile`): the PostgreSQL client of the bundled database's version, SQLite and GNU date; it runs as the user Pocket ID's files belong to, not as root.
- **Copies elsewhere are the operator's job.** Backups on the same disk protect against mistakes, not against losing the server; the guide (`docs/betrieb/sicherung.md`) says how to copy them away.
- **The CI restores a backup** on every change: a table dropped after the backup comes back.

## Consequences

- Without any setting flowy is backed up every night; a restore is one command.
- The dump matches PostgreSQL 19; a much older external server may need a client of its own version.
- Backups contain everything, including personal data and the credentials catalog: the folder must be protected like the database.
