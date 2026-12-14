# 3. Own engine for a small BPMN subset

Status: accepted (2026-12-03); details of the engine in ADR 12

## Context

A BPMN model is the template; instances are created from it and worked through step by step by people. Version 1 has no system integration (no service tasks, no connectors). Existing engines (Camunda, Flowable, Operaton) are large Java products; bpmn-engine is a Node library.

## Decision

- We write our own token engine in Rust and support only: start and end events, tasks done by people (user tasks; plain and manual tasks count as user tasks, because every step is manual in v1), exclusive gateways (user picks the path) and parallel gateways (fork and join).
- The Store rejects models with other elements when deploying.
- Every state change is written to an event log per instance (who, when, what); the current state follows from it.

## Consequences

- The core logic stays small, testable and fully under our control.
- Each new BPMN element is a deliberate extension with tests, not a feature we get for free.

## Update

- ADR 18 adds automatic tasks: webhooks (`serviceTask`), mails (`sendTask`) and documents (`serviceTask`), run by the engine.
- ADR 19 adds call tasks (`callActivity`): a person of the lane starts another flow, and this one waits for it.
- ADR 21 keeps the subset, but accepts elements without behaviour on import, and the standard BPMN form carries roles, data fields and calls instead of `flowy:*` extensions.
