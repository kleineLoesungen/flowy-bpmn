# flowy-bpmn

flowy lets you model processes in BPMN, version them and work through them step by step as instances — in the browser, via API or from AI agents over MCP.

> **Status:** early development. In the browser you can model processes, save drafts, check them and deploy them as versions; everyone can view deployed versions. Running instances (engine), API keys and MCP follow in the next changes.

## Quick start

Requirements: Docker with Compose v2.20+, a domain pointing to the host, and an OpenID Connect provider (or the bundled Pocket ID).

```bash
cp .env.example .env        # fill in DOMAIN, OIDC_* and COOKIE_SECRET
docker compose up -d --build
# with the bundled login provider and database:
docker compose --profile pocket-id --profile db up -d --build
```

Register `https://$DOMAIN/oauth2/callback` as redirect URL at your OIDC provider. With Pocket ID, open `https://$POCKET_ID_DOMAIN/setup` once to create the admin account, then add an OIDC client for flowy.

Who may model and deploy is decided by the group `ADMIN_GROUP` (default `flowy-admins`) at the login provider: create this group there and add yourself, otherwise you can only view deployed versions.

### Local test without a domain

Uses the names `flowy.test` and `id.flowy.test` on your machine, certificates from Caddy's local CA and the bundled Pocket ID.

1. Add `127.0.0.1 flowy.test id.flowy.test` to `/etc/hosts`.
2. `cp .env.example .env` and set `DOMAIN=flowy.test`, `POCKET_ID_DOMAIN=id.flowy.test`, `OIDC_ISSUER_URL=https://id.flowy.test`, plus `COOKIE_SECRET` and `POCKET_ID_ENCRYPTION_KEY`.
3. Start the gateway and Pocket ID:
   `docker compose -f compose.yml -f compose.local.yml --profile pocket-id up -d caddy pocket-id`
4. Trust Caddy's local CA, otherwise the browser blocks passkeys:
   `docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt ./caddy-local-root.crt`
   and import the file into your system's certificate store as trusted (macOS: Keychain Access → System → "Always Trust").
5. Open `https://id.flowy.test/setup` and create your account. Add a group `flowy-admins` with yourself as member, and an OIDC client with the callback URL `https://flowy.test/oauth2/callback`. Put its id and secret into `OIDC_CLIENT_ID` and `OIDC_CLIENT_SECRET`.
6. Start everything, including the database: `docker compose -f compose.yml -f compose.local.yml --profile pocket-id --profile db up -d --build` and open `https://flowy.test`.

`compose.local.yml` makes oauth2-proxy skip the certificate check of the login provider, accept unverified e-mail addresses and show the reason of a failed login on its error page. Never use it in production.

With Pocket ID in production, set `OIDC_ALLOW_UNVERIFIED_EMAIL=true`, unless Pocket ID reports your users' e-mail addresses as verified.

### Development without Docker

```bash
# tests need a PostgreSQL user that may create databases
DATABASE_URL=postgres://flowy:flowy@localhost/flowy cargo test --workspace

# Store on port 8080, then the editor on http://localhost:5173
DATABASE_URL=postgres://flowy:flowy@localhost/flowy cargo run -p flowy-store
cd apps/bpmn/editor && npm ci && npm run dev
```

The editor's dev server stands in for the gateway: it forwards `/api/store` to `FLOWY_STORE_URL` (default `http://localhost:8080`) and signs you in as `FLOWY_DEV_USER` (default `dev`) in the groups `FLOWY_DEV_GROUPS` (default `flowy-admins`). Start it with `FLOWY_DEV_GROUPS=staff` to see the app as a normal user.

## Configuration

All settings come from environment variables (`.env` for Compose, see `.env.example`).

| Variable | Used by | Meaning | Example |
| --- | --- | --- | --- |
| `DOMAIN` | Caddy, oauth2-proxy | Public domain of the app | `flowy.example.com` |
| `OIDC_ISSUER_URL` | oauth2-proxy | Issuer of the OIDC provider | `https://id.example.com` |
| `OIDC_CLIENT_ID` | oauth2-proxy | Client id registered at the provider | `flowy` |
| `OIDC_CLIENT_SECRET` | oauth2-proxy | Client secret | – |
| `OIDC_ALLOW_UNVERIFIED_EMAIL` | oauth2-proxy | Accept e-mail addresses the provider has not verified; needed for Pocket ID unless it marks them verified | `false` |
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
