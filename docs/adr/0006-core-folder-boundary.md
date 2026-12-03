# 6. Generic core in `core/`, extracted later

Status: accepted (2026-12-03)

## Context

Gateway, login and API keys are useful for further apps. Moving them to their own repository now would mean two repositories, two pull requests and a release for every interface change while the interfaces still change often. Our standards say: generalise only once a pattern repeats.

## Decision

- Generic parts live in `core/` (Caddy base configuration, oauth2-proxy setup, key service, shared Rust runtime, Rust Dockerfile).
- Rule: **nothing in `core/` knows about BPMN.** Apps plug in with their own Caddy routes (`apps/<name>/<name>.caddy`) and services.
- When the second app starts, `core/` moves to its own repository and is released as versioned images (`1.0.0`).

## Consequences

- Fast iteration now; the extraction later is a move, not a rewrite.
- Reviews must check that no app knowledge leaks into `core/`.
