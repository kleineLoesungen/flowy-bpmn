//! HTTP API of the key service (ADR 2, ADR 24).
//!
//! `/keys` is for people signed in with a browser session: a key never manages
//! keys. `/internal/verify` is called by the gateway only.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use flowy_runtime::{
    ApiError, Identity, KEY_SCOPES_HEADER, Scope, USER_EMAIL_HEADER, USER_ID_HEADER,
    USER_NAME_HEADER,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::format_description::well_known::Iso8601;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::db::{self, KeyRow, NewKey};
use crate::secret;

/// Longest accepted key name, in characters.
const MAX_NAME_CHARS: usize = 100;
/// Most keys one person may have.
const MAX_KEYS_PER_OWNER: i64 = 50;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
}

pub fn router(state: AppState) -> Router {
    let keys = flowy_runtime::scope::refuse_keys(
        Router::new()
            .route("/keys", get(list_keys).post(create_key))
            .route("/keys/{id}", patch(rename_key).delete(revoke_key)),
    );
    Router::new()
        .route("/internal/verify", get(verify))
        .merge(keys)
        .with_state(state)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Key {
    id: Uuid,
    name: String,
    /// The start of the key, for recognising it.
    prefix: String,
    scopes: Vec<String>,
    owner: Owner,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    /// Last day the key is valid (`YYYY-MM-DD`); `null` for no expiry.
    expires_on: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    last_used_at: Option<OffsetDateTime>,
}

#[derive(Debug, Serialize)]
struct Owner {
    id: String,
    name: Option<String>,
}

impl From<KeyRow> for Key {
    fn from(row: KeyRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            prefix: row.prefix,
            scopes: row.scopes,
            owner: Owner {
                id: row.owner_id,
                name: row.owner_name,
            },
            created_at: row.created_at,
            expires_on: row.expires_on.map(|day| day.to_string()),
            last_used_at: row.last_used_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    /// Admins only: the keys of everyone.
    #[serde(default)]
    all: bool,
}

/// The caller's keys, or with `?all=true` everyone's (admins).
async fn list_keys(
    State(state): State<AppState>,
    caller: Identity,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Key>>, ApiError> {
    if query.all && !caller.is_admin {
        return Err(ApiError::forbidden("Only admins see the keys of everyone."));
    }
    let owner = (!query.all).then_some(caller.user_id.as_str());
    let rows = db::list(&state.pool, owner).await?;
    Ok(Json(rows.into_iter().map(Key::from).collect()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewKeyRequest {
    name: String,
    /// `read` is added if missing.
    #[serde(default)]
    scopes: Vec<String>,
    /// Last day the key is valid (`YYYY-MM-DD`); missing or `null` for no expiry.
    #[serde(default)]
    expires_on: Option<String>,
}

#[derive(Debug, Serialize)]
struct CreatedKey {
    key: Key,
    /// The key itself; shown only now.
    secret: String,
}

async fn create_key(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewKeyRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_body(&rejection))?;
    let checked = check_new_key(&state.pool, &caller, &request).await?;
    let new = secret::generate().map_err(|error| ApiError::internal(&error))?;
    let row = db::insert(
        &state.pool,
        &NewKey {
            id: Uuid::new_v4(),
            hash: &new.hash,
            prefix: &new.prefix,
            name: checked.name,
            scopes: &checked.scopes,
            owner_id: &caller.user_id,
            owner_email: caller.email.as_deref(),
            owner_name: caller.name.as_deref(),
            expires_on: checked.expires_on,
        },
    )
    .await?;
    tracing::info!(key = %row.id, owner = %row.owner_id, scopes = ?row.scopes, "api key created");
    let created = CreatedKey {
        key: row.into(),
        secret: new.text,
    };
    // The secret must not stay in any cache.
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(created),
    )
        .into_response())
}

/// A new key's request after checking it.
struct CheckedKey<'a> {
    name: &'a str,
    scopes: Vec<String>,
    expires_on: Option<Date>,
}

/// Checks name, scopes and expiry of a new key and that its owner may have one more.
async fn check_new_key<'a>(
    pool: &PgPool,
    caller: &Identity,
    request: &'a NewKeyRequest,
) -> Result<CheckedKey<'a>, ApiError> {
    let name = valid_name(&request.name)?;
    let scopes = valid_scopes(&request.scopes, caller.is_admin)?;
    let expires_on = request.expires_on.as_deref().map(valid_day).transpose()?;
    if let Some(day) = expires_on
        && day < db::today(pool).await?
    {
        return Err(ApiError::unprocessable(
            "invalid_expiry",
            "The key would already have expired; choose today or a later day.",
        ));
    }
    if db::count_of(pool, &caller.user_id).await? >= MAX_KEYS_PER_OWNER {
        return Err(ApiError::conflict(
            "too_many_keys",
            format!("You already have {MAX_KEYS_PER_OWNER} keys; revoke one first."),
        ));
    }
    Ok(CheckedKey {
        name,
        scopes,
        expires_on,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    name: String,
}

/// Renames one of the caller's own keys.
async fn rename_key(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
    body: Result<Json<Rename>, JsonRejection>,
) -> Result<Json<Key>, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_body(&rejection))?;
    let name = valid_name(&request.name)?;
    let key = db::find(&state.pool, id).await?.ok_or_else(key_not_found)?;
    if key.owner_id != caller.user_id {
        return Err(key_not_found());
    }
    Ok(Json(db::rename(&state.pool, id, name).await?.into()))
}

