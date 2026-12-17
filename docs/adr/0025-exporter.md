# 25. Exporter: flows as documentation in other systems

Status: accepted (2026-12-15)

## Context

Teams keep their documentation in tools like Notion, and want the flows there without keeping them twice (issue #48). Only flowy decides who sees what (ADR 14, ADR 20): copying instances out would bypass that, and changes coming back would make a second place of truth. More targets than Notion will follow, WebDAV first (issue #134).

## Decision

### What is exported

- **Flows as documentation, one way: flowy → target.** No instances, nothing comes back. Changes made in the target are overwritten at the next export, and the target says so.
- **Visibility decides:** public flows in full; locked flows (ADR 20) only with their name and that they are locked; secret flows not at all. A flow that becomes secret or is deleted leaves the target (Notion: its page goes to the trash).
- **A flow's documentation** is built once, independent of the target: name, key, description, owner role, the roles that take part, tags, the newest version with its date and throughput (ADR 22), visibility, a link to the flow in flowy and one to its start form (issue #143; both over the query, `/?flow=<id>` and `&start=1`, so they survive the login, and flowy checks the start right when they are opened), the diagram as an image, the newest version's BPMN as a file for tools and programs (without the keys of secret flows it calls, `process_key::without_hidden_calls`), the flow in words (lanes, tasks with who does them and how long they take, decisions and their ways, automatic tasks, called flows) and its data fields (which task enters or shows which field).

### Targets as modules

- **`apps/bpmn/exporter`** collects the documentation of every flow from the Store's internal API and hands it to each target. A target only writes it in its own form. Adding a target is a module with the same two duties: write a flow, remove a flow.
- **Notion** is the first target: an admin names an integration token from the credentials catalog (never in the BPMN) and a Notion page, and may name the database (issue #156; a new name renames it, other new settings start over in a new database). flowy creates a database under that page, with one page per flow and the flow's settings as columns: among them the owner role ("Besitzer") and every role that takes part ("Rollen": the start lane's role and whoever does the tasks, the creator's supervisor as "Vorgesetzter"). The database opens in its first view, "Flows", with name, tags and the links to open and start (the view Notion makes with the database, since Notion opens the first view; issue #159); the view "Tabelle" shows every column. The lane of everyone counts among the roles as "Jeder". The database's description says that flowy exports it, that changes there are overwritten, and links to flowy. The page content is written as Notion-flavored Markdown in one call; the diagram follows as an uploaded image (Notion's Markdown cannot reference uploads). API version `2026-12-01`, at most three requests a second, waiting as `Retry-After` says.

### When

- **Every change of a flow is exported**, within a minute: the exporter compares a revision per flow, which the Store computes from what the documentation shows, with the one it exported last. Deploying, renaming, changing visibility, tags, description or owner role, and deleting all change it. No outbox is needed, and an exporter that was down catches up by itself.
- **Admins can export everything again**, for example after a role was renamed (role names live in the directory and do not change a flow's revision).
- A target that fails keeps its error per flow and tries again at the next round; the admin page shows the errors.

### The diagram

- **The Store keeps an SVG per version**, which the editor sends right after deploying, since nothing on the server can draw BPMN. Versions stay immutable; the diagram lives beside them. Flows deployed before, or through the API or MCP, get theirs when an admin lets the editor draw the missing ones.
- **An SVG may carry scripts.** The Store accepts only plain drawings (an allowlist of SVG elements, no event attributes, no links or `url(…)` outside the document) and serves them with a sandboxing Content-Security-Policy.

## Consequences

- Notion shows the state of a flow at most about a minute late; renamed roles only after exporting everything again.
- Reading a flow's documentation outside flowy needs no account in flowy. Public and locked flows are already meant to be known in the organisation; secret ones never leave flowy.
- A new target needs no change in the Store or the engine; in the editor only its settings on the exports page.
