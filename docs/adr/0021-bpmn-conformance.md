# 21. Standard BPMN carries the meaning

Status: accepted (2026-12-14)

## Context

Import and export (issue #85) are meant to keep flowy open: moving to flowy and away from it must be possible, and every proprietary extension builds a vendor lock. The check in [BPMN conformance](../bpmn-conformance.md) shows that every saved file is valid BPMN 2.0, but data fields, roles, called flows and automatic tasks carry their meaning only in `flowy:*` extensions, so other tools lose it. In the other direction the Store refuses common elements without behaviour, so files from other tools fail for no good reason.

No executable engine works without extensions: forms, assignment rules and connectors are vendor specific everywhere. The aim is that no meaning is lost, not that another engine runs a file unchanged.

## Decision

- **Where BPMN can express something, the standard form is the only one written and the one flowy reads:**
  - data fields: `itemDefinition` (type as XML Schema type), `dataObject`, and per task an `ioSpecification`; entering is an output, showing an input, required means not in `optionalOutputRefs` (#93);
  - roles: `resource` per role, `potentialOwner` on tasks, `partitionElementRef` on lanes; the supervisor lane as `resourceAssignmentExpression` (#97);
  - call tasks: `calledElement` with the called flow's process id (#98).
- **Process ids are formed automatically from the flow's name and never change**, also when the flow is renamed (#98).
- **Extensions remain only where BPMN has nothing:** automatic tasks, catalog elements, choice options, field types beyond XML Schema, fixed fields. The editor also writes what they do as plain-text `documentation`, without secrets (#100).
- **No shapes for data objects:** the diagram stays readable. A separate read-only view shows which task enters or shows which field (#99).
- **Import is tolerant:**
  - elements without behaviour are accepted and ignored (#92);
  - the editor's import removes conditions on flows with a hint, so the gateway becomes a choice by a person (#94);
  - unknown roles and data fields are mapped to existing ones, or created on request (#94); a file becomes a new flow only, never the draft of an existing one, and only admins create roles;
  - the check on deploy stays strict (ADR 3).
- **Old forms keep working:** published versions are immutable (ADR 4), so the model reads `flowy:role`, `flowy:performer`, `flowy:data`, `flowy:fixed` and `flowy:process` too, and the editor rewrites a draft into the standard form when saving it.
- **Files stay valid against the OMG schema**, checked in CI (#95).

## Consequences

- A flow exported from flowy keeps its data, roles and calls in a form other tools and engines read; what stays flowy-specific is also described in words.
- `apps/bpmn/model` reads two notations until no version uses the old one; the editor never writes the old one again.
- Data objects are invisible in the diagram, also in other modelers, which show only elements with shapes.
- Process ids become part of a flow's identity, so renaming a flow no longer changes how others refer to it.
