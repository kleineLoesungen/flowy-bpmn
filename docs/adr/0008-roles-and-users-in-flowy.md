# 8. Roles and users are kept in flowy

Status: accepted (2026-12-08); replaces the group-based parts of ADR 5

## Context

The engine has to know who may work on which task, and every flow needs an owner. Groups at the login provider are a poor fit for that: providers differ (Google has none), only their admins can change them, and flowy cannot list them. Admins of flowy should assign people to roles themselves.

## Decision

- A generic **directory** service in `core/` keeps users, roles and memberships in its own schema. Nothing in it knows about BPMN.
- A user is recorded on their first request (id = OIDC `sub`, plus e-mail and name). Admins can assign roles only to people who have signed in once.
- A role has a **stable key** (lowercase letters, digits, hyphens), which other services store, and a name that can change.
- **`everyone`** is built in: every signed-in user has it; nobody assigns it.
- **Admins** are the members of the group `ADMIN_GROUP` (default `flowy-admins`) at the login provider. This is the only group flowy reads from the provider, so there is always someone who can assign roles.
- After every successful authentication, Caddy calls the directory (`/internal/enrich`, `forward_auth`). The directory records the caller and answers with `X-User-Roles` and `X-User-Admin`, which Caddy passes on to the service. Services never ask the directory who someone is.
- Only admins create and rename roles and assign them (`/api/directory`). Every signed-in user can list roles, so pickers in the apps can offer them.

## Consequences

- Store, Engine and later apps get roles and the admin flag with every request, the same way as the user id.
- One more internal call per request (two small queries). If that ever matters, the directory can cache.
- Roles cannot be deleted yet: they may be referenced by flows. Deleting comes once references can be checked.
