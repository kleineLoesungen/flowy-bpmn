# BPMN conformance

How far flowy's diagrams follow BPMN 2.0 (OMG, `http://www.omg.org/spec/BPMN/20100524/MODEL`) as of December 2026, where they deviate, and what that means for importing and exporting (issue #85). The direction that follows is at the end and in [ADR 21](adr/0021-bpmn-conformance.md).

## How it was checked (2026-12-14)

- The fixtures of `e2e/` (`leave`, `approval`, `integration`, `calling`, `called`, `return`) were opened in the editor, arranged and saved, and the saved XML was validated against the OMG schema `BPMN20.xsd` (with lxml). One more file added a call task with `flowy:send` and a mail task with `flowy:mail`.
- The same files were parsed by a second engine, SpiffWorkflow 3.2 (Python).
- Typical constructs of other tools were sent to the Store's `POST /validate`.

## What is conformant

- Every file the editor saves is **valid against the BPMN 2.0 schema** and opens in SpiffWorkflow. The editor writes the standard namespaces, `isExecutable` (`false` for a flow that is only documented, issue #153), a `collaboration` with one `participant` and the diagram interchange (`bpmndi`), so the layout survives.
- **Extensions use BPMN's own extension points.** `flowy:*` attributes (`role`, `performer`, `element`, `action`, `process`, `documents`) are allowed by `anyAttribute namespace="##other"`; `flowy:data`, `flowy:fixed`, `flowy:send`, `flowy:receive`, `flowy:webhook`, `flowy:mail` and `flowy:document` live in `bpmn:extensionElements`. Other tools keep or ignore them; none rejects the file.
- The element types mean what the standard says: `userTask`, `manualTask`, `task` (done by people), `serviceTask` (webhook, document), `sendTask` (mail), `callActivity`, `exclusiveGateway`, `parallelGateway`, plain start and end events, lanes.
- On import, attributes of other vendors (e.g. `camunda:assignee`), `documentation`, `textAnnotation`, `association` and further participants without a process (black-box pools) are accepted and ignored.

## Where flowy deviates

Valid XML is not the same as a model another tool understands. These things carry meaning only through flowy's extensions, so other tools show the diagram but lose the meaning:

| Topic | flowy writes | BPMN would say | Seen in other tools |
|---|---|---|---|
| Data fields (ADR 15, 16) | `flowy:data field use required` in the task, `flowy:fixed` in the process | `dataObject` + `dataObjectReference`, `itemDefinition`, `ioSpecification` with `dataInput`/`dataOutput`, `dataInputAssociation`/`dataOutputAssociation` | nothing: fields are invisible |
| Roles of lanes (ADR 9) | `flowy:role="key"` on the lane, name as label | `resource` on `definitions`, lane `partitionElementRef` to it, `potentialOwner`/`performer` with `resourceRef` on tasks | only the lane name |
| Supervisor lanes (ADR 10) | `flowy:performer="creator-supervisor"` | `performer` with a `resourceAssignmentExpression` | only the lane name |
| Called flow (ADR 19) | `flowy:process="<store id>"` | `calledElement="<QName of a process>"` | a call activity that calls nothing |
| Automatic tasks (ADR 18) | `flowy:action` + `flowy:webhook`/`mail`/`document` | `implementation`, `operationRef`, `messageRef` | a service or send task without content |
| Catalog elements (ADR 11) | `flowy:element="key"` | no counterpart | — |

`flowy:element`, the templates of automatic tasks and the Store ids of called flows have no standard counterpart; they stay extensions in any case.

## What flowy refuses on import

The Store checks the subset of ADR 3 also for documents that come from elsewhere (`PUT /processes/{id}/draft`, MCP). Refused are, with the code `unsupported_element` unless noted:

- **Elements without behaviour that other tools write often:** `dataObject`, `dataObjectReference`, `dataStoreReference`, `property`, `group` and `category`, and on `definitions` `itemDefinition`, `message`, `resource`. They change nothing in a manual flow, yet a whole file fails because of them.
- **Elements with behaviour flowy does not have:** intermediate and boundary events, event-based gateways, inclusive gateways, sub-processes, loops and multi-instance, nested lanes, conditions on flows (`condition_not_supported`), more than one process (`process_count`). Refusing them stays right: ignoring them would change what the flow does.

## Import and export today

- The editor has **no import or export**: no button that downloads the diagram as a `.bpmn` file and none that opens one. The only ways are the API (`GET`/`PUT /processes/{id}/draft`, versions) and the MCP tools.
- An export is a valid BPMN file with flowy's extensions. Imported into flowy again (same installation), it keeps everything. In another installation, role keys, data field keys, catalog elements and called flows only work if they exist there too.

## Direction

Import and export are there to keep flowy open: moving to flowy and away from it must be possible. [ADR 21](adr/0021-bpmn-conformance.md) therefore turns the table above around: where BPMN has a place for something, that place carries the meaning, and `flowy:*` remains only where BPMN has none.

| Topic | Standard form | Issue |
|---|---|---|
| Elements without behaviour on import | accepted and ignored | #92 |
| Data fields | `itemDefinition` (type as `xsd:string`, `xsd:decimal`, `xsd:date`, `xsd:boolean`), `dataObject`, `ioSpecification` per task: entering = `dataOutput` with `dataOutputAssociation`, showing = `dataInput` with `dataInputAssociation`, required = not in `optionalOutputRefs`. No shapes in the diagram | #93 |
| Roles | `resource` per role, `potentialOwner` on tasks, `partitionElementRef` on lanes; supervisor lane as `resourceAssignmentExpression` | #97 |
| Called flow | `calledElement` with the called flow's process id, formed from its name once and never changed | #98 |
| Seeing data fields | a read-only view: tasks × fields with entering, showing, required, fixed | #99 |
| What stays an extension | automatic tasks, catalog elements, choice options, multi-line text, amount in €, fixed fields, durations in working days or hours (ADR 22, #82, #151; hours as ISO 8601 `PT4H`); also written as plain-text `documentation`, without secrets | #100 |
| Import and export in the editor | download as `.bpmn`; open a file as a new flow; unknown roles and data fields are mapped or created; conditions on flows are removed with a hint, so the gateway becomes a choice by a person | #94 |
| Staying valid | the fixtures and the XML the browser flows save are checked against `BPMN20.xsd` in CI | #95 |

Published versions keep the old form (ADR 4), so `apps/bpmn/model` reads both; the editor writes only the standard form from then on.

No engine runs another engine's files unchanged: forms, assignment rules and connectors are vendor specific everywhere. The goal is that no meaning is lost when a flow moves, not that it runs elsewhere without work.
