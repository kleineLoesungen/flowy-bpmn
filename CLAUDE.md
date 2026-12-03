# flowy-bpmn

BPMN editor, process store and token engine for manual workflows. Coding standards come from the `coding-standards` plugin (`.claude/settings.json`); don't repeat them here.

## Commands

- Rust: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
- Editor (`apps/bpmn/editor`): `npm ci`, `npm run lint`, `npm run build`, `npm run dev`
- OpenAPI: `npx @redocly/cli@2 lint`
- Compose: `docker compose --env-file .env.example config --quiet`

## Rules specific to this repo

- `core/` must not know anything about BPMN (ADR 6). App-specific code goes to `apps/bpmn/`.
- Services trust only the identity headers set by the gateway (`X-User-Id`, `X-User-Email`, `X-User-Groups`, `X-Key-Scopes`) and still check permissions per object (ADR 2, ADR 5).
- The engine supports only start/end events, user tasks, exclusive and parallel gateways (ADR 3). The Store rejects anything else on deploy.
- Deployed process versions are immutable; instances are pinned to one (ADR 4).
- Every service uses `flowy_runtime::run`, so config, logging, `/health` and shutdown stay identical.
- API changes update the service's `openapi.yaml` in the same commit.
