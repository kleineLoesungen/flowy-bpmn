//! HTTP API of the Store, described in `openapi.yaml`.

use axum::extract::rejection::{JsonRejection, StringRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use flowy_bpmn_model::Problem;
use flowy_runtime::{ApiError, Identity};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::access::Access;
use crate::db::{self, ProcessRow, VersionRow, VersionSummaryRow};
use crate::deploy;

/// Largest accepted BPMN document; models with diagram data stay far below.
const MAX_XML_BYTES: usize = 2 * 1024 * 1024;
/// Longest accepted process name, in characters.
const MAX_NAME_CHARS: usize = 200;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub access: Access,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/processes", get(list_processes).post(create_process))
        .route("/processes/{id}", get(get_process))
        .route("/processes/{id}/draft", get(get_draft).put(save_draft))
        .route(
            "/processes/{id}/versions",
            get(list_versions).post(deploy_draft),
        )
        .route("/processes/{id}/versions/{number}", get(get_version))
        .route("/validate", post(validate))
        .route("/me", get(me))
        .layer(DefaultBodyLimit::max(MAX_XML_BYTES))
        .with_state(state)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Process {
    id: Uuid,
    name: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    created_by: String,
    /// Number of the newest deployed version, `None` before the first deploy.
    latest_version: Option<i32>,
    #[serde(with = "time::serde::rfc3339::option")]
    draft_updated_at: Option<OffsetDateTime>,
    draft_updated_by: Option<String>,
}

impl From<ProcessRow> for Process {
    fn from(row: ProcessRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            created_at: row.created_at,
            created_by: row.created_by,
            latest_version: row.latest_version,
            draft_updated_at: row.draft_updated_at,
            draft_updated_by: row.draft_updated_by,
        }
    }
}

