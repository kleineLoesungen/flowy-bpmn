//! Export rounds against a stand-in for Store, directory and Notion, which
//! records every request to Notion (ADR 25).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::sync::Notify;
use tower::ServiceExt;

use crate::api::{AppState, router};
use crate::sources::Sources;
use crate::worker::Worker;

const URLAUB: &str = "11111111-1111-1111-1111-111111111111";
const GEHALT: &str = "22222222-2222-2222-2222-222222222222";
const GEHEIM: &str = "33333333-3333-3333-3333-333333333333";
const PAGE: &str = "https://www.notion.so/team/Ablaeufe-1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d";
const ADMIN: &[(&str, &str)] = &[("x-user-id", "ada"), ("x-user-admin", "true")];

/// One request Notion got: method, path and body.
type Seen = (String, String, Value);

#[derive(Default)]
struct World {
    flows: Vec<Value>,
    notion: Vec<Seen>,
    headers: Vec<HeaderMap>,
    pages: u32,
    /// Page ids Notion answers 500 for.
    failing: Vec<String>,
    /// The database's columns by name, as Notion keeps them.
    columns: Vec<String>,
    /// The database's views: id and name, in the order of their tabs.
    views: Vec<(String, String)>,
}

/// What a database's columns are called after a change of its data source.
fn change_columns(columns: &mut Vec<String>, change: &Value) {
    for (name, column) in change["properties"].as_object().into_iter().flatten() {
        match column["name"].as_str() {
            Some(new) => {
                if let Some(old) = columns.iter_mut().find(|known| *known == name) {
                    new.clone_into(old);
                }
            }
            None if !columns.contains(name) => columns.push(name.clone()),
            None => {}
        }
    }
}

type Shared = Arc<Mutex<World>>;

fn flow(id: &str, name: &str, visibility: &str, revision: &str) -> Value {
    json!({
        "id": id, "key": name.to_lowercase(), "name": name, "visibility": visibility,
        "description": "Beschreibung", "ownerRole": "staff", "tags": ["Personal"],
        "latestVersion": {
            "number": 1, "createdAt": "2026-12-15T09:30:00Z",
            "throughput": { "days": 3, "without": 0 }, "hasDiagram": id == URLAUB,
        },
        "revision": revision,
    })
}

fn note(world: &Shared, method: &str, path: String, headers: HeaderMap, body: &Bytes) {
    let json = serde_json::from_slice(body)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(body).into_owned()));
    let mut world = world.lock().unwrap();
    world.notion.push((method.to_owned(), path, json));
    world.headers.push(headers);
}

/// What the exporter reads from Store and directory.
fn flowy_routes() -> Router<Shared> {
    Router::new()
        .route("/internal/export/flows", get(|State(world): State<Shared>| async move {
            Json(Value::Array(world.lock().unwrap().flows.clone()))
        }))
        .route("/internal/processes/{id}/deployment", get(|| async {
            Json(json!({ "xml": include_str!("../../../../e2e/leave.bpmn"), "dataFields": [], "callDays": {} }))
        }))
        .route("/internal/processes/{id}/versions/{n}/diagram", get(|| async { "<svg xmlns=\"http://www.w3.org/2000/svg\"/>" }))
        .route("/internal/credentials/{key}", get(|Path(key): Path<String>| async move {
            if key == "notion" { Json(json!({ "value": "secret_test" })).into_response() } else { StatusCode::NOT_FOUND.into_response() }
        }))
        .route("/internal/role-names", get(|| async { Json(json!({ "everyone": "Everyone", "staff": "Mitarbeitende", "antragsteller": "Antragstellende" })) }))
}

