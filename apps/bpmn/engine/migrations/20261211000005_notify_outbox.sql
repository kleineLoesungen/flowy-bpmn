-- Events that someone should hear about (ADR 13): written in the same
-- transaction as the event, removed once notify accepted the message.
CREATE TABLE notify_outbox (
    event_id bigint PRIMARY KEY REFERENCES events (id)
);
