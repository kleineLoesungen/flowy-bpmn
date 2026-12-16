//! HTTP API of the Store, described in `openapi.yaml`.

use std::collections::{BTreeMap, HashMap};

use axum::extract::rejection::{JsonRejection, StringRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use flowy_bpmn_model::Problem;
use flowy_bpmn_model::durations::Throughput;
use flowy_bpmn_model::fields::{self, DataField};
use flowy_runtime::{ApiError, Identity, Scope};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::access::{
    Sight, Visibility, can_edit, has_own_role, require_edit, require_may_own,
    sees_without_instances, sight,
};
use crate::check::Known;
use crate::db::{self, Catalog, ElementRow, ProcessRow, Removal, VersionRow, VersionSummaryRow};
use crate::deploy;
use crate::involvement::{Involvement, RunTimes};
use crate::roles::RoleCatalog;

/// Largest accepted BPMN document; models with diagram data stay far below.
const MAX_XML_BYTES: usize = 2 * 1024 * 1024;
/// Longest accepted process or element name, in characters.
const MAX_NAME_CHARS: usize = 200;
/// Longest accepted element description, in characters.
const MAX_DESCRIPTION_CHARS: usize = 2000;
/// Longest accepted element key, in characters.
const MAX_KEY_CHARS: usize = 63;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub roles: RoleCatalog,
    /// Who takes part in which process through instances (engine, ADR 14).
    pub involvement: Involvement,
}

pub fn router(state: AppState) -> Router {
    let routes = Router::new()
        .route("/processes", get(list_processes).post(create_process))
        .route(
            "/processes/{id}",
            get(get_process)
                .patch(update_process)
                .delete(remove_process),
        )
        .route(
            "/processes/{id}/draft",
            get(get_draft).put(save_draft).delete(discard_draft),
        )
        .route(
            "/processes/{id}/versions",
            get(list_versions).post(deploy_draft),
        )
        .route("/processes/{id}/versions/{number}", get(get_version))
        .route("/processes/{id}/run-times", get(get_run_times))
        .route(
            "/settings/working-hours",
            get(crate::working_hours::get).put(crate::working_hours::put),
        )
        .route(
            "/processes/{id}/versions/{number}/diagram",
            get(get_diagram).put(put_diagram),
        )
        .route("/validate", post(validate))
        .route("/conflicts", get(list_conflicts))
        .route("/elements", get(list_elements).post(create_element))
        .route(
            "/elements/{key}",
            patch(update_element).delete(delete_element),
        )
        .route("/elements/{key}/restore", post(restore_element))
        .route(
            "/credentials",
            get(list_credentials).post(create_credential),
        )
        .route(
            "/credentials/{key}",
            patch(update_credential).delete(delete_credential),
        )
        .route("/tags", get(list_tags).post(create_tag))
        .route("/tags/{key}", patch(rename_tag).delete(delete_tag))
        .route("/tags/{key}/restore", post(restore_tag))
        .route(
            "/data-fields",
            get(list_data_fields).post(create_data_field),
        )
        .route(
            "/data-fields/{key}",
            patch(update_data_field).delete(delete_data_field),
        )
        .route("/data-fields/{key}/restore", post(restore_data_field))
        .merge(internal_routes());
    flowy_runtime::scope::guard_keys(routes, write_scope)
        .layer(DefaultBodyLimit::max(MAX_XML_BYTES))
        .with_state(state)
}

/// Routes for the other services; the gateway never routes `/internal/*`.
fn internal_routes() -> Router<AppState> {
    Router::new()
        .route("/internal/processes/{id}/deployment", get(deployment))
        .route("/internal/export/flows", get(export_flows))
        .route(
            "/internal/processes/{id}/versions/{number}/diagram",
            get(internal_diagram),
        )
        .route("/internal/credentials/{key}", get(credential_value))
        .route("/internal/roles/{key}/usage", get(role_usage))
}

