# 9. Processes belong to a role; lanes refer to roles

Status: accepted (2026-12-08)

## Context

With roles in flowy (ADR 8), modelling no longer has to be an admin task. Teams should own their processes, and the roles in a model should come from the shared list instead of free text, so they stay consistent and can be searched later.

## Decision

- **Every process belongs to one role** (`ownerRole`, never `everyone`). Members of that role and admins see the draft, model, deploy, rename, hand over and delete it. Everyone else reads the process and its deployed versions, unless it is locked (ADR 14).
- **Creating needs an own role.** Users give a new process to one of their roles, admins to any role. A user without a role cannot create processes until an admin assigns one.
- **Removing:** a process that was never deployed is deleted. A deployed one is **archived**: hidden from the list, read-only, its versions stay, because instances may refer to them.
- **Lanes store the role key** as the attribute `flowy:role` (namespace `urn:flowy:bpmn:1`); the lane's name only shows the role's name. The editor offers the roles as a list when a lane is selected.
- **Deploy and check** reject a lane with tasks but no role, and a lane whose role does not exist. The Store asks the directory for the list of roles (`/internal/roles`).
- A new process starts with a pool, one lane for its owner role and a start event.

## Consequences

- Renaming a role changes nothing in deployed versions: they keep the key; the name in the lane is only a label.
- Processes created before this change have no owner; only admins can change them until they hand them over to a role.
- The Store depends on the directory for checks that involve other roles than the caller's.

## Update

- Issue #97 (ADR 21): saved drafts name the role in the standard form: the lane's `partitionElementRef` points to the resource `Role_<key>` on `definitions`, and the lane's tasks have it as `potentialOwner`. `flowy:role` is read in older documents and used only while a draft is edited.
