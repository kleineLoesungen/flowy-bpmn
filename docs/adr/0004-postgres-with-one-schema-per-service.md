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
