//! HTTP API of notify, described in `openapi.yaml`.
//!
//! Clients reach `/notify/*` through the gateway; `/internal/*` is for other
//! services only and never routed by Caddy.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use flowy_runtime::{ApiError, Identity, Language};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::db::{self, Settings};
use crate::directory::Directory;
use crate::mail::{Mailer, OutgoingAttachment, OutgoingMail};
use crate::push::{self, InvalidSubscription, PushSender, Subscription};
use crate::text::{self, Text};

/// Longest title and text of a message, in characters.
const MAX_TITLE_CHARS: usize = 200;
const MAX_BODY_CHARS: usize = 500;
/// Most notifications in one request, and recipients of one notification.
const MAX_NOTIFICATIONS: usize = 100;
const MAX_RECIPIENTS: usize = 2000;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub directory: Directory,
    /// `None` without a VAPID key: push is unavailable.
    pub push: Option<Arc<PushSender>>,
    /// `None` without `SMTP_URL`: mail is unavailable.
    pub mail: Option<Arc<Mailer>>,
    /// A digest goes out once its oldest message is this old.
    pub digest_minutes: i64,
}

/// Limits of a mail another service sends (ADR 18).
const MAX_MAIL_RECIPIENTS: usize = 20;
const MAX_MAIL_TEXT_CHARS: usize = 100_000;
const MAX_ATTACHMENT_BYTES: usize = 5 * 1024 * 1024;

/// A mail to send now, e.g. by a workflow step.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MailRequest {
    to: Vec<String>,
    subject: String,
    text: String,
    #[serde(default)]
    attachments: Vec<AttachmentRequest>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentRequest {
    name: String,
    content_type: String,
    content: String,
}

pub fn router(state: AppState) -> Router {
    // Settings and devices belong to a person, not to scripts (ADR 24).
    let public = flowy_runtime::scope::refuse_keys(
        Router::new()
            .route("/notify/settings", get(get_settings).put(put_settings))
            .route(
                "/notify/subscriptions",
                post(add_subscription).delete(remove_subscription),
            )
            .route("/notify/test", post(send_test)),
    );
    Router::new()
        .merge(public)
        .route("/internal/notifications", post(notify))
        .route("/internal/mails", post(send_mail))
        .with_state(state)
}

/// The caller's settings and what this server can do.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    push: bool,
    mail: String,
    push_available: bool,
    mail_available: bool,
    /// For `PushManager.subscribe({ applicationServerKey })`.
    vapid_public_key: Option<String>,
    /// Where digests go: the login provider's e-mail address.
    email: Option<String>,
    /// Devices of the caller switched on for push.
    devices: i64,
    digest_minutes: i64,
}

async fn view(state: &AppState, caller: &Identity) -> Result<SettingsView, ApiError> {
    let settings = db::settings(&state.pool, &caller.user_id).await?;
    Ok(SettingsView {
        push: settings.push,
        mail: settings.mail,
        push_available: state.push.is_some(),
        mail_available: state.mail.is_some(),
        vapid_public_key: state.push.as_ref().map(|sender| sender.public_key()),
        email: caller.email.clone(),
        devices: db::device_count(&state.pool, &caller.user_id).await?,
        digest_minutes: state.digest_minutes,
    })
}