/// Notion's views, recording what they get (issues #156, #159).
fn notion_view_routes() -> Router<Shared> {
    Router::new()
        .route("/v1/views", get(|State(world): State<Shared>, headers: HeaderMap| async move {
            note(&world, "GET", "/v1/views".to_owned(), headers, &Bytes::new());
            let views = world.lock().unwrap().views.clone();
            Json(json!({ "results": views.iter().map(|(id, _)| json!({ "object": "view", "id": id })).collect::<Vec<_>>(), "has_more": false }))
        }).post(|State(world): State<Shared>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "POST", "/v1/views".to_owned(), headers, &body);
            let created: Value = serde_json::from_slice(&body).unwrap_or_default();
            let mut world = world.lock().unwrap();
            let id = format!("view-{}", world.views.len() + 1);
            let view = (id.clone(), created["name"].as_str().unwrap_or_default().to_owned());
            if created["position"]["type"] == "start" {
                world.views.insert(0, view);
            } else {
                world.views.push(view);
            }
            Json(json!({ "object": "view", "id": id }))
        }))
        .route("/v1/views/{id}", get(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap| async move {
            note(&world, "GET", format!("/v1/views/{id}"), headers, &Bytes::new());
            let name = world.lock().unwrap().views.iter().find(|(known, _)| *known == id).map(|(_, name)| name.clone());
            match name {
                Some(name) => Json(json!({ "object": "view", "id": id, "name": name })).into_response(),
                None => (StatusCode::NOT_FOUND, Json(json!({ "code": "object_not_found", "message": "gone" }))).into_response(),
            }
        }).patch(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "PATCH", format!("/v1/views/{id}"), headers, &body);
            let change: Value = serde_json::from_slice(&body).unwrap_or_default();
            if let (Some(name), Some(view)) = (change["name"].as_str(), world.lock().unwrap().views.iter_mut().find(|(known, _)| *known == id)) {
                name.clone_into(&mut view.1);
            }
            Json(json!({ "object": "view", "id": id }))
        }).delete(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap| async move {
            note(&world, "DELETE", format!("/v1/views/{id}"), headers, &Bytes::new());
            world.lock().unwrap().views.retain(|(known, _)| *known != id);
            Json(json!({ "object": "view", "id": id }))
        }))
}

/// Notion's databases, recording what they get.
fn notion_database_routes() -> Router<Shared> {
    Router::new().route(
        "/v1/databases/{id}",
        patch(
            |State(world): State<Shared>,
             Path(id): Path<String>,
             headers: HeaderMap,
             body: Bytes| async move {
                note(
                    &world,
                    "PATCH",
                    format!("/v1/databases/{id}"),
                    headers,
                    &body,
                );
                Json(json!({ "id": id }))
            },
        ),
    )
}

/// Notion, recording what it gets.
fn notion_routes() -> Router<Shared> {
    Router::new()
        .route("/v1/databases", post(|State(world): State<Shared>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "POST", "/v1/databases".to_owned(), headers, &body);
            let mut world = world.lock().unwrap();
            let created: Value = serde_json::from_slice(&body).unwrap_or_default();
            world.columns = created["initial_data_source"]["properties"].as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect();
            // Notion makes the database with one table view.
            world.views = vec![("view-1".to_owned(), "Default view".to_owned())];
            Json(json!({ "object": "database", "id": "db-1", "data_sources": [{ "id": "ds-1" }] }))
        }))
        .route("/v1/data_sources/{id}", get(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap| async move {
            note(&world, "GET", format!("/v1/data_sources/{id}"), headers, &Bytes::new());
            let columns = world.lock().unwrap().columns.clone();
            let properties: serde_json::Map<String, Value> = columns.iter().map(|name| (name.clone(), json!({ "id": format!("id-{name}"), "name": name }))).collect();
            Json(json!({ "id": id, "properties": properties }))
        }).patch(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "PATCH", format!("/v1/data_sources/{id}"), headers, &body);
            let change: Value = serde_json::from_slice(&body).unwrap_or_default();
            change_columns(&mut world.lock().unwrap().columns, &change);
            Json(json!({ "id": id }))
        }))
        .route("/v1/pages", post(|State(world): State<Shared>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "POST", "/v1/pages".to_owned(), headers, &body);
            let mut world = world.lock().unwrap();
            world.pages += 1;
            Json(json!({ "id": format!("page-{}", world.pages) }))
        }))
        .route("/v1/pages/{id}", patch(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "PATCH", format!("/v1/pages/{id}"), headers, &body);
            if world.lock().unwrap().failing.contains(&id) {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "code": "internal_server_error", "message": "kaputt" }))).into_response();
            }
            Json(json!({ "id": id })).into_response()
        }))
        .route("/v1/pages/{id}/markdown", patch(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "PATCH", format!("/v1/pages/{id}/markdown"), headers, &body);
            Json(json!({ "object": "page_markdown" }))
        }))
        .route("/v1/file_uploads", post(|State(world): State<Shared>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "POST", "/v1/file_uploads".to_owned(), headers, &body);
            Json(json!({ "id": "upload-1" }))
        }))
        .route("/v1/file_uploads/{id}/send", post(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "POST", format!("/v1/file_uploads/{id}/send"), headers, &body);
            Json(json!({ "id": id, "status": "uploaded" }))
        }))
        .route("/v1/blocks/{id}/children", get(|| async {
            Json(json!({ "results": [
                { "id": "h-1", "type": "heading_2", "heading_2": { "rich_text": [{ "plain_text": "Beschreibung" }] } },
                { "id": "h-2", "type": "heading_2", "heading_2": { "rich_text": [{ "plain_text": "Diagramm" }] } },
                { "id": "h-3", "type": "heading_2", "heading_2": { "rich_text": [{ "plain_text": "Diagram" }] } },
            ]}))
        }).patch(|State(world): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: Bytes| async move {
            note(&world, "PATCH", format!("/v1/blocks/{id}/children"), headers, &body);
            Json(json!({ "results": [] }))
        }))
}

