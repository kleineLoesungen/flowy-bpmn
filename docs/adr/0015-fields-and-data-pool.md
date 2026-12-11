# 15. Fields of catalog elements fill a data pool per instance

Status: partly superseded by ADR 16 (2026-12-11): fields are a catalog of their own and are used per task in the flow; the data pool and its history stay as described here.

## Context

Instances so far carry only choices and comments. Many manual workflows need structured data that travels with the case: number of days, an amount, a date, a choice. Later tasks read it and may correct it, and everyone involved wants to see what was entered and who changed it (issue #39). Summaries over many instances come later and build on this data.

## Decision

- **Fields belong to catalog elements** (ADR 11), not to a process. A field has a **key** (lowercase letters, digits and hyphens, starting with a letter), a label, a type, a required flag, and options for a choice. Types: `text`, `long-text`, `number`, `amount` (euros, at most two decimals), `date` (`YYYY-MM-DD`), `choice`, `yes-no`. At most 30 fields per element.
- The rules for definitions and values live in `apps/bpmn/model` (`fields`), so the Store and the Engine check the same way.
- **Who changes fields:** whoever creates an element sets them, and may change them later; admins may change any element's fields.
- **The data pool:** every instance keeps one current value per field **key**. Elements that use the same key share the value, so a later task shows it filled in and may change it.
- **Completing a task** sends values by key. A missing key keeps the current value; `null` clears it. Values for keys the element does not have are refused (`unknown_field`), values that do not fit are refused (`invalid_value`). Required fields must have a value afterwards, entered now or kept from before (`missing_value`).
- **Fields are read live.** The Engine asks the Store (`/internal/elements/{key}`) when a task is completed. A change to an element's fields applies to tasks completed from then on, also in running instances; it needs no new version.
- **History:** label and type are copied when a value is written, so old values stay readable when fields change. Every change is in the `task_completed` event (`values`: key, label, type, value, previous). Whoever sees the instance (ADR 12) sees its data.

## Consequences

- Deployed versions stay immutable (ADR 4), but the form of a task can change while an instance runs. Tasks that are already completed keep their values.
- A required field added later can block completing open tasks until it is filled in. That is intended: the requirement applies from then on.
- Elements that share a key but differ in type can conflict. The value is checked against the type of the task being completed; the label and type of the last write are shown.
- Decisions at gateways could later use the data, and summaries per instance or across flows can read it from one table.
