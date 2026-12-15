# 24. API keys, scopes and MCP

Status: accepted (2026-12-15)

## Context

ADR 2 routes every request with `Authorization: Bearer fk_…` through the key service, which so far rejects all keys. The README promises access by API and from AI agents over MCP (issue #35). Scripts and agents act for a person, but they should not get everything that person may do: a script that completes tasks has no business changing flows, and a key that leaks should do as little harm as possible.

## Decision

### Keys

- **Every user manages their own keys** under **Mehr → API-Schlüssel**: create, rename, revoke. Admins see all keys with their owner and may revoke any of them, for example when someone leaves. Revoking cannot be undone.
- **A key is `fk_` plus 32 random bytes** (base64url, 43 characters). It is shown once when it is created; only its SHA-256 hash is stored, with the first characters for recognising it (`fk_AbCd1234…`). A slow password hash is not needed: the key is random, not chosen by a person.
- **Expiry is up to the owner**: a date or none. An expired key counts as unknown.
- **The key service answers `forward_auth`** with `X-User-Id`, `X-User-Email` and `X-User-Name` of the owner (as they were when the key was created) and `X-Key-Scopes`. It notes the last use, at most once a minute.
- **A key never manages keys.** The key service refuses every request that carries a key, so a leaked key cannot make itself a successor.

### Scopes

A key has one or more of four scopes; `read` is always one of them.

| Scope | German | Allows |
| --- | --- | --- |
| `read` | Lesen | every `GET`, and checking a BPMN document (`POST /validate`) |
| `work` | Arbeiten | starting, renaming, withdrawing, cancelling and deleting instances, completing, starting and assigning tasks, own deputies |
| `model` | Modellieren | creating and changing flows, drafts and versions, and the catalogs (elements, data fields, tags, credentials) |
| `admin` | Verwalten | the owner's admin rights; only admins can choose it |

- **Scopes only narrow** what the owner may do. A request still needs the owner's rights on the object (ADR 5, 9, 12): a key with `work` completes only tasks its owner could complete.
- **Every service decides with one rule in `flowy_runtime`:** each service names the scope each of its write routes needs; a write route with no scope is refused to keys (fail closed), so a new route is never open to keys by accident. Browser sessions carry no `X-Key-Scopes` and are not affected. Notification settings and devices are refused to keys.
- **Admin rights through a key** need the scope `admin` and come from the directory: on every session request it notes whether the person is in the admin group of the login provider; a key request is admin only if its owner was at their last sign-in. Without `admin` a key of an admin acts like the key of anyone else.

### MCP

- **`apps/bpmn/mcp` serves MCP over Streamable HTTP at `/mcp`** with the official Rust SDK (rmcp), without sessions of its own. Clients send an API key as `Authorization: Bearer fk_…`; the gateway authenticates it like every other request.
- **It holds no rights logic and no data.** Every tool calls the public API of the Store or the engine inside the Compose network with the identity headers it got from the gateway, so the same permissions and scopes apply as for the editor.
- **Tools:**
  - read: find flows, read a flow (lanes, tasks, data fields, throughput and its BPMN), list and read instances, my open tasks, the catalogs;
  - work: start an instance with values, complete a task with values, decision and comment, start a call task, withdraw an instance;
  - model: create a flow, save a draft as BPMN, check it, deploy it;
  - catalogs: create data fields, elements and tags.
- **Later:** full OAuth 2.1 for MCP clients that cannot send a header (ADR 2); it changes nothing in the services.

### Documentation for people who connect scripts and agents

- **`/api/docs/` in flowy itself**, behind the login like the editor: a German guide (keys, rights, a `curl` example, connecting an MCP client) and a reference per service built from its `openapi.yaml`, so it always matches the installed version. The API keys page links to both.
- **The reference is built with Redocly** (`apps/bpmn/editor/scripts/api-docs.mjs`, exact version) when the editor image is built. Redocly's pages load Redoc from a CDN, run inline scripts and report usage; flowy loads nothing from outside and its Content-Security-Policy allows no inline scripts. So the script copies Redoc's bundle next to the pages, moves each page's script into a file, switches telemetry off, replaces Redoc's logo address with an empty image and fails if any of that no longer applies after an update. Routes under `/internal` are left out.

## Consequences

- A leaked key is limited by its scopes and can be revoked; it cannot create keys or change notification settings.
- Every service carries a small table of write routes and scopes; its tests check that keys are refused where none is given.
- Name and e-mail sent for a key are those of its creation; rights come from the directory at every request, so a role taken away also takes effect for keys at once. Admin rights of a key end at the owner's next sign-in without the admin group, or when it is revoked.
- The editor image needs the specs of the other services at build time (`additional_contexts` in `compose.yml`) and network access to npm, as for `npm ci`. Redoc (MIT) ships with it; see the editor's third-party notices.
