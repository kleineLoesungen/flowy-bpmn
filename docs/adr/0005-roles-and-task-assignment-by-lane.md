# 5. Two roles, task assignment by BPMN lane

Status: accepted (2026-12-08); roles now come from flowy (ADR 8), ownership and lane roles in ADR 9, approval by the supervisor in ADR 10, tasks of "everyone" and outside lanes go to the instance creator (ADR 12)

## Context

Version 1 needs simple, understandable permissions that come from the identity provider.

## Decision

- **Admins** (members of the IdP group `ADMIN_GROUP`, see ADR 8) manage everything. Who models a process depends on its owner role (ADR 9).
- A user task may be completed by members of the flowy **role** its lane refers to (ADR 8). A user task outside any lane may be completed by every user. A lane that holds user tasks must refer to a role; the Store rejects the model otherwise.
- Store and Engine check permissions on every request, including per object (this process, this instance, this task).

## Consequences

- Who may do what is visible in the model itself.
- Lanes store the role key in `flowy:role`; the lane name is only a label (ADR 9).
