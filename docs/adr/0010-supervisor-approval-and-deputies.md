# 10. Approval by the supervisor of the instance creator, with deputies

Status: accepted (2026-12-08); extends ADR 5 and ADR 9

## Context

Many manual workflows end in an approval: an employee applies, and **their own** supervisor approves. A lane role such as "Vorgesetzte" is not enough for that, because every member of the role could approve every application. Supervisors are also absent now and then, so someone has to stand in for them during that time.

## Decision

- **Supervisor.** The directory keeps at most one supervisor per user. Only admins set it. A user cannot be their own supervisor. A supervisor can have a supervisor of their own; the same rules apply to them.
- **Deputies.** Every user can name deputies for a period (from, until). More than one deputy and overlapping periods are allowed. While a period runs, the deputy may complete the tasks that are assigned to the user **personally** (today: approvals as a supervisor). The user may still complete them as well. Tasks for a role are not affected, because every member of the role can do them anyway.
- **Lane.** Instead of a role, a lane can refer to "the supervisor of the instance creator" (`flowy:performer="creator-supervisor"`, namespace `urn:flowy:bpmn:1`). The start lane always refers to a role, because it decides who may start (ADR 9).
- **Engine.**
  - When a task of such a lane becomes active, it is assigned to the supervisor of the person who started the instance, as known at that moment.
  - The task may be completed by the assignee or by one of the assignee's deputies whose period runs at the time of completion. Deputies named later therefore also reach tasks that are already open.
  - There is **no escalation upwards**: the supervisor's own supervisor cannot complete the task, only a deputy.
  - The instance creator can never complete such a task for their own instance, even if they are a deputy of their supervisor.
  - If the instance creator has no supervisor, starting the instance is refused with a clear message, so no task gets stuck without an owner.
- **Directory API.** Generic and without BPMN (ADR 6):
  - admins set the supervisor (`PUT /directory/users/{id}/supervisor`)
  - users manage their deputies (`/directory/me/deputies`)
  - every signed-in user can list people to pick a deputy (`/directory/people`: id, name, e-mail)
  - services read a user's supervisor and the deputies active now (`/internal/users/{id}`, `/internal/users/{id}/deputies`).

## Consequences

- The engine knows two kinds of assignment from the start: a role (any member) and a person (assignee plus active deputies).
- Admins have to keep supervisors up to date. A change applies to tasks created afterwards; open tasks stay with the person they were assigned to.
- Signed-in users see the names and e-mail addresses of everyone who has signed in, so they can pick a deputy.
- Approval chains over several levels ("supervisor of the supervisor") are not part of this decision.

## Update

- Issue #97 (ADR 21): the supervisor lane points with `partitionElementRef` to the resource `Performer_creator-supervisor`; `flowy:performer` is read in older documents and used only while a draft is edited.
