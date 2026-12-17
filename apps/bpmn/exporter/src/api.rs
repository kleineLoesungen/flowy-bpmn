//! HTTP API of the exporter (ADR 25): admins set up targets and see how the
//! export goes. Nothing here is for anyone else.

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use flowy_runtime::{ApiError, Identity, Scope};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::db::{self, TargetRow};
use crate::doc::Shown;
use crate::sources::Sources;
use crate::targets::notion;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub sources: Sources,
    /// Wakes the worker, e.g. for a new target or "Alles neu".
    pub wake: Arc<Notify>,
}

pub fn router(state: AppState) -> Router {
    let routes = Router::new()
        .route("/targets", get(list_targets).post(create_target))
        .route(
            "/targets/{id}",
            get(get_target).patch(update_target).delete(delete_target),
        )
        .route("/targets/{id}/refresh", post(refresh_target))
        .route("/targets/{id}/flows", get(target_flows))
        .route("/missing-diagrams", get(missing_diagrams));
    flowy_runtime::scope::guard_keys(routes, write_scope).with_state(state)
}

/// Setting up exports is admin work, also with an API key (ADR 24).
fn write_scope(method: &Method, path: &str) -> Option<Scope> {
    match (method.as_str(), path) {
        ("POST", "/targets" | "/targets/{id}/refresh") | ("PATCH" | "DELETE", "/targets/{id}") => {
            Some(Scope::Admin)
        }
        _ => None,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetView {
    id: Uuid,
    kind: String,
    name: String,
    enabled: bool,
    settings: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    last_run_at: Option<OffsetDateTime>,
    last_error: Option<String>,
    /// Whether "Alles neu" is still waiting for the next round.
    refresh: bool,
    exported: i64,
    failed: i64,
}

impl From<TargetRow> for TargetView {
    fn from(row: TargetRow) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            name: row.name,
            enabled: row.enabled,
            settings: row.settings.0,
            created_at: row.created_at,
            last_run_at: row.last_run_at,
            last_error: row.last_error,
            refresh: row.refresh,
            exported: row.exported,
            failed: row.failed,
        }
    }
}