/// What an API key needs for each write route (ADR 24): checking a document
/// only reads, everything else changes flows or catalogs.
fn write_scope(method: &Method, path: &str) -> Option<Scope> {
    match (method.as_str(), path) {
        ("POST", "/validate") => Some(Scope::Read),
        (
            "POST",
            "/processes"
            | "/processes/{id}/versions"
            | "/elements"
            | "/elements/{key}/restore"
            | "/credentials"
            | "/tags"
            | "/tags/{key}/restore"
            | "/data-fields"
            | "/data-fields/{key}/restore",
        )
        | (
            "PATCH" | "DELETE",
            "/processes/{id}" | "/elements/{key}" | "/credentials/{key}" | "/tags/{key}"
            | "/data-fields/{key}",
        )
        | ("PUT" | "DELETE", "/processes/{id}/draft")
        | ("PUT", "/processes/{id}/versions/{number}/diagram") => Some(Scope::Model),
        ("PUT", "/settings/working-hours") => Some(Scope::Admin),
        _ => None,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Process {
    id: Uuid,
    /// Formed from the name once, never changed; the id of the BPMN process
    /// and what call tasks name (issue #98). Shown with the title, so a locked
    /// flow can be called.
    key: String,
    name: String,
    /// Key of the owning role; `None` for processes from before roles (admins only).
    owner_role: Option<String>,
    /// Whether the caller may change this process.
    can_edit: bool,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    created_by: String,
    /// Number of the newest deployed version, `None` before the first deploy.
    latest_version: Option<i32>,
    #[serde(with = "time::serde::rfc3339::option")]
    draft_updated_at: Option<OffsetDateTime>,
    draft_updated_by: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    archived_at: Option<OffsetDateTime>,
    /// Who sees it (ADR 14, issue #73).
    visibility: Visibility,
    /// Only the title is shown: a locked process the caller does not take part in.
    title_only: bool,
    /// Keys of the roles of the lanes: of the draft for those who may edit, else of the latest version.
    roles: Vec<String>,
    /// Keys of the catalog elements of the tasks, from the same source as `roles`.
    elements: Vec<String>,
    /// Keys of its tags (issue #60).
    tags: Vec<String>,
    /// A few sentences about the flow, empty if none (issue #83).
    description: String,
    /// Keys of the data fields its latest version uses. Call tasks hand over
    /// only these (issue #84), so a locked flow shows them along with its title.
    data_fields: Vec<String>,
    /// How long its latest version takes at most in working days (ADR 22);
    /// call tasks to it take as long, so it shows along with a title.
    #[serde(skip_serializing_if = "Option::is_none")]
    throughput: Option<Throughput>,
    /// Key of the role whose members may start the latest version, `everyone`
    /// for anyone (issue #143); missing before the first deploy and for a
    /// title only. The engine still checks it on start.
    #[serde(skip_serializing_if = "Option::is_none")]
    start_role: Option<String>,
    /// Only documented: nobody starts it, and no flow calls it (issue #153).
    documentation_only: bool,
}

impl Process {
    fn for_caller(row: ProcessRow, caller: &Identity) -> Self {
        let can_edit = can_edit(caller, &row);
        let visibility = row.visibility();
        // Only editors see the draft (ADR 9), so only they see what it refers to.
        let (roles, elements) = if can_edit {
            (row.draft_roles, row.draft_elements)
        } else {
            (row.version_roles, row.version_elements)
        };
        Self {
            can_edit,
            roles,
            elements,
            tags: row.tags,
            description: row.description,
            data_fields: row.version_data_fields,
            throughput: row.version_throughput.map(|json| json.0),
            start_role: row.version_start_role,
            documentation_only: row.documentation_only,
            id: row.id,
            key: row.key,
            name: row.name,
            owner_role: row.owner_role,
            created_at: row.created_at,
            created_by: row.created_by,
            latest_version: row.latest_version,
            draft_updated_at: row.draft_updated_at,
            draft_updated_by: row.draft_updated_by,
            archived_at: row.archived_at,
            visibility,
            title_only: false,
        }
    }

    /// A locked process for someone who does not take part: its title, and
    /// whether it can be called, nothing about its content (issue #73).
    fn title_only(row: ProcessRow) -> Self {
        Self {
            can_edit: false,
            roles: Vec::new(),
            elements: Vec::new(),
            tags: Vec::new(),
            description: String::new(),
            data_fields: row.version_data_fields,
            throughput: row.version_throughput.map(|json| json.0),
            start_role: None,
            documentation_only: row.documentation_only,
            id: row.id,
            key: row.key,
            name: row.name,
            owner_role: None,
            created_at: row.created_at,
            created_by: String::new(),
            latest_version: row.latest_version,
            draft_updated_at: None,
            draft_updated_by: None,
            archived_at: row.archived_at,
            visibility: Visibility::Locked,
            title_only: true,
        }
    }

    fn seen_by(row: ProcessRow, caller: &Identity, sight: Sight) -> Self {
        if sight == Sight::Title {
            Self::title_only(row)
        } else {
            Self::for_caller(row, caller)
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewProcess {
    name: String,
    owner_role: Option<String>,
    /// Who sees it from the start (ADR 14, issue #73).
    #[serde(default)]
    visibility: Visibility,
    /// A few sentences about the flow (issue #83).
    #[serde(default)]
    description: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProcessChange {
    name: Option<String>,
    /// A few sentences about the flow; empty removes it (issue #83).
    description: Option<String>,
    owner_role: Option<String>,
    /// Who sees it (ADR 14, issue #73).
    visibility: Option<Visibility>,
    /// Replaces the tags; keys of the tag catalog (issue #60).
    tags: Option<Vec<String>>,
    /// Only documents the flow, or lets it be started again (issue #153).
    documentation_only: Option<bool>,
}

/// A tag of the catalog (issue #60).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Tag {
    key: String,
    name: String,
    /// In the trash since then; hidden from pickers (issue #66).
    #[serde(with = "time::serde::rfc3339::option")]
    deleted_at: Option<OffsetDateTime>,
    /// Processes (not archived) with the tag, also locked ones the caller does not see.
    process_count: i64,
}

impl From<db::TagRow> for Tag {
    fn from(row: db::TagRow) -> Self {
        Self {
            key: row.key,
            name: row.name,
            deleted_at: row.deleted_at,
            process_count: row.process_count,
        }
    }
}

#[derive(Debug, Deserialize)]
struct NewTag {
    key: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct TagChange {
    name: String,
}

/// Most tags a process may have.
const MAX_TAGS: usize = 10;
/// Longest tag name, in characters.
const MAX_TAG_NAME_CHARS: usize = 100;

/// Details of `everyone_in_locked_process`: what is open to everyone.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenToEveryone {
    element_ids: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ValidateQuery {
    /// Check for this visibility: unless public, nothing open to everyone (ADR 14).
    #[serde(default)]
    visibility: Visibility,
    /// The process the draft belongs to; a call task must not start it (ADR 19).
    process: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    archived: bool,
    /// Only processes with a lane of this role.
    role: Option<String>,
    /// Only processes with a task of this catalog element.
    element: Option<String>,
    /// Only processes whose name, or the name of one of their elements,
    /// contains this text, ignoring case.
    q: Option<String>,
    /// Also locked processes the caller sees only the title of, which they may
    /// still call (issue #105); left out otherwise, as they cannot open them.
    #[serde(default)]
    callable: bool,
}

impl ListQuery {
    /// `element_names` maps catalog keys to lowercase names.
    fn matches(&self, process: &Process, element_names: &HashMap<String, String>) -> bool {
        let text = self.q.as_deref().map(|text| text.trim().to_lowercase());
        self.role
            .as_ref()
            .is_none_or(|role| process.roles.contains(role))
            && self
                .element
                .as_ref()
                .is_none_or(|element| process.elements.contains(element))
            && text.is_none_or(|text| {
                process.name.to_lowercase().contains(&text)
                    || process.elements.iter().any(|key| {
                        element_names
                            .get(key)
                            .is_some_and(|name| name.contains(&text))
                    })
            })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Element {
    key: String,
    name: String,
    description: String,
    created_by: String,
    /// In the trash since then; hidden from pickers (issue #66).
    #[serde(with = "time::serde::rfc3339::option")]
    deleted_at: Option<OffsetDateTime>,
    /// Processes (not archived) whose draft or latest version uses the element.
    process_count: i64,
}

impl From<ElementRow> for Element {
    fn from(row: ElementRow) -> Self {
        Self {
            key: row.key,
            name: row.name,
            description: row.description,
            created_by: row.created_by,
            deleted_at: row.deleted_at,
            process_count: row.process_count,
        }
    }
}

#[derive(Debug, Deserialize)]
struct NewElement {
    key: String,
    name: String,
    #[serde(default)]
    description: String,
}

#[derive(Debug, Deserialize)]
struct ElementChange {
    name: Option<String>,
    description: Option<String>,
}

/// A data field of the catalog (ADR 16).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DataFieldView {
    #[serde(flatten)]
    field: DataField,
    created_by: String,
    /// In the trash since then; hidden from pickers (issue #66).
    #[serde(with = "time::serde::rfc3339::option")]
    deleted_at: Option<OffsetDateTime>,
    /// Processes (not archived) whose draft or latest version uses the field.
    process_count: i64,
}

impl From<db::DataFieldRow> for DataFieldView {
    fn from(row: db::DataFieldRow) -> Self {
        Self {
            field: row.definition(),
            created_by: row.created_by,
            deleted_at: row.deleted_at,
            process_count: row.process_count,
        }
    }
}

/// Label and options may change; key and type stay, values and templates rely on them.
#[derive(Debug, Deserialize)]
struct DataFieldChange {
    label: Option<String>,
    options: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum RemovalOutcome {
    Deleted,
    Archived,
}

#[derive(Debug, Serialize)]
struct Removed {
    outcome: RemovalOutcome,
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

#[derive(Debug, Serialize)]
struct Validation {
    valid: bool,
    problems: Vec<Problem>,
    /// Never block a deploy: deleted elements or data fields still in use (issue #66).
    hints: Vec<Problem>,
}

async fn list_processes(
    State(state): State<AppState>,
    caller: Identity,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Process>>, ApiError> {
    let rows = seen(
        &state,
        &caller,
        db::list_processes(&state.pool, query.archived).await?,
    )
    .await?;
    let element_names: HashMap<String, String> = if query.q.is_some() {
        db::list_elements(&state.pool)
            .await?
            .into_iter()
            .map(|element| (element.key, element.name.to_lowercase()))
            .collect()
    } else {
        HashMap::new()
    };
    Ok(Json(
        rows.into_iter()
            .filter(|(_, sight)| query.callable || *sight != Sight::Title)
            .map(|(row, sight)| Process::seen_by(row, &caller, sight))
            .filter(|process| query.matches(process, &element_names))
            .collect(),
    ))
}

async fn create_process(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewProcess>, JsonRejection>,
) -> Result<(StatusCode, Json<Process>), ApiError> {
    require_modeller(&caller)?;
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = valid_name(&new.name)?;
    let description = valid_flow_description(&new.description)?;
    let owner = new.owner_role.as_deref().ok_or_else(|| {
        ApiError::unprocessable("invalid_owner_role", "Every process needs an owner role.")
    })?;
    require_may_own(&caller, owner, &known_roles_for(&state, &caller).await?)?;
    let row = db::insert_process(
        &state.pool,
        Uuid::new_v4(),
        name,
        owner,
        &caller.user_id,
        new.visibility,
    )
    .await?;
    let row = if description.is_empty() {
        row
    } else {
        db::set_description(&state.pool, row.id, description).await?;
        find(&state, &row.id.to_string()).await?
    };
    Ok((StatusCode::CREATED, Json(Process::for_caller(row, &caller))))
}

/// How long a flow's cases and tasks really take (issue #145), for those who see the flow.
async fn get_run_times(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<RunTimes>, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    let hours = crate::working_hours::load(&state.pool).await?;
    let mut run_times = state.involvement.run_times(Some(process.id), hours).await?;
    Ok(Json(run_times.remove(&process.id).unwrap_or_default()))
}

async fn get_process(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<Process>, ApiError> {
    let row = find(&state, &id).await?;
    let (row, sight) = seen(&state, &caller, vec![row])
        .await?
        .pop()
        .ok_or_else(process_not_found)?;
    Ok(Json(Process::seen_by(row, &caller, sight)))
}

/// Renames or describes a process, hands it over to another role, or changes who sees it.
async fn update_process(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<ProcessChange>, JsonRejection>,
) -> Result<Json<Process>, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    let Json(change) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = change.name.as_deref().map(valid_name).transpose()?;
    let description = change
        .description
        .as_deref()
        .map(valid_flow_description)
        .transpose()?;
    if let Some(owner) = change.owner_role.as_deref() {
        require_may_own(&caller, owner, &known_roles_for(&state, &caller).await?)?;
    }
    if let Some(visibility) = change.visibility
        && let Err(open) = db::set_visibility(&state.pool, process.id, visibility).await?
    {
        return Err(ApiError::unprocessable(
            "everyone_in_locked_process",
            "A process that lets everyone start or work cannot be locked or secret.",
        )
        .with_details(&OpenToEveryone { element_ids: open }));
    }
    let tags = match change.tags {
        Some(tags) => Some(valid_tags(&state, tags).await?),
        None => None,
    };
    db::update_process(
        &state.pool,
        process.id,
        name,
        change.owner_role.as_deref(),
        tags.as_deref(),
    )
    .await?;
    if let Some(description) = description {
        db::set_description(&state.pool, process.id, description).await?;
    }
    if let Some(only) = change.documentation_only {
        db::set_documentation_only(&state.pool, process.id, only).await?;
    }
    if name.is_some() || change.documentation_only.is_some() {
        let executable = !change
            .documentation_only
            .unwrap_or(process.documentation_only);
        update_identity(&state, &process, name, executable, &caller).await?;
    }
    let row = find(&state, &id).await?;
    Ok(Json(Process::for_caller(row, &caller)))
}

/// The draft's diagram is named like the flow (issue #110) and says whether
/// it can be started (issue #153); a new name also renames the call tasks of
/// other drafts that carried the old one (issue #119).
async fn update_identity(
    state: &AppState,
    process: &ProcessRow,
    name: Option<&str>,
    executable: bool,
    caller: &Identity,
) -> Result<(), ApiError> {
    let shown = name.unwrap_or(&process.name);
    db::set_draft_identity(&state.pool, process.id, &process.key, shown, executable).await?;
    let Some(name) = name else {
        return Ok(());
    };
    db::rename_calls(
        &state.pool,
        process.id,
        &process.key,
        &process.name,
        name,
        &caller.user_id,
    )
    .await?;
    Ok(())
}

/// Deletes a process that was never deployed; archives a deployed one, so its history stays.
async fn remove_process(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<Removed>, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    let outcome = match db::remove_process(&state.pool, process.id, &caller.user_id).await? {
        Removal::Deleted => RemovalOutcome::Deleted,
        Removal::Archived => RemovalOutcome::Archived,
    };
    Ok(Json(Removed { outcome }))
}

async fn get_draft(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    match db::find_draft(&state.pool, process.id).await? {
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
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    let xml = body.map_err(|rejection| {
        ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
    })?;
    if xml.trim().is_empty() {
        return Err(ApiError::unprocessable(
            "empty_draft",
            "The draft must contain BPMN XML.",
        ));
    }
    // The process id is the flow's key (issue #98), the process and its pool
    // carry the flow's name (issue #110), and `isExecutable` says whether it
    // can be started (issue #153), whatever the document said.
    let executable = !process.documentation_only;
    let xml = flowy_bpmn_model::process_key::with_flow_identity(
        &xml,
        &process.key,
        &process.name,
        executable,
    )
    .unwrap_or(xml);
    let references = flowy_bpmn_model::references(&xml);
    if db::save_draft(&state.pool, process.id, &xml, &caller.user_id, &references).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(process_not_found())
    }
}

/// Throws the draft away: it becomes the latest version again (issue #83).
async fn discard_draft(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    if db::discard_draft(&state.pool, process.id, &caller.user_id).await? {
        // Versions from before process keys have another process id (issue #98).
        let executable = !process.documentation_only;
        db::set_draft_identity(
            &state.pool,
            process.id,
            &process.key,
            &process.name,
            executable,
        )
        .await?;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::conflict(
            "no_version",
            "There is no version to go back to; the draft stays.",
        ))
    }
}

/// Checks BPMN XML without storing it, so the editor can show problems early.
async fn validate(
    State(state): State<AppState>,
    _caller: Identity,
    Query(query): Query<ValidateQuery>,
    body: Result<String, StringRejection>,
) -> Result<Json<Validation>, ApiError> {
    let xml = body.map_err(|rejection| {
        ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
    })?;
    let roles = state.roles.keys().await?;
    let elements = db::element_keys(&state.pool).await?;
    let data_fields = db::data_field_catalog(&state.pool).await?;
    let credentials = db::credential_keys(&state.pool).await?;
    let callable = db::callable_processes(&state.pool).await?;
    let own = match query.process {
        Some(id) => db::find_process(&state.pool, id).await?,
        None => None,
    };
    let known = Known {
        roles: &roles,
        elements: &elements,
        data_fields: &data_fields,
        credentials: &credentials,
        locked: query.visibility.is_closed(),
        callable: &callable,
        own: own.as_ref().map(|own| (own.id, own.key.as_str())),
    };
    let problems = crate::check::check(&xml, &known).err().unwrap_or_default();
    let hints = crate::check::hints(
        &xml,
        &db::deleted_keys(&state.pool, Catalog::Elements).await?,
        &db::deleted_keys(&state.pool, Catalog::DataFields).await?,
    );
    Ok(Json(Validation {
        valid: problems.is_empty(),
        problems,
        hints,
    }))
}

async fn deploy_draft(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<VersionSummary>), ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    let roles = state.roles.keys().await?;
    let elements = db::element_keys(&state.pool).await?;
    let data_fields = db::data_field_catalog(&state.pool).await?;
    let credentials = db::credential_keys(&state.pool).await?;
    let callable = db::callable_processes(&state.pool).await?;
    // Whether the process is locked is read again under the row lock.
    let known = Known {
        roles: &roles,
        elements: &elements,
        data_fields: &data_fields,
        credentials: &credentials,
        locked: false,
        callable: &callable,
        own: Some((process.id, &process.key)),
    };
    let version = deploy::deploy(&state.pool, process.id, &caller.user_id, &known).await?;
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
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<Vec<VersionSummary>>, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    let rows = db::list_versions(&state.pool, process.id).await?;
    Ok(Json(rows.into_iter().map(VersionSummary::from).collect()))
}

async fn get_version(
    State(state): State<AppState>,
    caller: Identity,
    Path((id, number)): Path<(String, String)>,
) -> Result<Json<Version>, ApiError> {
    let id = find_for(&state, &caller, &id).await?.id;
    let number: i32 = number.parse().map_err(|_| version_not_found())?;
    db::find_version(&state.pool, id, number)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(version_not_found)
}

/// Stores the diagram of a version as SVG, drawn by the editor right after
/// deploying (ADR 25); whoever may edit the flow, again and again.
async fn put_diagram(
    State(state): State<AppState>,
    caller: Identity,
    Path((id, number)): Path<(String, String)>,
    body: Result<String, StringRejection>,
) -> Result<StatusCode, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    require_edit(&caller, &process)?;
    let number: i32 = number.parse().map_err(|_| version_not_found())?;
    if db::find_version(&state.pool, process.id, number)
        .await?
        .is_none()
    {
        return Err(version_not_found());
    }
    let svg = body.map_err(|rejection| {
        ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
    })?;
    let svg = crate::svg::check(&svg)
        .map_err(|message| ApiError::unprocessable("invalid_svg", message))?;
    db::save_diagram(&state.pool, process.id, number, &svg, &caller.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The diagram of a version, for those who may see the flow. A sandboxing
/// policy keeps it a picture even when opened on its own (ADR 25).
async fn get_diagram(
    State(state): State<AppState>,
    caller: Identity,
    Path((id, number)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let process = find_for(&state, &caller, &id).await?;
    let number: i32 = number.parse().map_err(|_| version_not_found())?;
    let svg = db::find_diagram(&state.pool, process.id, number)
        .await?
        .ok_or_else(|| {
            ApiError::not_found("diagram_not_found", "This version has no diagram yet.")
        })?;
    Ok(svg_response(svg))
}

/// A flow as the exporter sees it (ADR 25); not routed by the gateway.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportFlow {
    id: Uuid,
    key: String,
    name: String,
    visibility: Visibility,
    description: String,
    owner_role: Option<String>,
    tags: Vec<String>,
    latest_version: Option<ExportVersion>,
    /// Only documented, never started (issue #153).
    documentation_only: bool,
    /// Changes whenever anything a flow's documentation shows changes.
    revision: String,
    /// How long its cases and tasks really take (issue #145); not in `revision`.
    #[serde(skip_serializing_if = "Option::is_none")]
    run_times: Option<RunTimes>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportVersion {
    number: i32,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    throughput: Option<Throughput>,
    has_diagram: bool,
}

/// Every flow that is not deleted, for the exporter, which decides by
/// visibility what leaves flowy.
async fn export_flows(State(state): State<AppState>) -> Result<Json<Vec<ExportFlow>>, ApiError> {
    let rows = db::export_rows(&state.pool).await?;
    let hours = crate::working_hours::load(&state.pool).await?;
    let mut run_times = state.involvement.run_times(None, hours).await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| ExportFlow {
                visibility: Visibility::from_db(&row.visibility),
                latest_version: row.version.zip(row.version_at).map(|(number, created_at)| {
                    ExportVersion {
                        number,
                        created_at,
                        throughput: row.throughput.map(|json| json.0),
                        has_diagram: row.has_diagram,
                    }
                }),
                id: row.id,
                key: row.key,
                name: row.name,
                description: row.description,
                owner_role: row.owner_role,
                tags: row.tag_names,
                documentation_only: row.documentation_only,
                revision: row.revision,
                run_times: run_times.remove(&row.id),
            })
            .collect(),
    ))
}

/// The diagram of a version, for the exporter; not routed by the gateway.
async fn internal_diagram(
    State(state): State<AppState>,
    Path((id, number)): Path<(Uuid, i32)>,
) -> Result<Response, ApiError> {
    let svg = db::find_diagram(&state.pool, id, number)
        .await?
        .ok_or_else(|| {
            ApiError::not_found("diagram_not_found", "This version has no diagram yet.")
        })?;
    Ok(svg_response(svg))
}

/// An SVG answer that cannot run anything.
fn svg_response(svg: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "private, no-cache"),
        ],
        svg,
    )
        .into_response()
}

/// Call tasks of deployed flows that start a flow that can no longer be
/// called, for admins (issue #73).
async fn list_conflicts(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<crate::conflicts::Conflict>>, ApiError> {
    if !caller.is_admin {
        return Err(ApiError::forbidden(
            "Only admins see conflicts between flows.",
        ));
    }
    let latest = db::latest_versions(&state.pool).await?;
    let processes = db::list_processes(&state.pool, true).await?;
    Ok(Json(crate::conflicts::conflicts(&latest, &processes)))
}

/// The latest deployed version, for the engine (ADR 12); not routed by the gateway.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Deployment {
    process_id: Uuid,
    /// The flow's key (issue #98).
    key: String,
    name: String,
    owner_role: Option<String>,
    archived: bool,
    /// A secret process cannot be called (issue #73).
    visibility: Visibility,
    version: i32,
    xml: String,
    /// Definitions of the data fields the version uses, as deployed (ADR 16).
    data_fields: Vec<DataField>,
    /// Working days each call task takes: the throughput of the flow it
    /// starts, as it is now; call tasks whose flow has none are missing (ADR 22).
    call_days: BTreeMap<String, f64>,
    /// How long a working day was when the version was deployed, in minutes (issue #151).
    day_minutes: i32,
    /// Only documented: the engine starts no instance of it (issue #153).
    documentation_only: bool,
}

/// The newest version of the flow with this id or key; call tasks name it by
/// either (issue #98).
async fn deployment(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Deployment>, ApiError> {
    let process = if Uuid::parse_str(&id).is_ok() {
        find(&state, &id).await?
    } else {
        db::find_process_by_key(&state.pool, &id)
            .await?
            .ok_or_else(process_not_found)?
    };
    let visibility = process.visibility();
    let mut connection = state.pool.acquire().await?;
    let (version, xml, data_fields) = db::latest_version(&mut connection, process.id)
        .await?
        .ok_or_else(|| {
            ApiError::conflict("not_deployed", "The process has no deployed version yet.")
        })?;
    let day_minutes = db::day_minutes(&mut connection, process.id, version).await?;
    let callable = db::callable_processes(&state.pool).await?;
    let call_days = call_days(&xml, &callable);
    Ok(Json(Deployment {
        call_days,
        day_minutes,
        documentation_only: process.documentation_only,
        process_id: process.id,
        key: process.key,
        name: process.name,
        owner_role: process.owner_role,
        archived: process.archived_at.is_some(),
        visibility,
        version,
        xml,
        data_fields: data_fields.0,
    }))
}

/// Working days of the call tasks in `xml`, from the throughput of the flows they start (ADR 22).
fn call_days(xml: &str, callable: &[crate::check::Callable]) -> BTreeMap<String, f64> {
    let Ok(model) = flowy_bpmn_model::parse(xml) else {
        return BTreeMap::new();
    };
    model
        .nodes
        .iter()
        .filter_map(|node| {
            let call = node.call.as_ref()?;
            let flow = callable
                .iter()
                .find(|flow| call.process.is(flow.id, &flow.key))?;
            Some((node.id.clone(), flow.throughput.as_ref()?.days))
        })
        .collect()
}

/// Every signed-in user may read the catalog, to pick elements and filter processes.
/// The catalog. A locked process counts only for those who see it (ADR 14).
async fn list_elements(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<Element>>, ApiError> {
    let mut rows = db::list_elements(&state.pool).await?;
    let locked: Vec<ProcessRow> = db::list_processes(&state.pool, false)
        .await?
        .into_iter()
        .filter(|process| process.visibility().is_closed())
        .collect();
    let hidden: Vec<ProcessRow> = {
        let shown = visible(&state, &caller, locked.clone()).await?;
        locked
            .into_iter()
            .filter(|process| !shown.iter().any(|seen| seen.id == process.id))
            .collect()
    };
    for row in &mut rows {
        let uses = |process: &ProcessRow| {
            process.draft_elements.contains(&row.key) || process.version_elements.contains(&row.key)
        };
        let hidden_uses = i64::try_from(hidden.iter().filter(|process| uses(process)).count())
            .unwrap_or(i64::MAX);
        row.process_count -= hidden_uses;
    }
    Ok(Json(rows.into_iter().map(Element::from).collect()))
}

/// Adds an element to the catalog; whoever may model processes may do so.
async fn create_element(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewElement>, JsonRejection>,
) -> Result<(StatusCode, Json<Element>), ApiError> {
    require_modeller(&caller)?;
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    let key = valid_key(&new.key)?;
    let name = valid_name(&new.name)?;
    let description = valid_description(&new.description)?;
    if !db::insert_element(&state.pool, key, name, description, &caller.user_id).await? {
        return Err(ApiError::conflict(
            "element_exists",
            format!("An element with the key {key:?} exists already."),
        ));
    }
    let row = db::find_element(&state.pool, key)
        .await?
        .ok_or_else(element_not_found)?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// Renames an element or changes its description (admins); the key stays.
async fn update_element(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
    body: Result<Json<ElementChange>, JsonRejection>,
) -> Result<Json<Element>, ApiError> {
    if !caller.is_admin {
        return Err(ApiError::forbidden(
            "Only admins can change catalog elements.",
        ));
    }
    let Json(change) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = change.name.as_deref().map(valid_name).transpose()?;
    let description = change
        .description
        .as_deref()
        .map(valid_description)
        .transpose()?;
    if !db::update_element(&state.pool, &key, name, description).await? {
        return Err(element_not_found());
    }
    db::find_element(&state.pool, &key)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(element_not_found)
}

/// Creating processes and catalog elements needs a role besides `everyone`, or admin rights.
fn require_modeller(caller: &Identity) -> Result<(), ApiError> {
    if caller.is_admin || has_own_role(caller) {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "no_role",
            "You need a role to create processes and elements. Ask an admin to assign you one.",
        ))
    }
}

/// A key is lowercase letters, digits and hyphens, so it is safe in BPMN and URLs.
fn valid_key(key: &str) -> Result<&str, ApiError> {
    let valid = !key.is_empty()
        && key.chars().count() <= MAX_KEY_CHARS
        && key.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(key)
    } else {
        Err(ApiError::unprocessable(
            "invalid_element_key",
            format!(
                "The key must have 1 to {MAX_KEY_CHARS} lowercase letters, digits or hyphens and start with a letter or digit."
            ),
        ))
    }
}

/// A flow's description: two or three sentences (issue #83), stricter than an element's.
fn valid_flow_description(description: &str) -> Result<&str, ApiError> {
    let description = description.trim();
    if description.chars().count() > db::DESCRIPTION_MAX {
        return Err(ApiError::unprocessable(
            "invalid_description",
            format!(
                "The description may have at most {} characters.",
                db::DESCRIPTION_MAX
            ),
        ));
    }
    Ok(description)
}

fn valid_description(description: &str) -> Result<&str, ApiError> {
    let description = description.trim();
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        Err(ApiError::unprocessable(
            "invalid_description",
            format!("The description may have at most {MAX_DESCRIPTION_CHARS} characters."),
        ))
    } else {
        Ok(description)
    }
}

/// A credential without its value (ADR 18).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Credential {
    key: String,
    name: String,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
}

impl From<db::CredentialRow> for Credential {
    fn from(row: db::CredentialRow) -> Self {
        Self {
            key: row.key,
            name: row.name,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct NewCredential {
    key: String,
    name: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct CredentialChange {
    name: Option<String>,
    value: Option<String>,
}

#[derive(Debug, Serialize)]
struct CredentialValue {
    value: String,
}

/// Longest credential value, in characters.
const MAX_SECRET_CHARS: usize = 4096;

/// Everyone sees which credentials exist, to pick one for a webhook; nobody sees values.
async fn list_credentials(
    State(state): State<AppState>,
    _caller: Identity,
) -> Result<Json<Vec<Credential>>, ApiError> {
    let rows = db::list_credentials(&state.pool).await?;
    Ok(Json(rows.into_iter().map(Credential::from).collect()))
}

fn require_admin_for_credentials(caller: &Identity) -> Result<(), ApiError> {
    if caller.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden("Only admins manage credentials."))
    }
}

fn valid_secret(value: &str) -> Result<&str, ApiError> {
    if value.is_empty() || value.chars().count() > MAX_SECRET_CHARS {
        return Err(ApiError::unprocessable(
            "invalid_value",
            format!("A credential has 1 to {MAX_SECRET_CHARS} characters."),
        ));
    }
    Ok(value)
}

async fn create_credential(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewCredential>, JsonRejection>,
) -> Result<(StatusCode, Json<Credential>), ApiError> {
    require_admin_for_credentials(&caller)?;
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    let key = valid_key(&new.key)?;
    let name = valid_tag_name(&new.name)?;
    let value = valid_secret(&new.value)?;
    if !db::insert_credential(&state.pool, key, name, value, &caller.user_id).await? {
        return Err(ApiError::conflict(
            "credential_exists",
            "A credential with this key exists already.",
        ));
    }
    credential(&state, key)
        .await
        .map(|found| (StatusCode::CREATED, Json(found)))
}

async fn update_credential(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
    body: Result<Json<CredentialChange>, JsonRejection>,
) -> Result<Json<Credential>, ApiError> {
    require_admin_for_credentials(&caller)?;
    let Json(change) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = change.name.as_deref().map(valid_tag_name).transpose()?;
    let value = change.value.as_deref().map(valid_secret).transpose()?;
    if !db::update_credential(&state.pool, &key, name, value).await? {
        return Err(credential_not_found());
    }
    credential(&state, &key).await.map(Json)
}

/// Removes a credential at once; webhooks that use it fail with a note.
async fn delete_credential(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin_for_credentials(&caller)?;
    if !db::delete_credential(&state.pool, &key).await? {
        return Err(credential_not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Flows that use a role, for the directory before it deletes one (issue #69).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RoleUsage {
    used_by: Vec<RoleUser>,
}

#[derive(Debug, Serialize)]
struct RoleUser {
    id: Uuid,
    name: String,
}

/// Flows (not archived) that own the role or have a lane of it, in the draft
/// or the latest version; not routed by the gateway.
async fn role_usage(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<RoleUsage>, ApiError> {
    let used_by = db::processes_using_role(&state.pool, &key)
        .await?
        .into_iter()
        .map(|(id, name)| RoleUser { id, name })
        .collect();
    Ok(Json(RoleUsage { used_by }))
}

/// The value, for the engine; not routed by the gateway.
async fn credential_value(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<CredentialValue>, ApiError> {
    let value = db::credential_value(&state.pool, &key)
        .await?
        .ok_or_else(credential_not_found)?;
    Ok(Json(CredentialValue { value }))
}

async fn credential(state: &AppState, key: &str) -> Result<Credential, ApiError> {
    db::list_credentials(&state.pool)
        .await?
        .into_iter()
        .find(|row| row.key == key)
        .map(Credential::from)
        .ok_or_else(credential_not_found)
}

fn credential_not_found() -> ApiError {
    ApiError::not_found(
        "credential_not_found",
        "There is no credential with this key.",
    )
}

/// Tags of the catalog, without duplicates, at most [`MAX_TAGS`]; else 422.
async fn valid_tags(state: &AppState, tags: Vec<String>) -> Result<Vec<String>, ApiError> {
    let known = db::tag_keys(&state.pool).await?;
    let mut checked: Vec<String> = Vec::new();
    for tag in tags {
        if !known.contains(&tag) {
            return Err(ApiError::unprocessable(
                "unknown_tag",
                format!("There is no tag {tag:?}; add it to the catalog first."),
            ));
        }
        if !checked.contains(&tag) {
            checked.push(tag);
        }
    }
    if checked.len() > MAX_TAGS {
        return Err(ApiError::unprocessable(
            "too_many_tags",
            format!("A process may have at most {MAX_TAGS} tags."),
        ));
    }
    Ok(checked)
}

/// Every signed-in user reads the tags, to filter processes.
async fn list_tags(
    State(state): State<AppState>,
    _caller: Identity,
) -> Result<Json<Vec<Tag>>, ApiError> {
    let rows = db::list_tags(&state.pool).await?;
    Ok(Json(rows.into_iter().map(Tag::from).collect()))
}

/// Modellers add tags, like elements.
async fn create_tag(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewTag>, JsonRejection>,
) -> Result<(StatusCode, Json<Tag>), ApiError> {
    require_modeller(&caller)?;
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    let key = valid_key(&new.key)?;
    let name = valid_tag_name(&new.name)?;
    if !db::insert_tag(&state.pool, key, name, &caller.user_id).await? {
        return Err(ApiError::conflict(
            "tag_exists",
            "A tag with this key exists already.",
        ));
    }
    let row = db::find_tag(&state.pool, key)
        .await?
        .ok_or_else(tag_not_found)?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// Admins rename tags; the key stays.
async fn rename_tag(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
    body: Result<Json<TagChange>, JsonRejection>,
) -> Result<Json<Tag>, ApiError> {
    if !caller.is_admin {
        return Err(ApiError::forbidden("Only admins can rename tags."));
    }
    let Json(change) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = valid_tag_name(&change.name)?;
    if !db::rename_tag(&state.pool, &key, name).await? {
        return Err(tag_not_found());
    }
    let row = db::find_tag(&state.pool, &key)
        .await?
        .ok_or_else(tag_not_found)?;
    Ok(Json(row.into()))
}

fn valid_tag_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_TAG_NAME_CHARS {
        return Err(ApiError::unprocessable(
            "invalid_name",
            format!("A tag name has 1 to {MAX_TAG_NAME_CHARS} characters."),
        ));
    }
    Ok(name)
}

fn tag_not_found() -> ApiError {
    ApiError::not_found("tag_not_found", "There is no tag with this key.")
}

/// Every signed-in user may read the data fields, to pick them in processes.
async fn list_data_fields(
    State(state): State<AppState>,
    _caller: Identity,
) -> Result<Json<Vec<DataFieldView>>, ApiError> {
    let rows = db::list_data_fields(&state.pool).await?;
    Ok(Json(rows.into_iter().map(DataFieldView::from).collect()))
}

/// Modellers add data fields, like elements (ADR 16).
async fn create_data_field(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<DataField>, JsonRejection>,
) -> Result<(StatusCode, Json<DataFieldView>), ApiError> {
    require_modeller(&caller)?;
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    let field = valid_data_field(new)?;
    if !db::insert_data_field(&state.pool, &field, &caller.user_id).await? {
        return Err(ApiError::conflict(
            "data_field_exists",
            "A data field with this key exists already.",
        ));
    }
    let row = db::find_data_field(&state.pool, &field.key)
        .await?
        .ok_or_else(data_field_not_found)?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// Admins and whoever created the field change its label and options.
async fn update_data_field(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
    body: Result<Json<DataFieldChange>, JsonRejection>,
) -> Result<Json<DataFieldView>, ApiError> {
    let Json(change) = body.map_err(|rejection| invalid_json(&rejection))?;
    let row = db::find_data_field(&state.pool, &key)
        .await?
        .ok_or_else(data_field_not_found)?;
    if !(caller.is_admin || row.created_by == caller.user_id) {
        return Err(ApiError::forbidden(
            "Only admins and whoever created a data field can change it.",
        ));
    }
    let current = row.definition();
    let field = valid_data_field(DataField {
        label: change.label.unwrap_or(current.label.clone()),
        options: change.options.unwrap_or(current.options.clone()),
        ..current
    })?;
    db::update_data_field(&state.pool, &field).await?;
    let row = db::find_data_field(&state.pool, &key)
        .await?
        .ok_or_else(data_field_not_found)?;
    Ok(Json(row.into()))
}

/// A data field as `flowy_bpmn_model::fields` accepts it; else 422 `invalid_data_field`.
fn valid_data_field(field: DataField) -> Result<DataField, ApiError> {
    fields::check_data_field(field)
        .map_err(|error| ApiError::unprocessable("invalid_data_field", error.message))
}

fn data_field_not_found() -> ApiError {
    ApiError::not_found(
        "data_field_not_found",
        "There is no data field with this key.",
    )
}

/// Admins move entries to the trash and restore them (issue #66).
async fn trash_entry(
    state: &AppState,
    caller: &Identity,
    catalog: Catalog,
    key: &str,
    restore: bool,
) -> Result<StatusCode, ApiError> {
    if !caller.is_admin {
        return Err(ApiError::forbidden(
            "Only admins can delete and restore catalog entries.",
        ));
    }
    let changed = if restore {
        db::restore_entry(&state.pool, catalog, key).await?
    } else {
        db::delete_entry(&state.pool, catalog, key, &caller.user_id).await?
    };
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(
            "entry_not_found",
            if restore {
                "There is no such entry in the trash."
            } else {
                "There is no such entry, or it is deleted already."
            },
        ))
    }
}

async fn delete_element(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    trash_entry(&state, &caller, Catalog::Elements, &key, false).await
}

async fn restore_element(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    trash_entry(&state, &caller, Catalog::Elements, &key, true).await
}

async fn delete_data_field(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    trash_entry(&state, &caller, Catalog::DataFields, &key, false).await
}

async fn restore_data_field(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    trash_entry(&state, &caller, Catalog::DataFields, &key, true).await
}

async fn delete_tag(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    trash_entry(&state, &caller, Catalog::Tags, &key, false).await
}

async fn restore_tag(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    trash_entry(&state, &caller, Catalog::Tags, &key, true).await
}

fn element_not_found() -> ApiError {
    ApiError::not_found("element_not_found", "There is no element with this key.")
}

/// The roles an owner may be chosen from. Only admins pick roles they do not have,
/// so only they need the full list from the directory.
async fn known_roles_for(state: &AppState, caller: &Identity) -> Result<Vec<String>, ApiError> {
    if caller.is_admin {
        state.roles.keys().await
    } else {
        Ok(caller.roles.clone())
    }
}

/// The processes the caller sees at all, and how much of each; asks the
/// engine only if one is not visible by role (ADR 14, issue #73).
async fn seen(
    state: &AppState,
    caller: &Identity,
    rows: Vec<ProcessRow>,
) -> Result<Vec<(ProcessRow, Sight)>, ApiError> {
    let involved = if rows.iter().all(|row| sees_without_instances(caller, row)) {
        std::collections::HashSet::new()
    } else {
        state.involvement.processes_of(&caller.user_id).await?
    };
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let sight = sight(caller, &row, involved.contains(&row.id));
            (sight != Sight::Nothing).then_some((row, sight))
        })
        .collect())
}

/// The processes the caller sees in full; only the title is not enough.
async fn visible(
    state: &AppState,
    caller: &Identity,
    rows: Vec<ProcessRow>,
) -> Result<Vec<ProcessRow>, ApiError> {
    Ok(seen(state, caller, rows)
        .await?
        .into_iter()
        .filter_map(|(row, sight)| (sight == Sight::All).then_some(row))
        .collect())
}

/// A process the caller sees in full; for anyone else it does not exist.
async fn find_for(
    state: &AppState,
    caller: &Identity,
    raw_id: &str,
) -> Result<ProcessRow, ApiError> {
    let row = find(state, raw_id).await?;
    visible(state, caller, vec![row])
        .await?
        .pop()
        .ok_or_else(process_not_found)
}

async fn find(state: &AppState, raw_id: &str) -> Result<ProcessRow, ApiError> {
    db::find_process(&state.pool, process_id(raw_id)?)
        .await?
        .ok_or_else(process_not_found)
}

fn valid_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        Err(ApiError::unprocessable(
            "invalid_name",
            format!("The name must have 1 to {MAX_NAME_CHARS} characters."),
        ))
    } else {
        Ok(name)
    }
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

fn invalid_json(rejection: &JsonRejection) -> ApiError {
    ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request};
    use flowy_bpmn_model::process_key::with_process_id_and_name;
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use tower::ServiceExt;

    const APPROVAL: &str = include_str!("../../model/tests/fixtures/approval.bpmn");
    /// Admin without own roles.
    const ADMIN: &[(&str, &str)] = &[
        ("x-user-id", "ada"),
        ("x-user-admin", "true"),
        ("x-user-roles", "everyone"),
    ];
    /// Member of the role "staff".
    const STAFF: &[(&str, &str)] = &[
        ("x-user-id", "bob"),
        ("x-user-admin", "false"),
        ("x-user-roles", "everyone,staff"),
    ];
    /// Member of the role "team-leads" only.
    const LEAD: &[(&str, &str)] = &[
        ("x-user-id", "lea"),
        ("x-user-admin", "false"),
        ("x-user-roles", "everyone,team-leads"),
    ];
    /// Signed in, but without any own role.
    const NO_ROLE: &[(&str, &str)] = &[
        ("x-user-id", "eve"),
        ("x-user-admin", "false"),
        ("x-user-roles", "everyone"),
    ];
    const NOBODY: &[(&str, &str)] = &[];

    type Involved = std::sync::Arc<std::sync::Mutex<crate::involvement::Answers>>;

    async fn app(options: PgConnectOptions) -> Router {
        app_with_involvement(options).await.0
    }

    /// The app and who takes part in which process through instances.
    async fn app_with_involvement(options: PgConnectOptions) -> (Router, Involved) {
        let pool = flowy_runtime::postgres::connect_with(options, "store", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        let involved = Involved::default();
        let app = router(AppState {
            pool,
            roles: RoleCatalog::for_tests(),
            involvement: Involvement::Fixed(involved.clone()),
        });
        (app, involved)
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

    /// Creates a process owned by "staff" as a staff member and returns its id.
    async fn create(app: &Router, name: &str) -> String {
        let body = json!({ "name": name, "ownerRole": "staff" }).to_string();
        let (status, body) = send(app, Method::POST, "/processes", STAFF, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().to_owned()
    }

    async fn save_and_deploy(app: &Router, id: &str, xml: &str) -> (StatusCode, Value) {
        let (status, _) = send(
            app,
            Method::PUT,
            &format!("/processes/{id}/draft"),
            STAFF,
            Some(xml.to_owned()),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        send(
            app,
            Method::POST,
            &format!("/processes/{id}/versions"),
            STAFF,
            None,
        )
        .await
    }

    #[sqlx::test(migrations = false)]
    async fn rejects_requests_without_identity(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let (status, body) = send(&app, Method::GET, "/processes", NOBODY, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "unauthenticated");
    }

    #[sqlx::test(migrations = false)]
    async fn creating_needs_an_own_role(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let body = json!({ "name": "Holiday", "ownerRole": "staff" }).to_string();
        let (status, body) = send(&app, Method::POST, "/processes", NO_ROLE, Some(body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "no_role");
    }

    #[sqlx::test(migrations = false)]
    async fn users_give_processes_only_to_their_own_roles(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let to = |role: &str| Some(json!({ "name": "Holiday", "ownerRole": role }).to_string());

        let (status, _) = send(&app, Method::POST, "/processes", STAFF, to("team-leads")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, body) = send(&app, Method::POST, "/processes", STAFF, to("everyone")).await;
        assert_eq!(
            (status, body["error"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("invalid_owner_role")
            )
        );
        let no_owner = Some(json!({ "name": "Holiday" }).to_string());
        let (_, body) = send(&app, Method::POST, "/processes", STAFF, no_owner).await;
        assert_eq!(body["error"], "invalid_owner_role");

        let (status, created) = send(&app, Method::POST, "/processes", STAFF, to("staff")).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["ownerRole"], "staff");
        assert_eq!(created["canEdit"], true);
    }

    #[sqlx::test(migrations = false)]
    async fn admins_give_processes_to_any_existing_role(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let to = |role: &str| Some(json!({ "name": "Holiday", "ownerRole": role }).to_string());
        let (status, created) =
            send(&app, Method::POST, "/processes", ADMIN, to("team-leads")).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["canEdit"], true);
        let (status, body) = send(&app, Method::POST, "/processes", ADMIN, to("ghosts")).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("unknown_role"))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn only_owner_members_and_admins_change_a_process(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let draft = format!("/processes/{id}/draft");

        // Others read, but cannot see the draft or change anything.
        let (_, process) = send(&app, Method::GET, &format!("/processes/{id}"), LEAD, None).await;
        assert_eq!(process["canEdit"], false);
        for caller in [LEAD, NO_ROLE] {
            let (status, _) = send(&app, Method::GET, &draft, caller, None).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            let (status, _) = send(&app, Method::PUT, &draft, caller, Some(APPROVAL.into())).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            let uri = format!("/processes/{id}");
            let (status, _) = send(&app, Method::DELETE, &uri, caller, None).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
        // Owner members and admins may.
        for caller in [STAFF, ADMIN] {
            let (status, _) = send(&app, Method::PUT, &draft, caller, Some(APPROVAL.into())).await;
            assert_eq!(status, StatusCode::NO_CONTENT);
        }
    }

    #[sqlx::test(migrations = false)]
    async fn hands_a_process_over_to_another_role(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let uri = format!("/processes/{id}");

        // A member cannot hand over to a role they do not have.
        let body = Some(json!({ "ownerRole": "team-leads" }).to_string());
        let (status, _) = send(&app, Method::PATCH, &uri, STAFF, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // An admin can; then the new role edits and the old one no longer does.
        let (status, process) = send(&app, Method::PATCH, &uri, ADMIN, body).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(process["ownerRole"], "team-leads");
        let (_, as_lead) = send(&app, Method::GET, &uri, LEAD, None).await;
        assert_eq!(as_lead["canEdit"], true);
        let (_, as_staff) = send(&app, Method::GET, &uri, STAFF, None).await;
        assert_eq!(as_staff["canEdit"], false);

        let rename = Some(json!({ "name": "  Holiday request " }).to_string());
        let (_, renamed) = send(&app, Method::PATCH, &uri, LEAD, rename).await;
        assert_eq!(renamed["name"], "Holiday request");
    }

    #[sqlx::test(migrations = false)]
    async fn deletes_undeployed_and_archives_deployed_processes(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let draft_only = create(&app, "Draft only").await;
        let uri = format!("/processes/{draft_only}");
        let (status, body) = send(&app, Method::DELETE, &uri, STAFF, None).await;
        assert_eq!(
            (status, body["outcome"].clone()),
            (StatusCode::OK, json!("deleted"))
        );
        let (status, _) = send(&app, Method::GET, &uri, STAFF, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let deployed = create(&app, "Deployed").await;
        let (status, _) = save_and_deploy(&app, &deployed, APPROVAL).await;
        assert_eq!(status, StatusCode::CREATED);
        let uri = format!("/processes/{deployed}");
        let (_, body) = send(&app, Method::DELETE, &uri, STAFF, None).await;
        assert_eq!(body["outcome"], "archived");

        let (_, list) = send(&app, Method::GET, "/processes", STAFF, None).await;
        assert_eq!(list, json!([]));
        let (_, all) = send(&app, Method::GET, "/processes?archived=true", STAFF, None).await;
        assert_eq!(all[0]["canEdit"], false);
        assert!(all[0]["archivedAt"].is_string());
        let version_uri = format!("/processes/{deployed}/versions/1");
        let (_, version) = send(&app, Method::GET, &version_uri, NO_ROLE, None).await;
        assert_eq!(version["number"], 1);
        let draft_uri = format!("/processes/{deployed}/draft");
        let (status, body) =
            send(&app, Method::PUT, &draft_uri, STAFF, Some(APPROVAL.into())).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("process_archived"))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn every_user_can_read_processes(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "  Holiday request ").await;

        let (status, list) = send(&app, Method::GET, "/processes", NO_ROLE, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list[0]["id"], id.as_str());
        assert_eq!(list[0]["name"], "Holiday request");
        assert_eq!(list[0]["createdBy"], "bob");
        assert_eq!(list[0]["ownerRole"], "staff");
        assert_eq!(list[0]["latestVersion"], Value::Null);
    }

    #[sqlx::test(migrations = false)]
    async fn rejects_blank_names(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let body = Some(json!({ "name": "   ", "ownerRole": "staff" }).to_string());
        let (status, body) = send(&app, Method::POST, "/processes", STAFF, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"], "invalid_name");
    }

    #[sqlx::test(migrations = false)]
    async fn unknown_processes_are_not_found(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let unknown = format!("/processes/{}", Uuid::new_v4());
        let (status, body) = send(&app, Method::GET, &unknown, STAFF, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"], "process_not_found");
        let (status, _) = send(&app, Method::GET, "/processes/not-a-uuid", STAFF, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn deploying_needs_a_draft(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let uri = format!("/processes/{id}/versions");
        let (status, body) = send(&app, Method::POST, &uri, STAFF, None).await;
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
            r#"<bpmn:scriptTask id="Payroll" name="Inform payroll" />"#,
        );
        let (status, body) = save_and_deploy(&app, &id, &invalid).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"], "invalid_bpmn");
        assert_eq!(body["details"][0]["code"], "unsupported_element");
        assert_eq!(body["details"][0]["elementId"], "Payroll");
    }

    #[sqlx::test(migrations = false)]
    async fn deploying_rejects_lanes_with_unknown_roles(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let unknown = APPROVAL.replace(r#"flowy:role="team-leads""#, r#"flowy:role="ghosts""#);
        let (status, body) = save_and_deploy(&app, &id, &unknown).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["details"][0]["code"], "unknown_role");
        assert_eq!(body["details"][0]["elementId"], "Lane_Lead");
    }

    #[sqlx::test(migrations = false)]
    async fn flows_keep_the_key_formed_from_their_first_name(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let pool =
            flowy_runtime::postgres::connect_with(options.clone(), "store", &crate::MIGRATOR)
                .await
                .unwrap();
        // A flow from before keys, with a draft, gets one when the store starts.
        let old = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO processes (id, name, owner_role, created_by, usage_known, draft_xml)
             VALUES ($1, 'Urlaub beantragen', 'staff', 'staff-user', true, $2)",
        )
        .bind(old)
        .bind(APPROVAL)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(db::backfill_keys(&pool).await.unwrap(), 1);
        assert_eq!(db::backfill_keys(&pool).await.unwrap(), 0);
        let app = app(options).await;
        let (_, process) = send(&app, Method::GET, &format!("/processes/{old}"), STAFF, None).await;
        assert_eq!(process["key"], "urlaub-beantragen");
        let draft = format!("/processes/{old}/draft");
        let (_, xml) = send(&app, Method::GET, &draft, STAFF, None).await;
        assert_eq!(
            xml,
            Value::String(
                with_process_id_and_name(APPROVAL, "urlaub-beantragen", "Urlaub beantragen")
                    .unwrap()
            )
        );

        // The next flow of that name gets a number; renaming keeps the key.
        let id = create(&app, "Urlaub beantragen!").await;
        let uri = format!("/processes/{id}");
        let rename = Some(json!({ "name": "Freie Tage" }).to_string());
        let (status, renamed) = send(&app, Method::PATCH, &uri, STAFF, rename).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (renamed["name"].clone(), renamed["key"].clone()),
            (json!("Freie Tage"), json!("urlaub-beantragen-2"))
        );

        // Whatever process id a draft brings, the key is set (issue #98), and
        // call tasks find the flow by it.
        assert_eq!(
            save_and_deploy(&app, &id, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let (_, xml) = send(&app, Method::GET, &format!("{uri}/draft"), STAFF, None).await;
        assert!(
            xml.as_str()
                .unwrap()
                .contains(r#"id="urlaub-beantragen-2""#)
        );
        assert!(
            xml.as_str().unwrap().contains(r#"name="Freie Tage""#),
            "{xml}"
        );
        // Renaming names the draft's diagram at once (issue #110).
        let rename = Some(json!({ "name": "Urlaub nehmen" }).to_string());
        assert_eq!(
            send(&app, Method::PATCH, &uri, STAFF, rename).await.0,
            StatusCode::OK
        );
        let (_, xml) = send(&app, Method::GET, &format!("{uri}/draft"), STAFF, None).await;
        let xml = xml.as_str().unwrap();
        assert!(
            xml.contains(r#"name="Urlaub nehmen""#) && !xml.contains("Freie Tage"),
            "{xml}"
        );
        let path = "/internal/processes/urlaub-beantragen-2/deployment";
        let (status, deployment) = send(&app, Method::GET, path, NO_ROLE, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (deployment["processId"].clone(), deployment["key"].clone()),
            (json!(id), json!("urlaub-beantragen-2"))
        );
        let (status, _) = send(
            &app,
            Method::GET,
            "/internal/processes/gibt-es-nicht/deployment",
            NO_ROLE,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn calls_follow_the_rename_of_their_flow(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let laptop = create(&app, "Laptop").await;
        let calling = create(&app, "Neue Mitarbeiterin").await;
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
            r#"<bpmn:callActivity id="Request" name="Laptop" calledElement="laptop" /><bpmn:callActivity id="Own" name="Gerät besorgen" calledElement="laptop" />"#,
        );
        let draft = format!("/processes/{calling}/draft");
        let (status, _) = send(&app, Method::PUT, &draft, STAFF, Some(xml)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        // The call task named after the flow follows it (issue #119); one with a name of its own does not.
        let rename = Some(json!({ "name": "Laptop bestellen" }).to_string());
        let uri = format!("/processes/{laptop}");
        assert_eq!(
            send(&app, Method::PATCH, &uri, STAFF, rename).await.0,
            StatusCode::OK
        );
        let (_, saved) = send(&app, Method::GET, &draft, STAFF, None).await;
        let saved = saved.as_str().unwrap();
        assert!(
            saved.contains(r#"id="Request" name="Laptop bestellen" calledElement="laptop""#),
            "{saved}"
        );
        assert!(
            saved.contains(r#"id="Own" name="Gerät besorgen""#),
            "{saved}"
        );
    }

    const DIAGRAM: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;

    #[sqlx::test(migrations = false)]
    async fn the_exporter_sees_every_flow_with_a_revision(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let tag = json!({ "key": "personal", "name": "Personal" }).to_string();
        assert_eq!(
            send(&app, Method::POST, "/tags", ADMIN, Some(tag)).await.0,
            StatusCode::CREATED
        );
        let urlaub = create(&app, "Urlaub").await;
        assert_eq!(
            save_and_deploy(&app, &urlaub, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let path = format!("/processes/{urlaub}");
        let change = |body: Value| send(&app, Method::PATCH, &path, STAFF, Some(body.to_string()));
        assert_eq!(
            change(json!({ "tags": ["personal"], "description": "Für alle Urlaube." }))
                .await
                .0,
            StatusCode::OK
        );
        let entwurf = create(&app, "Entwurf").await;
        let weg = create(&app, "Weg").await;
        assert!(
            send(
                &app,
                Method::DELETE,
                &format!("/processes/{weg}"),
                STAFF,
                None
            )
            .await
            .0
            .is_success()
        );

        let list = || async {
            send(&app, Method::GET, "/internal/export/flows", NOBODY, None)
                .await
                .1
        };
        let flows = list().await;
        let names: Vec<&str> = flows
            .as_array()
            .unwrap()
            .iter()
            .map(|flow| flow["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Entwurf", "Urlaub"], "deleted flows are not listed");
        let first = flows[1].clone();
        assert_eq!(first["key"], "urlaub");
        assert_eq!(first["visibility"], "public");
        assert_eq!(first["tags"], json!(["Personal"]));
        assert_eq!(first["description"], "Für alle Urlaube.");
        assert_eq!(first["ownerRole"], "staff");
        assert_eq!(first["latestVersion"]["number"], 1);
        assert_eq!(first["latestVersion"]["hasDiagram"], false);
        assert_eq!(flows[0]["id"], entwurf.as_str());
        assert_eq!(flows[0]["latestVersion"], Value::Null);

        // Whatever the documentation shows changes the revision.
        let revision = |flows: &Value| flows[1]["revision"].as_str().unwrap().to_owned();
        let mut seen = vec![first["revision"].as_str().unwrap().to_owned()];
        let diagram = format!("/processes/{urlaub}/versions/1/diagram");
        send(&app, Method::PUT, &diagram, STAFF, Some(DIAGRAM.to_owned())).await;
        let flows = list().await;
        assert_eq!(flows[1]["latestVersion"]["hasDiagram"], true);
        seen.push(revision(&flows));
        assert_eq!(
            change(json!({ "visibility": "locked" })).await.0,
            StatusCode::OK
        );
        seen.push(revision(&list().await));
        assert_eq!(
            change(json!({ "name": "Urlaub beantragen" })).await.0,
            StatusCode::OK
        );
        let flows = list().await;
        seen.push(revision(&flows));
        seen.dedup();
        assert_eq!(seen.len(), 4, "{seen:?}");
        assert_eq!(flows[1]["visibility"], "locked");
        assert_eq!(
            revision(&list().await),
            seen[3],
            "the same flow keeps its revision"
        );

        let (status, body) = send(
            &app,
            Method::GET,
            &format!("/internal/processes/{urlaub}/versions/1/diagram"),
            NOBODY,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, Value::String(DIAGRAM.to_owned()));
    }

    #[sqlx::test(migrations = false)]
    async fn versions_keep_the_diagram_the_editor_drew(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let id = create(&app, "Urlaub").await;
        assert_eq!(
            save_and_deploy(&app, &id, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let uri = format!("/processes/{id}/versions/1/diagram");

        let (status, body) = send(&app, Method::GET, &uri, STAFF, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"], "diagram_not_found");

        let put = |caller: &'static [(&'static str, &'static str)], svg: &str| {
            send(&app, Method::PUT, &uri, caller, Some(svg.to_owned()))
        };
        assert_eq!(
            put(LEAD, DIAGRAM).await.0,
            StatusCode::FORBIDDEN,
            "only who may edit the flow"
        );
        let (status, body) = put(
            STAFF,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><script/></svg>",
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"], "invalid_svg");
        assert_eq!(put(STAFF, DIAGRAM).await.0, StatusCode::NO_CONTENT);
        let (status, _) = send(
            &app,
            Method::PUT,
            &format!("/processes/{id}/versions/7/diagram"),
            STAFF,
            Some(DIAGRAM.to_owned()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "only for versions that exist"
        );

        // Read by anyone who sees the flow, as a picture that cannot run anything.
        let mut request = Request::builder().method(Method::GET).uri(&uri);
        for (name, value) in LEAD {
            request = request.header(*name, *value);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers().clone();
        assert_eq!(
            headers[header::CONTENT_TYPE],
            "image/svg+xml; charset=utf-8"
        );
        assert!(
            headers[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("sandbox")
        );
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes, DIAGRAM.as_bytes());

        // API keys need the scope model to send one.
        let key = &[
            ("x-user-id", "bob"),
            ("x-user-roles", "everyone,staff"),
            ("x-key-scopes", "read,work"),
        ];
        let (status, body) = send(&app, Method::PUT, &uri, key, Some(DIAGRAM.to_owned())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "scope_missing");
    }

    #[sqlx::test(migrations = false)]
    async fn admins_set_the_working_hours_versions_keep(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let path = "/settings/working-hours";
        let (status, hours) = send(&app, Method::GET, path, STAFF, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            hours,
            json!({ "start": "08:00", "end": "16:00", "dayMinutes": 480 })
        );
        let six = Some(json!({ "start": "08:00", "end": "14:00" }).to_string());
        assert_eq!(
            send(&app, Method::PUT, path, STAFF, six.clone()).await.0,
            StatusCode::FORBIDDEN
        );
        let wrong = Some(json!({ "start": "14:00", "end": "08:00" }).to_string());
        let (status, body) = send(&app, Method::PUT, path, ADMIN, wrong).await;
        assert_eq!(
            (status, &body["error"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("invalid_working_hours")
            )
        );
        let (status, hours) = send(&app, Method::PUT, path, ADMIN, six).await;
        assert_eq!(
            (status, &hours["dayMinutes"]),
            (StatusCode::OK, &json!(360))
        );

        // Request 1.5 days, Review 3 hours (half of a six-hour day), Calendar a quarter.
        let laptop = create(&app, "Laptop").await;
        let timed = APPROVAL
            .replace(
                r#"id="Request" name="Fill in request""#,
                r#"id="Request" name="Fill in request" flowy:duration="1.5""#,
            )
            .replace(
                r#"id="Review" name="Review request""#,
                r#"id="Review" name="Review request" flowy:duration="PT3H""#,
            )
            .replace(
                r#"id="Calendar" name="Enter in team calendar""#,
                r#"id="Calendar" name="Enter in team calendar" flowy:duration="0.25""#,
            );
        assert_eq!(
            save_and_deploy(&app, &laptop, &timed).await.0,
            StatusCode::CREATED
        );
        let eight = Some(json!({ "start": "08:00", "end": "16:00" }).to_string());
        assert_eq!(
            send(&app, Method::PUT, path, ADMIN, eight).await.0,
            StatusCode::OK
        );

        // The version keeps the working day it was deployed with.
        let (_, process) = send(
            &app,
            Method::GET,
            &format!("/processes/{laptop}"),
            STAFF,
            None,
        )
        .await;
        assert_eq!(process["throughput"], json!({ "days": 2.25, "without": 1 }));
        let uri = format!("/internal/processes/{laptop}/deployment");
        let (_, deployment) = send(&app, Method::GET, &uri, NOBODY, None).await;
        assert_eq!(deployment["dayMinutes"], json!(360));
    }

    #[sqlx::test(migrations = false)]
    async fn versions_know_how_long_they_take(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        // Request 2, Review 1, then Calendar 3 beside Payroll without a duration (ADR 22).
        let laptop = create(&app, "Laptop").await;
        let timed = APPROVAL
            .replace(
                r#"id="Request" name="Fill in request""#,
                r#"id="Request" name="Fill in request" flowy:duration="2""#,
            )
            .replace(
                r#"id="Review" name="Review request""#,
                r#"id="Review" name="Review request" flowy:duration="1""#,
            )
            .replace(
                r#"id="Calendar" name="Enter in team calendar""#,
                r#"id="Calendar" name="Enter in team calendar" flowy:duration="3""#,
            );
        assert_eq!(
            save_and_deploy(&app, &laptop, &timed).await.0,
            StatusCode::CREATED
        );
        let (_, process) = send(
            &app,
            Method::GET,
            &format!("/processes/{laptop}"),
            STAFF,
            None,
        )
        .await;
        assert_eq!(process["throughput"], json!({ "days": 6.0, "without": 1 }));

        // A call task takes as long as the flow it starts.
        let calling = create(&app, "Neue Mitarbeiterin").await;
        let xml = timed.replace(
            r#"<bpmn:userTask id="Request" name="Fill in request" flowy:duration="2" />"#,
            r#"<bpmn:callActivity id="Request" name="Laptop" calledElement="laptop" />"#,
        );
        assert_eq!(
            save_and_deploy(&app, &calling, &xml).await.0,
            StatusCode::CREATED
        );
        let (_, process) = send(
            &app,
            Method::GET,
            &format!("/processes/{calling}"),
            STAFF,
            None,
        )
        .await;
        assert_eq!(process["throughput"], json!({ "days": 10.0, "without": 1 }));

        // Without durations there is nothing to say.
        let plain = create(&app, "Ohne Fristen").await;
        assert_eq!(
            save_and_deploy(&app, &plain, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let (_, process) = send(
            &app,
            Method::GET,
            &format!("/processes/{plain}"),
            STAFF,
            None,
        )
        .await;
        assert!(process.get("throughput").is_none(), "{process}");
    }

    #[sqlx::test(migrations = false)]
    async fn deploys_numbered_immutable_versions(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let draft = format!("/processes/{id}/draft");
        let versions = format!("/processes/{id}/versions");

        let (status, first) = save_and_deploy(&app, &id, APPROVAL).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(first["number"], 1);

        let (status, body) = send(&app, Method::POST, &versions, STAFF, None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "draft_unchanged");

        let changed = APPROVAL.replace("Fill in request", "Fill in the request");
        let (status, second) = save_and_deploy(&app, &id, &changed).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(second["number"], 2);

        // The process id became the flow's key (issue #98).
        let keyed = with_process_id_and_name(APPROVAL, "holiday", "Holiday").unwrap();
        assert_ne!(keyed, APPROVAL);
        let one = format!("{versions}/1");
        let (_, version_one) = send(&app, Method::GET, &one, NO_ROLE, None).await;
        assert_eq!(version_one["xml"], keyed.as_str());
        let (_, list) = send(&app, Method::GET, &versions, NO_ROLE, None).await;
        assert_eq!(list.as_array().unwrap().len(), 2);
        let uri = format!("/processes/{id}");
        let (_, process) = send(&app, Method::GET, &uri, NO_ROLE, None).await;
        assert_eq!(process["latestVersion"], 2);
        let (status, saved) = send(&app, Method::GET, &draft, STAFF, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            saved,
            Value::String(with_process_id_and_name(&changed, "holiday", "Holiday").unwrap())
        );
    }

    #[sqlx::test(migrations = false)]
    async fn database_refuses_to_change_versions(pool: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options.clone()).await;
        let id = create(&app, "Holiday").await;
        save_and_deploy(&app, &id, APPROVAL).await;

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
    async fn thins_out_old_versions(_: PgPoolOptions, options: PgConnectOptions) {
        let pool = flowy_runtime::postgres::connect_with(options, "store", &crate::MIGRATOR)
            .await
            .unwrap();
        // Monday, 14 December 2026, noon (UTC); week 51.
        let now = time::Date::from_calendar_date(2026, time::Month::December, 14)
            .unwrap()
            .with_hms(12, 0, 0)
            .unwrap()
            .assume_utc();
        let process = |name: &'static str| {
            let pool = pool.clone();
            async move {
                let id = Uuid::new_v4();
                sqlx::query(
                    "INSERT INTO processes (id, key, name, owner_role, created_by, usage_known)
                     VALUES ($1, $2, $2, 'staff', 'staff-user', true)",
                )
                .bind(id)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
                id
            }
        };
        let version = |id: Uuid, number: i32, age: time::Duration| {
            let pool = pool.clone();
            async move {
                sqlx::query(
                    "INSERT INTO versions (process_id, number, xml, created_at, created_by)
                     VALUES ($1, $2, '<x/>', $3, 'staff-user')",
                )
                .bind(id)
                .bind(number)
                .bind(now - age)
                .execute(&pool)
                .await
                .unwrap();
            }
        };
        let days = time::Duration::days;
        let busy = process("busy").await;
        for (number, age) in [
            // Older than four weeks: only the last stays.
            (1, days(40)),
            (2, days(30)),
            // Two to four weeks: the last of each week (47 and 48).
            (3, days(23)),
            (4, days(22)),
            (5, days(20)),
            (6, days(17)),
            // One to two weeks: the last of each day.
            (7, days(10) + time::Duration::hours(3)),
            (8, days(10)),
            (9, days(8)),
            // This week: all.
            (10, days(2)),
            (11, days(1)),
        ] {
            version(busy, number, age).await;
        }
        let quiet = process("quiet").await;
        version(quiet, 1, days(100)).await;

        assert_eq!(db::thin_versions(&pool, now).await.unwrap(), 4);
        let kept = |id: Uuid| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i32>(
                    "SELECT number FROM versions WHERE process_id = $1 ORDER BY number",
                )
                .bind(id)
                .fetch_all(&pool)
                .await
                .unwrap()
            }
        };
        assert_eq!(kept(busy).await, [2, 4, 6, 8, 9, 10, 11]);
        // The newest version stays, however old.
        assert_eq!(kept(quiet).await, [1]);
        assert_eq!(db::thin_versions(&pool, now).await.unwrap(), 0);

        // Outside the thinning, versions still cannot be deleted.
        let error = sqlx::query("DELETE FROM versions")
            .execute(&pool)
            .await
            .expect_err("only the thinning deletes versions")
            .to_string();
        assert!(error.contains("deployed versions are immutable"), "{error}");
    }

    #[sqlx::test(migrations = false)]
    async fn validate_reports_problems_without_storing(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let (status, body) = send(
            &app,
            Method::POST,
            "/validate",
            NO_ROLE,
            Some(APPROVAL.into()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["valid"], true);

        let (_, body) = send(
            &app,
            Method::POST,
            "/validate",
            NO_ROLE,
            Some("<x/>".into()),
        )
        .await;
        assert_eq!(body["valid"], false);
        assert_eq!(body["problems"][0]["code"], "not_bpmn");

        let unknown = APPROVAL.replace(r#"flowy:role="staff""#, r#"flowy:role="ghosts""#);
        let (_, body) = send(&app, Method::POST, "/validate", NO_ROLE, Some(unknown)).await;
        assert_eq!(body["problems"][0]["code"], "unknown_role");
    }

    #[sqlx::test(migrations = false)]
    async fn api_keys_need_the_scope_model(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let key = |scopes: &'static str| {
            [
                ("x-user-id", "bob"),
                ("x-user-admin", "false"),
                ("x-user-roles", "everyone,staff"),
                ("x-key-scopes", scopes),
            ]
        };
        let (status, body) = send(
            &app,
            Method::POST,
            "/validate",
            &key("read"),
            Some(APPROVAL.into()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "checking only reads: {body}");

        let new = json!({ "name": "Urlaub", "ownerRole": "staff" }).to_string();
        let (status, body) = send(
            &app,
            Method::POST,
            "/processes",
            &key("read,work"),
            Some(new.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "scope_missing");
        let (status, body) = send(
            &app,
            Method::POST,
            "/processes",
            &key("read,model"),
            Some(new),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let (status, body) = send(&app, Method::GET, "/processes", &key("read"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    async fn create_element(app: &Router, key: &str, name: &str) -> (StatusCode, Value) {
        let body = json!({ "key": key, "name": name, "description": "  Checks it.  " }).to_string();
        send(app, Method::POST, "/elements", STAFF, Some(body)).await
    }

    #[sqlx::test(migrations = false)]
    async fn data_fields_are_a_catalog_their_creator_may_change(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let new = json!({ "key": "amount", "label": " Amount ", "type": "amount" });
        let (status, field) = send(
            &app,
            Method::POST,
            "/data-fields",
            STAFF,
            Some(new.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{field}");
        assert_eq!(
            field,
            json!({ "key": "amount", "label": "Amount", "type": "amount", "createdBy": "bob", "deletedAt": null, "processCount": 0 })
        );
        let (status, body) = send(
            &app,
            Method::POST,
            "/data-fields",
            STAFF,
            Some(new.to_string()),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("data_field_exists"))
        );
        let bad = json!({ "key": "kind", "label": "Kind", "type": "choice", "options": [] });
        let (status, body) = send(
            &app,
            Method::POST,
            "/data-fields",
            STAFF,
            Some(bad.to_string()),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("invalid_data_field")
            )
        );
        let (status, _) = send(
            &app,
            Method::POST,
            "/data-fields",
            NOBODY,
            Some(new.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Label and options change, the type stays; others with a role may not.
        let change = Some(json!({ "label": "Sum", "type": "text" }).to_string());
        let (status, field) = send(
            &app,
            Method::PATCH,
            "/data-fields/amount",
            STAFF,
            change.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (field["label"].clone(), field["type"].clone()),
            (json!("Sum"), json!("amount"))
        );
        let (status, _) = send(
            &app,
            Method::PATCH,
            "/data-fields/amount",
            LEAD,
            change.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(&app, Method::PATCH, "/data-fields/amount", ADMIN, change).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(
            &app,
            Method::PATCH,
            "/data-fields/ghost",
            ADMIN,
            Some("{}".to_owned()),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (_, list) = send(&app, Method::GET, "/data-fields", LEAD, None).await;
        assert_eq!(list.as_array().unwrap().len(), 1);
    }

    #[sqlx::test(migrations = false)]
    async fn flows_have_a_short_description(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let new =
            json!({ "name": "Laptop", "ownerRole": "staff", "description": " Orders a laptop. " });
        let (status, process) = send(
            &app,
            Method::POST,
            "/processes",
            STAFF,
            Some(new.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(process["description"], "Orders a laptop.");
        let uri = format!("/processes/{}", process["id"].as_str().unwrap());
        let long = json!({ "description": "x".repeat(301) }).to_string();
        let (status, body) = send(&app, Method::PATCH, &uri, STAFF, Some(long)).await;
        assert_eq!(
            (status, body["error"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("invalid_description")
            )
        );
        let none = json!({ "description": "" }).to_string();
        let (_, process) = send(&app, Method::PATCH, &uri, STAFF, Some(none)).await;
        assert_eq!(process["description"], "");
    }

    #[sqlx::test(migrations = false)]
    async fn drafts_are_discarded_back_to_the_latest_version(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let draft = format!("/processes/{id}/draft");
        // Nothing to go back to before the first version.
        let (status, body) = send(&app, Method::DELETE, &draft, STAFF, None).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("no_version"))
        );
        assert_eq!(
            save_and_deploy(&app, &id, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let changed = APPROVAL.replace("Fill in request", "Something else");
        send(&app, Method::PUT, &draft, STAFF, Some(changed)).await;
        // Only those who may edit discard.
        assert_eq!(
            send(&app, Method::DELETE, &draft, NO_ROLE, None).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(&app, Method::DELETE, &draft, STAFF, None).await.0,
            StatusCode::NO_CONTENT
        );
        let (_, xml) = send(&app, Method::GET, &draft, STAFF, None).await;
        assert_eq!(
            xml,
            Value::String(with_process_id_and_name(APPROVAL, "holiday", "Holiday").unwrap())
        );
    }

    #[sqlx::test(migrations = false)]
    async fn versions_keep_the_data_fields_they_use(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let xml = APPROVAL
            .replace(
                r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
                r#"<bpmn:userTask id="Request" name="Fill in request">
      <bpmn:extensionElements><flowy:data field="days" required="true" /></bpmn:extensionElements>
    </bpmn:userTask>"#,
            )
            .replace(
                r#"isExecutable="true">"#,
                r#"isExecutable="true"><bpmn:extensionElements><flowy:fixed field="days" /></bpmn:extensionElements>"#,
            );
        let (status, body) = save_and_deploy(&app, &id, &xml).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["details"][0]["code"], "unknown_data_field");
        assert_eq!(body["details"][0]["elementId"], "Request");

        let days = json!({ "key": "days", "label": "Days", "type": "number" }).to_string();
        send(&app, Method::POST, "/data-fields", STAFF, Some(days)).await;
        let unused = json!({ "key": "unused", "label": "Unused", "type": "text" }).to_string();
        send(&app, Method::POST, "/data-fields", STAFF, Some(unused)).await;
        let (status, _) = save_and_deploy(&app, &id, &xml).await;
        assert_eq!(status, StatusCode::CREATED);
        let path = format!("/internal/processes/{id}/deployment");
        let (_, deployment) = send(&app, Method::GET, &path, NOBODY, None).await;
        assert_eq!(
            deployment["dataFields"],
            json!([{ "key": "days", "label": "Days", "type": "number" }])
        );
        let (_, list) = send(&app, Method::GET, "/data-fields", STAFF, None).await;
        assert_eq!(list[0]["key"], "days");
        assert_eq!(list[0]["processCount"], 1);
        // The flow names the fields its version uses, for call tasks (issue #84).
        let (_, process) = send(&app, Method::GET, &format!("/processes/{id}"), STAFF, None).await;
        assert_eq!(process["dataFields"], json!(["days"]));

        // The same draft again is no new version, a changed label is.
        let (status, _) = save_and_deploy(&app, &id, &xml).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let label = Some(json!({ "label": "Days off" }).to_string());
        send(&app, Method::PATCH, "/data-fields/days", STAFF, label).await;
        let (status, version) = save_and_deploy(&app, &id, &xml).await;
        assert_eq!(
            (status, version["number"].clone()),
            (StatusCode::CREATED, json!(2))
        );
        let (_, deployment) = send(&app, Method::GET, &path, NOBODY, None).await;
        assert_eq!(deployment["dataFields"][0]["label"], "Days off");
    }

    #[sqlx::test(migrations = false)]
    async fn admins_delete_catalog_entries_into_the_trash(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let pool = flowy_runtime::postgres::connect_with(options, "store", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        let app = router(AppState {
            pool: pool.clone(),
            roles: RoleCatalog::for_tests(),
            involvement: Involvement::Fixed(Involved::default()),
        });
        let (status, _) = create_element(&app, "review", "Review").await;
        assert_eq!(status, StatusCode::CREATED);
        let unused = json!({ "key": "note", "label": "Note", "type": "text" }).to_string();
        send(&app, Method::POST, "/data-fields", STAFF, Some(unused)).await;
        let id = create(&app, "Holiday").await;
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Review""#,
            r#"<bpmn:userTask flowy:element="review" id="Review""#,
        );
        let (status, _) = save_and_deploy(&app, &id, &xml).await;
        assert_eq!(status, StatusCode::CREATED);

        // Only admins delete; deleted entries stay listed with the time, for names and the trash.
        let (status, _) = send(&app, Method::DELETE, "/elements/review", STAFF, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(&app, Method::DELETE, "/elements/review", ADMIN, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = send(&app, Method::DELETE, "/elements/review", ADMIN, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (_, elements) = send(&app, Method::GET, "/elements", STAFF, None).await;
        assert!(elements[0]["deletedAt"].is_string());

        // A flow that still uses it keeps working: checking hints, deploying works.
        let (_, validation) = send(&app, Method::POST, "/validate", STAFF, Some(xml.clone())).await;
        assert_eq!(validation["valid"], true);
        assert_eq!(validation["hints"][0]["code"], "deleted_element");
        assert_eq!(validation["hints"][0]["elementId"], "Review");
        let (status, _) = save_and_deploy(&app, &id, &format!("{xml}<!-- 2 -->")).await;
        assert_eq!(status, StatusCode::CREATED);

        // A week later, unused entries are removed; used ones wait for their flow.
        send(&app, Method::DELETE, "/data-fields/note", ADMIN, None).await;
        for table in ["elements", "data_fields"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET deleted_at = now() - interval '8 days' WHERE deleted_at IS NOT NULL"
            )))
            .execute(&pool)
            .await
            .unwrap();
        }
        assert_eq!(db::purge_deleted(&pool).await.unwrap(), 1);
        let (_, fields) = send(&app, Method::GET, "/data-fields", STAFF, None).await;
        assert_eq!(fields, json!([]));
        let (status, _) = send(
            &app,
            Method::DELETE,
            &format!("/processes/{id}"),
            STAFF,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(db::purge_deleted(&pool).await.unwrap(), 1);
        let (_, elements) = send(&app, Method::GET, "/elements", STAFF, None).await;
        assert_eq!(elements, json!([]));

        // Restoring brings an entry back.
        let tag = json!({ "key": "hr", "name": "HR" }).to_string();
        send(&app, Method::POST, "/tags", STAFF, Some(tag)).await;
        send(&app, Method::DELETE, "/tags/hr", ADMIN, None).await;
        let (status, _) = send(&app, Method::POST, "/tags/hr/restore", ADMIN, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, tags) = send(&app, Method::GET, "/tags", STAFF, None).await;
        assert_eq!(tags[0]["deletedAt"], Value::Null);
        let (status, _) = send(&app, Method::POST, "/tags/hr/restore", ADMIN, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn admins_keep_credentials_that_only_the_engine_reads(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let new = json!({ "key": "hr-api", "name": "HR-API", "value": "s3cret" }).to_string();
        let (status, _) = send(&app, Method::POST, "/credentials", STAFF, Some(new.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, created) = send(&app, Method::POST, "/credentials", ADMIN, Some(new)).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        assert!(created.get("value").is_none());
        let (_, list) = send(&app, Method::GET, "/credentials", STAFF, None).await;
        assert_eq!(
            (list[0]["key"].clone(), list[0].get("value")),
            (json!("hr-api"), None)
        );
        let change = Some(json!({ "value": "n3w" }).to_string());
        let (status, _) = send(&app, Method::PATCH, "/credentials/hr-api", ADMIN, change).await;
        assert_eq!(status, StatusCode::OK);
        let (status, secret) = send(
            &app,
            Method::GET,
            "/internal/credentials/hr-api",
            NOBODY,
            None,
        )
        .await;
        assert_eq!(
            (status, secret["value"].clone()),
            (StatusCode::OK, json!("n3w"))
        );

        // A webhook must use a credential that exists.
        let xml = APPROVAL
            .replace(
                r#"<bpmn:userTask id="Review" name="Review request" />"#,
                r#"<bpmn:userTask id="Review" name="Review request" />
    <bpmn:serviceTask id="Hook" flowy:action="webhook">
      <bpmn:extensionElements><flowy:webhook url="https://hr.example" auth="hmac" credential="other">{}</flowy:webhook></bpmn:extensionElements>
    </bpmn:serviceTask>
    <bpmn:sequenceFlow id="FH" sourceRef="Hook" targetRef="Review" />"#,
            )
            .replace(
                r#"<bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="Review" />"#,
                r#"<bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="Hook" />"#,
            );
        let (_, validation) = send(&app, Method::POST, "/validate", STAFF, Some(xml)).await;
        let codes: Vec<&str> = validation["problems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|problem| problem["code"].as_str().unwrap())
            .collect();
        assert!(codes.contains(&"unknown_credential"), "{codes:?}");
        let (status, _) = send(&app, Method::DELETE, "/credentials/hr-api", ADMIN, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = send(
            &app,
            Method::GET,
            "/internal/credentials/hr-api",
            NOBODY,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn processes_get_tags_from_the_catalog(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        for (key, name) in [("hr", "HR"), ("it", "IT")] {
            let body = json!({ "key": key, "name": name }).to_string();
            let (status, _) = send(&app, Method::POST, "/tags", STAFF, Some(body)).await;
            assert_eq!(status, StatusCode::CREATED);
        }
        let path = format!("/processes/{id}");
        let tags = |tags: Value| Some(json!({ "tags": tags }).to_string());
        let (status, process) = send(
            &app,
            Method::PATCH,
            &path,
            STAFF,
            tags(json!(["hr", "it", "hr"])),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(process["tags"], json!(["hr", "it"]));
        let (status, body) =
            send(&app, Method::PATCH, &path, STAFF, tags(json!(["finance"]))).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("unknown_tag"))
        );
        // Only who may change the process sets its tags.
        let (status, _) = send(&app, Method::PATCH, &path, LEAD, tags(json!([]))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (_, list) = send(&app, Method::GET, "/tags", LEAD, None).await;
        assert_eq!(
            list[0],
            json!({ "key": "hr", "name": "HR", "deletedAt": null, "processCount": 1 })
        );
        let rename = Some(json!({ "name": "Personal" }).to_string());
        let (status, _) = send(&app, Method::PATCH, "/tags/hr", STAFF, rename.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, tag) = send(&app, Method::PATCH, "/tags/hr", ADMIN, rename).await;
        assert_eq!(
            (status, tag["name"].clone()),
            (StatusCode::OK, json!("Personal"))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn modellers_add_elements_admins_change_them(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let (status, element) = create_element(&app, "review", "Review request").await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            element,
            json!({
                "key": "review", "name": "Review request", "description": "Checks it.",
                "createdBy": "bob", "deletedAt": null, "processCount": 0
            })
        );
        let (status, body) = create_element(&app, "review", "Again").await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("element_exists"))
        );
        let (status, body) = create_element(&app, "Review Request", "x").await;
        assert_eq!(body["error"], "invalid_element_key", "{status}");

        let new = Some(json!({ "key": "x", "name": "X" }).to_string());
        let (status, body) = send(&app, Method::POST, "/elements", NO_ROLE, new).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::FORBIDDEN, json!("no_role"))
        );

        let change = || Some(json!({ "name": "Check request" }).to_string());
        let (status, _) = send(&app, Method::PATCH, "/elements/review", STAFF, change()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, element) =
            send(&app, Method::PATCH, "/elements/review", ADMIN, change()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(element["name"], "Check request");
        assert_eq!(element["description"], "Checks it.");
        let (status, _) = send(&app, Method::PATCH, "/elements/ghost", ADMIN, change()).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Everyone reads the catalog.
        let (status, list) = send(&app, Method::GET, "/elements", NO_ROLE, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list[0]["key"], "review");
    }

    #[sqlx::test(migrations = false)]
    async fn tasks_refer_to_catalog_elements_and_processes_can_be_filtered(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Review""#,
            r#"<bpmn:userTask flowy:element="review" id="Review""#,
        );
        let holiday = create(&app, "Holiday").await;
        create(&app, "Expenses").await;

        // Unknown element: not deployable, yet the draft already counts for filters.
        let (status, body) = save_and_deploy(&app, &holiday, &xml).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["details"][0]["code"], "unknown_element");
        let names = |list: &Value| -> Vec<Value> {
            list.as_array()
                .unwrap()
                .iter()
                .map(|p| p["name"].clone())
                .collect()
        };
        let (_, list) = send(&app, Method::GET, "/processes?element=review", STAFF, None).await;
        assert_eq!(names(&list), [json!("Holiday")]);
        assert_eq!(list[0]["roles"], json!(["staff", "team-leads"]));
        assert_eq!(list[0]["elements"], json!(["review"]));

        create_element(&app, "review", "Review request").await;
        let (status, _) = save_and_deploy(&app, &holiday, &xml).await;
        assert_eq!(status, StatusCode::CREATED);
        let (_, elements) = send(&app, Method::GET, "/elements", STAFF, None).await;
        assert_eq!(elements[0]["processCount"], 1);

        // Who may not edit sees what the deployed version uses.
        let (_, list) = send(
            &app,
            Method::GET,
            "/processes?role=team-leads",
            NO_ROLE,
            None,
        )
        .await;
        assert_eq!(names(&list), [json!("Holiday")]);
        let (_, list) = send(&app, Method::GET, "/processes?q=EXP", NO_ROLE, None).await;
        assert_eq!(names(&list), [json!("Expenses")]);
        assert_eq!(list[0]["elements"], json!([]));
        // The text also finds processes by the names of their elements.
        let (_, list) = send(&app, Method::GET, "/processes?q=review%20REQ", STAFF, None).await;
        assert_eq!(names(&list), [json!("Holiday")]);
        let (_, list) = send(&app, Method::GET, "/processes?element=ghost", STAFF, None).await;
        assert_eq!(list, json!([]));
    }

    #[sqlx::test(migrations = false)]
    async fn fills_usage_of_processes_from_before_the_catalog(
        pool: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options.clone()).await;
        let id = create(&app, "Holiday").await;
        save_and_deploy(&app, &id, APPROVAL).await;
        let pool = pool
            .connect_with(options.options([("search_path", "store")]))
            .await
            .unwrap();
        sqlx::query(
            "UPDATE processes SET draft_roles = '{}', version_roles = '{}', usage_known = false",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(db::backfill_usage(&pool).await.unwrap(), 1);
        assert_eq!(db::backfill_usage(&pool).await.unwrap(), 0);
        let (_, list) = send(&app, Method::GET, "/processes?role=staff", NO_ROLE, None).await;
        assert_eq!(list[0]["name"], "Holiday");
    }

    #[sqlx::test(migrations = false)]
    async fn tells_who_may_start_the_latest_version(
        pool: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options.clone()).await;
        let id = create(&app, "Holiday").await;
        let path = format!("/processes/{id}");
        let (_, process) = send(&app, Method::GET, &path, STAFF, None).await;
        assert_eq!(
            process.get("startRole"),
            None,
            "nothing to start before the first deploy"
        );
        save_and_deploy(&app, &id, APPROVAL).await;
        let (_, process) = send(&app, Method::GET, &path, NO_ROLE, None).await;
        assert_eq!(process["startRole"], "staff");

        // Processes deployed before it was kept get it when the Store starts.
        let pool = pool
            .connect_with(options.options([("search_path", "store")]))
            .await
            .unwrap();
        sqlx::query("UPDATE processes SET version_start_role = NULL")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(db::backfill_start_roles(&pool).await.unwrap(), 1);
        assert_eq!(db::backfill_start_roles(&pool).await.unwrap(), 0);
        let (_, process) = send(&app, Method::GET, &path, NO_ROLE, None).await;
        assert_eq!(process["startRole"], "staff");
    }

    #[sqlx::test(migrations = false)]
    async fn tells_the_engine_the_latest_deployment(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let id = create(&app, "Holiday").await;
        let path = format!("/internal/processes/{id}/deployment");
        let (status, body) = send(&app, Method::GET, &path, NOBODY, None).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("not_deployed"))
        );

        save_and_deploy(&app, &id, APPROVAL).await;
        // A changed draft, because an unchanged one is not deployed again.
        let (status, _) = save_and_deploy(&app, &id, &format!("{APPROVAL}<!-- 2 -->")).await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, body) = send(&app, Method::GET, &path, NOBODY, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["version"], 2);
        assert_eq!(body["name"], "Holiday");
        assert_eq!(body["ownerRole"], "staff");
        assert_eq!(body["archived"], false);
        assert!(body["xml"].as_str().unwrap().contains("bpmn:definitions"));
        let (status, _) = send(
            &app,
            Method::GET,
            "/internal/processes/x/deployment",
            NOBODY,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn flows_show_how_long_their_cases_really_take(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let (app, involved) = app_with_involvement(options).await;
        let id = create(&app, "Urlaub").await;
        let other = create(&app, "Bestellung").await;
        let times = crate::involvement::RunTimes {
            instances: Some(crate::involvement::Average {
                days: 3.5,
                hours: 28.0,
                count: 12,
            }),
            tasks: [(
                "Approve".to_owned(),
                crate::involvement::Average {
                    days: 1.5,
                    hours: 12.0,
                    count: 14,
                },
            )]
            .into(),
        };
        involved
            .lock()
            .unwrap()
            .run_times
            .insert(Uuid::parse_str(&id).unwrap(), times);

        let uri = format!("/processes/{id}/run-times");
        let (status, body) = send(&app, Method::GET, &uri, NO_ROLE, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({
                "instances": { "days": 3.5, "hours": 28.0, "count": 12 },
                "tasks": { "Approve": { "days": 1.5, "hours": 12.0, "count": 14 } }
            })
        );
        let (_, nothing) = send(
            &app,
            Method::GET,
            &format!("/processes/{other}/run-times"),
            NO_ROLE,
            None,
        )
        .await;
        assert_eq!(nothing, json!({ "tasks": {} }), "nothing done yet");

        // Only for those who see the flow in full.
        let lock = Some(json!({ "visibility": "locked" }).to_string());
        assert_eq!(
            send(
                &app,
                Method::PATCH,
                &format!("/processes/{id}"),
                STAFF,
                lock
            )
            .await
            .0,
            StatusCode::OK
        );
        let (status, body) = send(&app, Method::GET, &uri, NO_ROLE, None).await;
        assert_eq!(
            (status, &body["error"]),
            (StatusCode::NOT_FOUND, &json!("process_not_found"))
        );
        assert_eq!(
            send(&app, Method::GET, &uri, STAFF, None).await.0,
            StatusCode::OK
        );
        let (status, _) = send(&app, Method::GET, "/processes/x/run-times", STAFF, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "no flow id");

        // The exporter gets them with every flow.
        let (_, flows) = send(&app, Method::GET, "/internal/export/flows", NOBODY, None).await;
        let flow = |id: &str| {
            flows
                .as_array()
                .unwrap()
                .iter()
                .find(|flow| flow["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(flow(&id)["runTimes"]["instances"]["days"], json!(3.5));
        assert!(flow(&other).get("runTimes").is_none(), "{flows}");
    }

    #[sqlx::test(migrations = false)]
    async fn secret_processes_are_seen_only_by_those_involved(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let (app, involved) = app_with_involvement(options).await;
        let id = create(&app, "Geheim").await;
        let uri = format!("/processes/{id}");
        let lock = |visibility: &str| Some(json!({ "visibility": visibility }).to_string());
        let draft = |xml: &str| {
            let (app, uri, xml) = (app.clone(), format!("{uri}/draft"), xml.to_owned());
            async move { send(&app, Method::PUT, &uri, STAFF, Some(xml)).await.0 }
        };
        let open_to_everyone =
            APPROVAL.replace(r#"flowy:role="staff""#, r#"flowy:role="everyone""#);

        // Nothing may be open to everyone in a secret (or locked) process.
        assert_eq!(draft(&open_to_everyone).await, StatusCode::NO_CONTENT);
        let (status, body) = send(&app, Method::PATCH, &uri, STAFF, lock("secret")).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("everyone_in_locked_process")
            )
        );
        assert_eq!(body["details"]["elementIds"], json!(["Request", "Start"]));

        create_element(&app, "review", "Review").await;
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Review""#,
            r#"<bpmn:userTask flowy:element="review" id="Review""#,
        );
        let (status, _) = save_and_deploy(&app, &id, &xml).await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, body) = send(&app, Method::PATCH, &uri, STAFF, lock("secret")).await;
        assert_eq!(
            (status, body["visibility"].as_str()),
            (StatusCode::OK, Some("secret"))
        );

        // Owner role, lane roles and admins see it; others not even that it exists.
        let listed = |caller: &'static [(&'static str, &'static str)]| {
            let app = app.clone();
            async move {
                let (_, list) = send(&app, Method::GET, "/processes", caller, None).await;
                list.as_array()
                    .unwrap()
                    .iter()
                    .any(|process| process["name"] == "Geheim")
            }
        };
        assert!(listed(STAFF).await && listed(LEAD).await && listed(ADMIN).await);
        assert!(!listed(NO_ROLE).await);
        for path in [
            uri.clone(),
            format!("{uri}/versions"),
            format!("{uri}/versions/1"),
        ] {
            let (status, _) = send(&app, Method::GET, &path, NO_ROLE, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        let (status, _) = send(&app, Method::PATCH, &uri, NO_ROLE, lock("public")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // The catalog does not give it away.
        let count = |caller: &'static [(&'static str, &'static str)]| {
            let app = app.clone();
            async move {
                send(&app, Method::GET, "/elements", caller, None).await.1[0]["processCount"]
                    .clone()
            }
        };
        assert_eq!(
            (count(LEAD).await, count(NO_ROLE).await),
            (json!(1), json!(0))
        );

        // Taking part through an instance (e.g. as supervisor) shows it.
        involved
            .lock()
            .unwrap()
            .processes
            .insert("eve".to_owned(), vec![Uuid::parse_str(&id).unwrap()]);
        assert!(listed(NO_ROLE).await);
        assert_eq!(count(NO_ROLE).await, json!(1));

        // A secret process cannot be deployed with a lane of everyone.
        let (status, body) = save_and_deploy(&app, &id, &open_to_everyone).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["details"][0]["code"], "everyone_in_locked_process");
        let check = |query: &str| {
            let (app, uri, xml) = (
                app.clone(),
                format!("/validate{query}"),
                open_to_everyone.clone(),
            );
            async move { send(&app, Method::POST, &uri, STAFF, Some(xml)).await.1["valid"].clone() }
        };
        assert_eq!(
            (
                check("").await,
                check("?visibility=locked").await,
                check("?visibility=secret").await
            ),
            (json!(true), json!(false), json!(false))
        );

        // Public again, everyone sees it.
        let (status, _) = send(&app, Method::PATCH, &uri, STAFF, lock("public")).await;
        assert_eq!(status, StatusCode::OK);
        involved.lock().unwrap().processes.clear();
        assert!(listed(NO_ROLE).await);
    }
    #[sqlx::test(migrations = false)]
    async fn locked_processes_show_others_only_their_title(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let (app, _) = app_with_involvement(options).await;
        let laptop = create(&app, "Laptop").await;
        assert_eq!(
            save_and_deploy(&app, &laptop, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let uri = format!("/processes/{laptop}");
        let visibility = |value: &str| Some(json!({ "visibility": value }).to_string());
        let (status, body) = send(&app, Method::PATCH, &uri, STAFF, visibility("locked")).await;
        assert_eq!(
            (status, body["titleOnly"].clone()),
            (StatusCode::OK, json!(false))
        );

        // Others do not find it in the list (issue #105), only when they look
        // for flows to call: the title, nothing more, and not its content.
        let (_, list) = send(&app, Method::GET, "/processes", NO_ROLE, None).await;
        assert!(
            list.as_array()
                .unwrap()
                .iter()
                .all(|process| process["name"] != "Laptop"),
            "{list}"
        );
        let (_, mine) = send(&app, Method::GET, "/processes", STAFF, None).await;
        assert!(
            mine.as_array()
                .unwrap()
                .iter()
                .any(|process| process["name"] == "Laptop")
        );
        let (_, list) = send(&app, Method::GET, "/processes?callable=true", NO_ROLE, None).await;
        let entry = list
            .as_array()
            .unwrap()
            .iter()
            .find(|process| process["name"] == "Laptop")
            .unwrap()
            .clone();
        assert_eq!(entry["titleOnly"], true);
        assert_eq!(entry["visibility"], "locked");
        assert_eq!(entry["roles"], json!([]));
        assert_eq!(entry["latestVersion"], 1);
        let (status, body) = send(&app, Method::GET, &uri, NO_ROLE, None).await;
        assert_eq!(
            (status, body["titleOnly"].clone()),
            (StatusCode::OK, json!(true))
        );
        for path in [
            format!("{uri}/versions"),
            format!("{uri}/versions/1"),
            format!("{uri}/draft"),
        ] {
            let (status, _) = send(&app, Method::GET, &path, NO_ROLE, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }

        // Other flows may call it; once secret, not any more.
        let calling = create(&app, "Neue Mitarbeiterin").await;
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
            &format!(r#"<bpmn:callActivity id="Request" name="Laptop bestellen" flowy:process="{laptop}" />"#),
        );
        assert_eq!(
            save_and_deploy(&app, &calling, &xml).await.0,
            StatusCode::CREATED
        );
        let (status, _) = send(&app, Method::GET, "/conflicts", ADMIN, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            send(&app, Method::GET, "/conflicts", ADMIN, None).await.1,
            json!([])
        );
        send(&app, Method::PATCH, &uri, STAFF, visibility("secret")).await;
        let (status, body) = send(&app, Method::POST, "/validate", STAFF, Some(xml)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["problems"][0]["code"], "unknown_called_flow");

        // Admins learn about the call that goes nowhere; nobody else may ask.
        let (_, conflicts) = send(&app, Method::GET, "/conflicts", ADMIN, None).await;
        assert_eq!(
            conflicts,
            json!([{
                "processId": calling,
                "processName": "Neue Mitarbeiterin",
                "taskId": "Request",
                "taskName": "Laptop bestellen",
                "calledId": laptop,
                "called": laptop,
                "calledName": "Laptop",
                "reason": "secret",
            }])
        );
        let (status, _) = send(&app, Method::GET, "/conflicts", STAFF, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = false)]
    async fn flows_can_be_only_documented(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let laptop = create(&app, "Laptop").await;
        assert_eq!(
            save_and_deploy(&app, &laptop, APPROVAL).await.0,
            StatusCode::CREATED
        );
        let calling = create(&app, "Neue Mitarbeiterin").await;
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
            r#"<bpmn:callActivity id="Request" name="Laptop" calledElement="laptop" />"#,
        );
        assert_eq!(
            save_and_deploy(&app, &calling, &xml).await.0,
            StatusCode::CREATED
        );

        // Only documented: said in the flow and in its BPMN (issue #153).
        let uri = format!("/processes/{laptop}");
        let only = Some(json!({ "documentationOnly": true }).to_string());
        let (status, process) = send(&app, Method::PATCH, &uri, STAFF, only).await;
        assert_eq!(
            (status, &process["documentationOnly"]),
            (StatusCode::OK, &json!(true))
        );
        let draft_uri = format!("/processes/{laptop}/draft");
        let draft = || async {
            let (_, body) = send(&app, Method::GET, &draft_uri, STAFF, None).await;
            body.as_str().unwrap_or_default().to_owned()
        };
        assert!(draft().await.contains(r#"isExecutable="false""#));
        // Whatever a saved draft says, the setting wins.
        let saved = send(
            &app,
            Method::PUT,
            &draft_uri,
            STAFF,
            Some(APPROVAL.to_owned()),
        )
        .await;
        assert_eq!(saved.0, StatusCode::NO_CONTENT);
        assert!(draft().await.contains(r#"isExecutable="false""#));
        let (_, deployment) = send(
            &app,
            Method::GET,
            &format!("/internal/processes/{laptop}/deployment"),
            NOBODY,
            None,
        )
        .await;
        assert_eq!(
            deployment["documentationOnly"],
            json!(true),
            "the engine starts none"
        );

        // Nobody calls it: refused on deploy, listed for admins; the editor
        // leaves it out of its picker but still lists it as a flow.
        let (_, list) = send(&app, Method::GET, "/processes?callable=true", STAFF, None).await;
        let entry = list
            .as_array()
            .unwrap()
            .iter()
            .find(|process| process["name"] == "Laptop");
        assert_eq!(
            entry.map(|process| &process["documentationOnly"]),
            Some(&json!(true))
        );
        let (_, body) = send(&app, Method::POST, "/validate", STAFF, Some(xml)).await;
        assert_eq!(body["problems"][0]["code"], "unknown_called_flow");
        let (_, conflicts) = send(&app, Method::GET, "/conflicts", ADMIN, None).await;
        assert_eq!(conflicts[0]["reason"], "documentation", "{conflicts}");

        // Started again, as before.
        let again = Some(json!({ "documentationOnly": false }).to_string());
        let (_, process) = send(&app, Method::PATCH, &uri, STAFF, again).await;
        assert_eq!(process["documentationOnly"], json!(false));
        assert!(draft().await.contains(r#"isExecutable="true""#));
        assert_eq!(
            send(&app, Method::GET, "/conflicts", ADMIN, None).await.1,
            json!([])
        );
    }

    #[sqlx::test(migrations = false)]
    async fn the_directory_learns_which_flows_use_a_role(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let leave = create(&app, "Urlaub").await;
        let (status, _) = send(
            &app,
            Method::PUT,
            &format!("/processes/{leave}/draft"),
            STAFF,
            Some(APPROVAL.to_owned()),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        create(&app, "Reise").await;
        let usage = |key: &'static str| {
            let app = app.clone();
            async move {
                send(
                    &app,
                    Method::GET,
                    &format!("/internal/roles/{key}/usage"),
                    NOBODY,
                    None,
                )
                .await
                .1
            }
        };
        // Owner of both, lane of one, used by none.
        let names = |usage: &Value| -> Vec<String> {
            usage["usedBy"]
                .as_array()
                .unwrap()
                .iter()
                .map(|used| used["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(&usage("staff").await), ["Reise", "Urlaub"]);
        assert_eq!(names(&usage("team-leads").await), ["Urlaub"]);
        assert_eq!(names(&usage("ghosts").await), Vec::<String>::new());
    }
}