async fn stand_in() -> (String, Shared) {
    let world = Shared::default();
    let routes = flowy_routes()
        .merge(notion_routes())
        .merge(notion_view_routes())
        .merge(notion_database_routes())
        .with_state(world.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    (url, world)
}

async fn setup(options: PgConnectOptions) -> (Router, Worker, Shared, PgPool) {
    let pool = flowy_runtime::postgres::connect_with(options, "exporter", &crate::MIGRATOR)
        .await
        .expect("test database is reachable");
    let (url, world) = stand_in().await;
    let sources = Sources::new(&url, &url);
    let wake = Arc::new(Notify::new());
    let worker = Worker {
        pool: pool.clone(),
        sources: sources.clone(),
        public_url: "https://flowy.example.com".to_owned(),
        notion_api: url,
        interval: Duration::from_mins(1),
        wake: wake.clone(),
    };
    let app = router(AppState {
        pool: pool.clone(),
        sources,
        wake,
    });
    (app, worker, world, pool)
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
            request = request.header("content-type", "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };
    let response: Response = app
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

/// Requests Notion got since the last call, as "METHOD path".
fn taken(world: &Shared) -> Vec<Seen> {
    std::mem::take(&mut world.lock().unwrap().notion)
}

/// What Notion got, without reading the columns and setting up the views.
fn without_views(seen: Vec<Seen>) -> Vec<Seen> {
    seen.into_iter()
        .filter(|(method, path, _)| {
            let setting_up = path.starts_with("/v1/views")
                || (method == "GET" && path.starts_with("/v1/data_sources/"));
            !setting_up
        })
        .collect()
}

/// The ids of the visible columns of a view as it was sent.
fn visible(view: &Value) -> Vec<&str> {
    view["configuration"]["properties"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|property| property["visible"] == true)
        .map(|property| property["property_id"].as_str().unwrap())
        .collect()
}

fn calls(seen: &[Seen]) -> Vec<String> {
    seen.iter()
        .map(|(method, path, _)| format!("{method} {path}"))
        .collect()
}

async fn add_target(app: &Router) -> String {
    let body = json!({ "kind": "notion", "name": "Team-Wiki", "settings": { "credentialKey": "notion", "parentPage": PAGE } });
    let (status, target) = send(app, Method::POST, "/targets", ADMIN, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{target}");
    assert_eq!(
        target["settings"]["parentPage"],
        "1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d"
    );
    target["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = false)]
async fn a_first_round_creates_the_database_and_one_page_per_flow_that_may_be_known(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, _) = setup(options).await;
    world.lock().unwrap().flows = vec![
        flow(URLAUB, "Urlaub", "public", "u1"),
        flow(GEHALT, "Gehalt", "locked", "g1"),
        flow(GEHEIM, "Geheim", "secret", "s1"),
    ];
    add_target(&app).await;
    worker.round().await;

    let seen = taken(&world);
    // Notion's own view, which opens first, becomes "Flows"; "Tabelle" shows
    // every column (issues #156, #159).
    assert_eq!(
        calls(&seen)[1..5],
        [
            "GET /v1/data_sources/ds-1",
            "GET /v1/views",
            "PATCH /v1/views/view-1",
            "POST /v1/views"
        ]
    );
    let table = &seen[4].2;
    assert_eq!(
        (
            &table["name"],
            &table["position"]["type"],
            &table["database_id"],
            &table["data_source_id"]
        ),
        (
            &json!("Tabelle"),
            &json!("end"),
            &json!("db-1"),
            &json!("ds-1")
        )
    );
    assert_eq!(visible(table).len(), 13, "{table}");
    let main = &seen[3].2;
    assert_eq!(main["name"], "Flows");
    assert_eq!(
        visible(main),
        [
            "id-Name",
            "id-Tags",
            "id-In flowy öffnen",
            "id-Vorgang starten"
        ]
    );
    let seen = without_views(seen);
    let (_, _, database) = &seen[0];
    assert_eq!(
        database["parent"]["page_id"],
        "1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d"
    );
    let note: String = database["description"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["text"]["content"].as_str().unwrap())
        .collect();
    assert!(
        note.contains("von flowy exportiert") && note.contains("überschrieben"),
        "{note}"
    );
    assert_eq!(
        database["description"][1]["text"]["link"]["url"],
        "https://flowy.example.com/"
    );
    assert_eq!(
        calls(&seen),
        [
            "POST /v1/databases",
            "POST /v1/pages",
            "PATCH /v1/pages/page-1/markdown",
            "POST /v1/file_uploads",
            "POST /v1/file_uploads/upload-1/send",
            "POST /v1/file_uploads",
            "POST /v1/file_uploads/upload-1/send",
            "PATCH /v1/blocks/page-1/children",
            "POST /v1/pages",
            "PATCH /v1/pages/page-2/markdown",
        ]
    );
    // The diagram for people, the BPMN file for tools and programs.
    assert_eq!(
        (&seen[5].2["filename"], &seen[5].2["content_type"]),
        (&json!("urlaub.bpmn"), &json!("application/xml"))
    );
    let blocks = &seen[7].2["children"];
    assert_eq!(
        (&blocks[0]["type"], &blocks[1]["type"]),
        (&json!("image"), &json!("file"))
    );
    assert_eq!(
        blocks[1]["file"]["caption"][0]["text"]["content"],
        "BPMN-Datei der neuesten Version, zum Öffnen in jedem BPMN-Werkzeug"
    );
    assert!(
        !format!("{seen:?}").contains("Geheim"),
        "secret flows never leave flowy"
    );
    let urlaub = &seen[1].2;
    assert_eq!(urlaub["parent"]["data_source_id"], "ds-1");
    // Links go over the query, so they survive the login; the start link opens the form.
    assert_eq!(
        urlaub["properties"]["In flowy öffnen"]["url"],
        format!("https://flowy.example.com/?flow={URLAUB}")
    );
    assert_eq!(
        urlaub["properties"]["Vorgang starten"]["url"],
        format!("https://flowy.example.com/?flow={URLAUB}&start=1")
    );
    assert_eq!(
        urlaub["properties"]["Name"]["title"][0]["text"]["content"],
        "Urlaub"
    );
    assert_eq!(
        urlaub["properties"]["Besitzer"]["select"]["name"],
        "Mitarbeitende"
    );
    assert_eq!(
        urlaub["properties"]["Rollen"]["multi_select"],
        json!([{ "name": "Antragstellende" }, { "name": "Vorgesetzter" }])
    );
    let text = seen[2].2["replace_content"]["new_str"].as_str().unwrap();
    assert!(
        text.contains("### 2. Antrag stellen\n\nWer: Antragstellende"),
        "{text}"
    );
    assert_eq!(
        seen[7].2["position"]["after_block"]["id"], "h-2",
        "the diagram follows its heading"
    );
    let gehalt = seen[9].2["replace_content"]["new_str"].as_str().unwrap();
    assert!(
        gehalt.contains("Dieser Flow ist gesperrt.") && !gehalt.contains("Antrag"),
        "{gehalt}"
    );

    let headers = world.lock().unwrap().headers.clone();
    assert!(
        headers
            .iter()
            .all(|headers| headers["authorization"] == "Bearer secret_test"
                && headers["notion-version"] == "2026-12-01")
    );

    // Nothing changed: nothing is sent.
    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new());
}

#[sqlx::test(migrations = false)]
async fn databases_and_pages_of_an_older_flowy_are_brought_up_to_date(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, pool) = setup(options).await;
    world.lock().unwrap().flows = vec![flow(URLAUB, "Urlaub", "public", "u1")];
    add_target(&app).await;
    worker.round().await;
    taken(&world);

    // As an older flowy left them: without "Vorgang starten" and "Rollen",
    // the owner as "Rolle", views of its own, pages with the bare revision.
    sqlx::query(r#"UPDATE targets SET state = '{"databaseId":"db-1","dataSourceId":"ds-1"}'"#)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE exported SET revision = 'u1'")
        .execute(&pool)
        .await
        .unwrap();
    {
        let mut world = world.lock().unwrap();
        world.columns = ["Name", "Rolle", "Tags", "Version", "Eigene Spalte"]
            .map(str::to_owned)
            .to_vec();
        world.views = vec![
            ("view-1".to_owned(), "Meine Sicht".to_owned()),
            ("view-2".to_owned(), "Board".to_owned()),
        ];
    }
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(
        calls(&seen)[..9],
        [
            "GET /v1/data_sources/ds-1",
            "PATCH /v1/data_sources/ds-1",
            "PATCH /v1/data_sources/ds-1",
            "GET /v1/data_sources/ds-1",
            "GET /v1/views",
            "POST /v1/views",
            "POST /v1/views",
            "PATCH /v1/pages/page-1",
            "PATCH /v1/pages/page-1/markdown"
        ]
    );
    assert_eq!(
        seen[1].2,
        json!({ "properties": { "Rolle": { "name": "Besitzer" } } }),
        "the owner keeps its column under the new name"
    );
    let columns = &seen[2].2["properties"];
    assert_eq!(
        columns["Vorgang starten"],
        json!({ "type": "url", "url": {} })
    );
    assert_eq!(columns["Rollen"]["type"], "multi_select");
    assert_eq!(columns.get("Name"), None, "the title column stays as it is");
    // Views people made stay; "Flows" comes first, "Tabelle" last.
    assert_eq!(
        (&seen[5].2["name"], &seen[5].2["position"]["type"]),
        (&json!("Flows"), &json!("start"))
    );
    assert_eq!(
        (&seen[6].2["name"], &seen[6].2["position"]["type"]),
        (&json!("Tabelle"), &json!("end"))
    );
    let known = world.lock().unwrap().columns.clone();
    assert!(
        known.contains(&"Besitzer".to_owned()) && !known.contains(&"Rolle".to_owned()),
        "{known:?}"
    );

    // Once up to date, nothing more is sent.
    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new());
}

#[sqlx::test(migrations = false)]
async fn the_view_flowy_of_before_gives_way_to_flows_which_opens_first(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, pool) = setup(options).await;
    world.lock().unwrap().flows = vec![flow(URLAUB, "Urlaub", "public", "u1")];
    add_target(&app).await;
    worker.round().await;
    taken(&world);

    // As issue #156 left them: Notion's own view as "Tabelle", "flowy" in front.
    sqlx::query(r#"UPDATE targets SET state = '{"databaseId":"db-1","dataSourceId":"ds-1","schema":5,"views":true}'"#)
        .execute(&pool)
        .await
        .unwrap();
    world.lock().unwrap().views = vec![
        ("view-2".to_owned(), "flowy".to_owned()),
        ("view-1".to_owned(), "Tabelle".to_owned()),
    ];
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(
        calls(&seen),
        [
            "GET /v1/data_sources/ds-1",
            "GET /v1/views",
            "GET /v1/views/view-2",
            "DELETE /v1/views/view-2",
            "GET /v1/views/view-1",
            "PATCH /v1/views/view-1",
            "POST /v1/views"
        ]
    );
    let views: Vec<String> = world
        .lock()
        .unwrap()
        .views
        .iter()
        .map(|(_, name)| name.clone())
        .collect();
    assert_eq!(views, ["Flows", "Tabelle"]);

    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new());
}

#[sqlx::test(migrations = false)]
async fn later_rounds_write_only_what_changed_and_remove_what_may_no_longer_be_known(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, _) = setup(options).await;
    world.lock().unwrap().flows = vec![
        flow(URLAUB, "Urlaub", "public", "u1"),
        flow(GEHALT, "Gehalt", "public", "g1"),
    ];
    let target = add_target(&app).await;
    worker.round().await;
    taken(&world);

    // Urlaub changed, Gehalt became secret.
    world.lock().unwrap().flows = vec![
        flow(URLAUB, "Urlaub", "public", "u2"),
        flow(GEHALT, "Gehalt", "secret", "g2"),
    ];
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(
        calls(&seen)[..2],
        ["PATCH /v1/pages/page-1", "PATCH /v1/pages/page-1/markdown"]
    );
    assert_eq!(calls(&seen).last().unwrap(), "PATCH /v1/pages/page-2");
    assert_eq!(seen.last().unwrap().2, json!({ "in_trash": true }));

    // A failing page keeps its error and is tried again.
    world.lock().unwrap().flows = vec![flow(URLAUB, "Urlaub", "public", "u3")];
    world.lock().unwrap().failing = vec!["page-1".to_owned()];
    worker.round().await;
    let (_, flows) = send(
        &app,
        Method::GET,
        &format!("/targets/{target}/flows"),
        ADMIN,
        None,
    )
    .await;
    assert!(
        flows[0]["error"].as_str().unwrap().contains("kaputt"),
        "{flows}"
    );
    let (_, listed) = send(&app, Method::GET, "/targets", ADMIN, None).await;
    assert_eq!(
        (listed[0]["exported"].as_i64(), listed[0]["failed"].as_i64()),
        (Some(1), Some(1))
    );
    taken(&world);
    world.lock().unwrap().failing.clear();
    worker.round().await;
    assert_eq!(calls(&taken(&world))[0], "PATCH /v1/pages/page-1");
    let (_, flows) = send(
        &app,
        Method::GET,
        &format!("/targets/{target}/flows"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(flows[0]["error"], Value::Null);

    // "Alles neu" writes everything again and renews the note on the database.
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/targets/{target}/refresh"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    worker.round().await;
    let seen = calls(&taken(&world));
    assert_eq!(seen[0], "PATCH /v1/databases/db-1");
    assert!(seen.contains(&"PATCH /v1/pages/page-1/markdown".to_owned()));

    // Deleted flows leave Notion too.
    world.lock().unwrap().flows = vec![];
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(calls(&seen), ["PATCH /v1/pages/page-1"]);
    assert_eq!(seen[0].2, json!({ "in_trash": true }));
}

#[sqlx::test(migrations = false)]
async fn pages_follow_the_averages_but_not_every_finished_case(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, _) = setup(options).await;
    let timed = |days: f64, count: u64| {
        let mut urlaub = flow(URLAUB, "Urlaub", "public", "u1");
        urlaub["runTimes"] = json!({
            "instances": { "days": days, "count": count },
            "tasks": { "Approve": { "days": 1.5, "count": count } },
        });
        urlaub
    };
    world.lock().unwrap().flows = vec![timed(3.5, 12)];
    add_target(&app).await;
    worker.round().await;
    let seen = taken(&world);
    let page = seen
        .iter()
        .find(|(method, path, _)| method == "POST" && path == "/v1/pages")
        .unwrap();
    assert_eq!(
        page.2["properties"]["Ø Laufzeit (Arbeitstage)"]["number"],
        3.5
    );

    // Another finished case with the same averages changes nothing Notion shows.
    world.lock().unwrap().flows = vec![timed(3.5, 13)];
    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new());

    world.lock().unwrap().flows = vec![timed(3.6, 14)];
    worker.round().await;
    let seen = taken(&world);
    let update = seen
        .iter()
        .find(|(method, _, _)| method == "PATCH")
        .unwrap();
    assert_eq!(
        update.2["properties"]["Ø Laufzeit (Arbeitstage)"]["number"], 3.6,
        "{seen:?}"
    );
}

#[sqlx::test(migrations = false)]
async fn another_language_starts_over_in_a_database_in_that_language(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, _) = setup(options).await;
    world.lock().unwrap().flows = vec![flow(URLAUB, "Urlaub", "public", "u1")];
    let target = add_target(&app).await;
    worker.round().await;
    taken(&world);

    // Settings sent back unchanged are German without saying so.
    let path = format!("/targets/{target}");
    let same = json!({ "settings": { "credentialKey": "notion", "parentPage": PAGE } });
    let (status, shown) = send(&app, Method::PATCH, &path, ADMIN, Some(same)).await;
    assert_eq!(
        (status, &shown["settings"]["language"]),
        (StatusCode::OK, &json!("de"))
    );
    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new(), "nothing starts over");

    let english =
        json!({ "settings": { "credentialKey": "notion", "parentPage": PAGE, "language": "en" } });
    send(&app, Method::PATCH, &path, ADMIN, Some(english)).await;
    worker.round().await;
    let seen = taken(&world);
    let main = seen
        .iter()
        .find(|(method, path, _)| method == "PATCH" && path.starts_with("/v1/views/"))
        .unwrap();
    assert_eq!(main.2["name"], "Flows");
    assert_eq!(
        visible(&main.2),
        ["id-Name", "id-Tags", "id-Open in flowy", "id-Start case"]
    );
    let seen = without_views(seen);
    assert_eq!(calls(&seen)[0], "POST /v1/databases");
    let database = &seen[0].2;
    assert_eq!(
        database["title"][0]["text"]["content"], "flowy – Flows",
        "{database}"
    );
    let columns = database["initial_data_source"]["properties"]
        .as_object()
        .unwrap();
    assert!(columns.contains_key("Start case") && !columns.contains_key("Vorgang starten"));
    let page = &seen[1].2;
    assert_eq!(
        page["properties"]["Owner"]["select"]["name"],
        "Mitarbeitende"
    );
    assert_eq!(
        page["properties"]["Roles"]["multi_select"][1]["name"],
        "Supervisor"
    );
    let text = seen[2].2["replace_content"]["new_str"].as_str().unwrap();
    assert!(
        text.contains("## Steps") && text.contains("Who: Antragstellende"),
        "{text}"
    );
    assert_eq!(
        seen[7].2["position"]["after_block"]["id"], "h-3",
        "the diagram follows the English heading"
    );
    assert_eq!(
        seen[7].2["children"][1]["file"]["caption"][0]["text"]["content"],
        "BPMN file of the newest version, to open in any BPMN tool"
    );
}