async fn list_targets(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<TargetView>>, ApiError> {
    require_admin(&caller)?;
    let rows = db::list_targets(&state.pool).await?;
    Ok(Json(rows.into_iter().map(TargetView::from).collect()))
}

async fn get_target(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
) -> Result<Json<TargetView>, ApiError> {
    require_admin(&caller)?;
    Ok(Json(find(&state, id).await?.into()))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTarget {
    kind: String,
    name: String,
    settings: serde_json::Value,
}

async fn create_target(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewTarget>, JsonRejection>,
) -> Result<(StatusCode, Json<TargetView>), ApiError> {
    require_admin(&caller)?;
    let Json(request) = body.map_err(|rejection| invalid_body(&rejection))?;
    let name = valid_name(&request.name)?;
    let settings = valid_settings(&request.kind, request.settings)?;
    let id = Uuid::new_v4();
    db::insert_target(
        &state.pool,
        id,
        &request.kind,
        name,
        &settings,
        &caller.user_id,
    )
    .await?;
    tracing::info!(target = %id, kind = request.kind, by = caller.user_id, "export target created");
    state.wake.notify_one();
    Ok((StatusCode::CREATED, Json(find(&state, id).await?.into())))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetChange {
    name: Option<String>,
    enabled: Option<bool>,
    /// New settings start over in a new place; what was exported stays in
    /// the old one. A new database name only renames the database (issue #156).
    settings: Option<serde_json::Value>,
}

async fn update_target(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
    body: Result<Json<TargetChange>, JsonRejection>,
) -> Result<Json<TargetView>, ApiError> {
    require_admin(&caller)?;
    let Json(change) = body.map_err(|rejection| invalid_body(&rejection))?;
    let target = find(&state, id).await?;
    let name = match &change.name {
        Some(name) => valid_name(name)?.to_owned(),
        None => target.name.clone(),
    };
    let settings = change
        .settings
        .map(|settings| valid_settings(&target.kind, settings))
        .transpose()?
        .filter(|settings| *settings != target.settings.0);
    let enabled = change.enabled.unwrap_or(target.enabled);
    let change = match settings {
        Some(settings) if same_place(&target.kind, &target.settings.0, &settings) => {
            db::SettingsChange::SamePlace(settings)
        }
        Some(settings) => db::SettingsChange::NewPlace(settings),
        None => db::SettingsChange::None,
    };
    db::update_target(&state.pool, id, &name, enabled, &change).await?;
    state.wake.notify_one();
    Ok(Json(find(&state, id).await?.into()))
}

/// Stops exporting there; what was exported stays in the target.
async fn delete_target(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_admin(&caller)?;
    find(&state, id).await?;
    db::delete_target(&state.pool, id).await?;
    tracing::info!(target = %id, by = caller.user_id, "export target removed");
    Ok(StatusCode::NO_CONTENT)
}

/// "Alles neu": every flow is written again, at once.
async fn refresh_target(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<TargetView>), ApiError> {
    require_admin(&caller)?;
    find(&state, id).await?;
    db::request_refresh(&state.pool, id).await?;
    state.wake.notify_one();
    Ok((StatusCode::ACCEPTED, Json(find(&state, id).await?.into())))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FlowStatus {
    process_id: Uuid,
    /// `full` or `name`; missing while it never succeeded.
    shown: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    exported_at: Option<OffsetDateTime>,
    error: Option<String>,
}

async fn target_flows(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<FlowStatus>>, ApiError> {
    require_admin(&caller)?;
    find(&state, id).await?;
    let rows = db::list_exported(&state.pool, id).await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| FlowStatus {
                process_id: row.process_id,
                shown: row.remote_id.and(row.shown),
                exported_at: row.exported_at,
                error: row.error,
            })
            .collect(),
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MissingDiagram {
    process_id: Uuid,
    name: String,
    version: i32,
}

/// Newest versions of exported flows without a diagram, e.g. deployed before
/// diagrams were kept or through the API; the editor draws them (ADR 25).
async fn missing_diagrams(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<MissingDiagram>>, ApiError> {
    require_admin(&caller)?;
    let flows =
        state.sources.flows().await.map_err(|error| {
            ApiError::new(StatusCode::BAD_GATEWAY, "store_unavailable", error.0)
        })?;
    Ok(Json(
        flows
            .into_iter()
            .filter(|flow| Shown::of(&flow.visibility) == Some(Shown::Full))
            .filter_map(|flow| {
                let version = flow.latest_version.filter(|version| !version.has_diagram)?;
                Some(MissingDiagram {
                    process_id: flow.id,
                    name: flow.name,
                    version: version.number,
                })
            })
            .collect(),
    ))
}

async fn find(state: &AppState, id: Uuid) -> Result<TargetRow, ApiError> {
    db::find_target(&state.pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found("target_not_found", "There is no such export target."))
}

fn require_admin(caller: &Identity) -> Result<(), ApiError> {
    if caller.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden("Only admins set up exports."))
    }
}

fn valid_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.contains(char::is_control) {
        return Err(ApiError::unprocessable(
            "invalid_name",
            "A target needs a name of 1 to 100 characters.",
        ));
    }
    Ok(name)
}

/// The settings of a target of `kind`, checked; never a secret, only the key
/// of one in the credentials catalog.
fn valid_settings(kind: &str, settings: serde_json::Value) -> Result<serde_json::Value, ApiError> {
    match kind {
        "notion" => {
            let mut settings: notion::Settings =
                serde_json::from_value(settings).map_err(|error| {
                    ApiError::unprocessable(
                        "invalid_settings",
                        format!("Notion needs credentialKey and parentPage: {error}"),
                    )
                })?;
            let key_ok = credential_key(&settings.credential_key);
            if !key_ok {
                return Err(ApiError::unprocessable(
                    "invalid_settings",
                    "credentialKey must be the key of a credential in the catalog.",
                ));
            }
            let page = notion::page_id(&settings.parent_page).ok_or_else(|| {
                ApiError::unprocessable(
                    "invalid_settings",
                    "parentPage must be a Notion page link or its id.",
                )
            })?;
            settings.parent_page = page;
            settings.database_name = valid_database_name(settings.database_name)?;
            Ok(serde_json::to_value(settings).unwrap_or_default())
        }
        _ => Err(ApiError::unprocessable(
            "invalid_kind",
            format!("There is no target of kind {kind:?}; there is notion."),
        )),
    }
}

/// Whether checked settings of `kind` still write where `before` did.
fn same_place(kind: &str, before: &serde_json::Value, after: &serde_json::Value) -> bool {
    match kind {
        "notion" => {
            let read = |settings: &serde_json::Value| {
                serde_json::from_value::<notion::Settings>(settings.clone()).ok()
            };
            read(before)
                .zip(read(after))
                .is_some_and(|(before, after)| before.same_place(&after))
        }
        _ => false,
    }
}

/// A database name of up to 100 characters; empty means flowy's own (issue #156).
fn valid_database_name(name: Option<String>) -> Result<Option<String>, ApiError> {
    let name = name
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty());
    if name.as_ref().is_some_and(|name| name.chars().count() > 100) {
        return Err(ApiError::unprocessable(
            "invalid_settings",
            "databaseName may have at most 100 characters.",
        ));
    }
    Ok(name)
}

/// The form of a key in the Store's credentials catalog: `^[a-z0-9][a-z0-9-]{0,62}$`.
fn credential_key(key: &str) -> bool {
    let simple = |character: char| character.is_ascii_lowercase() || character.is_ascii_digit();
    key.len() <= 63
        && key.starts_with(simple)
        && key
            .chars()
            .all(|character| simple(character) || character == '-')
}

fn invalid_body(rejection: &JsonRejection) -> ApiError {
    ApiError::bad_request("invalid_body", rejection.body_text())
}

#[cfg(test)]
mod tests {
    use super::credential_key;

    #[test]
    fn credential_keys_have_the_form_of_the_catalog() {
        assert!(
            credential_key("notion")
                && credential_key("notion-2")
                && credential_key(&"a".repeat(63))
        );
        for wrong in [
            "",
            "-notion",
            "Notion",
            "mein token",
            "nötion",
            &"a".repeat(64),
        ] {
            assert!(!credential_key(wrong), "{wrong:?}");
        }
    }
}
