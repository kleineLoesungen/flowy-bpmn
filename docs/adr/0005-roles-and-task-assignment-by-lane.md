# 5. Two roles, task assignment by BPMN lane

Status: accepted (2026-12-03); roles now come from flowy, see ADR 8

## Context

Version 1 needs simple, understandable permissions that come from the identity provider.

## Decision

- **Admins** (members of the IdP group `ADMIN_GROUP`, see ADR 8) manage everything; every other signed-in user is a normal user.
- A user task may be completed by members of the flowy **role** its lane refers to (ADR 8). A user task outside any lane may be completed by every user. A lane that holds user tasks must refer to a role; the Store rejects the model otherwise.
- Store and Engine check permissions on every request, including per object (this process, this instance, this task).

## Consequences

- Who may do what is visible in the model itself.
- Until lanes store the role key (issue #17), the lane name must equal the role key.
