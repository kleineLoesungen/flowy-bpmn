# 20. Flows are public, locked or secret

Status: accepted (2026-12-12)

## Context

ADR 14 hides a process from everyone not involved. Call tasks (ADR 19) need to name the flow they start, so a hidden flow could never be called, and owners of flows like "Laptop bestellen" want them called from many places without showing their content to everyone (issue #73). Admins are not involved in every flow, but they are the only ones who see everything, so conflicts between flows must reach them.

## Decision

- **Three levels** (`visibility` on `POST` and `PATCH /processes`):
  - **Public:** as before, everyone sees the flow.
  - **Locked:** everyone sees the title (`titleOnly` in the list and on `GET /processes/{id}`), but not owner, draft, versions or what the flow refers to. Other flows may call it.
  - **Secret:** what ADR 14 called locked: seen only by admins, the owner role, the roles of its lanes and whoever takes part in an instance. No flow may call it.
- Locked processes from before become secret (migration), so nothing changes for them.
- **No lane of "everyone"** in a locked or a secret flow (`everyone_in_locked_process`), as before.
- **Calling needs the start right.** A call brings no right with it: whoever starts the call task needs the role of the called flow's start lane, whatever its visibility. Otherwise flows could be started by people who must not.
- **A flow that becomes secret** cannot be called any more: the Store's check reports such calls (`unknown_called_flow`), and the engine refuses to start them (`called_flow_secret`). On a call card its name is not shown.
- **Admins learn about conflicts** (`GET /conflicts`): call tasks in the latest version of a flow that start a secret, archived or deleted flow. The editor shows their number on "Mehr" and lists them under **Mehr → Konflikte**. No notification is sent.

## Consequences

- Flows can be shared as building blocks without showing their content.
- Making a flow secret can break calls elsewhere; the admins see where and the owners of the calling flows change them.
- The conflict list parses the latest versions on each request; that is fine for the expected number of flows.

## Update

- Issue #105: a locked flow someone may not open is no longer in their flow list or filters, so the list holds only what they can open. They still find it when picking a flow to call (`GET /processes?callable=true`), with its title only.