/// Revokes a key: its owner or an admin. The key stops working at once.
async fn revoke_key(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let key = db::find(&state.pool, id).await?.ok_or_else(key_not_found)?;
    if key.owner_id != caller.user_id && !caller.is_admin {
        return Err(key_not_found());
    }
    db::delete(&state.pool, id).await?;
    tracing::info!(key = %id, owner = %key.owner_id, by = %caller.user_id, "api key revoked");
    Ok(StatusCode::NO_CONTENT)
}

/// Verifies the API key of a request on behalf of the gateway (`forward_auth`):
/// 204 with the owner and scopes as headers, or 401.
async fn verify(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let text = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(secret::from_authorization)
        .ok_or_else(invalid_key)?;
    let holder = db::use_key(&state.pool, &secret::hash(text))
        .await?
        .ok_or_else(invalid_key)?;

    let mut answer = HeaderMap::new();
    let mut set = |name: &'static str, value: &str| -> Result<(), ApiError> {
        // Names may hold any UTF-8; header values carry it as bytes.
        let value = HeaderValue::from_bytes(value.as_bytes())
            .map_err(|error| ApiError::internal(&error))?;
        answer.insert(HeaderName::from_static(name), value);
        Ok(())
    };
    set(USER_ID_HEADER, &holder.owner_id)?;
    set(KEY_SCOPES_HEADER, &holder.scopes.join(","))?;
    if let Some(email) = &holder.owner_email {
        set(USER_EMAIL_HEADER, email)?;
    }
    if let Some(name) = &holder.owner_name {
        set(USER_NAME_HEADER, name)?;
    }
    Ok((StatusCode::NO_CONTENT, answer).into_response())
}

fn valid_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || name.contains(char::is_control) {
        return Err(ApiError::unprocessable(
            "invalid_name",
            format!("A key needs a name of 1 to {MAX_NAME_CHARS} characters."),
        ));
    }
    Ok(name)
}

