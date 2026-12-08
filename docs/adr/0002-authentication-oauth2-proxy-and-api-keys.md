# 2. Authentication with oauth2-proxy and an own API key service

Status: accepted (2026-12-03)

## Context

Users log in with OpenID Connect, either against a bundled Pocket ID or an external provider (Google, Entra ID, GitHub …). Scripts and MCP clients need machine access that does not depend on the provider. Our standards say: use established libraries for authentication, do not build it yourself.

## Decision

- **oauth2-proxy** handles the OIDC login and the session (encrypted cookie). The provider is chosen by configuration only (`OIDC_ISSUER_URL`).
- An own small **API key service** (Rust) manages keys with the prefix `fk_` and verifies them. Only a hash of each key is stored.
- Caddy calls `forward_auth` on every request: requests with `Authorization: Bearer fk_…` go to the key service, all others to oauth2-proxy.
- Rights depend only on the user id (OIDC `sub`) and groups, never on the e-mail address. Unverified e-mail addresses are therefore accepted by default (`OIDC_ALLOW_UNVERIFIED_EMAIL`), so the login never needs a mail server. A mail server may be added later as an option (for example for notifications), never as a requirement for the login.
- Services receive the identity as headers (`X-User-Id`, `X-User-Email`, `X-User-Name`, `X-User-Groups`, `X-Key-Scopes`, and from the directory `X-User-Roles` and `X-User-Admin`, see ADR 8). Caddy removes these headers from client requests first. Services are only reachable inside the Compose network.

## Consequences

- No self-built login or session handling; the security-critical own code is limited to API keys.
- Services must still check permissions per object themselves (see ADR 5): the gateway only says *who* the caller is.
- Full OAuth 2.1 for MCP clients can be added later without changing the services.
