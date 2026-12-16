# Browser flows

End-to-end tests with [Playwright](https://playwright.dev/python/): every flow clicks through the editor against the real services, as a person would, on phone and desktop sizes. CI runs them on every pull request (job `e2e`).

## Run locally

```sh
cargo build --workspace
(cd apps/bpmn/editor && npm ci && npm run build && npm run api-docs)
pip install -r e2e/requirements.txt && python -m playwright install chromium
export DATABASE_URL=postgres://flowy:flowy@localhost/flowy   # a role that may create schemas
e2e/services.sh     # directory, store, engine, notify, keys, mcp, exporter, a Notion stand-in and an SMTP sink from the debug build
e2e/run_all.sh      # every flow on fresh data; fails if one fails
```

- `run_all.sh` empties the services' tables before the flows, so use a database of its own.
- Each flow writes its output to `$LOGS/<flow>.log` (default `/tmp`) and screenshots into this folder; neither is committed.
- After each flow `check_xsd.py keep` copies the drafts and versions it left in the Store to `$LOGS/xml/<flow>/`; at the end `check_xsd.py check` validates them and the fixtures here against the OMG schema `BPMN20.xsd` (as bpmn-moddle ships it with the editor, so `npm ci` must have run). An invalid file fails the run (issue #95).
- `CHROME=/path/to/chrome` uses that browser instead of Playwright's Chromium. Without it the flows run the full Chromium (`channel="chromium"`), because Playwright's headless shell always denies notifications.
- A single flow runs with `python3 e2e/<name>_flow.py` once the services and `e2e/preview.sh <user> <admin> <roles>` are up; most flows expect the data `run_all.sh` sets up just before them.

## Screenshots for the product page

`screenshots.sh` fills the running services with a small German example (a holiday request) and photographs it into `docs/img` for `docs/index.html`. It wipes the database it is given and is not part of `run_all.sh`; run it when the app looks different.

## Adding a flow

Put a `<name>_flow.py` here that ends with a line like `NAME OK` and fails with an exception (a non-zero exit) otherwise, and add it to `run_all.sh` with the data it needs. Name screenshots after what they show; they help when a flow fails in CI (artifact `e2e-<commit>`).
