//! Tells notify about new tasks and ended instances (ADR 13).
//!
//! Every relevant event leaves an outbox row in its own transaction. This loop
//! turns the rows into messages, posts them to notify and removes the rows once
//! notify accepted them; if notify is down, the rows wait (for at most a day).

use crate::words::{self, Texts};
use std::time::Duration;

use flowy_runtime::BoxError;
use serde::Serialize;
use sqlx::PgPool;

use crate::db::{self, OutboxRow};
use crate::services::Directory;

/// How often the outbox is looked at, and how many rows per round.
const INTERVAL: Duration = Duration::from_secs(5);
const BATCH: i64 = 50;

/// One message for notify's `POST /internal/notifications`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notification {
    pub users: Vec<String>,
    pub roles: Vec<String>,
    pub except: Vec<String>,
    /// In every language; notify picks each reader's (issue #78).
    pub title: Texts,
    pub body: Texts,
    pub url: String,
}

/// notify, asked over HTTP inside the Compose network.
#[derive(Clone)]
pub struct Notify {
    client: reqwest::Client,
    base: String,
}

impl Notify {
    /// `None` if `NOTIFY_URL` is empty: then nobody is notified.
    pub fn from_env() -> Option<Self> {
        let base = std::env::var("NOTIFY_URL").unwrap_or_else(|_| "http://notify:8080".to_owned());
        let base = base.trim().trim_end_matches('/').to_owned();
        (!base.is_empty()).then(|| Self {
            client: reqwest::Client::new(),
            base,
        })
    }

    /// For tests: notify at another address.
    #[cfg(test)]
    pub fn at(base: &str) -> Self {
        Self {
            client: reqwest::Client::new(),
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// Sends a mail of a mail task now (ADR 18).
    pub async fn mail(&self, mail: &serde_json::Value) -> MailOutcome {
        let response = match self
            .client
            .post(format!("{}/internal/mails", self.base))
            .json(mail)
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                return MailOutcome::Retry(format!("notify ist nicht erreichbar: {error}"));
            }
        };
        let status = response.status();
        if status.is_success() {
            return MailOutcome::Sent;
        }
        let body: serde_json::Value = response.json().await.unwrap_or_default();
        let message = body["message"].as_str().unwrap_or_default();
        match body["error"].as_str() {
            Some("mail_disabled") => {
                MailOutcome::Refused("Mails sind nicht eingerichtet (SMTP).".to_owned())
            }
            Some("invalid_mail") => {
                MailOutcome::Refused(format!("Die Mail ist ungültig: {message}"))
            }
            _ => MailOutcome::Retry(format!("Versand fehlgeschlagen ({status}): {message}")),
        }
    }

    async fn send(&self, notifications: &[Notification]) -> Result<(), reqwest::Error> {
        self.client
            .post(format!("{}/internal/notifications", self.base))
            .json(&serde_json::json!({ "notifications": notifications }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}

/// What became of a mail.
#[derive(Debug, PartialEq, Eq)]
pub enum MailOutcome {
    Sent,
    /// Trying again does not help: no SMTP, or the mail is invalid.
    Refused(String),
    /// Perhaps later.
    Retry(String),
}

pub fn spawn(pool: PgPool, directory: Directory, notify: Notify) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            if let Err(error) = round(&pool, &directory, &notify).await {
                tracing::warn!(%error, "notifying failed; trying again");
            }
        }
    });
}

async fn round(pool: &PgPool, directory: &Directory, notify: &Notify) -> Result<(), BoxError> {
    let dropped = db::drop_stale_outbox(pool).await?;
    if dropped > 0 {
        tracing::warn!(dropped, "gave up notifying about events older than a day");
    }
    let mut transaction = pool.begin().await?;
    let rows = db::pending_outbox(&mut transaction, BATCH).await?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut notifications = Vec::new();
    for row in &rows {
        notifications.extend(
            notification(row, directory)
                .await
                .map_err(|error| format!("{error:?}"))?,
        );
    }
    if !notifications.is_empty() {
        notify.send(&notifications).await?;
    }
    let ids: Vec<i64> = rows.iter().map(|row| row.event_id).collect();
    db::remove_outbox(&mut transaction, &ids).await?;
    transaction.commit().await?;
    Ok(())
}

/// Who hears about a new task, and what: the role's members, or the assignee
/// and their deputies; `None` if the task is done or gone by now.
async fn task_message(
    row: &OutboxRow,
    directory: &Directory,
    starter: &str,
) -> Result<Option<Message>, flowy_runtime::ApiError> {
    let Some(task) = &row.task_name else {
        return Ok(None);
    };
    let (users, roles) = match (&row.task_role, &row.task_assignee) {
        (Some(role), _) => (Vec::new(), vec![role.clone()]),
        // Tasks of whoever started go to them alone, without deputies (ADR 12).
        (None, Some(assignee)) if *assignee == row.created_by => {
            (vec![assignee.clone()], Vec::new())
        }
        (None, Some(assignee)) => {
            let mut users = vec![assignee.clone()];
            users.extend(directory.deputies_of(assignee).await?);
            (users, Vec::new())
        }
        (None, None) => return Ok(None),
    };
    Ok(Some((
        users,
        roles,
        Texts::of(|language| words::new_task(language, task)),
        Texts::of(|language| words::started_by(language, &row.process_name, starter)),
        "/#tasks".to_owned(),
    )))
}

