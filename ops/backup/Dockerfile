# Backups of flowy (ADR 23): the PostgreSQL client of the bundled database's
# version, SQLite for a consistent copy of Pocket ID's data, GNU date for weeks.
FROM postgres:19-alpine
RUN apk add --no-cache sqlite coreutils
COPY backup.sh /usr/local/bin/flowy-backup
# Pocket ID's files belong to this user (see pocket-id-volumes in compose.yml).
USER 65532:65532
ENTRYPOINT ["flowy-backup"]
CMD ["daemon"]
