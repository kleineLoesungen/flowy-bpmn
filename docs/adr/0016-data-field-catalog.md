# 16. Data fields are a catalog; flows say which task enters, shows or fixes them

Status: accepted (2026-12-11); replaces the fields of elements from ADR 15

## Context

ADR 15 put fields on catalog elements and shared values by key. In use, three things did not fit:

- The fields were hard to find (**Mehr → Elemente → Felder bearbeiten**) and could not be set while modelling.
- The same key could have different types in two elements.
- Fields were read live, so a running instance could suddenly ask for something else.

The use cases are:

- data is collected over the whole instance and complete at the end;
- it is used at the end or in between (webhook, mail, document; #38);
- some data is entered once and must not change afterwards;
- other data is updated along the way;
- a task shows data without changing it, e.g. to decide on it.

## Decision

- **Catalog of data fields** in the Store (`/data-fields`), like elements and tags.
  - A field has a key (`^[a-z][a-z0-9-]{0,39}$`), a label, a type and, for `choice`, its options.
  - Key and type never change, because values and templates rely on them. Label and options may change.
  - Modellers add fields. Whoever created a field, and admins, change it.
  - The fields of elements from ADR 15 moved into this catalog (one per key, the first definition wins). Elements have no fields any more.
- **Tasks use fields in the flow**: `<flowy:data field="…" use="enter|show" required="true"/>` in the task's `extensionElements`.
  - `enter` asks for the value; `required` only applies there.
  - `show` displays it read-only.
  - The modeler edits this in the task's properties, where a new field can also be added to the catalog.
- **Fixed per flow**: `<flowy:fixed field="…"/>` in the process's `extensionElements`. Once such a field has a value in an instance, no task can change it (`fixed_value`). In the editor this is a checkbox per field ("festschreiben"); it applies to the whole flow. There is no exception for admins: a wrong fixed value means starting a new instance.
- **Versions keep their field definitions.**
  - On deploy, the Store checks that every field exists (`unknown_data_field`) and copies the definitions of the fields the flow uses into the version (`versions.data_fields`).
  - The engine copies them with the version and uses only those. Running instances never change.
  - A changed label or option is a reason to deploy again, even with an unchanged draft.
- **The engine** (`apps/bpmn/engine/src/data.rs`):
  - Tasks list their fields (`fields`: definition plus `use`, `required` and `fixed`).
  - Completing accepts values only for `enter` fields, checks them (model crate) and keeps required fields filled.
  - The instance view lists every field of its version, also empty ones, so it is visible what is still missing.
- **The data pool and its history stay as in ADR 15**: one value per key and instance, every change in the `task_completed` event.

## Consequences

- Templates for webhooks, mails and documents (#38) can refer to `{{key}}`. The Store can check on deploy that a template only uses fields the flow collects.
- The fields of a flow are visible where they are used, in the modeler; the catalog keeps names and types consistent across flows.
- Instances started before this change have no field definitions in their version: their tasks show no fields. Their existing values stay visible.

## Update

- Issue #93 (ADR 21): saved drafts write data fields in the standard form: a `dataObject` `Field_<key>` with an `itemDefinition` `Item_<key>` (type as XML Schema type, `flowy:type` where that says too little), and per task an `ioSpecification` whose inputs are the fields it shows and whose outputs those it enters, joined to the data objects by data associations; an output in `optionalOutputRefs` need not be filled in. Data objects get no shapes, so the diagram stays readable. `flowy:data` is read in older documents and used only while a draft is edited; `flowy:fixed` stays an extension. Opened again, a task lists the fields it shows before those it enters.
