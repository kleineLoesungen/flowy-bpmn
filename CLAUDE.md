# flowy-bpmn

BPMN editor, process store and token engine for manual workflows. Coding standards come from the `coding-standards` plugin (`.claude/settings.json`); don't repeat them here.

## Commands

- Rust: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `DATABASE_URL=postgres://flowy:flowy@localhost/flowy cargo test --workspace` (Store tests create their own databases, so the user needs `CREATEDB`)
- Editor (`apps/bpmn/editor`): `npm ci`, `npm run lint`, `npm run build`, `npm run dev`
- OpenAPI: `npx @redocly/cli@2 lint`
- Compose: `docker compose --env-file .env.example config --quiet`
- Browser flows (`e2e/`, see its README): `e2e/services.sh` then `e2e/run_all.sh`, after `cargo build --workspace` and the editor's `npm run build`; new UI behaviour gets a flow there.

## Rules specific to this repo

- `core/` must not know anything about BPMN (ADR 6). App-specific code goes to `apps/bpmn/`.
- Services trust only the identity headers set by the gateway (`X-User-Id`, `X-User-Email`, `X-User-Name`, `X-User-Groups`, `X-Key-Scopes`, `X-User-Roles`, `X-User-Admin`) and still check permissions per object (ADR 2, ADR 5, ADR 8). Rights depend on flowy roles and the admin flag, never on e-mail or provider groups.
- The engine supports only start/end events, tasks (user, manual and plain tasks are all done by people), automatic tasks (webhook, mail, document; ADR 18), call tasks (ADR 19), exclusive and parallel gateways (ADR 3). Elements without behaviour (data objects and stores, groups, properties, item definitions, messages, resources; `WITHOUT_BEHAVIOUR` in `read.rs`, issue #92) are kept and ignored; the Store rejects anything else on deploy.
- Automatic tasks (ADR 18) have no role or assignee; the engine's worker runs them, retries twice and then goes on with a note, completing as `flowy`. Templates use `{{key}}` from `apps/bpmn/model` (`templates`, `automation`). Secrets live only in the Store's credentials catalog (admins; values only on `/internal/credentials/{key}`), never in the BPMN. Mails go through notify's `/internal/mails`.
- Call tasks (ADR 19) are `callActivity` elements with `calledElement` (the flow's key; older ones `flowy:process` with its Store id) and `flowy:documents`. Every flow has a key formed from its first name that never changes (issue #98); the Store sets it as the BPMN process id whenever a draft is saved. A person of the lane starts the newest version of that flow (`/tasks/{id}/start`), with their right to start it, and becomes its creator. The task waits until that instance ends. Values go by equal key, and the fields the call task enters come back; `flowy:send`/`flowy:receive` map other keys, with an offset for dates, numbers and amounts (issue #72, `call::hand_over`). Withdrawn or cancelled, the call task can start again. Ending the calling instance cancels what it started.
- Deployed process versions are immutable; instances are pinned to one (ADR 4).
- Every process belongs to a role; a lane refers to a role with `partitionElementRef` to the resource `Role_<key>`, or to a person with `Performer_creator-supervisor` (ADR 9, ADR 10, issue #97), and its tasks have that resource as `potentialOwner`. Older documents use `flowy:role`/`flowy:performer` (namespace `urn:flowy:bpmn:1`), which the editor also uses while a draft is open (`standard-form.ts`). Role names are only labels.
- Tasks refer to elements of the Store's catalog by key in `flowy:element` (ADR 11).
- Data fields are a catalog in the Store; tasks use them through data associations with the data object `Field_<key>`: outputs are entered, inputs shown, outputs not in `optionalOutputRefs` are required (ADR 16, issue #93); older documents and the open editor use `flowy:data`. The process fixes them with `flowy:fixed`. Key and type never change. The Store copies the definitions into the version on deploy, and the engine uses only those. Values go into the instance's data pool by key, checked by `apps/bpmn/model` (`fields`); every change is in the `task_completed` event (ADR 15).
- Processes have tags from a catalog, like elements; only the flow list filters by them, several tags narrow down (issue #60).
- Deleting means a week in the trash (ADR 17): admins delete elements, data fields and tags, admins and the owner role delete ended instances. Deleted entries are hidden from pickers but keep working in flows (only a hint when checking); Store and engine remove them for good after 7 days, catalog entries only once no flow uses them. The event log stays append-only except for instances purged from the trash. Admins delete roles only while no flow uses them (the directory asks `ROLE_USAGE_URL`), and clear ended instances older than a period at once.
- In the lane of `everyone` (or outside lanes) everyone may start, but every task there belongs to the instance creator, without deputies (ADR 12).
- Approvals by the supervisor of the instance creator: supervisors and deputies live in the directory; deputies may act only on tasks assigned to a person, never escalate upwards, and nobody approves their own instance (ADR 10).
- A process is public by default (ADR 14, ADR 20). A secret one is seen only by admins, the owner role, the roles of its lanes and those involved in its instances; a locked one is not in the list of everyone else, who see only its title when picking a flow to call (`?callable=true`, issue #105), and other flows may call it. Neither may let `everyone` in. The Store asks the engine via `/internal/users/{id}/processes`. Calling needs the called flow's start right; calls to secret flows are refused and listed for admins (`GET /conflicts`).
- Whoever started an instance may always withdraw it; admins and the owner role may cancel it (ADR 12).
- Role tasks can be assigned to one member of the role (`assigned_to`, `PUT /tasks/{id}/assignment`, issue #80) by members of the role and admins; every member may still complete them. Only whoever gets a task from someone else is notified (`assigned` event).
- Instances have a name, by default "<flow> - <creator> <DD.MM.YYYY>"; the creator, the owner role and admins rename them (`renamed` event, issue #83). A draft can be discarded back to the latest version.
- Notifications go through `core/notify` (ADR 13): apps post to its `/internal/notifications`; push and mail are optional, mail is never required. The engine writes an outbox row in the same transaction as the event.
- Shared `reqwest` stays without TLS (plain HTTP inside Compose). A service that needs HTTPS to the outside brings its own client, like notify's hyper-rustls with ring.
- Engine semantics (tokens, choices at exclusive gateways, joins, assignment, event log) follow ADR 12; services call each other only on `/internal/*`, which the gateway never routes.
- Every service uses `flowy_runtime::run`, so config, logging, `/health` and shutdown stay identical. Errors use `flowy_runtime::ApiError`, the caller comes from the `Identity` extractor, and databases are opened with `flowy_runtime::postgres::connect(<schema>, …)`.
- BPMN is parsed and checked only by `apps/bpmn/model` (no I/O); Store and Engine share it.
- Openness first (ADR 21): where BPMN has a place for something, the standard form carries the meaning and is what flowy writes and reads; `flowy:*` only where BPMN has none, then also described in `documentation`. Saved files stay valid against `BPMN20.xsd`.
- API changes update the service's `openapi.yaml` in the same commit.
