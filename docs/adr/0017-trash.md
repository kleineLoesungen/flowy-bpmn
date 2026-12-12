# 17. Deleting means a week in the trash

Status: accepted (2026-12-11)

## Context

Elements, data fields, tags and instances pile up: test runs, old entries, ended instances. They should be removable (issue #66), but a mistake must be recoverable. Removing a catalog entry must not break the flows that still use it.

## Decision

- **Who deletes:**
  - Elements, data fields and tags: admins only.
  - Instances: admins and members of the owner role of the flow (as for cancelling, ADR 12).
  - Only ended instances (completed, withdrawn, cancelled) can be deleted (`instance_running` otherwise).
- **Deleting hides.** Entries get `deleted_at`/`deleted_by`.
  - A deleted catalog entry disappears from every picker and from its catalog page. Lists still return it with `deletedAt`, so names in existing flows keep resolving.
  - A deleted instance disappears from every list and view.
- **Flows keep working.** A task may still refer to a deleted element or data field: drafts deploy as before. Checking returns a hint (`hints`, codes `deleted_element`, `deleted_data_field`), never a problem.
- **The trash** (Mehr → Papierkorb) lists what the user may restore: instances for admins and the owner role, catalog entries for admins.
- **A week later it is removed for good.** Store and engine each empty their trash once an hour:
  - Instances older than 7 days in the trash go with their tasks, values, waiting tokens, events and outbox rows.
  - Catalog entries go only once no flow that is not archived uses them any more (draft or latest version, or tags); until then they stay in the trash as "noch in N Flows".
  - A removed tag also leaves archived flows.
- **The event log stays append-only** (ADR 12). The trigger allows exactly one exception: deleting the events of an instance that has been in the trash for more than 7 days.

## Consequences

- No data is lost by a single click; what is removed for good was in the trash for a week.
- Keys of deleted entries stay taken while they are in the trash.
- History of a removed instance is gone for good; whoever needs it keeps a backup (#37).

## Update (issue #69)

- **Roles** can be deleted by admins too, but only while no flow (not archived) owns them or has a lane of them, in the draft or the latest version. The directory knows nothing about flows: before deleting it asks `ROLE_USAGE_URL` (Compose: the Store's `/internal/roles/{key}/usage`) and refuses with `role_in_use`, naming the flows. In the trash a role grants nothing, cannot be assigned and is missing from pickers and `/internal/roles`; its memberships stay for a restore. After a week the directory removes it with its memberships.
- **Old instances in bulk:** admins put every ended instance whose end lies more than 1, 3, 6, 12 or 24 months back into the trash at once (`POST /trash/old-instances`, with `dryRun` to count first). Running instances stay; the week in the trash applies as for single ones.

