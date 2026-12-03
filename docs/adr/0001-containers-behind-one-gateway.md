# 1. Containers behind one gateway with path routing

Status: accepted (2026-12-03)

## Context

flowy consists of an editor, a store for process definitions, a workflow engine, an MCP gateway and the login. All of it must be reachable over HTTPS, with one login, from the browser, from scripts and from AI agents.

## Decision

- Every part runs as its own container; one `compose.yml` starts them all.
- Caddy is the only entry point. It terminates TLS, sets security headers, authenticates every request (see ADR 2) and routes **by path on one domain**: `/` editor, `/oauth2/*` login, `/api/keys/*`, `/api/store/*`, `/api/engine/*`, `/mcp`.
- The editor is a static single-page app in its own container (static-web-server), so the gateway carries no app code.
- Services talk to each other over HTTP APIs only, never through another service's tables.

## Consequences

- One origin: no CORS, and the session cookie is valid for all APIs.
- A service can be replaced or scaled without touching the others.
- Only Pocket ID needs its own host name, because it cannot run under a path.
