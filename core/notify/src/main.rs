//! Notify service (ADR 13): delivers short messages to users by Web Push and,
//! if a mail server is configured and the user wants it, as e-mail digests.
//!
//! Apps post what to tell whom to `/internal/notifications`; users manage their
//! settings and devices under `/notify`. A background loop delivers the queue.
//! Nothing here knows about BPMN (ADR 6).
//!
//! `docker compose run --rm --no-deps notify generate-vapid-key` prints a new key
//! for `NOTIFY_VAPID_PRIVATE_KEY` and exits.

mod api;
mod db;
mod directory;
mod mail;
mod push;
mod text;
mod worker;

use std::process::ExitCode;
use std::sync::Arc;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;

/// Migrations of the `notify` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Minutes a digest waits for more messages, unless `MAIL_DIGEST_MINUTES` is set.
const DEFAULT_DIGEST_MINUTES: i64 = 15;

#[tokio::main]
async fn main() -> ExitCode {
    // Also when the image's entrypoint (/service) is given again as an argument.
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "generate-vapid-key")
    {
        let key = push::VapidKey::generate();
        println!("NOTIFY_VAPID_PRIVATE_KEY={}", key.private_base64());
        return ExitCode::SUCCESS;
    }
    flowy_runtime::run("notify", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let pool = flowy_runtime::postgres::connect("notify", &MIGRATOR).await?;

    let push = match std::env::var("NOTIFY_VAPID_PRIVATE_KEY") {
        Ok(key) if !key.trim().is_empty() => {
            let subject = std::env::var("NOTIFY_VAPID_SUBJECT")
                .ok()
                .filter(|subject| !subject.trim().is_empty())
                .unwrap_or_else(|| {
                    let url = mail::public_url();
                    if url.is_empty() {
                        "mailto:admin@localhost".to_owned()
                    } else {
                        url
                    }
                });
            Some(Arc::new(push::PushSender::new(
                push::VapidKey::from_base64(&key)?,
                subject,
                push::allowed_hosts(),
            )))
        }
        _ => {
            tracing::info!("no NOTIFY_VAPID_PRIVATE_KEY: push is unavailable");
            None
        }
    };
    let mail = mail::Mailer::from_env()?.map(Arc::new);
    if mail.is_none() {
        tracing::info!("no SMTP_URL: mail is unavailable");
    }
    let digest_minutes = match std::env::var("MAIL_DIGEST_MINUTES") {
        Ok(minutes) => minutes
            .parse::<i64>()
            .ok()
            .filter(|minutes| (1..=1440).contains(minutes))
            .ok_or("MAIL_DIGEST_MINUTES is a number of minutes from 1 to 1440")?,
        Err(_) => DEFAULT_DIGEST_MINUTES,
    };

    let state = api::AppState {
        pool,
        directory: directory::Directory::from_env(),
        push,
        mail,
        digest_minutes,
    };
    worker::spawn(state.clone());
    Ok(api::router(state))
}
