# 19. A flow starts another flow

Status: accepted (2026-12-12)

## Context

A flow should be able to start other flows, e.g. "Neue Mitarbeiterin" starts "Laptop bestellen" and "Zugänge einrichten" (issue #62). BPMN calls this a call activity. Data fields (ADR 15, ADR 16) and documents (ADR 18) should travel along, and the right people must start the new instances, because the creator decides about supervisor approvals and withdrawing (ADR 10, ADR 12).

## Decision

- **A call task is a `callActivity` in a lane:** `flowy:process` names the flow (its id in the Store), `flowy:documents` the document tasks whose documents go along, `flowy:data` the fields that come back.
- **A person of the lane starts it.** The task is in their list like any task, with a start button instead of a form (`POST /tasks/{id}/start`). Whoever starts becomes the creator of the new instance, with their right to start that flow: the role of its start lane, and supervisor if the flow needs one. Locked flows (ADR 14) are started only by those who may.
- **The newest version** of the called flow is started.
- **The calling flow waits.** The call task stays open until the new instance ends. Several calls run at once behind a parallel gateway. Right after a call task there may be no choice at an exclusive gateway (`choice_after_call`): the flow goes on by itself.
- **Data and documents:**
  - Values go by equal key, because the catalog is shared. The new instance gets the values of the fields its version uses, without a task (`taskId: null`).
  - At the end, the values of the fields the call task enters come back, and so do the documents the new instance wrote. The engine's worker (ADR 18) completes the call task as `flowy` and moves on.
  - The chosen documents are copied into the new instance, marked with where they came from.
  - **Pairs (issue #72):** `<flowy:send from to offset>` hands a field of the calling flow to a field with another key in the new instance; `<flowy:receive from to offset>` brings one back, only into a field the call task enters. A pair wins over the same key. Both fields have the same type. An offset moves dates by whole days and numbers and amounts by a value (at most two decimals); a value that does not fit afterwards is left out. The Store checks types, offsets and that the called flow uses its side of each pair (`invalid_mapping`). Computed fields (formulas) are a separate feature.
- **Not finished:** if the new instance is withdrawn or cancelled, the call task can be started again (`call_ended` in the history).
- **Ending the caller ends its calls:** withdrawing or cancelling the calling instance cancels the running instances it started, and theirs.
- **Links both ways:** an instance names its parent (`parent`), a call task its instance (`childId`), events `call_started`, `call_ended` and the completed task name it.
- **The Store checks** that the called flow exists, is not archived, has a version and is not the flow itself (`unknown_called_flow`).

## Consequences

- Big flows can be split into smaller ones that also run alone.
- Whoever starts a call task needs the right to start the called flow; the flow's owner chooses the lane accordingly.
- A called flow may change between two starts; the calling flow keeps working as long as the fields with the same keys still exist. A pair whose field the newest version no longer uses hands nothing over; **Prüfen** names it.

## Update

- Issue #98 (ADR 21): call tasks name the flow by its key in the standard `calledElement`. A key is formed from the flow's first name and never changes; it is also the id of the BPMN process. Drafts and versions with `flowy:process` (the Store id) keep working, and the editor writes `calledElement` when it saves them.