/// Who is reminded of a task due today (ADR 22): the member it is assigned
/// to, or else everyone who may complete it, deputies included; tasks of
/// whoever started only them (ADR 12).
async fn reminder_message(
    row: &OutboxRow,
    directory: &Directory,
    starter: &str,
) -> Result<Option<Message>, flowy_runtime::ApiError> {
    let Some(task) = &row.task_name else {
        return Ok(None);
    };
    let (users, roles) = match (&row.task_assigned_to, &row.task_role, &row.task_assignee) {
        (Some(member), _, _) => {
            let mut users = vec![member.clone()];
            users.extend(directory.deputies_of(member).await?);
            (users, Vec::new())
        }
        (None, Some(role), _) => (Vec::new(), vec![role.clone()]),
        (None, None, Some(assignee)) if *assignee == row.created_by => {
            (vec![assignee.clone()], Vec::new())
        }
        (None, None, Some(assignee)) => {
            let mut users = vec![assignee.clone()];
            users.extend(directory.deputies_of(assignee).await?);
            (users, Vec::new())
        }
        (None, None, None) => return Ok(None),
    };
    let details: serde_json::Value = serde_json::from_str(&row.details).unwrap_or_default();
    let overdue = details["overdue"].as_bool() == Some(true);
    let title = Texts::of(|language| {
        details["dueOn"]
            .as_str()
            .filter(|_| overdue)
            .and_then(|due_on| words::overdue_since(language, due_on, task))
            .unwrap_or_else(|| words::due_today(language, task))
    });
    Ok(Some((
        users,
        roles,
        title,
        Texts::of(|language| words::started_by(language, &row.process_name, starter)),
        "/#tasks".to_owned(),
    )))
}

/// Only whoever gets an open task hears about it; the notification leaves out
/// whoever assigned it, so assigning oneself is not news (issue #80).
fn assigned_message(row: &OutboxRow, starter: &str) -> Option<Message> {
    let details: serde_json::Value = serde_json::from_str(&row.details).unwrap_or_default();
    let (Some(to), Some(task)) = (details["to"].as_str(), &row.task_name) else {
        return None;
    };
    Some((
        vec![to.to_owned()],
        Vec::new(),
        Texts::of(|language| words::assigned_to_you(language, task)),
        Texts::of(|language| words::started_by(language, &row.process_name, starter)),
        "/#tasks".to_owned(),
    ))
}

/// For whoever started: their instance was withdrawn or cancelled, and why.
fn ended_message(row: &OutboxRow, kind: &str, instance: String) -> Message {
    let details: serde_json::Value = serde_json::from_str(&row.details).unwrap_or_default();
    let comment = details["comment"].as_str();
    let withdrawn = kind == "withdrawn";
    (
        vec![row.created_by.clone()],
        Vec::new(),
        Texts::of(|language| words::ended(language, withdrawn, &row.process_name)),
        Texts::of(|language| words::reason(language, comment)),
        instance,
    )
}

/// Users, roles, title, body and link of a notification.
type Message = (Vec<String>, Vec<String>, Texts, Texts, String);

/// The message for one event, if anyone should hear about it.
pub async fn notification(
    row: &OutboxRow,
    directory: &Directory,
) -> Result<Option<Notification>, flowy_runtime::ApiError> {
    let starter = row
        .created_by_name
        .clone()
        .unwrap_or_else(|| row.created_by.clone());
    let instance = format!("/#instance?id={}", row.instance_id);
    let (users, roles, title, body, url) = match row.kind.as_str() {
        "task_opened" => {
            let Some(message) = task_message(row, directory, &starter).await? else {
                return Ok(None);
            };
            message
        }
        "reminded" => {
            let Some(message) = reminder_message(row, directory, &starter).await? else {
                return Ok(None);
            };
            message
        }
        "assigned" => {
            let Some(message) = assigned_message(row, &starter) else {
                return Ok(None);
            };
            message
        }
        "completed" => (
            vec![row.created_by.clone()],
            Vec::new(),
            Texts::of(|language| words::completed(language, &row.process_name)),
            Texts::of(words::all_tasks_done),
            instance,
        ),
        kind @ ("withdrawn" | "cancelled") => ended_message(row, kind, instance),
        _ => return Ok(None),
    };
    let except = vec![row.actor.clone()];
    if roles.is_empty() && users.iter().all(|user| except.contains(user)) {
        return Ok(None);
    }
    Ok(Some(Notification {
        users,
        roles,
        except,
        title,
        body,
        url,
    }))
}