async fn get_settings(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<SettingsView>, ApiError> {
    Ok(Json(view(&state, &caller).await?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsRequest {
    push: bool,
    mail: String,
}

async fn put_settings(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<SettingsRequest>, JsonRejection>,
) -> Result<Json<SettingsView>, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    if request.mail == "digest" {
        if state.mail.is_none() {
            return Err(ApiError::unprocessable(
                "mail_unavailable",
                "This server cannot send mail; ask an admin to set SMTP_URL.",
            ));
        }
        if caller.email.is_none() {
            return Err(ApiError::unprocessable(
                "no_email",
                "Your login provider gives no e-mail address for you.",
            ));
        }
    } else if request.mail != "off" {
        return Err(ApiError::unprocessable(
            "invalid_mail",
            "mail is \"off\" or \"digest\".",
        ));
    }
    let settings = Settings {
        push: request.push,
        mail: request.mail,
    };
    db::save_settings(&state.pool, &caller.user_id, &settings).await?;
    Ok(Json(view(&state, &caller).await?))
}

/// The browser's `PushSubscription.toJSON()`.
#[derive(Debug, Deserialize)]
struct SubscriptionRequest {
    endpoint: String,
    #[serde(default)]
    keys: Option<SubscriptionKeys>,
}

#[derive(Debug, Deserialize)]
struct SubscriptionKeys {
    p256dh: String,
    auth: String,
}

async fn add_subscription(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<SubscriptionRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let Some(sender) = &state.push else {
        return Err(ApiError::conflict(
            "push_unavailable",
            "This server has no VAPID key; ask an admin to set NOTIFY_VAPID_PRIVATE_KEY.",
        ));
    };
    let keys = request
        .keys
        .ok_or_else(|| ApiError::unprocessable("invalid_keys", "The subscription has no keys."))?;
    let subscription = Subscription {
        endpoint: request.endpoint,
        p256dh: keys.p256dh,
        auth: keys.auth,
    };
    push::validate(&subscription, &sender.allowed_hosts).map_err(|invalid| match invalid {
        InvalidSubscription::Endpoint => ApiError::unprocessable(
            "invalid_endpoint",
            "The endpoint is not an https address of a known push service.",
        ),
        InvalidSubscription::Keys => ApiError::unprocessable(
            "invalid_keys",
            "The keys of the subscription are not valid.",
        ),
    })?;
    db::save_subscription(&state.pool, &caller.user_id, &subscription).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct RemoveRequest {
    endpoint: String,
}

async fn remove_subscription(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<RemoveRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    db::remove_subscription(&state.pool, &caller.user_id, &request.endpoint).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Queues a test message for the caller, through the same channels as any other.
async fn send_test(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<StatusCode, ApiError> {
    let users = [caller.user_id];
    let language = state
        .directory
        .languages(&users)
        .await?
        .get(&users[0])
        .copied()
        .unwrap_or_default();
    let own = text::own(language);
    db::queue(
        &state.pool,
        &users,
        own.test_title,
        own.test_body,
        "/#more",
        state.mail.is_some(),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

/// What an app wants to tell whom.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NotificationsRequest {
    notifications: Vec<Notification>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Notification {
    #[serde(default)]
    users: Vec<String>,
    /// Keys of roles whose members are notified.
    #[serde(default)]
    roles: Vec<String>,
    /// Left out even if they are in `users` or a role, e.g. whoever caused it.
    #[serde(default)]
    except: Vec<String>,
    /// The same for everyone, or one per language (issue #78).
    title: Text,
    body: Text,
    /// A path inside flowy such as `/#tasks`; never an outside address.
    url: String,
}

#[derive(Debug, Serialize)]
struct Queued {
    queued: u64,
}

/// For other services: queues one message per recipient (ADR 13).
async fn notify(
    State(state): State<AppState>,
    body: Result<Json<NotificationsRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    if request.notifications.len() > MAX_NOTIFICATIONS {
        return Err(invalid_notification(format!(
            "At most {MAX_NOTIFICATIONS} notifications per request."
        )));
    }
    for notification in &request.notifications {
        check(notification)?;
    }
    let mut queued = 0;
    for notification in request.notifications {
        let mut users = notification.users;
        for role in &notification.roles {
            users.extend(state.directory.members(role).await?);
        }
        users.retain(|user| !user.is_empty() && !notification.except.contains(user));
        users.sort_unstable();
        users.dedup();
        users.truncate(MAX_RECIPIENTS);
        if users.is_empty() {
            continue;
        }
        // Everyone gets title and text in their language (issue #78).
        for (language, group) in by_language(&users, &state.directory.languages(&users).await?) {
            queued += db::queue(
                &state.pool,
                &group,
                notification.title.in_language(language),
                notification.body.in_language(language),
                &notification.url,
                state.mail.is_some(),
            )
            .await?;
        }
    }
    Ok((StatusCode::ACCEPTED, Json(Queued { queued })))
}

/// Users grouped by the language they read; German for those the directory does not know.
fn by_language(
    users: &[String],
    languages: &HashMap<String, Language>,
) -> BTreeMap<Language, Vec<String>> {
    let mut groups: BTreeMap<Language, Vec<String>> = BTreeMap::new();
    for user in users {
        let language = languages.get(user).copied().unwrap_or_default();
        groups.entry(language).or_default().push(user.clone());
    }
    groups
}

fn check(notification: &Notification) -> Result<(), ApiError> {
    notification
        .title
        .check(1, MAX_TITLE_CHARS)
        .map_err(|problem| invalid_notification(format!("title: {problem}")))?;
    notification
        .body
        .check(0, MAX_BODY_CHARS)
        .map_err(|problem| invalid_notification(format!("body: {problem}")))?;
    // Links stay inside flowy: a path, not "//host" or "https://…".
    if !notification.url.starts_with('/') || notification.url.starts_with("//") {
        return Err(invalid_notification(
            "url is a path inside flowy, e.g. /#tasks.",
        ));
    }
    Ok(())
}

fn invalid_notification(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable("invalid_notification", message)
}

fn invalid_json(rejection: &JsonRejection) -> ApiError {
    ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
}

/// Sends a mail now: for steps of workflows, not for users' notifications.
/// Without SMTP it answers 503 `mail_disabled`, so the caller can go on
/// without it (mail is never required, ADR 13).
async fn send_mail(
    State(state): State<AppState>,
    body: Result<Json<MailRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| {
        ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
    })?;
    let mail = checked_mail(request)?;
    let Some(mailer) = state.mail.as_ref() else {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "mail_disabled",
            "Mail is not set up (SMTP_URL).",
        ));
    };
    mailer.send_mail(&mail).await.map_err(|reason| {
        tracing::warn!(%reason, "sending a mail failed");
        ApiError::new(StatusCode::BAD_GATEWAY, "mail_failed", reason)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// The mail to send, if recipients, subject, text and attachments are within
/// the limits; `invalid_mail` otherwise.
fn checked_mail(request: MailRequest) -> Result<OutgoingMail, ApiError> {
    let invalid = |message: &str| ApiError::unprocessable("invalid_mail", message.to_owned());
    let to: Vec<String> = request
        .to
        .iter()
        .map(|address| address.trim().to_owned())
        .filter(|address| !address.is_empty())
        .collect();
    if to.is_empty() || to.len() > MAX_MAIL_RECIPIENTS {
        return Err(invalid("A mail needs 1 to 20 recipients."));
    }
    if to
        .iter()
        .any(|address| address.parse::<lettre::Address>().is_err())
    {
        return Err(invalid("Every recipient must be an e-mail address."));
    }
    let subject = request.subject.trim().to_owned();
    if subject.is_empty() || subject.chars().count() > MAX_TITLE_CHARS {
        return Err(invalid("A subject has 1 to 200 characters."));
    }
    if request.text.chars().count() > MAX_MAIL_TEXT_CHARS {
        return Err(invalid("The text is too long."));
    }
    let size: usize = request
        .attachments
        .iter()
        .map(|attachment| attachment.content.len())
        .sum();
    if size > MAX_ATTACHMENT_BYTES {
        return Err(invalid("Attachments may have 5 MB together."));
    }
    Ok(OutgoingMail {
        to,
        subject,
        text: request.text,
        attachments: request
            .attachments
            .into_iter()
            .map(|attachment| OutgoingAttachment {
                name: attachment.name,
                content_type: attachment.content_type,
                content: attachment.content,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::directory::{Contact, Fixed};
    use crate::push::VapidKey;
    use axum::body::Body;
    use axum::http::{Method, Request, header};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use tower::ServiceExt;

    const BOB: &[(&str, &str)] = &[("x-user-id", "bob"), ("x-user-email", "bob@example.com")];
    const CARL: &[(&str, &str)] = &[("x-user-id", "carl")];

    async fn state(options: PgConnectOptions, push: bool, mail: bool) -> AppState {
        let pool = flowy_runtime::postgres::connect_with(options, "notify", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        let mut fixed = Fixed::default();
        fixed.members.insert(
            "staff".to_owned(),
            vec!["bob".to_owned(), "carl".to_owned(), "dora".to_owned()],
        );
        fixed.contacts.insert(
            "bob".to_owned(),
            Contact {
                name: Some("Bob".to_owned()),
                email: Some("bob@example.com".to_owned()),
                language: Language::De,
            },
        );
        // Carl reads English; whom the directory does not know reads German.
        fixed.languages.insert("bob".to_owned(), Language::De);
        fixed.languages.insert("carl".to_owned(), Language::En);
        AppState {
            pool,
            directory: Directory::Fixed(Arc::new(fixed)),
            push: push.then(|| {
                Arc::new(PushSender::new(
                    VapidKey::generate(),
                    "mailto:a@example.com".to_owned(),
                    push::allowed_hosts(),
                ))
            }),
            mail: mail.then(|| Arc::new(Mailer::for_tests())),
            digest_minutes: 15,
        }
    }

    async fn send(
        app: &Router,
        method: Method,
        uri: &str,
        caller: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in caller {
            request = request.header(*name, *value);
        }
        let body = match body {
            Some(json) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn pending(pool: &PgPool) -> Vec<(String, bool, bool)> {
        sqlx::query_as("SELECT user_id, push_pending, mail_pending FROM messages ORDER BY user_id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[sqlx::test(migrations = false)]
    async fn mails_of_other_services_are_checked_and_optional(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let mail = |to: Value| {
            json!({
                "to": to, "subject": "Urlaub", "text": "Hallo",
                "attachments": [{ "name": "a.json", "contentType": "application/json", "content": "{}" }]
            })
        };
        let without_smtp = router(state(options.clone(), false, false).await);
        let (status, body) = send(
            &without_smtp,
            Method::POST,
            "/internal/mails",
            &[],
            Some(mail(json!(["a@example.com"]))),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::SERVICE_UNAVAILABLE, json!("mail_disabled"))
        );
        let (status, body) = send(
            &without_smtp,
            Method::POST,
            "/internal/mails",
            &[],
            Some(mail(json!(["kein-mail"]))),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_mail"))
        );
        let (status, _) = send(
            &without_smtp,
            Method::POST,
            "/internal/mails",
            &[],
            Some(mail(json!([]))),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[sqlx::test(migrations = false)]
    async fn settings_start_with_push_on_and_mail_off(_: PgPoolOptions, options: PgConnectOptions) {
        let app = router(state(options, true, false).await);
        let (status, settings) = send(&app, Method::GET, "/notify/settings", BOB, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(settings["push"], true);
        assert_eq!(settings["mail"], "off");
        assert_eq!(settings["pushAvailable"], true);
        assert_eq!(settings["mailAvailable"], false);
        assert!(
            settings["vapidPublicKey"]
                .as_str()
                .is_some_and(|key| key.len() > 80)
        );
        assert_eq!(settings["email"], "bob@example.com");

        // Without SMTP, mail cannot be chosen.
        let body = json!({ "push": false, "mail": "digest" });
        let (status, error) = send(&app, Method::PUT, "/notify/settings", BOB, Some(body)).await;
        assert_eq!(
            (status, error["error"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("mail_unavailable"))
        );
        let body = json!({ "push": false, "mail": "off" });
        let (status, settings) = send(&app, Method::PUT, "/notify/settings", BOB, Some(body)).await;
        assert_eq!(
            (status, settings["push"].as_bool()),
            (StatusCode::OK, Some(false))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn api_keys_cannot_reach_settings_or_devices(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = router(state(options, true, false).await);
        let key = &[("x-user-id", "bob"), ("x-key-scopes", "read,work,model")];
        let (status, body) = send(&app, Method::GET, "/notify/settings", key, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "key_not_allowed");
        let (status, _) = send(&app, Method::POST, "/notify/test", key, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = false)]
    async fn devices_must_belong_to_a_known_push_service(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = router(state(options, true, false).await);
        let key = VapidKey::generate().public_base64();
        let subscription = |endpoint: &str| json!({ "endpoint": endpoint, "keys": { "p256dh": key, "auth": "AAAAAAAAAAAAAAAAAAAAAA" } });
        let (status, _) = send(
            &app,
            Method::POST,
            "/notify/subscriptions",
            BOB,
            Some(subscription("https://fcm.googleapis.com/fcm/send/1")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, error) = send(
            &app,
            Method::POST,
            "/notify/subscriptions",
            BOB,
            Some(subscription("https://directory:8080/internal/enrich")),
        )
        .await;
        assert_eq!(
            (status, error["error"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_endpoint"))
        );
        let (_, settings) = send(&app, Method::GET, "/notify/settings", BOB, None).await;
        assert_eq!(settings["devices"], 1);

        // Only the owner removes a device.
        let endpoint = json!({ "endpoint": "https://fcm.googleapis.com/fcm/send/1" });
        send(
            &app,
            Method::DELETE,
            "/notify/subscriptions",
            CARL,
            Some(endpoint.clone()),
        )
        .await;
        let (_, settings) = send(&app, Method::GET, "/notify/settings", BOB, None).await;
        assert_eq!(settings["devices"], 1);
        send(
            &app,
            Method::DELETE,
            "/notify/subscriptions",
            BOB,
            Some(endpoint),
        )
        .await;
        let (_, settings) = send(&app, Method::GET, "/notify/settings", BOB, None).await;
        assert_eq!(settings["devices"], 0);
    }

    #[sqlx::test(migrations = false)]
    async fn without_a_vapid_key_push_is_unavailable(_: PgPoolOptions, options: PgConnectOptions) {
        let app = router(state(options, false, false).await);
        let (_, settings) = send(&app, Method::GET, "/notify/settings", BOB, None).await;
        assert_eq!(
            (
                settings["pushAvailable"].as_bool(),
                settings["vapidPublicKey"].is_null()
            ),
            (Some(false), true)
        );
        let body = json!({ "endpoint": "https://fcm.googleapis.com/fcm/send/1", "keys": { "p256dh": "x", "auth": "y" } });
        let (status, _) = send(&app, Method::POST, "/notify/subscriptions", BOB, Some(body)).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    async fn titles(pool: &PgPool) -> Vec<(String, String, String)> {
        sqlx::query_as("SELECT user_id, title, body FROM messages ORDER BY user_id, created_at")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[sqlx::test(migrations = false)]
    async fn everyone_reads_notifications_in_their_language(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let state = state(options, true, false).await;
        let pool = state.pool.clone();
        let app = router(state);
        let body = json!({ "notifications": [{
            "roles": ["staff"], "users": ["erin"],
            "title": { "de": "Neue Aufgabe: Prüfen", "en": "New task: Prüfen" },
            "body": { "de": "Urlaubsantrag", "en": "Holiday request" },
            "url": "/#tasks",
        }] });
        let path = "/internal/notifications";
        let (status, queued) = send(&app, Method::POST, path, &[], Some(body)).await;
        assert_eq!(
            (status, queued["queued"].as_u64()),
            (StatusCode::ACCEPTED, Some(4))
        );
        let german = |user: &str| {
            (
                user.to_owned(),
                "Neue Aufgabe: Prüfen".to_owned(),
                "Urlaubsantrag".to_owned(),
            )
        };
        assert_eq!(
            titles(&pool).await,
            [
                german("bob"),
                (
                    "carl".to_owned(),
                    "New task: Prüfen".to_owned(),
                    "Holiday request".to_owned()
                ),
                german("dora"),
                german("erin"),
            ]
        );

        // flowy's own words follow too.
        send(&app, Method::POST, "/notify/test", CARL, None).await;
        let carl = titles(&pool)
            .await
            .into_iter()
            .rfind(|(user, ..)| user == "carl")
            .unwrap();
        assert_eq!(
            (carl.1.as_str(), carl.2.as_str()),
            ("Test from flowy", "This is what notifications look like.")
        );

        // A text per language needs German, and only languages flowy speaks.
        for title in [
            json!({ "en": "New task" }),
            json!({ "de": "A", "fr": "B" }),
            json!({ "de": "" }),
        ] {
            let body = json!({ "notifications": [{ "users": ["bob"], "title": title.clone(), "body": "", "url": "/#tasks" }] });
            let (status, _) = send(&app, Method::POST, path, &[], Some(body)).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{title}");
        }
    }

    #[sqlx::test(migrations = false)]
    async fn apps_notify_users_and_roles_except_whoever_caused_it(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let state = state(options, true, true).await;
        let pool = state.pool.clone();
        let app = router(state);
        // Bob wants digests; Carl keeps the defaults.
        let body = json!({ "push": true, "mail": "digest" });
        let (status, _) = send(&app, Method::PUT, "/notify/settings", BOB, Some(body)).await;
        assert_eq!(status, StatusCode::OK);

        let body = json!({ "notifications": [
            { "roles": ["staff"], "users": ["erin", "bob"], "except": ["dora"],
              "title": "Neue Aufgabe: Prüfen", "body": "Urlaubsantrag", "url": "/#tasks" },
            { "users": [], "title": "Niemand", "body": "", "url": "/#tasks" }
        ] });
        let (status, queued) = send(
            &app,
            Method::POST,
            "/internal/notifications",
            &[],
            Some(body),
        )
        .await;
        assert_eq!(
            (status, queued["queued"].as_u64()),
            (StatusCode::ACCEPTED, Some(3))
        );
        assert_eq!(
            pending(&pool).await,
            [
                ("bob".to_owned(), true, true),
                ("carl".to_owned(), true, false),
                ("erin".to_owned(), true, false)
            ]
        );

        for url in ["https://evil.example", "//evil.example", "tasks"] {
            let body = json!({ "notifications": [{ "users": ["bob"], "title": "x", "body": "", "url": url }] });
            let (status, _) = send(
                &app,
                Method::POST,
                "/internal/notifications",
                &[],
                Some(body),
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        }

        // A test message goes to the caller only.
        let (status, _) = send(&app, Method::POST, "/notify/test", CARL, None).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(
            pending(&pool)
                .await
                .iter()
                .filter(|(user, ..)| user == "carl")
                .count(),
            2
        );
    }
}
