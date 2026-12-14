# 21. Standard BPMN with flowy extensions

Status: proposed (2026-12-14)

## Context

Flows should be importable and exportable (issue #85). The check in [BPMN conformance](../bpmn-conformance.md) shows that every saved file is valid BPMN 2.0, but data fields, roles, called flows and automatic tasks carry their meaning only in `flowy:*` extensions. Other tools show the diagram and lose that meaning. In the other direction the Store refuses common elements that have no behaviour, such as data objects or groups, so files from other tools fail for no good reason.

## Decision

- **The `flowy:*` extensions stay the source of truth.** The engine needs the catalog keys (roles, data fields, elements) and Store ids, which BPMN has no place for.
- **Standard counterparts are written next to them**, derived by the editor on save: data objects and data associations for data fields, resources and potential owners for roles, `calledElement` for call tasks. The Store ignores them and never reads meaning from them.
- **Import is tolerant where nothing changes:** elements without behaviour in a manual flow are accepted and ignored. Elements with behaviour flowy lacks are still refused (ADR 3).
- **Files stay valid against the OMG schema**, checked in CI.

## Consequences

- Other tools show data fields, roles and called flows; flowy behaves as before.
- Two representations of the same thing exist in a file. Because only the extensions count and the editor rewrites the derived part, they cannot disagree inside flowy; a file edited elsewhere may, and then the extensions win.
- Import into another installation still depends on its catalogs; the editor names what is missing.
