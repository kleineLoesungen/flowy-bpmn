# flowy-bpmn

flowy lets you model processes in BPMN, version them and work through them step by step as instances — in the browser, via API or from AI agents over MCP.

flowy speaks German and English: each person picks a language under **Mehr → Darstellung**, else the browser's language counts (ADR 26). Names of flows, roles, fields and the like stay as people wrote them.

What flowy does, with screenshots (German): [product page](https://kleineloesungen.github.io/flowy-bpmn/), source in [docs/index.html](docs/index.html).

> **Status:** early development. Admins manage roles and assign them to users. Every process belongs to a role: its members model it in the browser, pick the role of each lane from a list, save, check and deploy it as versions; everyone can view deployed versions. The editor works on phones and desktops and opens on **Aufgaben**. Deployed processes can be started; their tasks appear under **Aufgaben** for the lane's role or, for approvals, for the supervisor of the person who started and their deputies (ADR 12). Everyone can create API keys for scripts and AI agents under **Mehr → API-Schlüssel**, with only the rights they need; agents connect over MCP (ADR 24).

## Quick start

Requirements: Docker with Compose v2.20+, a domain pointing to the host, and an OpenID Connect provider (or the bundled Pocket ID). Step-by-step guides in German: [docs/betrieb](docs/betrieb/README.md), for [beginners](docs/betrieb/einsteiger.md) with the bundled login and database, and [advanced](docs/betrieb/fortgeschritten.md) with your own.

```bash
ops/init-env.sh flowy.example.com id.example.com   # .env with bundled Pocket ID and database, random secrets
docker compose up -d --build
# set up Pocket ID, put its OIDC client into .env, then:
docker compose up -d
ops/check.sh                                        # says what is missing or broken
```

Or by hand: `cp .env.example .env` and fill in `DOMAIN`, `OIDC_*`, `COOKIE_SECRET` and `DATABASE_URL`; `COMPOSE_PROFILES` picks the bundled parts (`pocket-id`, `db`).

Register `https://$DOMAIN/oauth2/callback` as redirect URL at your OIDC provider. With Pocket ID, open `https://$POCKET_ID_DOMAIN` once: while it has no account, it shows **Set up Pocket ID**, where you create the admin account. Then add a client for flowy under **Clients**.

Admins are the members of the group `ADMIN_GROUP` (default `flowy-admins`) at the login provider: create this group there and add yourself. As admin you create roles under **Rollen** in flowy and assign them to people once they have signed in. To create processes, a person needs a role; everyone else can only view. Admins also set each person's supervisor there, and everyone names their own deputies for a period under **Vertretung** (ADR 10). Nobody else needs a group at the login provider. Tasks are picked from the shared catalog under **Elemente** (ADR 11).

Optional notifications (ADR 13): set `NOTIFY_VAPID_PRIVATE_KEY` for Web Push (create it with `docker compose run --rm --no-deps notify generate-vapid-key`) and `SMTP_URL` plus `MAIL_FROM` for mail digests. Without them flowy works as before; people switch push on per device under **Mehr → Benachrichtigungen**. On iPhones, push needs flowy on the home screen (Share → Add to Home Screen).

**Updating Pocket ID from 2 to 3:** back up the volume `flowy_pocket-id-data` first; there is no way back without it. The service `pocket-id-volumes` hands the data to the user Pocket ID 3 runs as. Plain `http://` callback URLs are refused unless they point to localhost.

### Local test without a domain

Uses the names `flowy.test` and `id.flowy.test` on your machine, certificates from Caddy's local CA and the bundled Pocket ID and database. The operator guide in `docs/betrieb/einsteiger.md` is for running flowy on a server with public names; with other names than these, or without `compose.local.yml`, Caddy asks Let's Encrypt for certificates it cannot get, and the browser reports `ERR_SSL_PROTOCOL_ERROR`.

1. Add `127.0.0.1 flowy.test id.flowy.test` to `/etc/hosts`. This needs admin rights; as a standard user on macOS, switch to an admin first:
   ```bash
   su <admin>
   sudo sh -c 'echo "127.0.0.1 flowy.test id.flowy.test" >> /etc/hosts'
   sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder
   exit
   ```
2. Write `.env` with random secrets, the bundled login and database, then add the local settings, so that every command picks them up:
   ```bash
   ops/init-env.sh flowy.test id.flowy.test
   echo 'COMPOSE_FILE=compose.yml:compose.local.yml' >> .env   # on Windows: compose.yml;compose.local.yml
   ```
   The script never overwrites an existing `.env`. To start over, move it away and remove the old data too with `docker compose down -v`, since the database keeps the password it was created with.
3. Start the gateway and Pocket ID: `docker compose up -d caddy pocket-id`
4. Trust Caddy's local CA, otherwise the browser blocks passkeys. Copy the certificate out of the container:
   `docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt /tmp/caddy-local-root.crt`
   and import it into your system's certificate store as trusted. On macOS this needs an admin as well (or Keychain Access → System → "Always Trust"):
   ```bash
   su <admin>
   sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain /tmp/caddy-local-root.crt
   exit
   ```
   Then quit the browser completely and start it again.
5. Open `https://id.flowy.test`: while Pocket ID has no account, it shows **Set up Pocket ID**, where you create yours. If it shows the sign-in instead, an account exists from an earlier try; to start the login over, `docker compose rm -sf pocket-id && docker volume rm flowy_pocket-id-data && docker compose up -d pocket-id`. Add a group `flowy-admins` with yourself as member, and under **Clients** a client with the callback URL `https://flowy.test/oauth2/callback`. Put its id and secret into `OIDC_CLIENT_ID` and `OIDC_CLIENT_SECRET` in `.env`.
6. Start everything, including the database: `docker compose up -d --build` and open `https://flowy.test`.

After a change, `docker compose up -d --build` again is all it takes: only what changed is compiled again, and Caddy is rebuilt when its configuration changed. The first build takes a while; later ones reuse the build cache (`docker builder prune` frees its space).

`compose.local.yml` makes oauth2-proxy skip the certificate check of the login provider and show the reason of a failed login on its error page. Never use it in production.

### Development without Docker

```bash
# tests need a PostgreSQL user that may create databases
DATABASE_URL=postgres://flowy:flowy@localhost/flowy cargo test --workspace
# unit tests of the editor's logic, with Node's own test runner
(cd apps/bpmn/editor && npm test)

# Store on port 8080, then the editor on http://localhost:5173
DATABASE_URL=postgres://flowy:flowy@localhost/flowy cargo run -p flowy-store
cd apps/bpmn/editor && npm ci && npm run dev
```

The editor's dev server stands in for the gateway: it forwards `/api/store` to `FLOWY_STORE_URL` (default `http://localhost:8080`), `/api/directory` to `FLOWY_DIRECTORY_URL` (default `http://localhost:8081`), `/api/engine` to `FLOWY_ENGINE_URL` (default `http://localhost:8082`) and `/api/notify` to `FLOWY_NOTIFY_URL` (default `http://localhost:8083`), and signs you in as `FLOWY_DEV_USER` (default `dev`) with `FLOWY_DEV_ADMIN` (default `true`) and the roles `FLOWY_DEV_ROLES` (default `everyone`). Start it with `FLOWY_DEV_ADMIN=false` to see the app as a normal user. Run the directory with `PORT=8081 DATABASE_URL=… cargo run -p flowy-directory` (add `ROLE_USAGE_URL=http://localhost:8080/internal/roles/{key}/usage` so it refuses to delete roles that flows still use); users appear there once the gateway (or a request to `/internal/enrich` with an `X-User-Id` header) has seen them.

The browser flows in [`e2e/`](e2e/README.md) click through the editor against all services; CI runs them on every pull request.

## Configuration

All settings come from environment variables (`.env` for Compose, see `.env.example`).

| Variable | Used by | Meaning | Example |
| --- | --- | --- | --- |
| `COMPOSE_PROFILES` | Compose | Bundled parts to start: `pocket-id` (login), `db` (PostgreSQL); empty for your own | `pocket-id,db` |
| `DOMAIN` | Caddy, oauth2-proxy | Public domain of the app | `flowy.example.com` |
| `OIDC_ISSUER_URL` | oauth2-proxy | Issuer of the OIDC provider | `https://id.example.com` |
| `OIDC_CLIENT_ID` | oauth2-proxy | Client id registered at the provider | `flowy` |
| `OIDC_CLIENT_SECRET` | oauth2-proxy | Client secret | – |
| `OIDC_SCOPE` | oauth2-proxy | Scopes asked for at login; the `groups` claim must come back (default `openid email profile groups`) | `openid email profile` |
| `OIDC_ALLOW_UNVERIFIED_EMAIL` | oauth2-proxy | Accept e-mail addresses the provider has not verified, so the login needs no mail server (default `true`) | `true` |
| `COOKIE_SECRET` | oauth2-proxy | Encrypts the session cookie (32 bytes, URL-safe base64) | `openssl rand -base64 32 \| tr -- '+/' '-_'` |
| `RUST_LOG` | Rust services | Log level | `info` |
| `DATABASE_URL` | Rust services | PostgreSQL connection; each service uses its own schema | `postgres://flowy:secret@postgres:5432/flowy` |
| `ADMIN_GROUP` | Directory | Group at the login provider whose members are admins | `flowy-admins` |
| `PORT` | Rust services | HTTP port inside the container | `8080` |
| `NOTIFY_VAPID_PRIVATE_KEY` | Notify | Key for Web Push; without it push is off. Create one with `docker compose run --rm --no-deps notify generate-vapid-key` | – |
| `NOTIFY_VAPID_SUBJECT` | Notify | Contact for push services (`mailto:` or `https:`), default `https://$DOMAIN` | `mailto:admin@example.com` |
| `SMTP_URL` | Notify | Mail server for optional digests; without it mail is off | `smtps://user:pass@mail.example.com:465` |
| `MAIL_FROM` | Notify | Sender of digests (needed with `SMTP_URL`) | `flowy <flowy@example.com>` |
| `MAIL_DIGEST_MINUTES` | Notify | A digest goes out once its oldest message is this old (1–1440, default 15) | `15` |
| `TIME_ZONE` | Engine | Time zone of due dates and reminders (ADR 22), default `Europe/Berlin` | `Europe/Vienna` |
| `BACKUP_DIR` | backup | Folder for the nightly backups (ADR 23) | `./backups` |
| `BACKUP_HOUR` | backup | Hour from which the nightly backup runs, in `TIME_ZONE` (default 2) | `2` |
| `BACKUP_KEEP_DAYS`, `BACKUP_KEEP_WEEKS` | backup | Backups kept: the newest of each of the last days and weeks (default 7 and 4) | `7`, `4` |
| `REMINDER_HOUR` | Engine | Hour of the due day from which reminders go out, 0–23 (default 7) | `7` |
| `NOTIFY_PUSH_HOSTS` | Notify | Allowed push service hosts, comma-separated; a leading dot allows subdomains (defaults cover Chrome, Firefox, Edge, Safari) | – |
| `POCKET_ID_DOMAIN` | Caddy, Pocket ID | Host name of Pocket ID (profile `pocket-id`) | `id.example.com` |
| `POCKET_ID_ENCRYPTION_KEY` | Pocket ID | Encrypts Pocket ID's secrets | `openssl rand -base64 32` |
| `POSTGRES_PASSWORD` | PostgreSQL | Password of the bundled database (profile `db`) | – |

## Structure

```
core/                generic, reusable for further apps — no BPMN knowledge
  caddy/Caddyfile    gateway: TLS, security headers, forward_auth, imports app routes (built into the Caddy image)
  directory/         users, roles, memberships, supervisors and deputies (Rust); adds the caller's roles to every request
  keys/              API key service (Rust)
  notify/            Web Push and optional mail digests (Rust, ADR 13)
  runtime/           shared Rust crate: config, JSON logs, /health, graceful shutdown
  docker/            Dockerfile for all Rust services
apps/bpmn/           the BPMN app
  bpmn.caddy         routes of the app
  editor/            bpmn-js editor (TypeScript, Vite), served by static-web-server
  model/             BPMN parsing and validation of the supported subset (no I/O)
  store/             Store API (Rust): processes, drafts, versions
  engine/            Engine API (Rust): instances, tokens, tasks
  mcp/               MCP gateway (Rust)
  exporter/          exports flows as documentation to Notion (Rust, ADR 25)
docs/adr/            architecture decisions
docs/betrieb/        guides for running flowy (German): setup, backups, updates, security
docs/index.html      product page (German), served by GitHub Pages from docs/; screenshots in docs/img
ops/                 commands for operators: init-env.sh, check.sh, backup.sh, restore.sh; backup/ is the backup service
docs/bpmn-conformance.md  where flowy follows BPMN 2.0 and where not
compose.yml          all containers; profiles pocket-id and db; nightly backups
```

How a request flows: Caddy removes any identity headers sent by the client, asks oauth2-proxy (session cookie) or the key service (`Authorization: Bearer fk_…`) via `forward_auth`, and passes the request on with `X-User-Id`, `X-User-Email`, `X-User-Name` and, for a session, `X-User-Groups` or, for a key, `X-Key-Scopes`; the directory adds roles and the admin flag. Services are reachable only inside the Compose network. Details and reasons: [docs/adr](docs/adr).

## API

Each HTTP service describes its API in OpenAPI 3.1 next to its code (`core/directory/openapi.yaml`, `core/keys/openapi.yaml`, `core/notify/openapi.yaml`, `apps/bpmn/store/openapi.yaml`, `apps/bpmn/engine/openapi.yaml`, `apps/bpmn/exporter/openapi.yaml`). Lint them with `npx @redocly/cli@2 lint`.

A German guide and the reference of every service, matching the installed version, are at `https://<your domain>/api/docs/` (linked on the API keys page; `npm run api-docs` in `apps/bpmn/editor` builds them locally).

Scripts use an API key from **Mehr → API-Schlüssel** in the header `Authorization: Bearer fk_…`, for example `curl -H "Authorization: Bearer fk_…" https://flowy.example.com/api/engine/tasks`. A key acts for the person who created it and can only narrow their rights with its scopes: `read` (every GET), `work` (instances and tasks), `model` (flows and catalogs) and `admin` (the owner's admin rights). A key never manages keys or notification settings (ADR 24).

### MCP for AI agents

`https://<your domain>/mcp` serves MCP over Streamable HTTP, without sessions, for clients on the stateless protocol (2026-07-28) and older ones alike. Agents send an API key like scripts do, for example in Claude Code:

```sh
claude mcp add --transport http flowy https://flowy.example.com/mcp --header "Authorization: Bearer fk_…"
```

Tools: `list_flows`, `get_flow`, `list_instances`, `get_instance`, `my_tasks`, `list_catalog`, `check_bpmn` (read); `start_instance`, `complete_task`, `start_call_task`, `withdraw_instance` (work); `create_flow`, `save_draft`, `deploy_flow`, `create_data_field`, `create_element`, `create_tag` (model). They call the Store and the engine with the key's identity, so the same rights and scopes apply as everywhere else.

## Deployment

Build the images with `docker compose build` and run them with the same Compose file and a production `.env`. Caddy obtains TLS certificates automatically; ports 80 and 443 must be reachable. `ops/check.sh` checks a running installation; updates and a security checklist are in [docs/betrieb](docs/betrieb/README.md).

The service `exporter` writes the flows as documentation to Notion once an admin sets an export up under **Mehr → Exporte**: public flows in full, locked ones by name, secret ones never, one way and within a minute of a change (ADR 25). Setup in [docs/betrieb/notion.md](docs/betrieb/notion.md) (German).

The service `backup` backs up the database and Pocket ID's data every night into `./backups`; `ops/backup.sh` makes a backup now and `ops/restore.sh` puts one back. See [docs/betrieb/sicherung.md](docs/betrieb/sicherung.md) (German) and ADR 23.

## License

GPL-3.0, see [LICENSE](LICENSE).
