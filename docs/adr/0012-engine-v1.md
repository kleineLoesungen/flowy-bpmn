# 12. Engine v1: tokens, decisions, assignment

Status: accepted (2026-12-09); implements ADR 3, ADR 5 and ADR 10

## Context

Deployed process versions (ADR 4) shall be started and worked through by people. Approvals go to the supervisor of the instance creator, with deputies (ADR 10).

## Decision

- **Definitions.** When an instance starts, the engine fetches the latest version of the process from the Store (`/internal/processes/{id}/deployment`, not routed by the gateway) and keeps a copy per process and version. Versions are immutable, so running instances never need the Store again.
- **Starting.** Whoever has the role of the start event's lane may start (ADR 9); a start event outside lanes, or in the lane of `everyone`, may be started by every user. Archived or never deployed processes cannot be started. If the process has a lane of the creator's supervisor and the creator has no supervisor, the start is refused (`no_supervisor`).
- **Tokens.** One action (start, completing a task) moves tokens until each one reaches a task, an end event or a waiting join:
  - a task becomes an open task;
  - an end event consumes the token; the instance is completed when no task is open and no token waits at a join;
  - an exclusive gateway with one outgoing flow passes the token on; with several, the action must name the path (`choices`: gateway id → sequence flow id). The task list shows these **decisions** with the names of the paths, so the person completing the task decides;
  - a parallel gateway with several outgoing flows forks; with several incoming flows it waits until a token arrived on every incoming flow, then goes on once.
- **Assignment.** A task in a role's lane is open to every member of the role. A task in the lane of the creator's supervisor is assigned to the supervisor known when the task opens. A task in the lane of "everyone", or outside lanes, belongs to the person who started the instance: everyone may start, but what comes back later ("fix your request") is theirs, not every user's (changes ADR 5 for tasks outside lanes).
- **Completing.** Members of the task's role complete role tasks. The person who started completes their own tasks; deputies do not. Another person task is completed by its assignee or one of the assignee's deputies whose period runs at that moment; never by the instance creator, never by the supervisor's supervisor (ADR 10). Admins have no extra rights on tasks.
- **Ending early.** Whoever started an instance may always withdraw it; admins and members of the process's owner role may cancel it. Open tasks and waiting joins are removed, the instance ends as `withdrawn` or `cancelled`, and the log records who ended it, why (optional) and which tasks were open (#41).
- **Assigning role tasks (issue #80).** Members of a task's role and admins assign it to one member of the role or to nobody; every member may still complete it. The history keeps each assignment (`assigned`), and whoever gets the task from someone else is notified.
- **Seeing instances.** The creator, admins, members of the process's owner role, everyone who completed or may complete one of its tasks, and all members of a role that had a task in it, open or done (issue #79). Tasks in the lane of `everyone` belong to the creator and let nobody else in.
- **Event log.** Every change (started, task opened, task completed with the chosen paths, completed, withdrawn, cancelled) is written to an append-only log per instance. Tables for open tasks and waiting joins hold the current state for fast queries; both change in the same transaction as the log. One instance is changed by one transaction at a time (row lock).

## Consequences

- Deploying a new version never changes running instances.
- Loops are allowed; a path that cycles through gateways without reaching a task is stopped as an error.
- Supervisors changed later do not move open tasks; this needs a later "reassign" feature.
- Decisions right after the start event are supported by the API (`choices` on start); the editor does not ask for them yet.
