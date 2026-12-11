//! Queries on the `notify` schema.

use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::push::Subscription;

/// A user's choices; defaults for users who never changed anything.
#[derive(Debug, Clone, FromRow)]
pub struct Settings {
    pub push: bool,
    pub mail: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            push: true,
            mail: "off".to_owned(),
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct MessageRow {
    pub id: Uuid,
    pub user_id: String,
    pub title: String,
    pub body: String,
    pub url: String,
}

pub async fn settings(pool: &PgPool, user_id: &str) -> Result<Settings, sqlx::Error> {
    let found: Option<Settings> =
        sqlx::query_as("SELECT push, mail FROM settings WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(found.unwrap_or_default())
}

pub async fn save_settings(
    pool: &PgPool,
    user_id: &str,
    settings: &Settings,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO settings (user_id, push, mail) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET push = $2, mail = $3, updated_at = now()",
    )
    .bind(user_id)
    .bind(settings.push)
    .bind(&settings.mail)
    .execute(pool)
    .await?;
    Ok(())
}

/// Stores a device; a device that belonged to someone else (a shared browser)
/// now belongs to this user.
pub async fn save_subscription(
    pool: &PgPool,
    user_id: &str,
    subscription: &Subscription,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO push_subscriptions (endpoint, user_id, p256dh, auth) VALUES ($1, $2, $3, $4)
         ON CONFLICT (endpoint) DO UPDATE
         SET user_id = $2, p256dh = $3, auth = $4, created_at = now()",
    )
    .bind(&subscription.endpoint)
    .bind(user_id)
    .bind(&subscription.p256dh)
    .bind(&subscription.auth)
    .execute(pool)
    .await?;
    Ok(())
}

/// Removes one of the user's devices; `false` if it was not theirs.
pub async fn remove_subscription(
    pool: &PgPool,
    user_id: &str,
    endpoint: &str,
) -> Result<bool, sqlx::Error> {
    let removed =
        sqlx::query("DELETE FROM push_subscriptions WHERE user_id = $1 AND endpoint = $2")
            .bind(user_id)
            .bind(endpoint)
            .execute(pool)
            .await?;
    Ok(removed.rows_affected() > 0)
}

pub async fn forget_subscription(
    connection: &mut PgConnection,
    endpoint: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM push_subscriptions WHERE endpoint = $1")
        .bind(endpoint)
        .execute(connection)
        .await?;
    Ok(())
}

pub async fn device_count(pool: &PgPool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM push_subscriptions WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await
}

pub async fn subscriptions(
    connection: &mut PgConnection,
    user_id: &str,
) -> Result<Vec<Subscription>, sqlx::Error> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(connection)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(endpoint, p256dh, auth)| Subscription {
            endpoint,
            p256dh,
            auth,
        })
        .collect())
}

/// Queues one message per user, following each user's settings. Mail is queued
/// only if the server can send mail. Returns how many were queued.
pub async fn queue(
    pool: &PgPool,
    users: &[String],
    title: &str,
    body: &str,
    url: &str,
    mail_available: bool,
) -> Result<u64, sqlx::Error> {
    let ids: Vec<Uuid> = users.iter().map(|_| Uuid::new_v4()).collect();
    let queued = sqlx::query(
        "INSERT INTO messages (id, user_id, title, body, url, push_pending, mail_pending)
         SELECT r.id, r.user_id, $3, $4, $5, COALESCE(s.push, true),
                $6 AND COALESCE(s.mail, 'off') = 'digest'
         FROM unnest($1::uuid[], $2::text[]) AS r (id, user_id)
         LEFT JOIN settings s ON s.user_id = r.user_id",
    )
    .bind(&ids)
    .bind(users)
    .bind(title)
    .bind(body)
    .bind(url)
    .bind(mail_available)
    .execute(pool)
    .await?;
    Ok(queued.rows_affected())
}

/// Messages waiting for push, locked for this worker.
pub async fn pending_push(
    connection: &mut PgConnection,
    limit: i64,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, user_id, title, body, url FROM messages
         WHERE push_pending ORDER BY created_at LIMIT $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(limit)
    .fetch_all(connection)
    .await
}

pub async fn push_done(connection: &mut PgConnection, ids: &[Uuid]) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE messages SET push_pending = false WHERE id = ANY($1)")
        .bind(ids)
        .execute(connection)
        .await?;
    Ok(())
}

/// Users whose oldest message waiting for mail is at least `minutes` old.
pub async fn digest_due(
    pool: &PgPool,
    minutes: i64,
    limit: i64,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT user_id FROM messages WHERE mail_pending
         GROUP BY user_id
         HAVING min(created_at) <= now() - make_interval(mins => $1::int)
         ORDER BY min(created_at) LIMIT $2",
    )
    .bind(minutes)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// A user's messages waiting for mail, locked for this worker.
pub async fn pending_mail(
    connection: &mut PgConnection,
    user_id: &str,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, user_id, title, body, url FROM messages
         WHERE mail_pending AND user_id = $1 ORDER BY created_at FOR UPDATE SKIP LOCKED",
    )
    .bind(user_id)
    .fetch_all(connection)
    .await
}

pub async fn mail_done(connection: &mut PgConnection, ids: &[Uuid]) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE messages SET mail_pending = false WHERE id = ANY($1)")
        .bind(ids)
        .execute(connection)
        .await?;
    Ok(())
}

/// Forgets delivered messages after 30 days, and gives up on any still pending
/// after a day.
pub async fn clean_up(pool: &PgPool) -> Result<u64, sqlx::Error> {
    sqlx::query(
        "UPDATE messages SET push_pending = false, mail_pending = false
         WHERE (push_pending OR mail_pending) AND created_at < now() - interval '1 day'",
    )
    .execute(pool)
    .await?;
    let deleted = sqlx::query("DELETE FROM messages WHERE created_at < now() - interval '30 days'")
        .execute(pool)
        .await?;
    Ok(deleted.rows_affected())
}
