//! HTTP API of the directory, described in `openapi.yaml`.
//!
//! `/internal/enrich` is called by the gateway only; Caddy routes clients to
//! `/directory/*` and never to `/internal/*`.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::header::ACCEPT_LANGUAGE;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use flowy_runtime::{
    ApiError, EVERYONE_ROLE, Identity, Language, Scope, USER_ADMIN_HEADER, USER_ROLES_HEADER,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::BTreeMap;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::db::{self, DeputyRow, PersonRow, RoleRow, UserRow};

/// Longest accepted role name, in characters.
const MAX_ROLE_NAME_CHARS: usize = 100;
/// Longest accepted role key, in characters.
const MAX_ROLE_KEY_CHARS: usize = 63;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// Group at the login provider whose members are admins.
    pub admin_group: String,
    /// Asks who still uses a role before it is deleted (issue #69).
    pub role_usage: RoleUsage,
}

/// Where the directory asks who uses a role: `ROLE_USAGE_URL` with `{key}`,
/// answering `{"usedBy": [{"name": …}]}`. The directory knows nothing about
/// what uses roles; an app such as the BPMN Store answers. Without a URL any
/// role may be deleted.
#[derive(Clone)]
pub enum RoleUsage {
    None,
    Http {
        client: reqwest::Client,
        url: String,
    },
    #[cfg(test)]
    Fixed(std::collections::HashMap<String, Vec<String>>),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    used_by: Vec<UsedBy>,
}

#[derive(Debug, Deserialize, Serialize)]
struct UsedBy {
    name: String,
}

impl RoleUsage {
    pub fn from_env() -> Self {
        match std::env::var("ROLE_USAGE_URL") {
            Ok(url) if !url.trim().is_empty() => Self::Http {
                client: reqwest::Client::new(),
                url: url.trim().to_owned(),
            },
            _ => Self::None,
        }
    }

    /// Names of what uses the role; `Err` if that cannot be found out now.
    async fn used_by(&self, key: &str) -> Result<Vec<String>, ApiError> {
        let unavailable = |error: &dyn std::fmt::Display| {
            tracing::warn!(%error, "asking who uses a role failed");
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "usage_unavailable",
                "Whether the role is still used cannot be checked right now.",
            )
        };
        match self {
            Self::None => Ok(Vec::new()),
            Self::Http { client, url } => {
                let usage: Usage = client
                    .get(url.replace("{key}", key))
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|error| unavailable(&error))?
                    .json()
                    .await
                    .map_err(|error| unavailable(&error))?;
                Ok(usage.used_by.into_iter().map(|used| used.name).collect())
            }
            #[cfg(test)]
            Self::Fixed(usage) => Ok(usage.get(key).cloned().unwrap_or_default()),
        }
    }
}

pub fn router(state: AppState) -> Router {
    let public = Router::new()
        .route("/directory/me", get(me))
        .route("/directory/me/language", put(set_language))
        .route(
            "/directory/me/deputies",
            get(list_deputies).post(add_deputy),
        )
        .route("/directory/me/deputies/{id}", delete(remove_deputy))
        .route("/directory/people", get(list_people))
        .route("/directory/roles", get(list_roles).post(create_role))
        .route(
            "/directory/roles/{key}",
            patch(rename_role).delete(delete_role),
        )
        .route("/directory/roles/{key}/restore", post(restore_role))
        .route("/directory/users", get(list_users))
        .route("/directory/users/{id}/roles", put(set_user_roles))
        .route("/directory/users/{id}/supervisor", put(set_supervisor));
    Router::new()
        .route("/internal/enrich", get(enrich))
        .route("/internal/roles", get(role_keys))
        .route("/internal/role-names", get(role_names))
        .route("/internal/roles/{key}/members", get(role_members))
        .route("/internal/users/{id}", get(internal_user))
        .route("/internal/users/languages", post(user_languages))
        .route("/internal/users/{id}/deputies", get(active_deputies))
        .route("/internal/users/{id}/represented", get(represented))
        .route("/internal/users/{id}/reports", get(reports))
        .merge(flowy_runtime::scope::guard_keys(public, write_scope))
        .with_state(state)
}