/// The requested scopes in their fixed order, always with `read`; `admin`
/// only for admins.
fn valid_scopes(requested: &[String], is_admin: bool) -> Result<Vec<String>, ApiError> {
    let mut wanted = vec![Scope::Read];
    for key in requested {
        let scope = Scope::from_key(key).ok_or_else(|| {
            ApiError::unprocessable("invalid_scope", format!("There is no scope {key:?}."))
        })?;
        wanted.push(scope);
    }
    if wanted.contains(&Scope::Admin) && !is_admin {
        return Err(ApiError::forbidden(
            "Only admins can give a key the scope \"admin\".",
        ));
    }
    Ok(Scope::ALL
        .into_iter()
        .filter(|scope| wanted.contains(scope))
        .map(|scope| scope.key().to_owned())
        .collect())
}

fn valid_day(text: &str) -> Result<Date, ApiError> {
    Date::parse(text, &Iso8601::DATE).map_err(|_| {
        ApiError::unprocessable(
            "invalid_expiry",
            "The expiry must be a day like 2027-03-31.",
        )
    })
}

fn invalid_key() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "invalid_api_key",
        "The API key is unknown, expired or revoked.",
    )
}

fn key_not_found() -> ApiError {
    ApiError::not_found("key_not_found", "There is no such key.")
}

