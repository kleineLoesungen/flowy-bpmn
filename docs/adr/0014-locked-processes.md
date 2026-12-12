# 14. Locked processes are seen only by those involved

Status: accepted (2026-12-11), extended by ADR 20: what was "locked" here is now "secret"

## Context

Every user sees every process and its deployed versions (ADR 9). That suits most flows, but some are meant only for a few roles, such as an HR process or one for managers. For them, seeing the process only in the list is already too much. Instances already have their own visibility (ADR 12), but the process itself did not.

## Decision

- A process is **open** by default. Whoever may change it (owner role, admins) can **lock** it when creating it or later, and unlock it again (`locked` on `POST` and `PATCH /processes`).
- A locked process is seen only by those **involved**:
  - admins,
  - members of the owner role,
  - members of a role used in a lane of the draft or of a deployed version,
  - users who started an instance of it, completed one of its tasks, or have an open task of it (also as a deputy, as in ADR 10).
- The Store learns about instances from the engine (`GET /internal/users/{id}/processes`). It asks only if the caller does not already see every listed process by role. If the engine is not reachable, it answers 503.
- Others do not see the process in the list or in the catalog counts. For them its draft, versions and the process itself return 404, as if it did not exist.
- **No "everyone" in a locked process.** A lane with the role `everyone`, or a start event or task outside a lane with a role or performer, would let anyone start the process. Locking refuses such a process (422 `everyone_in_locked_process` with the element ids). Check and deploy report it as the problem `everyone_in_locked_process`. The editor hides "Jeder" from the lane picker while the process is locked.
- Locking checks the draft and the latest version under the same row lock as deploy, so the two cannot overtake each other.

## Consequences

- Instances, tasks and their history keep their own rules (ADR 12). Someone who no longer sees a locked process can still see their own instances of it.
- Whether someone sees a process can change without a change to the process, for example when they get a role or a task.
- The Store now depends on the engine for the list of processes. The engine does not call the Store on this path, so there is no cycle at runtime; in Compose the Store has no `depends_on` on the engine.
