# BPMN conformance

How far flowy's diagrams follow BPMN 2.0 (OMG, `http://www.omg.org/spec/BPMN/20100524/MODEL`), where they deviate, and what that means for importing and exporting (issue #85). Decisions that follow from it: [ADR 21](adr/0021-bpmn-conformance.md).

## How it was checked (2026-12-14)

- The fixtures of `e2e/` (`leave`, `approval`, `integration`, `calling`, `called`, `return`) were opened in the editor, arranged and saved, and the saved XML was validated against the OMG schema `BPMN20.xsd` (with lxml). One more file added a call task with `flowy:send` and a mail task with `flowy:mail`.
- The same files were parsed by a second engine, SpiffWorkflow 3.2 (Python).
- Typical constructs of other tools were sent to the Store's `POST /validate`.

## What is conformant

- Every file the editor saves is **valid against the BPMN 2.0 schema** and opens in SpiffWorkflow. The editor writes the standard namespaces, `isExecutable="true"`, a `collaboration` with one `participant` and the diagram interchange (`bpmndi`), so the layout survives.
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

## Proposals

ADR 21 records the direction; each step has its own issue.

1. **Accept elements without behaviour** (#92): `dataObject`, `dataObjectReference`, `dataStoreReference`, `property`, `group`, `category`, `itemDefinition`, `message`, `resource`, data associations, and ignore them, as for `textAnnotation`. A file from another tool then fails only where flowy really lacks behaviour.
2. **Write the standard counterparts next to the extensions** (#93). The editor adds, derived on save, `dataObject`/`dataObjectReference` for data fields used in the flow with data associations for `enter` (output) and `show` (input), `resource` per role with `partitionElementRef` on the lanes and `potentialOwner` on the tasks of a lane, and `calledElement` with the called process's BPMN id. The `flowy:*` extensions stay the source of truth; the Store ignores the derived elements and the editor rewrites them. Open: whether data objects get shapes in the diagram (visible, but busier) or exist only in the XML.
3. **Import and export in the editor** (#94): download a version or the draft as `.bpmn`, and open a `.bpmn` file as the draft of a new or the current flow. On import the editor names what does not exist here (roles, data fields, elements, called flows) and offers to pick a replacement, as **Prüfen** does now.
4. **Check conformance in CI** (#95): validate the fixtures and the XML the browser flows save against `BPMN20.xsd`, so a change of the editor cannot write an invalid file unnoticed.
