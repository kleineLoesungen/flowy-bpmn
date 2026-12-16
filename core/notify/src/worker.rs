//! Delivers queued messages in the background: push right away, mail as one
//! digest per user once the oldest message waited long enough (ADR 13).

use std::time::Duration;

use flowy_runtime::{BoxError, Language};
use serde_json::json;

use crate::api::AppState;
use crate::db;
use crate::push::Delivery;

/// How often the queue is looked at.
const INTERVAL: Duration = Duration::from_secs(5);
/// Messages pushed per round, and users mailed per round.
const PUSH_BATCH: i64 = 50;
const MAIL_BATCH: i64 = 20;

pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            if let Err(error) = round(&state).await {
                tracing::warn!(%error, "delivering notifications failed; trying again");
            }
        }
    });
}

async fn round(state: &AppState) -> Result<(), BoxError> {
    push(state).await?;
    mail(state).await?;
    db::clean_up(&state.pool).await?;
    Ok(())
}

async fn push(state: &AppState) -> Result<(), BoxError> {
    let mut transaction = state.pool.begin().await?;
    let messages = db::pending_push(&mut transaction, PUSH_BATCH).await?;
    if messages.is_empty() {
        return Ok(());
    }
    if let Some(sender) = &state.push {
        for message in &messages {
            let payload =
                json!({ "title": message.title, "body": message.body, "url": message.url })
                    .to_string();
            for subscription in db::subscriptions(&mut transaction, &message.user_id).await? {
                match sender.send(&subscription, payload.as_bytes()).await {
                    Delivery::Sent => {}
                    Delivery::Gone => {
                        db::forget_subscription(&mut transaction, &subscription.endpoint).await?;
                    }
                    Delivery::Failed(error) => {
                        tracing::warn!(%error, user = %message.user_id, "push failed");
                    }
                }
            }
        }
    }
    let ids: Vec<_> = messages.iter().map(|message| message.id).collect();
    db::push_done(&mut transaction, &ids).await?;
    transaction.commit().await?;
    Ok(())
}

async fn mail(state: &AppState) -> Result<(), BoxError> {
    for user_id in db::digest_due(&state.pool, state.digest_minutes, MAIL_BATCH).await? {
        let mut transaction = state.pool.begin().await?;
        let messages = db::pending_mail(&mut transaction, &user_id).await?;
        if messages.is_empty() {
            continue;
        }
        let Ok(contact) = state.directory.contact(&user_id).await else {
            // The directory is down; the next round tries again.
            return Ok(());
        };
        let email = contact
            .as_ref()
            .and_then(|contact| contact.email.as_deref());
        if let (Some(mailer), Some(email)) = (&state.mail, email) {
            let name = contact.as_ref().and_then(|contact| contact.name.as_deref());
            let language = contact
                .as_ref()
                .map_or_else(Language::default, |contact| contact.language);
            if let Err(error) = mailer.send_digest(email, name, language, &messages).await {
                // Stays pending; the next round tries again (for at most a day).
                tracing::warn!(%error, user = %user_id, "mail failed");
                continue;
            }
        } else {
            tracing::info!(user = %user_id, "no mail server or address; digest dropped");
        }
        let ids: Vec<_> = messages.iter().map(|message| message.id).collect();
        db::mail_done(&mut transaction, &ids).await?;
        transaction.commit().await?;
    }
    Ok(())
}
