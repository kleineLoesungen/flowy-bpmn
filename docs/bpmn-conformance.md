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

- **Download:** the button beside the draft's actions saves the flow as shown as a `.bpmn` file: the draft with unsaved changes (`<key>.bpmn`, or `<key>-v<n>.bpmn` while it is unchanged since version n), or the version picked (`<key>-v<n>.bpmn`). It is the standard form a saved draft has (ADR 21).
- **Open a file** (beside **Neu** in the flow list) makes a new flow from a `.bpmn` file; importing into an existing flow is not offered (issue #94). Whoever may create flows may import, and the owner role is one of their own, as when creating one. The flow gets its key from its name like any new flow (#98); a file with more than one process is refused.
  - Roles come from the lanes: the resource a lane names (`partitionElementRef`), else its name. Roles flowy knows by key go in unchanged; for the others the editor suggests one of the same name, or to create it, which only admins may; a lane may also stay without a role. The supervisor lane needs nothing.
  - Data fields come from the data objects the tasks enter (output association) or show (input association), with the type of their `itemDefinition`. Known keys go in unchanged, the others are mapped to a field of the same label or created. Data objects, their references and their shapes do not stay; the associations become flowy's standard form.
  - Catalog elements (`flowy:element`) and called flows (`calledElement`) that do not exist are mapped or removed; the task stays.
  - Credentials (ADR 18): a file names only the key of the credentials a webhook uses, never their value, so nothing secret leaves flowy with a download. Keys this installation does not have are mapped to existing credentials, or kept; then an admin creates credentials under that key before deploying, which the Store refuses until then.
  - Conditions on sequence flows are removed with a note, so the gateway becomes a choice by a person (ADR 12). What flowy cannot run (other elements, event definitions on start and end events) stays in the draft and is listed; the check on deploy stays strict.
  - One imported flow opens with its draft checked, so the problems left are marked.
- **Admins** (issue #159) download all flows at once as a ZIP archive (beside **Neu**; each flow's draft, else its newest version, as `<key>.bpmn`), and open many `.bpmn` files or ZIP archives of them at once: one owner role and one decision per role, field, element, called flow and credential for all files; flows of the same import may call each other.
- The API (`GET`/`PUT /processes/{id}/draft`, versions) and the MCP tools take and give the same files.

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
| Import and export in the editor | download as `.bpmn`; open a file as a new flow; unknown roles and data fields are mapped or created; conditions on flows are removed with a hint, so the gateway becomes a choice by a person (done) | #94 |
| Staying valid | the fixtures and the XML the browser flows save are checked against `BPMN20.xsd` in CI | #95 |

Published versions keep the old form (ADR 4), so `apps/bpmn/model` reads both; the editor writes only the standard form from then on.

No engine runs another engine's files unchanged: forms, assignment rules and connectors are vendor specific everywhere. The goal is that no meaning is lost when a flow moves, not that it runs elsewhere without work.
