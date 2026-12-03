# core

Generic building blocks for flowy apps: gateway, login, API keys and the shared Rust runtime. **Nothing in here knows about BPMN** (ADR 6); once a second app exists, this folder moves to its own repository.

## How an app plugs in

1. Add its routes as `apps/<name>/<name>.caddy` and mount the file to `/etc/caddy/apps/` in `compose.yml`. Use `import authenticate_api` for APIs and `import authenticate_browser` for pages. Only one app can own the catch-all `handle`.
2. Build Rust services with `core/docker/rust.Dockerfile` (`PACKAGE` build argument) and start them with `flowy_runtime::run`.
3. Read the caller from the headers `X-User-Id`, `X-User-Email`, `X-User-Groups` and `X-Key-Scopes`. The gateway removes these headers from client requests and sets them only after successful authentication.