#[sqlx::test(migrations = false)]
async fn a_new_database_name_renames_the_database_and_keeps_its_pages(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, _) = setup(options).await;
    world.lock().unwrap().flows = vec![flow(URLAUB, "Urlaub", "public", "u1")];
    let body = json!({ "kind": "notion", "name": "Team-Wiki", "settings": { "credentialKey": "notion", "parentPage": PAGE, "databaseName": "  Prozesse " } });
    let (status, target) = send(&app, Method::POST, "/targets", ADMIN, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{target}");
    assert_eq!(target["settings"]["databaseName"], "Prozesse");
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(seen[0].2["title"][0]["text"]["content"], "Prozesse");

    let path = format!("/targets/{}", target["id"].as_str().unwrap());
    let renamed = json!({ "settings": { "credentialKey": "notion", "parentPage": PAGE, "databaseName": "Abläufe im Team" } });
    let (status, shown) = send(&app, Method::PATCH, &path, ADMIN, Some(renamed)).await;
    assert_eq!(
        (status, &shown["exported"]),
        (StatusCode::OK, &json!(1)),
        "{shown}"
    );
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(calls(&seen), ["PATCH /v1/databases/db-1"]);
    assert_eq!(seen[0].2["title"][0]["text"]["content"], "Abläufe im Team");

    // Without a name the database gets flowy's own title back.
    let unnamed = json!({ "settings": { "credentialKey": "notion", "parentPage": PAGE, "databaseName": "" } });
    let (_, shown) = send(&app, Method::PATCH, &path, ADMIN, Some(unnamed)).await;
    assert_eq!(shown["settings"].get("databaseName"), None, "{shown}");
    worker.round().await;
    let seen = taken(&world);
    assert_eq!(seen[0].2["title"][0]["text"]["content"], "flowy – Abläufe");
    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new());

    let long = json!({ "settings": { "credentialKey": "notion", "parentPage": PAGE, "databaseName": "x".repeat(101) } });
    let (status, _) = send(&app, Method::PATCH, &path, ADMIN, Some(long)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = false)]