/// What an API key needs for each write route (ADR 24): own deputies are
/// work, roles and people are admin work.
fn write_scope(method: &Method, path: &str) -> Option<Scope> {
    match (method.as_str(), path) {
        ("POST", "/directory/me/deputies")
        | ("DELETE", "/directory/me/deputies/{id}")
        | ("PUT", "/directory/me/language") => Some(Scope::Work),
        ("POST", "/directory/roles" | "/directory/roles/{key}/restore")
        | ("PATCH" | "DELETE", "/directory/roles/{key}")
        | ("PUT", "/directory/users/{id}/roles" | "/directory/users/{id}/supervisor") => {
            Some(Scope::Admin)
        }
        _ => None,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Role {
    key: String,
    name: String,
    /// `everyone` is built in: every signed-in user has it, nobody assigns it.
    built_in: bool,
    /// Number of assigned users; `None` for `everyone`.
    member_count: Option<i64>,
    /// In the trash since then (issue #69): hidden from pickers, grants nothing.
    #[serde(with = "time::serde::rfc3339::option")]
    deleted_at: Option<OffsetDateTime>,
}

impl Role {
    fn everyone() -> Self {
        Self {
            key: EVERYONE_ROLE.to_owned(),
            name: "Everyone".to_owned(),
            built_in: true,
            member_count: None,
            deleted_at: None,
        }
    }
}

impl From<RoleRow> for Role {
    fn from(row: RoleRow) -> Self {
        Self {
            key: row.key,
            name: row.name,
            built_in: false,
            member_count: Some(row.member_count),
            deleted_at: row.deleted_at,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String,
    email: Option<String>,
    name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    first_seen_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    last_seen_at: OffsetDateTime,
    /// Keys of the assigned roles (without `everyone`).
    roles: Vec<String>,
    supervisor_id: Option<String>,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        Self {
            id: row.id,
            email: row.email,
            name: row.name,
            first_seen_at: row.first_seen_at,
            last_seen_at: row.last_seen_at,
            roles: row.roles,
            supervisor_id: row.supervisor_id,
        }
    }
}

#[derive(Debug, Serialize)]
struct Person {
    id: String,
    name: Option<String>,
    email: Option<String>,
}

impl From<PersonRow> for Person {
    fn from(row: PersonRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            email: row.email,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Deputy {
    id: Uuid,
    /// Who stands in.
    person: Person,
    #[serde(with = "time::serde::rfc3339")]
    from: OffsetDateTime,
    /// End of the period, exclusive.
    #[serde(with = "time::serde::rfc3339")]
    until: OffsetDateTime,
}

impl From<DeputyRow> for Deputy {
    fn from(row: DeputyRow) -> Self {
        Self {
            id: row.id,
            person: Person {
                id: row.deputy_id,
                name: row.deputy_name,
                email: row.deputy_email,
            },
            from: row.starts_at,
            until: row.ends_at,
        }
    }
}

/// What other services need to know about a user: the supervisor (ADR 10)
/// and how to reach them (ADR 13).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InternalUser {
    id: String,
    name: Option<String>,
    email: Option<String>,
    supervisor_id: Option<String>,
    /// The language texts for them come in: their pick, else their browser's, else German (issue #78).
    language: Language,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Me {
    user_id: String,
    email: Option<String>,
    name: Option<String>,
    is_admin: bool,
    /// All roles of the caller, `everyone` first.
    roles: Vec<Role>,
    /// Set by admins; approves what the caller starts (ADR 10).
    supervisor: Option<Person>,
    /// The language the caller picked for flowy's texts (issue #78); `None`
    /// follows the browser.
    language: Option<Language>,
}

#[derive(Debug, Deserialize)]
struct NewRole {
    key: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct RoleChange {
    name: String,
}

#[derive(Debug, Deserialize)]
struct RoleAssignment {
    roles: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SupervisorAssignment {
    /// `null` removes the supervisor.
    supervisor_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewDeputy {
    deputy_id: String,
    #[serde(with = "time::serde::rfc3339")]
    from: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    until: OffsetDateTime,
}

/// For the gateway: records the caller and answers with roles and admin flag as headers.
async fn enrich(
    State(state): State<AppState>,
    caller: Identity,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let is_admin = match &caller.key_scopes {
        // A browser session: the login provider's groups decide, and are noted
        // for the person's keys.
        None => {
            db::touch_user(
                &state.pool,
                &caller.user_id,
                caller.email.as_deref(),
                caller.name.as_deref(),
            )
            .await?;
            // Texts made on the server follow the browser until the person picks (issue #78).
            if let Some(language) = headers
                .get(ACCEPT_LANGUAGE)
                .and_then(|value| value.to_str().ok())
                .and_then(Language::from_accept_language)
            {
                db::note_browser_language(&state.pool, &caller.user_id, language).await?;
            }
            let is_admin = caller.is_in_group(&state.admin_group);
            db::note_admin(&state.pool, &caller.user_id, is_admin).await?;
            is_admin
        }
        // An API key carries name and e-mail of its creation, which must not
        // overwrite newer ones; it is admin only with the scope "admin" (ADR 24).
        Some(scopes) => {
            db::touch_user(&state.pool, &caller.user_id, None, None).await?;
            scopes.iter().any(|scope| scope == Scope::Admin.key())
                && db::was_admin(&state.pool, &caller.user_id).await?
        }
    };
    let mut roles = vec![EVERYONE_ROLE.to_owned()];
    roles.extend(db::role_keys_of(&state.pool, &caller.user_id).await?);

    let header =
        |value: String| HeaderValue::from_str(&value).map_err(|error| ApiError::internal(&error));
    let headers = [
        (
            HeaderName::from_static(USER_ROLES_HEADER),
            header(roles.join(","))?,
        ),
        (
            HeaderName::from_static(USER_ADMIN_HEADER),
            header(is_admin.to_string())?,
        ),
    ];
    Ok((StatusCode::NO_CONTENT, headers).into_response())
}

/// For other services: keys of all roles, so they can check references (e.g. lanes).
async fn role_keys(State(state): State<AppState>) -> Result<Json<Vec<String>>, ApiError> {
    let mut keys = vec![EVERYONE_ROLE.to_owned()];
    keys.extend(
        db::list_roles(&state.pool)
            .await?
            .into_iter()
            .filter(|role| role.deleted_at.is_none())
            .map(|role| role.key),
    );
    Ok(Json(keys))
}

/// For other services: the name of every role by key, those in the trash
/// included, since flows that use them keep working (ADR 17).
async fn role_names(
    State(state): State<AppState>,
) -> Result<Json<BTreeMap<String, String>>, ApiError> {
    let mut names = BTreeMap::from([(EVERYONE_ROLE.to_owned(), Role::everyone().name)]);
    names.extend(
        db::list_roles(&state.pool)
            .await?
            .into_iter()
            .map(|role| (role.key, role.name)),
    );
    Ok(Json(names))
}

/// For other services: a user's supervisor, e.g. to assign an approval.
async fn internal_user(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<InternalUser>, ApiError> {
    let row = db::find_user(&state.pool, &id)
        .await?
        .ok_or_else(user_not_found)?;
    Ok(Json(InternalUser {
        language: row.language(),
        id: row.id,
        name: row.name,
        email: row.email,
        supervisor_id: row.supervisor_id,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguagesRequest {
    users: Vec<String>,
}

/// Most users one request asks the languages of; notify's recipients of one notification.
const MAX_LANGUAGE_USERS: usize = 2000;

/// For other services: the language texts come in for each user, e.g. to
/// notify a role's members each in theirs (issue #78). Users the directory
/// does not know are left out; they get German.
async fn user_languages(
    State(state): State<AppState>,
    body: Result<Json<LanguagesRequest>, JsonRejection>,
) -> Result<Json<BTreeMap<String, Language>>, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    if request.users.len() > MAX_LANGUAGE_USERS {
        return Err(ApiError::unprocessable(
            "too_many_users",
            format!("At most {MAX_LANGUAGE_USERS} users per request."),
        ));
    }
    Ok(Json(
        db::languages(&state.pool, &request.users)
            .await?
            .into_iter()
            .collect(),
    ))
}

/// For other services: ids of the members of a role, e.g. to notify them
/// (ADR 13). `everyone` is not a stored role, so it has no members here.
async fn role_members(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(db::role_member_ids(&state.pool, &key).await?))
}

/// For other services: ids of the people standing in for a user right now.
async fn active_deputies(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    if !db::user_exists(&state.pool, &id).await? {
        return Err(user_not_found());
    }
    Ok(Json(db::active_deputy_ids(&state.pool, &id).await?))
}

/// For other services: ids of the people whose supervisor the user is.
async fn reports(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    if !db::user_exists(&state.pool, &id).await? {
        return Err(user_not_found());
    }
    Ok(Json(db::report_ids(&state.pool, &id).await?))
}

/// For other services: ids of the people a user stands in for right now.
async fn represented(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    if !db::user_exists(&state.pool, &id).await? {
        return Err(user_not_found());
    }
    Ok(Json(db::represented_ids(&state.pool, &id).await?))
}

async fn me(State(state): State<AppState>, caller: Identity) -> Result<Json<Me>, ApiError> {
    let mut roles = vec![Role::everyone()];
    for key in db::role_keys_of(&state.pool, &caller.user_id).await? {
        if let Some(row) = db::find_role(&state.pool, &key).await? {
            roles.push(row.into());
        }
    }
    let user = db::find_user(&state.pool, &caller.user_id).await?;
    let language = user
        .as_ref()
        .and_then(|user| user.language.as_deref())
        .and_then(Language::from_code);
    let supervisor = match user.and_then(|user| user.supervisor_id) {
        Some(id) => db::find_person(&state.pool, &id).await?.map(Person::from),
        None => None,
    };
    Ok(Json(Me {
        user_id: caller.user_id,
        email: caller.email,
        name: caller.name,
        is_admin: caller.is_admin,
        roles,
        supervisor,
        language,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageChoice {
    /// `null` to follow the browser again; required, so a body without it
    /// does not reset the pick by accident.
    #[serde(deserialize_with = "present")]
    language: Option<Language>,
}

/// Reads a field that must be there but may be `null`; serde would treat a
/// missing `Option` field as `null`.
fn present<'de, D: serde::Deserializer<'de>>(field: D) -> Result<Option<Language>, D::Error> {
    Option::deserialize(field)
}

/// The caller picks the language of flowy's texts (issue #78).
async fn set_language(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<LanguageChoice>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(choice) = body.map_err(|rejection| invalid_json(&rejection))?;
    if !db::set_language(&state.pool, &caller.user_id, choice.language).await? {
        return Err(user_not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct PeopleQuery {
    /// Only members of this role, e.g. to assign a task (issue #80).
    role: Option<String>,
}

/// Every signed-in user may list people, to pick a deputy or whom to assign a task.
async fn list_people(
    State(state): State<AppState>,
    _caller: Identity,
    Query(query): Query<PeopleQuery>,
) -> Result<Json<Vec<Person>>, ApiError> {
    let rows = db::list_people(&state.pool, query.role.as_deref()).await?;
    Ok(Json(rows.into_iter().map(Person::from).collect()))
}

/// The caller's deputies whose period has not ended yet.
async fn list_deputies(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<Deputy>>, ApiError> {
    let rows = db::list_deputies(&state.pool, &caller.user_id).await?;
    Ok(Json(rows.into_iter().map(Deputy::from).collect()))
}

async fn add_deputy(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewDeputy>, JsonRejection>,
) -> Result<(StatusCode, Json<Deputy>), ApiError> {
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    if new.deputy_id == caller.user_id {
        return Err(ApiError::unprocessable(
            "invalid_deputy",
            "Nobody can stand in for themselves.",
        ));
    }
    if new.until <= new.from || new.until <= OffsetDateTime::now_utc() {
        return Err(ApiError::unprocessable(
            "invalid_period",
            "The period must end after it starts, and in the future.",
        ));
    }
    if !db::user_exists(&state.pool, &caller.user_id).await? {
        return Err(user_not_found());
    }
    if !db::user_exists(&state.pool, &new.deputy_id).await? {
        return Err(unknown_user());
    }
    let row = db::insert_deputy(
        &state.pool,
        &caller.user_id,
        &new.deputy_id,
        new.from,
        new.until,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

async fn remove_deputy(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let not_found = || ApiError::not_found("deputy_not_found", "You have no deputy with this id.");
    let id = Uuid::parse_str(&id).map_err(|_| not_found())?;
    if db::delete_deputy(&state.pool, &caller.user_id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

/// Every signed-in user may list roles, for example to pick the role of a lane.
async fn list_roles(
    State(state): State<AppState>,
    _caller: Identity,
) -> Result<Json<Vec<Role>>, ApiError> {
    let mut roles = vec![Role::everyone()];
    roles.extend(
        db::list_roles(&state.pool)
            .await?
            .into_iter()
            .map(Role::from),
    );
    Ok(Json(roles))
}

async fn create_role(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<NewRole>, JsonRejection>,
) -> Result<(StatusCode, Json<Role>), ApiError> {
    require_admin(&caller)?;
    let Json(new) = body.map_err(|rejection| invalid_json(&rejection))?;
    let key = valid_key(&new.key)?;
    let name = valid_name(&new.name)?;
    let row = db::insert_role(&state.pool, key, name, &caller.user_id)
        .await?
        .ok_or_else(|| {
            ApiError::conflict(
                "role_exists",
                format!("A role with the key {key:?} exists already."),
            )
        })?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

async fn rename_role(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
    body: Result<Json<RoleChange>, JsonRejection>,
) -> Result<Json<Role>, ApiError> {
    require_admin(&caller)?;
    if key == EVERYONE_ROLE {
        return Err(built_in_role());
    }
    let Json(change) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = valid_name(&change.name)?;
    if !db::rename_role(&state.pool, &key, name).await? {
        return Err(role_not_found());
    }
    db::find_role(&state.pool, &key)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(role_not_found)
}

/// Puts an unused role into the trash for a week (issue #69); admins only.
async fn delete_role(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&caller)?;
    if key == EVERYONE_ROLE {
        return Err(built_in_role());
    }
    let role = db::find_role(&state.pool, &key)
        .await?
        .filter(|role| role.deleted_at.is_none())
        .ok_or_else(role_not_found)?;
    let used_by = state.role_usage.used_by(&role.key).await?;
    if !used_by.is_empty() {
        return Err(ApiError::conflict(
            "role_in_use",
            format!("The role is still used by {}.", used_by.join(", ")),
        )
        .with_details(&serde_json::json!({ "usedBy": used_by })));
    }
    db::delete_role(&state.pool, &key, &caller.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a role out of the trash, with its memberships; admins only.
async fn restore_role(
    State(state): State<AppState>,
    caller: Identity,
    Path(key): Path<String>,
) -> Result<Json<Role>, ApiError> {
    require_admin(&caller)?;
    if !db::restore_role(&state.pool, &key).await? {
        return Err(role_not_found());
    }
    db::find_role(&state.pool, &key)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(role_not_found)
}

async fn list_users(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<User>>, ApiError> {
    require_admin(&caller)?;
    let rows = db::list_users(&state.pool).await?;
    Ok(Json(rows.into_iter().map(User::from).collect()))
}

/// Replaces the roles of a user.
async fn set_user_roles(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<RoleAssignment>, JsonRejection>,
) -> Result<Json<User>, ApiError> {
    require_admin(&caller)?;
    let Json(assignment) = body.map_err(|rejection| invalid_json(&rejection))?;
    let mut keys = assignment.roles;
    keys.sort();
    keys.dedup();
    if keys.iter().any(|key| key == EVERYONE_ROLE) {
        return Err(built_in_role());
    }
    let unknown = db::unknown_roles(&state.pool, &keys).await?;
    if !unknown.is_empty() {
        return Err(
            ApiError::unprocessable("unknown_role", "Some of these roles do not exist.")
                .with_details(&unknown),
        );
    }
    if !db::set_roles(&state.pool, &id, &keys, &caller.user_id).await? {
        return Err(user_not_found());
    }
    db::find_user(&state.pool, &id)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(user_not_found)
}

/// Sets or removes the supervisor of a user (ADR 10).
async fn set_supervisor(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<SupervisorAssignment>, JsonRejection>,
) -> Result<Json<User>, ApiError> {
    require_admin(&caller)?;
    let Json(assignment) = body.map_err(|rejection| invalid_json(&rejection))?;
    let supervisor = assignment.supervisor_id.as_deref();
    if supervisor == Some(id.as_str()) {
        return Err(ApiError::unprocessable(
            "invalid_supervisor",
            "Nobody can be their own supervisor.",
        ));
    }
    if let Some(supervisor) = supervisor
        && !db::user_exists(&state.pool, supervisor).await?
    {
        return Err(unknown_user());
    }
    if !db::set_supervisor(&state.pool, &id, supervisor).await? {
        return Err(user_not_found());
    }
    db::find_user(&state.pool, &id)
        .await?
        .map(|row| Json(row.into()))
        .ok_or_else(user_not_found)
}

fn require_admin(caller: &Identity) -> Result<(), ApiError> {
    if caller.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only admins can manage roles and supervisors.",
        ))
    }
}

/// A key is lowercase letters, digits and hyphens, so it is safe in headers and BPMN.
fn valid_key(key: &str) -> Result<&str, ApiError> {
    let valid = !key.is_empty()
        && key.chars().count() <= MAX_ROLE_KEY_CHARS
        && key.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if key == EVERYONE_ROLE {
        return Err(built_in_role());
    }
    if valid {
        Ok(key)
    } else {
        Err(ApiError::unprocessable(
            "invalid_role_key",
            format!(
                "The key must have 1 to {MAX_ROLE_KEY_CHARS} lowercase letters, digits or hyphens and start with a letter or digit."
            ),
        ))
    }
}

fn valid_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_ROLE_NAME_CHARS {
        Err(ApiError::unprocessable(
            "invalid_role_name",
            format!("The name must have 1 to {MAX_ROLE_NAME_CHARS} characters."),
        ))
    } else {
        Ok(name)
    }
}

fn invalid_json(rejection: &JsonRejection) -> ApiError {
    ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
}

fn built_in_role() -> ApiError {
    ApiError::unprocessable(
        "built_in_role",
        "The role \"everyone\" is built in; every signed-in user has it.",
    )
}

fn role_not_found() -> ApiError {
    ApiError::not_found("role_not_found", "There is no role with this key.")
}

fn unknown_user() -> ApiError {
    ApiError::unprocessable(
        "unknown_user",
        "There is no user with this id; users appear after their first sign-in.",
    )
}

fn user_not_found() -> ApiError {
    ApiError::not_found(
        "user_not_found",
        "There is no user with this id; users appear after their first sign-in.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request, header};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use tower::ServiceExt;

    /// An admin as the gateway forwards them to the public API.
    const ADMIN: &[(&str, &str)] = &[("x-user-id", "ada"), ("x-user-admin", "true")];
    /// A normal user.
    const BOB: &[(&str, &str)] = &[("x-user-id", "bob"), ("x-user-admin", "false")];

    async fn app(options: PgConnectOptions) -> Router {
        let pool = flowy_runtime::postgres::connect_with(options, "directory", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        router(AppState {
            pool,
            admin_group: "flowy-admins".to_owned(),
            role_usage: RoleUsage::Fixed(std::collections::HashMap::from([(
                "hr".to_owned(),
                vec!["Urlaub".to_owned()],
            )])),
        })
    }

    async fn send(
        app: &Router,
        method: Method,
        uri: &str,
        caller: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, axum::http::HeaderMap, Value) {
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
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, json)
    }

    #[sqlx::test(migrations = false)]
    async fn everyone_picks_their_language(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        let (_, _, me) = send(&app, Method::GET, "/directory/me", BOB, None).await;
        assert_eq!(
            me["language"],
            Value::Null,
            "without a pick the browser decides"
        );

        let path = "/directory/me/language";
        let (status, _, _) = send(
            &app,
            Method::PUT,
            path,
            BOB,
            Some(json!({ "language": "en" })),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, _, me) = send(&app, Method::GET, "/directory/me", BOB, None).await;
        assert_eq!(me["language"], "en");
        let (status, _, _) = send(
            &app,
            Method::PUT,
            path,
            BOB,
            Some(json!({ "language": null })),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, _, me) = send(&app, Method::GET, "/directory/me", BOB, None).await;
        assert_eq!(me["language"], Value::Null);

        for wrong in [
            json!({ "language": "fr" }),
            json!({ "language": "EN" }),
            json!({ "lang": "en" }),
            json!({}),
        ] {
            let (status, _, body) = send(&app, Method::PUT, path, BOB, Some(wrong.clone())).await;
            assert!(status.is_client_error(), "{wrong} → {status} {body}");
        }
        // Someone the directory never saw has nothing to set.
        let nobody = &[("x-user-id", "nobody"), ("x-user-admin", "false")];
        let (status, _, _) = send(
            &app,
            Method::PUT,
            path,
            nobody,
            Some(json!({ "language": "en" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // An API key needs the scope "work" for it.
        let key = &[
            ("x-user-id", "bob"),
            ("x-user-admin", "false"),
            ("x-key-scopes", "read"),
        ];
        let (status, _, _) = send(
            &app,
            Method::PUT,
            path,
            key,
            Some(json!({ "language": "en" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = false)]
    async fn services_learn_whose_texts_go_in_which_language(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let language = |user: &str| {
            let app = app.clone();
            let path = format!("/internal/users/{user}");
            async move { send(&app, Method::GET, &path, &[], None).await.2["language"].clone() }
        };
        // Without a pick and without a browser's word: German.
        sign_in(&app, BOB).await;
        assert_eq!(language("bob").await, "de");
        // A browser that prefers English counts until the person picks.
        let english = &[
            ("x-user-id", "ada"),
            ("accept-language", "en-US,en;q=0.9,de;q=0.8"),
        ];
        sign_in(&app, english).await;
        assert_eq!(language("ada").await, "en");
        let (_, _, me) = send(&app, Method::GET, "/directory/me", english, None).await;
        assert_eq!(me["language"], Value::Null, "the browser's word is no pick");
        let path = "/directory/me/language";
        send(
            &app,
            Method::PUT,
            path,
            english,
            Some(json!({ "language": "de" })),
        )
        .await;
        sign_in(&app, english).await;
        assert_eq!(language("ada").await, "de", "a pick wins over the browser");
        // A browser speaking nothing flowy speaks leaves the last word as it was.
        send(
            &app,
            Method::PUT,
            path,
            english,
            Some(json!({ "language": null })),
        )
        .await;
        sign_in(&app, &[("x-user-id", "ada"), ("accept-language", "fr-FR")]).await;
        assert_eq!(language("ada").await, "en");

        // Several at once, e.g. the members of a role; unknown users are left out.
        let body = json!({ "users": ["ada", "bob", "nobody"] });
        let (status, _, languages) = send(
            &app,
            Method::POST,
            "/internal/users/languages",
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(languages, json!({ "ada": "en", "bob": "de" }));
        let body = json!({ "users": vec!["x"; 2001] });
        let (status, _, _) = send(
            &app,
            Method::POST,
            "/internal/users/languages",
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    /// Signs a user in, as the gateway does on every request.
    async fn sign_in(app: &Router, caller: &[(&str, &str)]) -> axum::http::HeaderMap {
        let (status, headers, _) = send(app, Method::GET, "/internal/enrich", caller, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        headers
    }

    async fn create_role(app: &Router, key: &str, name: &str) {
        let body = json!({ "key": key, "name": name });
        let (status, _, _) = send(app, Method::POST, "/directory/roles", ADMIN, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED);
    }

    #[sqlx::test(migrations = false)]
    async fn enrich_records_the_user_and_returns_roles(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let headers = sign_in(
            &app,
            &[
                ("x-user-id", "ada"),
                ("x-user-email", "ada@example.com"),
                ("x-user-name", "Ada"),
                ("x-user-groups", "flowy-admins"),
            ],
        )
        .await;
        assert_eq!(headers["x-user-roles"], "everyone");
        assert_eq!(headers["x-user-admin"], "true");

        sign_in(&app, BOB).await;
        let (_, _, users) = send(&app, Method::GET, "/directory/users", ADMIN, None).await;
        let names: Vec<_> = users
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["id"].clone())
            .collect();
        assert_eq!(names, [json!("ada"), json!("bob")]);
        assert_eq!(users[0]["email"], "ada@example.com");
    }

    #[sqlx::test(migrations = false)]
    async fn enrich_keeps_known_email_for_api_key_requests(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        sign_in(
            &app,
            &[("x-user-id", "ada"), ("x-user-email", "ada@example.com")],
        )
        .await;
        sign_in(&app, &[("x-user-id", "ada")]).await;
        let (_, _, users) = send(&app, Method::GET, "/directory/users", ADMIN, None).await;
        assert_eq!(users[0]["email"], "ada@example.com");
    }

    #[sqlx::test(migrations = false)]
    async fn api_keys_are_admin_only_with_the_admin_scope(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        let ada = &[
            ("x-user-id", "ada"),
            ("x-user-name", "Ada Lovelace"),
            ("x-user-groups", "flowy-admins"),
        ];
        assert_eq!(sign_in(&app, ada).await["x-user-admin"], "true");

        let key = |scopes: &'static str| {
            [
                ("x-user-id", "ada"),
                ("x-user-name", "Ada (old)"),
                ("x-key-scopes", scopes),
            ]
        };
        assert_eq!(
            sign_in(&app, &key("read,work")).await["x-user-admin"],
            "false"
        );
        assert_eq!(
            sign_in(&app, &key("read,admin")).await["x-user-admin"],
            "true"
        );
        let (_, _, users) = send(&app, Method::GET, "/directory/users", ADMIN, None).await;
        assert_eq!(
            users[0]["name"], "Ada Lovelace",
            "a key's old name is not taken over"
        );

        // Out of the admin group at the next sign-in: the key loses it too.
        sign_in(&app, &[("x-user-id", "ada"), ("x-user-groups", "staff")]).await;
        assert_eq!(
            sign_in(&app, &key("read,admin")).await["x-user-admin"],
            "false"
        );
        // Keys of people who never signed in are never admin.
        let ghost = [("x-user-id", "ghost"), ("x-key-scopes", "read,admin")];
        assert_eq!(sign_in(&app, &ghost).await["x-user-admin"], "false");
    }

    #[sqlx::test(migrations = false)]
    async fn api_keys_need_the_scope_of_the_route(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        sign_in(&app, ADMIN).await;
        let admin_key = &[
            ("x-user-id", "ada"),
            ("x-user-admin", "true"),
            ("x-key-scopes", "read,model"),
        ];
        let body = json!({ "key": "leads", "name": "Leads" });
        let (status, _, json) = send(
            &app,
            Method::POST,
            "/directory/roles",
            admin_key,
            Some(body.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(json["error"], "scope_missing");
        let admin_key = &[
            ("x-user-id", "ada"),
            ("x-user-admin", "true"),
            ("x-key-scopes", "read,admin"),
        ];
        let (status, _, _) = send(
            &app,
            Method::POST,
            "/directory/roles",
            admin_key,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let bob_key = &[("x-user-id", "bob"), ("x-key-scopes", "read,work")];
        let (status, _, people) = send(&app, Method::GET, "/directory/people", bob_key, None).await;
        assert_eq!(status, StatusCode::OK, "{people}");
        let deputy = json!({ "deputyId": "ada", "from": "2030-01-01T00:00:00Z", "until": "2030-01-10T00:00:00Z" });
        let (status, _, json) = send(
            &app,
            Method::POST,
            "/directory/me/deputies",
            bob_key,
            Some(deputy),
        )
        .await;
        assert!(status.is_success(), "{json}");
    }

    #[sqlx::test(migrations = false)]
    async fn enrich_rejects_requests_without_user(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        let (status, _, _) = send(&app, Method::GET, "/internal/enrich", &[], None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[sqlx::test(migrations = false)]
    async fn admins_assign_roles_that_reach_the_gateway(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        create_role(&app, "leads", "Team leads").await;
        create_role(&app, "staff", "Staff").await;

        let body = json!({ "roles": ["staff", "leads", "staff"] });
        let (status, _, user) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(user["roles"], json!(["leads", "staff"]));

        let headers = sign_in(&app, BOB).await;
        assert_eq!(headers["x-user-roles"], "everyone,leads,staff");
        assert_eq!(headers["x-user-admin"], "false");

        let body = json!({ "roles": ["leads"] });
        send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            ADMIN,
            Some(body),
        )
        .await;
        let (_, _, me) = send(&app, Method::GET, "/directory/me", BOB, None).await;
        let keys: Vec<_> = me["roles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["key"].clone())
            .collect();
        assert_eq!(keys, [json!("everyone"), json!("leads")]);
        assert_eq!(me["roles"][1]["name"], "Team leads");

        // Other services can list the members of a role (ADR 13).
        let (_, _, members) = send(
            &app,
            Method::GET,
            "/internal/roles/leads/members",
            &[],
            None,
        )
        .await;
        assert_eq!(members, json!(["bob"]));
        let (_, _, members) = send(
            &app,
            Method::GET,
            "/internal/roles/staff/members",
            &[],
            None,
        )
        .await;
        assert_eq!(members, json!([]));
    }

    #[sqlx::test(migrations = false)]
    async fn only_admins_manage_roles(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        let body = json!({ "key": "leads", "name": "Leads" });
        let (status, _, _) = send(&app, Method::POST, "/directory/roles", BOB, Some(body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _, _) = send(&app, Method::GET, "/directory/users", BOB, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let body = json!({ "roles": [] });
        let (status, _, _) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            BOB,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // Everyone may list roles (for pickers).
        let (status, _, roles) = send(&app, Method::GET, "/directory/roles", BOB, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(roles[0]["key"], "everyone");
        assert_eq!(roles[0]["builtIn"], true);
    }

    #[sqlx::test(migrations = false)]
    async fn validates_keys_names_and_assignments(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        let post = |key: &str, name: &str| json!({ "key": key, "name": name });

        let (status, _, body) = send(
            &app,
            Method::POST,
            "/directory/roles",
            ADMIN,
            Some(post("Team Leads", "x")),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_role_key"))
        );
        let (_, _, body) = send(
            &app,
            Method::POST,
            "/directory/roles",
            ADMIN,
            Some(post("everyone", "x")),
        )
        .await;
        assert_eq!(body["error"], "built_in_role");
        let (_, _, body) = send(
            &app,
            Method::POST,
            "/directory/roles",
            ADMIN,
            Some(post("leads", "  ")),
        )
        .await;
        assert_eq!(body["error"], "invalid_role_name");

        create_role(&app, "leads", "Leads").await;
        let (status, _, body) = send(
            &app,
            Method::POST,
            "/directory/roles",
            ADMIN,
            Some(post("leads", "Again")),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("role_exists"))
        );

        let body = json!({ "roles": ["leads", "ghosts"] });
        let (status, _, body) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["details"], json!(["ghosts"]));

        let body = json!({ "roles": ["leads"] });
        let (status, _, body) = send(
            &app,
            Method::PUT,
            "/directory/users/nobody/roles",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::NOT_FOUND, json!("user_not_found"))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn lists_role_keys_for_other_services(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        create_role(&app, "leads", "Leads").await;
        let (status, _, keys) = send(&app, Method::GET, "/internal/roles", &[], None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(keys, json!(["everyone", "leads"]));
    }

    #[sqlx::test(migrations = false)]
    async fn names_roles_for_other_services(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        create_role(&app, "leads", "Teamleitung").await;
        let (status, _, names) = send(&app, Method::GET, "/internal/role-names", &[], None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            names,
            json!({ "everyone": "Everyone", "leads": "Teamleitung" })
        );
    }

    const CARL: &[(&str, &str)] = &[("x-user-id", "carl"), ("x-user-admin", "false")];

    /// A point in time relative to now, as RFC 3339.
    fn in_hours(hours: i64) -> String {
        (OffsetDateTime::now_utc() + time::Duration::hours(hours))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    }

    #[sqlx::test(migrations = false)]
    async fn admins_set_supervisors(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        sign_in(&app, &[("x-user-id", "carl"), ("x-user-name", "Carl")]).await;
        let to = |id: Value| Some(json!({ "supervisorId": id }));

        let (status, _, user) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/supervisor",
            ADMIN,
            to(json!("carl")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(user["supervisorId"], "carl");

        let (_, _, internal) = send(&app, Method::GET, "/internal/users/bob", &[], None).await;
        assert_eq!(
            internal,
            json!({ "id": "bob", "name": null, "email": null, "supervisorId": "carl", "language": "de" })
        );
        let (_, _, me) = send(&app, Method::GET, "/directory/me", BOB, None).await;
        assert_eq!(
            me["supervisor"],
            json!({ "id": "carl", "name": "Carl", "email": null })
        );
        let (_, _, reports) =
            send(&app, Method::GET, "/internal/users/carl/reports", &[], None).await;
        assert_eq!(reports, json!(["bob"]));

        // A supervisor can have a supervisor; nobody is their own.
        let (status, _, _) = send(
            &app,
            Method::PUT,
            "/directory/users/carl/supervisor",
            ADMIN,
            to(json!("bob")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, _, body) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/supervisor",
            ADMIN,
            to(json!("bob")),
        )
        .await;
        assert_eq!(body["error"], "invalid_supervisor");
        let (_, _, body) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/supervisor",
            ADMIN,
            to(json!("ghost")),
        )
        .await;
        assert_eq!(body["error"], "unknown_user");
        let (status, _, _) = send(
            &app,
            Method::PUT,
            "/directory/users/ghost/supervisor",
            ADMIN,
            to(json!("bob")),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/supervisor",
            BOB,
            to(json!("carl")),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (_, _, user) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/supervisor",
            ADMIN,
            to(Value::Null),
        )
        .await;
        assert_eq!(user["supervisorId"], Value::Null);
        let (_, _, me) = send(&app, Method::GET, "/directory/me", BOB, None).await;
        assert_eq!(me["supervisor"], Value::Null);
        let (status, _, _) = send(&app, Method::GET, "/internal/users/ghost", &[], None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn users_manage_their_deputies(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, &[("x-user-id", "bob"), ("x-user-name", "Bob")]).await;
        sign_in(&app, CARL).await;
        sign_in(&app, &[("x-user-id", "dora"), ("x-user-name", "Dora")]).await;
        let deputy = |id: &str, from: i64, until: i64| {
            Some(json!({ "deputyId": id, "from": in_hours(from), "until": in_hours(until) }))
        };

        let (status, _, now) = send(
            &app,
            Method::POST,
            "/directory/me/deputies",
            CARL,
            deputy("bob", -1, 24),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(now["person"]["name"], "Bob");
        let (status, _, _) = send(
            &app,
            Method::POST,
            "/directory/me/deputies",
            CARL,
            deputy("dora", 48, 72),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        // Both are listed; only the running period counts for other services.
        let (_, _, list) = send(&app, Method::GET, "/directory/me/deputies", CARL, None).await;
        let ids: Vec<_> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["person"]["id"].clone())
            .collect();
        assert_eq!(ids, [json!("bob"), json!("dora")]);
        let (_, _, active) = send(
            &app,
            Method::GET,
            "/internal/users/carl/deputies",
            &[],
            None,
        )
        .await;
        assert_eq!(active, json!(["bob"]));

        for (body, error) in [
            (deputy("carl", 0, 24), "invalid_deputy"),
            (deputy("bob", 24, 1), "invalid_period"),
            (deputy("bob", -48, -24), "invalid_period"),
            (deputy("ghost", 0, 24), "unknown_user"),
        ] {
            let (status, _, body) =
                send(&app, Method::POST, "/directory/me/deputies", CARL, body).await;
            assert_eq!(
                (status, body["error"].clone()),
                (StatusCode::UNPROCESSABLE_ENTITY, json!(error))
            );
        }

        // Only the owner removes a deputy.
        let path = format!("/directory/me/deputies/{}", now["id"].as_str().unwrap());
        let (status, _, _) = send(&app, Method::DELETE, &path, BOB, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = send(&app, Method::DELETE, &path, CARL, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, _, active) = send(
            &app,
            Method::GET,
            "/internal/users/carl/deputies",
            &[],
            None,
        )
        .await;
        assert_eq!(active, json!([]));
        let (status, _, _) = send(
            &app,
            Method::DELETE,
            "/directory/me/deputies/not-a-uuid",
            CARL,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn everyone_lists_people(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        sign_in(&app, &[("x-user-id", "z1"), ("x-user-name", "Anna")]).await;
        sign_in(&app, &[("x-user-id", "a1"), ("x-user-name", "Zoe")]).await;
        let (status, _, people) = send(&app, Method::GET, "/directory/people", BOB, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            people,
            json!([
                { "id": "z1", "name": "Anna", "email": null },
                { "id": "a1", "name": "Zoe", "email": null },
            ])
        );
        // Only the members of a role, to assign a task (issue #80).
        create_role(&app, "leads", "Leads").await;
        let roles = Some(json!({ "roles": ["leads"] }));
        send(&app, Method::PUT, "/directory/users/a1/roles", ADMIN, roles).await;
        let (_, _, leads) =
            send(&app, Method::GET, "/directory/people?role=leads", BOB, None).await;
        assert_eq!(leads, json!([{ "id": "a1", "name": "Zoe", "email": null }]));
    }

    #[sqlx::test(migrations = false)]
    async fn renames_roles_but_never_everyone(_: PgPoolOptions, options: PgConnectOptions) {
        let app = app(options).await;
        create_role(&app, "leads", "Leads").await;
        let body = json!({ "name": "Team leads" });
        let (status, _, role) = send(
            &app,
            Method::PATCH,
            "/directory/roles/leads",
            ADMIN,
            Some(body.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(role["name"], "Team leads");
        let (_, _, body_everyone) = send(
            &app,
            Method::PATCH,
            "/directory/roles/everyone",
            ADMIN,
            Some(body.clone()),
        )
        .await;
        assert_eq!(body_everyone["error"], "built_in_role");
        let (status, _, _) = send(
            &app,
            Method::PATCH,
            "/directory/roles/ghosts",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn only_unused_roles_go_to_the_trash_and_come_back(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let app = app(options).await;
        sign_in(&app, BOB).await;
        create_role(&app, "hr", "HR").await;
        create_role(&app, "temp", "Aushilfen").await;
        create_role(&app, "staff", "Staff").await;
        let body = json!({ "roles": ["temp", "staff"] });
        let (status, _, _) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Still used by a flow, built in, or not an admin: refused.
        let (status, _, error) =
            send(&app, Method::DELETE, "/directory/roles/hr", ADMIN, None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(error["error"], "role_in_use");
        assert_eq!(error["details"]["usedBy"], json!(["Urlaub"]));
        let (status, _, _) = send(
            &app,
            Method::DELETE,
            "/directory/roles/everyone",
            ADMIN,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (status, _, _) = send(&app, Method::DELETE, "/directory/roles/temp", BOB, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, _, _) = send(&app, Method::DELETE, "/directory/roles/temp", ADMIN, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _, _) = send(&app, Method::DELETE, "/directory/roles/temp", ADMIN, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // In the trash it grants nothing and cannot be assigned, but the name still resolves.
        let (_, _, roles) = send(&app, Method::GET, "/directory/roles", BOB, None).await;
        let temp = roles
            .as_array()
            .unwrap()
            .iter()
            .find(|role| role["key"] == "temp")
            .unwrap();
        assert!(temp["deletedAt"].is_string());
        let (_, _, keys) = send(&app, Method::GET, "/internal/roles", &[], None).await;
        assert_eq!(keys, json!(["everyone", "hr", "staff"]));
        assert_eq!(sign_in(&app, BOB).await["x-user-roles"], "everyone,staff");
        let (_, _, members) =
            send(&app, Method::GET, "/internal/roles/temp/members", &[], None).await;
        assert_eq!(members, json!([]));
        let body = json!({ "roles": ["temp"] });
        let (status, _, _) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        // Changing other roles keeps the membership for a restore.
        let body = json!({ "roles": [] });
        let (_, _, bob) = send(
            &app,
            Method::PUT,
            "/directory/users/bob/roles",
            ADMIN,
            Some(body),
        )
        .await;
        assert_eq!(bob["roles"], json!([]));

        let (status, _, restored) = send(
            &app,
            Method::POST,
            "/directory/roles/temp/restore",
            ADMIN,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(restored["deletedAt"], Value::Null);
        assert_eq!(sign_in(&app, BOB).await["x-user-roles"], "everyone,temp");
        let (status, _, _) = send(
            &app,
            Method::POST,
            "/directory/roles/temp/restore",
            ADMIN,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
