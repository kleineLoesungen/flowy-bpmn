# 7. Rust for services, TypeScript for the editor

Status: accepted (2026-12-03)

## Context

The engine is a state machine whose correctness matters; services should be small, fast to start and cheap to run.

## Decision

- All services (keys, store, engine, MCP gateway) are Rust in one Cargo workspace: axum for HTTP, sqlx for PostgreSQL, quick-xml for BPMN, rmcp for MCP. A shared crate (`core/runtime`) gives every service the same configuration, JSON logging, `/health` and graceful shutdown.
- The editor is TypeScript with bpmn-js (a JavaScript library) and Vite. The bpmn.io watermark stays visible, as its license requires.

## Consequences

- Strong types for the engine's states and small, non-root container images.
- Two toolchains (Cargo and npm) in CI.