fn invalid_body(rejection: &JsonRejection) -> ApiError {
    ApiError::bad_request("invalid_body", rejection.body_text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use tower::ServiceExt;

    const ADA: &[(&str, &str)] = &[
        ("x-user-id", "ada"),
        ("x-user-email", "ada@example.com"),
        ("x-user-name", "Ada Jürgens"),
        ("x-user-admin", "true"),
    ];
    const BOB: &[(&str, &str)] = &[("x-user-id", "bob"), ("x-user-admin", "false")];

    async fn app(options: PgConnectOptions) -> (Router, PgPool) {
        let pool = flowy_runtime::postgres::connect_with(options, "keys", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        (router(AppState { pool: pool.clone() }), pool)
    }

    async fn send(
        app: &Router,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, HeaderMap, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, HeaderValue::from_bytes(value.as_bytes()).unwrap());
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
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, headers, json)
    }

    async fn verify(app: &Router, secret: &str) -> (StatusCode, HeaderMap) {
        let bearer = format!("Bearer {secret}");
        let (status, headers, _) = send(
            app,
            Method::GET,
            "/internal/verify",
            &[("authorization", bearer.as_str())],
            None,
        )
        .await;
        (status, headers)
    }

    async fn create(app: &Router, caller: &[(&str, &str)], body: Value) -> (StatusCode, Value) {
        let (status, headers, json) = send(app, Method::POST, "/keys", caller, Some(body)).await;
        if status == StatusCode::CREATED {
            assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        }
        (status, json)
    }

    #[sqlx::test(migrations = false)]
    async fn a_key_is_shown_once_and_names_its_owner(_: PgPoolOptions, options: PgConnectOptions) {
        let (app, _) = app(options).await;
        let (status, created) = create(
            &app,
            ADA,
            json!({"name": " Skript für Berichte ", "scopes": ["work", "read"]}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        let secret = created["secret"].as_str().unwrap().to_owned();
        assert!(secret.starts_with("fk_"));
        assert_eq!(created["key"]["name"], "Skript für Berichte");
        assert_eq!(created["key"]["scopes"], json!(["read", "work"]));
        assert_eq!(created["key"]["prefix"], &secret[..11]);
        assert_eq!(created["key"]["expiresOn"], Value::Null);

        let (_, _, list) = send(&app, Method::GET, "/keys", ADA, None).await;
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert!(
            !list.to_string().contains(&secret),
            "the list never shows the key"
        );

        let (status, headers) = verify(&app, &secret).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(headers["x-user-id"], "ada");
        assert_eq!(headers["x-user-email"], "ada@example.com");
        assert_eq!(headers["x-user-name"].as_bytes(), "Ada Jürgens".as_bytes());
        assert_eq!(headers["x-key-scopes"], "read,work");

        let (_, _, list) = send(&app, Method::GET, "/keys", ADA, None).await;
        assert!(list[0]["lastUsedAt"].is_string(), "{list}");

        assert_eq!(verify(&app, "fk_unknown").await.0, StatusCode::UNAUTHORIZED);
        let (status, _) = verify(&app, &secret.replace("fk_", "xx_")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[sqlx::test(migrations = false)]
    async fn scopes_and_expiry_are_checked(_: PgPoolOptions, options: PgConnectOptions) {
        let (app, pool) = app(options).await;
        let (status, json) = create(&app, BOB, json!({"name": "x", "scopes": ["admin"]})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
        let (status, json) = create(&app, BOB, json!({"name": "x", "scopes": ["all"]})).await;
        assert_eq!(json["error"], "invalid_scope");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (_, json) = create(&app, BOB, json!({"name": "  "})).await;
        assert_eq!(json["error"], "invalid_name");
        let (_, json) = create(&app, BOB, json!({"name": "x", "expiresOn": "2020-01-01"})).await;
        assert_eq!(json["error"], "invalid_expiry");
        let (_, json) = create(&app, BOB, json!({"name": "x", "expiresOn": "morgen"})).await;
        assert_eq!(json["error"], "invalid_expiry");

        let (status, json) = create(&app, ADA, json!({"name": "admin", "scopes": ["admin"]})).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(json["key"]["scopes"], json!(["read", "admin"]));

        let today = db::today(&pool).await.unwrap().to_string();
        let (status, json) = create(&app, BOB, json!({"name": "heute", "expiresOn": today})).await;
        assert_eq!(status, StatusCode::CREATED, "{json}");
        assert_eq!(json["key"]["expiresOn"], today.as_str());
        let secret = json["secret"].as_str().unwrap();
        assert_eq!(
            verify(&app, secret).await.0,
            StatusCode::NO_CONTENT,
            "valid through its last day"
        );

        sqlx::query("UPDATE api_keys SET expires_on = current_date - 1")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(verify(&app, secret).await.0, StatusCode::UNAUTHORIZED);
    }

    #[sqlx::test(migrations = false)]
    async fn owners_rename_and_admins_revoke(_: PgPoolOptions, options: PgConnectOptions) {
        let (app, _) = app(options).await;
        let (_, json) = create(&app, BOB, json!({"name": "Bobs Skript"})).await;
        let id = json["key"]["id"].as_str().unwrap().to_owned();
        let secret = json["secret"].as_str().unwrap().to_owned();
        let uri = format!("/keys/{id}");

        let (status, _, _) = send(
            &app,
            Method::PATCH,
            &uri,
            ADA,
            Some(json!({"name": "fremd"})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "only the owner renames");
        let (status, _, json) = send(
            &app,
            Method::PATCH,
            &uri,
            BOB,
            Some(json!({"name": "Bericht"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["name"], "Bericht");

        let (status, _, json) = send(&app, Method::GET, "/keys?all=true", BOB, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
        let (_, _, all) = send(&app, Method::GET, "/keys?all=true", ADA, None).await;
        assert_eq!(all[0]["owner"]["id"], "bob");
        let (_, _, own) = send(&app, Method::GET, "/keys", ADA, None).await;
        assert_eq!(own, json!([]));

        let carol = &[("x-user-id", "carol")];
        let (status, _, _) = send(&app, Method::DELETE, &uri, carol, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = send(&app, Method::DELETE, &uri, ADA, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(verify(&app, &secret).await.0, StatusCode::UNAUTHORIZED);
    }

    #[sqlx::test(migrations = false)]
    async fn a_key_never_manages_keys(_: PgPoolOptions, options: PgConnectOptions) {
        let (app, _) = app(options).await;
        let with_key = &[
            ("x-user-id", "ada"),
            ("x-user-admin", "true"),
            ("x-key-scopes", "read,admin"),
        ];
        let (status, _, json) = send(&app, Method::GET, "/keys", with_key, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(json["error"], "key_not_allowed");
        let (status, _) = create(&app, with_key, json!({"name": "neu"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
