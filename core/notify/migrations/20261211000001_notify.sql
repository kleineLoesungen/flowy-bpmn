-- Notifications (ADR 13): per-user settings, the devices a user switched on for
-- Web Push, and the queue of messages still to deliver.

CREATE TABLE settings (
    user_id    text PRIMARY KEY,
    -- Push to every device the user switched on.
    push       boolean NOT NULL DEFAULT true,
    -- 'off' or 'digest': at most one mail per digest interval.
    mail       text NOT NULL DEFAULT 'off' CHECK (mail IN ('off', 'digest')),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE push_subscriptions (
    endpoint   text PRIMARY KEY,
    user_id    text NOT NULL,
    -- Keys of the browser (RFC 8291), base64url.
    p256dh     text NOT NULL,
    auth       text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX push_subscriptions_by_user ON push_subscriptions (user_id);

CREATE TABLE messages (
    id           uuid PRIMARY KEY,
    user_id      text NOT NULL,
    title        text NOT NULL,
    body         text NOT NULL,
    -- Path inside flowy, e.g. /#tasks.
    url          text NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    push_pending boolean NOT NULL,
    mail_pending boolean NOT NULL
);

CREATE INDEX messages_push_pending ON messages (created_at) WHERE push_pending;
CREATE INDEX messages_mail_pending ON messages (user_id, created_at) WHERE mail_pending;
CREATE INDEX messages_by_age ON messages (created_at);
