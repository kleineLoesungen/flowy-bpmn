# 18. Automatic tasks: webhook, mail and document

Status: accepted (2026-12-12)

## Context

Until now every step of a flow is done by a person (ADR 3). Issue #38 asks for steps without a person: tell another system (webhook), write a mail, and produce a file from the data (document), e.g. a JSON or Markdown summary to download or to pass on. Auth and mail stay optional (ADR 2, ADR 13); secrets must not be stored in the BPMN.

## Decision

- **Three kinds of automatic tasks** in the BPMN, settings in the namespace `urn:flowy:bpmn:1`; the template is the element text:
  - Webhook: `serviceTask flowy:action="webhook"` with `<flowy:webhook url method contentType auth credential header document>`.
  - Mail: `sendTask` with `<flowy:mail to subject attachments>`.
  - Document: `serviceTask flowy:action="document"` with `<flowy:document name>`; the extension of the file name decides the type (json, yaml/yml, txt, md, xml, csv).
- **Templates** use `{{key}}`: the instance's data fields (only those some task of the flow uses) and `ersteller.name`, `ersteller.email`, `bearbeiter.name`, `bearbeiter.email`, `vorgang.id`, `vorgang.link`, `flow.name`, `flow.version`, `heute`. `bearbeiter` is whoever completed the step that led here (behind a chain of automatic tasks: the last person). Values are escaped for JSON and XML bodies and URLs; unknown keys are a problem when checking.
- **Checking** (in `apps/bpmn/model`): required settings, valid document references, known placeholders, no body for `GET`, and no exclusive gateway with a choice right after an automatic task (nobody could choose). The Store also checks that a webhook's credential exists.
- **Credentials** are a catalog in the Store, managed by admins: key, name and a value that is never returned again, except to the engine on `/internal/credentials/{key}`. Webhooks refer to them by key, as a header value or as the HMAC key (`X-Flowy-Signature: sha256=<hex>` over the body).
- **The engine runs them.** Reaching an automatic task opens a task without role or assignee; a worker takes due tasks with `FOR UPDATE SKIP LOCKED`.
  - A failed attempt is tried again after 1 and after 5 minutes. After the third, or at once for an error that a retry cannot fix (4xx, missing credential, no SMTP), the flow goes on and the history notes the error.
  - It completes the task as `flowy` in one transaction with the event, the values and the next tasks, like a person would.
  - A webhook's JSON object answer fills the data fields the task enters, by equal key; other keys are listed as not taken over.
  - Mails go through notify's `/internal/mails`; without SMTP that is an error the flow goes on with.
  - Documents are stored per instance, downloadable by everyone who sees the instance, usable as mail attachment and as webhook body; they leave with the instance from the trash (ADR 17).
- **Webhooks may go anywhere,** inside the network too. The engine brings its own HTTP(S) client (rustls with ring), as notify does; the shared `reqwest` stays without TLS.
- `vorgang.link` uses `PUBLIC_URL` of the engine (Compose: `https://${DOMAIN}`).

## Consequences

- Flows can talk to other systems without code; the history shows what happened and why something failed.
- Whoever models a flow can send its data to any address. That is intended (the user asked for internal targets too); only people who may change a flow can do it, and published versions are visible.
- A webhook may run twice if the engine stops between the call and the commit; receivers should be idempotent (`vorgang.id` helps).
