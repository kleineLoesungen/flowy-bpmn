# 11. Tasks refer to a shared element catalog

Status: accepted (2026-12-08)

## Context

Processes consist of lanes and tasks. If everyone names tasks freely, the same step appears under many names, and nobody can find "all processes that check a request". Picking from what exists should be the rule, creating something new the exception (issue #18).

## Decision

- The **Store** keeps a catalog of elements: a stable **key** (lowercase letters, digits, hyphens), a name and a description. It belongs to the BPMN app, so it lives in the Store, not in `core/`.
- A task refers to an element by key in `flowy:element` (namespace `urn:flowy:bpmn:1`). The task's label shows the element's name.
- Checking and deploying reject tasks whose element is not in the catalog (`unknown_element`). A task without an element is still allowed for now.
- Whoever may create processes (an own role, or admin) may add elements. Only admins rename them or change descriptions; keys never change. Elements cannot be deleted yet, because versions refer to them.
- For filters, the Store records which roles and elements the draft and the latest version refer to, read leniently by the model crate (`references`), so unfinished drafts count too. Callers who may edit see the draft's references, everyone else those of the latest version, because only editors may see the draft (ADR 9).
- `GET /processes` filters by `role`, `element` and name (`q`).

## Consequences

- The editor offers the catalog when a task is selected and creates a new element only on request.
- Processes and the catalog can be searched without reading BPMN in SQL.
- Making the element mandatory for every task later only needs one more check.
- Data that tasks enter or show is a catalog of its own (ADR 16), not part of the elements.