async fn targets_made_before_languages_stay_german(_: PgPoolOptions, options: PgConnectOptions) {
    let (app, _, _, pool) = setup(options).await;
    let target = add_target(&app).await;
    sqlx::query("UPDATE targets SET settings = settings - 'language'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!(
        "../migrations/20261216000001_export_language.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let (_, shown) = send(
        &app,
        Method::GET,
        &format!("/targets/{target}"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(shown["settings"]["language"], "de", "{shown}");
}

#[sqlx::test(migrations = false)]
async fn only_admins_set_up_exports_and_settings_are_checked(
    _: PgPoolOptions,
    options: PgConnectOptions,
) {
    let (app, worker, world, pool) = setup(options).await;
    let bob = &[("x-user-id", "bob"), ("x-user-admin", "false")];
    assert_eq!(
        send(&app, Method::GET, "/targets", bob, None).await.0,
        StatusCode::FORBIDDEN
    );
    let wrong = [
        json!({ "kind": "webdav", "name": "x", "settings": {} }),
        json!({ "kind": "notion", "name": "x", "settings": { "credentialKey": "notion", "parentPage": "keine Seite" } }),
        json!({ "kind": "notion", "name": "x", "settings": { "credentialKey": "Mein Token!", "parentPage": PAGE } }),
        json!({ "kind": "notion", "name": "x", "settings": { "credentialKey": "notion", "parentPage": PAGE, "token": "secret_x" } }),
        json!({ "kind": "notion", "name": "x", "settings": { "credentialKey": "notion", "parentPage": PAGE, "language": "fr" } }),
    ];
    for body in wrong {
        let (status, json) = send(&app, Method::POST, "/targets", ADMIN, Some(body.clone())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} → {json}");
    }
    let key = &[
        ("x-user-id", "ada"),
        ("x-user-admin", "true"),
        ("x-key-scopes", "read,model"),
    ];
    let body = json!({ "kind": "notion", "name": "x", "settings": { "credentialKey": "notion", "parentPage": PAGE } });
    let (status, json) = send(&app, Method::POST, "/targets", key, Some(body)).await;
    assert_eq!(
        (status, json["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("scope_missing"))
    );

    // A credential that is not in the catalog stops the target, with a reason.
    let target = add_target(&app).await;
    let body = json!({ "settings": { "credentialKey": "fehlt", "parentPage": PAGE } });
    assert_eq!(
        send(
            &app,
            Method::PATCH,
            &format!("/targets/{target}"),
            ADMIN,
            Some(body)
        )
        .await
        .0,
        StatusCode::OK
    );
    world.lock().unwrap().flows = vec![flow(URLAUB, "Urlaub", "public", "u1")];
    worker.round().await;
    let (_, shown) = send(
        &app,
        Method::GET,
        &format!("/targets/{target}"),
        ADMIN,
        None,
    )
    .await;
    assert!(
        shown["lastError"].as_str().unwrap().contains("\"fehlt\""),
        "{shown}"
    );
    assert_eq!(taken(&world), Vec::<Seen>::new());

    // Paused targets are left alone; removing one keeps what it exported.
    let body =
        json!({ "enabled": false, "settings": { "credentialKey": "notion", "parentPage": PAGE } });
    send(
        &app,
        Method::PATCH,
        &format!("/targets/{target}"),
        ADMIN,
        Some(body),
    )
    .await;
    worker.round().await;
    assert_eq!(taken(&world), Vec::<Seen>::new());
    assert_eq!(
        send(
            &app,
            Method::DELETE,
            &format!("/targets/{target}"),
            ADMIN,
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM targets")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
