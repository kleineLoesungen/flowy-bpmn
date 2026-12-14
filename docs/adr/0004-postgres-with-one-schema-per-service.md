# 4. PostgreSQL with one schema per service, versions via the Store API

Status: accepted (2026-12-03)

## Context

Keys, process versions and instances need transactions, especially for token moves in the engine. The core should also work for apps that already have a database.

## Decision

- PostgreSQL, connected by `DATABASE_URL` only. The Compose profile `db` bundles a container; without it an existing server is used.
- One schema per service (`keys`, `store`, `engine`). No service reads another service's schema.
- Deployed process versions are immutable. The engine fetches a version through the Store API when it starts an instance and pins the instance to it.

## Consequences

- One backup covers everything, while the services stay independent.
- The engine depends on the Store API being available when an instance starts.

## Update

- Issue #106: old versions are thinned out by the Store every six hours: of the versions older than a week the last of each day stays, older than two weeks the last of each week, older than four weeks only the last of them all; the newest version of a flow always stays (days and weeks in UTC). Versions are still never changed, and only the thinning may delete them (`store.thinning` in its transaction). Instances are not affected: the engine keeps its own copy of the version they run on (ADR 12). Numbers are not reused, so the list of versions has gaps.
