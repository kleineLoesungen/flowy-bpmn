# flowy-bpmn

flowy lets you model processes in BPMN, version them and work through them step by step as instances — in the browser, via API or from AI agents over MCP.

> **Status:** early development. The Store API manages processes, drafts and versions with BPMN validation. The editor shows an empty diagram; engine, API keys and MCP follow in the next changes.

## Quick start

Requirements: Docker with Compose v2.20+, a domain pointing to the host, and an OpenID Connect provider (or the bundled Pocket ID).

```bash
cp .env.example .env        # fill in DOMAIN, OIDC_* and COOKIE_SECRET
docker compose up -d --build
# with the bundled login provider and database:
docker compose --profile pocket-id --profile db up -d --build
```

Register `https://$DOMAIN/oauth2/callback` as redirect URL at your OIDC provider. With Pocket ID, open `https://$POCKET_ID_DOMAIN/setup` once to create the admin account, then add an OIDC client for flowy.

Development without Docker:

```bash
# tests need a PostgreSQL user that may create databases
DATABASE_URL=postgres://flowy:flowy@localhost/flowy cargo test --workspace
DATABASE_URL=… cargo run -p flowy-store    # one service on PORT (default 8080)
cd apps/bpmn/editor && npm ci && npm run dev   # editor on http://localhost:5173
```

## Configuration

All settings come from environment variables (`.env` for Compose, see `.env.example`).

| Variable | Used by | Meaning | Example |
| --- | --- | --- | --- |
| `DOMAIN` | Caddy, oauth2-proxy | Public domain of the app | `flowy.example.com` |
| `OIDC_ISSUER_URL` | oauth2-proxy | Issuer of the OIDC provider | `https://id.example.com` |
| `OIDC_CLIENT_ID` | oauth2-proxy | Client id registered at the provider | `flowy` |
| `OIDC_CLIENT_SECRET` | oauth2-proxy | Client secret | – |
| `COOKIE_SECRET` | oauth2-proxy | Encrypts the session cookie (32 bytes, URL-safe base64) | `openssl rand -base64 32 \| tr -- '+/' '-_'` |
| `RUST_LOG` | Rust services | Log level | `info` |
| `DATABASE_URL` | Store | PostgreSQL connection; each service uses its own schema | `postgres://flowy:secret@postgres:5432/flowy` |
| `ADMIN_GROUP` | Store | Group (from the login provider) that may model and deploy processes | `flowy-admins` |
| `PORT` | Rust services | HTTP port inside the container | `8080` |
| `POCKET_ID_DOMAIN` | Caddy, Pocket ID | Host name of Pocket ID (profile `pocket-id`) | `id.example.com` |
| `POCKET_ID_ENCRYPTION_KEY` | Pocket ID | Encrypts Pocket ID's secrets | `openssl rand -base64 32` |
| `POSTGRES_PASSWORD` | PostgreSQL | Password of the bundled database (profile `db`) | – |

## Structure

```
core/                generic, reusable for further apps — no BPMN knowledge
  caddy/Caddyfile    gateway: TLS, security headers, forward_auth, imports app routes
  keys/              API key service (Rust)
  runtime/           shared Rust crate: config, JSON logs, /health, graceful shutdown
  docker/            Dockerfile for all Rust services
apps/bpmn/           the BPMN app
  bpmn.caddy         routes of the app
  editor/            bpmn-js editor (TypeScript, Vite), served by static-web-server
  model/             BPMN parsing and validation of the supported subset (no I/O)
  store/             Store API (Rust): processes, drafts, versions
  engine/            Engine API (Rust): instances, tokens, tasks
  mcp/               MCP gateway (Rust)
docs/adr/            architecture decisions
compose.yml          all containers; profiles pocket-id and db
```

How a request flows: Caddy removes any identity headers sent by the client, asks oauth2-proxy (session cookie) or the key service (`Authorization: Bearer fk_…`) via `forward_auth`, and passes the request on with `X-User-Id`, `X-User-Email` and `X-User-Groups`. Services are reachable only inside the Compose network. Details and reasons: [docs/adr](docs/adr).

## API

Each HTTP service describes its API in OpenAPI 3.1 next to its code (`core/keys/openapi.yaml`, `apps/bpmn/store/openapi.yaml`, `apps/bpmn/engine/openapi.yaml`). Lint them with `npx @redocly/cli@2 lint`.

## Deployment

Build the images with `docker compose build` and run them with the same Compose file and a production `.env`. Caddy obtains TLS certificates automatically; ports 80 and 443 must be reachable.

## License

GPL-3.0, see [LICENSE](LICENSE).
