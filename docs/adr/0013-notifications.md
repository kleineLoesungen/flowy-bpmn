# 13. Notifications by Web Push and optional e-mail digests

Status: accepted (2026-12-11)

## Context

People learn about new tasks only when they open flowy (issue #36). Mail must never be required (ADR 2), many installations have no mail server, and phones should be reached without an app store.

## Decision

- A new core service, **notify**, delivers short messages (title, text, link) to users. It knows nothing about BPMN (ADR 6): apps tell it whom to notify and what to say.
- Two channels, both optional:
  - **Web Push** (RFC 8030/8291/8292) to every device a user switched on in the browser. Needs a VAPID key pair (`NOTIFY_VAPID_PRIVATE_KEY`); without it, push is unavailable. Sent right away. Push services answering 404 or 410 drop the subscription.
  - **E-mail digests**, only if `SMTP_URL` is set and the user chose them. All pending messages of a user go out as one mail once the oldest is `MAIL_DIGEST_MINUTES` old (default 15), so nobody gets more than one mail per interval. The address comes from the directory (the login provider's e-mail claim).
- Per user: push on or off (default on; it only reaches devices that were switched on), mail off or digest (default off).
- Apps post to `POST /internal/notifications` with user ids, role keys (resolved to members by the directory) and users to leave out. notify stores one message per recipient and delivers from that queue in a background loop, so a slow push service or mail server never blocks the app. Delivered messages are deleted after 30 days.
- The **engine** writes an outbox row in the same transaction as each relevant event and forwards it in a background loop; rows stay until notify accepted them (at least once, at most a day). It notifies:
  - a new task: the role's members, or the assignee and their active deputies (not for tasks of the instance creator, ADR 12), never whoever caused it;
  - a completed, withdrawn or cancelled instance: whoever started it, unless they ended it themselves.
- The editor registers a service worker for push, offers the settings under **Mehr → Benachrichtigungen** and can send a test message.

## Consequences

- iPhones receive Web Push only when flowy is added to the home screen (iOS 16.4+); the settings page says so.
- Messages carry little: a title, one line and a link into flowy. Details stay behind the login.
- Notification texts are German, like the rest of the interface.