#[derive(Debug, Deserialize)]
struct NewProcess {
    name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionSummary {
    number: i32,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    created_by: String,
}

impl From<VersionSummaryRow> for VersionSummary {
    fn from(row: VersionSummaryRow) -> Self {
        Self {
            number: row.number,
            created_at: row.created_at,
            created_by: row.created_by,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    process_id: Uuid,
    number: i32,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    created_by: String,
    xml: String,
}

impl From<VersionRow> for Version {
    fn from(row: VersionRow) -> Self {
        Self {
            process_id: row.process_id,
            number: row.number,
            created_at: row.created_at,
            created_by: row.created_by,
            xml: row.xml,
        }
    }
}

/// The caller and what they may do, so a client can show the right actions.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Me {
    user_id: String,
    email: Option<String>,
    is_admin: bool,
}

#[derive(Debug, Serialize)]
struct Validation {
    valid: bool,
    problems: Vec<Problem>,
}

async fn me(State(state): State<AppState>, caller: Identity) -> Json<Me> {
    Json(Me {
        is_admin: state.access.is_admin(&caller),
        user_id: caller.user_id,
        email: caller.email,
    })
}

async fn list_processes(
    State(state): State<AppState>,
    _caller: Identity,
) -> Result<Json<Vec<Process>>, ApiError> {
    let rows = db::list_processes(&state.pool).await?;
    Ok(Json(rows.into_iter().map(Process::from).collect()))
}

async fn create_process(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewProcess>, JsonRejection>,
) -> Result<(StatusCode, Json<Process>), ApiError> {
    state.access.require_admin(&caller)?;
    let Json(new) =
        body.map_err(|rejection| invalid_body(rejection.status(), &rejection.body_text()))?;
    let name = new.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(ApiError::unprocessable(
            "invalid_name",
            format!("The name must have 1 to {MAX_NAME_CHARS} characters."),
        ));
    }
    let row = db::insert_process(&state.pool, Uuid::new_v4(), name, &caller.user_id).await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

async fn get_process(
    State(state): State<AppState>,
    _caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<Process>, ApiError> {
    let id = process_id(&id)?;
    db::find_process(&state.pool, id)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(process_not_found)
}

async fn get_draft(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    state.access.require_admin(&caller)?;
    let id = process_id(&id)?;
    match db::find_draft(&state.pool, id).await? {
        None => Err(process_not_found()),
        Some(None) => Err(ApiError::not_found(
            "draft_missing",
            "The process has no draft yet.",
        )),
        Some(Some(xml)) => Ok(([(header::CONTENT_TYPE, "application/xml")], xml).into_response()),
    }
}

async fn save_draft(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<String, StringRejection>,
) -> Result<StatusCode, ApiError> {
    state.access.require_admin(&caller)?;
    let id = process_id(&id)?;
    let xml = body.map_err(|rejection| invalid_body(rejection.status(), &rejection.body_text()))?;
    if xml.trim().is_empty() {
        return Err(ApiError::unprocessable(
            "empty_draft",
            "The draft must contain BPMN XML.",
        ));
    }
    if db::save_draft(&state.pool, id, &xml, &caller.user_id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(process_not_found())
    }
}

/// Checks BPMN XML without storing it, so the editor can show problems early.
async fn validate(
    _caller: Identity,
    body: Result<String, StringRejection>,
) -> Result<Json<Validation>, ApiError> {
    let xml = body.map_err(|rejection| invalid_body(rejection.status(), &rejection.body_text()))?;
    let problems = flowy_bpmn_model::parse(&xml).err().unwrap_or_default();
    Ok(Json(Validation {
        valid: problems.is_empty(),
        problems,
    }))
}

async fn deploy_draft(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<VersionSummary>), ApiError> {
    state.access.require_admin(&caller)?;
    let id = process_id(&id)?;
    let version = deploy::deploy(&state.pool, id, &caller.user_id).await?;
    Ok((
        StatusCode::CREATED,
        Json(VersionSummary {
            number: version.number,
            created_at: version.created_at,
            created_by: version.created_by,
        }),
    ))
}

async fn list_versions(
    State(state): State<AppState>,
    _caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<Vec<VersionSummary>>, ApiError> {
    let id = process_id(&id)?;
    if db::find_process(&state.pool, id).await?.is_none() {
        return Err(process_not_found());
    }
    let rows = db::list_versions(&state.pool, id).await?;
    Ok(Json(rows.into_iter().map(VersionSummary::from).collect()))
}

async fn get_version(
    State(state): State<AppState>,
    _caller: Identity,
    Path((id, number)): Path<(String, String)>,
) -> Result<Json<Version>, ApiError> {
    let id = process_id(&id)?;
    let number: i32 = number.parse().map_err(|_| version_not_found())?;
    db::find_version(&state.pool, id, number)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(version_not_found)
}

/// Parses a process id; an id that cannot exist is simply not found.
fn process_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| process_not_found())
}

pub fn process_not_found() -> ApiError {
    ApiError::not_found("process_not_found", "There is no process with this id.")
}

fn version_not_found() -> ApiError {
    ApiError::not_found(
        "version_not_found",
        "The process has no version with this number.",
    )
}

fn invalid_body(status: StatusCode, reason: &str) -> ApiError {
    ApiError::new(status, "invalid_body", reason)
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

    const APPROVAL: &str = include_str!("../../model/tests/fixtures/approval.bpmn");
    const ADMIN: &[(&str, &str)] = &[("x-user-id", "ada"), ("x-user-groups", "admins,staff")];
    const USER: &[(&str, &str)] = &[("x-user-id", "bob"), ("x-user-groups", "staff")];
    const NOBODY: &[(&str, &str)] = &[];

    async fn app(options: PgConnectOptions) -> Router {
        let pool = flowy_runtime::postgres::connect_with(options, "store", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        router(AppState {
            pool,
            access: Access::new("admins".to_owned()),
        })
    }

    /// Sends a request and returns status and body (JSON if possible, else a string).
    async fn send(
        app: &Router,
        method: Method,
        uri: &str,
        caller: &[(&str, &str)],
        body: Option<String>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in caller {
            request = request.header(*name, *value);
        }
        if body.as_deref().is_some_and(|text| text.starts_with('{')) {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let request = request
            .body(body.map_or_else(Body::empty, Body::from))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    async fn create(app: &Router, name: &str) -> String {
        let (status, body) = send(
            app,
            Method::POST,
            "/processes",
            ADMIN,
            Some(json!({ "name": name }).to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        body["id"].as_str().unwrap().to_owned()
    }

    #[sqlx::test(migrations = false)]
    async fn rejects_requests_without_identity(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let (status, body) = send(&app, Method::GET, "/processes", NOBODY, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "unauthenticated");
    }

    #[sqlx::test(migrations = false)]
    async fn only_admins_create_processes_and_see_drafts(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let body = Some(json!({ "name": "Holiday" }).to_string());
        let (status, _) = send(&app, Method::POST, "/processes", USER, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let id = create(&app, "Holiday").await;
        let draft = format!("/processes/{id}/draft");
        let (status, _) = send(&app, Method::PUT, &draft, USER, Some(APPROVAL.into())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(&app, Method::GET, &draft, USER, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = false)]
    async fn every_user_can_read_processes(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "  Holiday request ").await;

        let (status, list) = send(&app, Method::GET, "/processes", USER, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list[0]["id"], id.as_str());
        assert_eq!(list[0]["name"], "Holiday request");
        assert_eq!(list[0]["createdBy"], "ada");
        assert_eq!(list[0]["latestVersion"], Value::Null);
    }

    #[sqlx::test(migrations = false)]
    async fn me_tells_whether_the_caller_is_admin(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let (status, admin) = send(&app, Method::GET, "/me", ADMIN, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(admin["userId"], "ada");
        assert_eq!(admin["isAdmin"], true);
        let (_, user) = send(&app, Method::GET, "/me", USER, None).await;
        assert_eq!(user["isAdmin"], false);
    }

    #[sqlx::test(migrations = false)]
    async fn rejects_blank_names(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let body = Some(json!({ "name": "   " }).to_string());
        let (status, body) = send(&app, Method::POST, "/processes", ADMIN, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"], "invalid_name");
    }

    #[sqlx::test(migrations = false)]
    async fn unknown_processes_are_not_found(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let unknown = format!("/processes/{}", Uuid::new_v4());
        let (status, body) = send(&app, Method::GET, &unknown, USER, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"], "process_not_found");
        let (status, _) = send(&app, Method::GET, "/processes/not-a-uuid", USER, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn deploying_needs_a_draft(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let (status, body) = send(
            &app,
            Method::POST,
            &format!("/processes/{id}/versions"),
            ADMIN,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "draft_missing");
    }

    #[sqlx::test(migrations = false)]
    async fn deploying_an_invalid_draft_lists_its_problems(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let invalid = APPROVAL.replace(
            r#"<bpmn:userTask id="Payroll" name="Inform payroll" />"#,
            r#"<bpmn:serviceTask id="Payroll" name="Inform payroll" />"#,
        );
        let (status, _) = send(
            &app,
            Method::PUT,
            &format!("/processes/{id}/draft"),
            ADMIN,
            Some(invalid),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let (status, body) = send(
            &app,
            Method::POST,
            &format!("/processes/{id}/versions"),
            ADMIN,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"], "invalid_bpmn");
        assert_eq!(body["details"][0]["code"], "unsupported_element");
        assert_eq!(body["details"][0]["elementId"], "Payroll");
    }

    #[sqlx::test(migrations = false)]
    async fn deploys_numbered_immutable_versions(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let draft = format!("/processes/{id}/draft");
        let versions = format!("/processes/{id}/versions");

        send(&app, Method::PUT, &draft, ADMIN, Some(APPROVAL.into())).await;
        let (status, first) = send(&app, Method::POST, &versions, ADMIN, None).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(first["number"], 1);

        let (status, body) = send(&app, Method::POST, &versions, ADMIN, None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "draft_unchanged");

        let changed = APPROVAL.replace("Fill in request", "Fill in the request");
        send(&app, Method::PUT, &draft, ADMIN, Some(changed.clone())).await;
        let (status, second) = send(&app, Method::POST, &versions, ADMIN, None).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(second["number"], 2);

        let (_, version_one) = send(&app, Method::GET, &format!("{versions}/1"), USER, None).await;
        assert_eq!(version_one["xml"], APPROVAL);
        let (_, list) = send(&app, Method::GET, &versions, USER, None).await;
        assert_eq!(list.as_array().unwrap().len(), 2);
        let (_, process) = send(&app, Method::GET, &format!("/processes/{id}"), USER, None).await;
        assert_eq!(process["latestVersion"], 2);
        let (status, saved) = send(&app, Method::GET, &draft, ADMIN, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved, Value::String(changed));
    }

    #[sqlx::test(migrations = false)]
    async fn database_refuses_to_change_versions(pool: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options.clone()).await;
        let id = create(&app, "Holiday").await;
        send(
            &app,
            Method::PUT,
            &format!("/processes/{id}/draft"),
            ADMIN,
            Some(APPROVAL.into()),
        )
        .await;
        send(
            &app,
            Method::POST,
            &format!("/processes/{id}/versions"),
            ADMIN,
            None,
        )
        .await;

        let pool = pool
            .connect_with(options.options([("search_path", "store")]))
            .await
            .unwrap();
        let result = sqlx::query("UPDATE versions SET xml = 'changed'")
            .execute(&pool)
            .await;
        let error = result.expect_err("versions must be immutable").to_string();
        assert!(error.contains("deployed versions are immutable"), "{error}");
    }

    #[sqlx::test(migrations = false)]
    async fn validate_reports_problems_without_storing(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let (status, body) =
            send(&app, Method::POST, "/validate", USER, Some(APPROVAL.into())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["valid"], true);

        let (_, body) = send(&app, Method::POST, "/validate", USER, Some("<x/>".into())).await;
        assert_eq!(body["valid"], false);
        assert_eq!(body["problems"][0]["code"], "not_bpmn");
    }
}
