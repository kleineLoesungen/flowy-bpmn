# 5. Two roles, task assignment by BPMN lane

Status: accepted (2026-12-03)

## Context

Version 1 needs simple, understandable permissions that come from the identity provider.

## Decision

- Two roles: **admin** (models and deploys processes, manages everything) and **user** (starts instances, completes tasks). Admins are the members of the IdP group named in `ADMIN_GROUP` (default `flowy-admins`); every other signed-in user is a user.
- A user task may be completed by members of the group whose name equals the task's **lane** name. A user task outside any lane may be completed by every user. A lane that holds user tasks must have a name; the Store rejects the model otherwise.
- Store and Engine check permissions on every request, including per object (this process, this instance, this task).

## Consequences

- Who may do what is visible in the model itself.
- Lane names must match group names in the identity provider exactly.
