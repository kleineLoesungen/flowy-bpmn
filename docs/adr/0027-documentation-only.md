# 27. Flows that are only documented

Status: accepted (2026-12-16)

## Context

Teams want all their flows in one place, also those that run outside flowy: done by hand, in another system, or too rare to be worth a case (issue #153). Until now every deployed flow could be started, so such flows either stayed out of flowy or invited cases nobody meant to run.

## Decision

- **A flow can be only documented.** It is a setting of the flow beside its visibility (`documentationOnly` in the Store, "Nur dokumentieren" in the flow's settings), set by those who may edit the flow, and it takes effect at once, like visibility (ADR 14).
- **The standard carries it** (ADR 21): the Store writes it into every saved draft as `isExecutable="false"` on the process (`true` otherwise), as it writes the process id and name, whatever the document said. Versions deployed afterwards keep it, so an exported file says whether flowy runs the flow.
- **Same rules as any flow:** only the elements flowy knows and lanes with flowy roles. A documented flow can be switched back to started at any time without changes.
- **Nobody starts it:** the engine refuses starts with `documentation_only`, through the editor, the API, MCP and from call tasks alike; the editor offers no start and says why when its start link is opened.
- **No flow calls it:** the editor does not offer it to call tasks, a deploy with a call to it is refused (`unknown_called_flow`), and calls deployed before it became documented are listed for admins as conflicts (`documentation`), like calls to secret flows (issue #73).
- **The Notion export keeps it** (ADR 25): in full like any public flow, without a start link, with the column "Nur Doku" and a note on its page.

## Consequences

- One list holds every flow of an organisation; a flow can grow from documentation into a started flow.
- Switching a called flow to documentation only breaks its callers at once; admins see them under conflicts.
- Versions deployed before the switch still say `isExecutable="true"`; the setting decides, not an old version.
