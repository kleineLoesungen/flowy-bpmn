//! Notion as an export target (ADR 25): one database under a page an admin
//! names, one page per flow, the flow's settings as columns.
//!
//! The page content is written as Notion-flavored Markdown in one call; the
//! diagram follows as an uploaded image after the heading "Diagramm", since
//! Notion's Markdown cannot reference uploads. API version 2026-12-01, at most
//! three requests a second, waiting as `Retry-After` says.
//!
//! The database opens in the view "Flows" with the columns to work with; the
//! view "Tabelle" shows every column (issues #156, #159).

use flowy_runtime::Language;

use crate::words::{self, COLUMNS, Column};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use bytes::Bytes;
use hyper::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{Target, TargetError};
use crate::doc::{FieldUse, FlowDoc, Shown, Step};
use crate::https::{Answer, Https, multipart_file};

const VERSION: &str = "2026-12-01";
/// Notion allows about three requests a second.
const GAP: Duration = Duration::from_millis(350);
/// Waiting on rate limits gives up after this many tries.
const TRIES: u32 = 4;

/// What an admin sets for a Notion target; the token stays in the credentials catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// Key of the integration token in the Store's credentials catalog.
    pub credential_key: String,
    /// The page the database goes under, as its id or its Notion link.
    pub parent_page: String,
    /// The language of the documentation, German unless set (issue #78).
    /// Another language starts over in a new database, as any new settings do.
    #[serde(default)]
    pub language: Language,
    /// The database's title; flowy's own unless set (issue #156). Changing
    /// it renames the database instead of starting over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_name: Option<String>,
}

impl Settings {
    /// Whether `other` still writes to the same database: everything but its
    /// name is the same.
    pub fn same_place(&self, other: &Self) -> bool {
        self.credential_key == other.credential_key
            && self.parent_page == other.parent_page
            && self.language == other.language
    }

    /// The title the database should have.
    fn title(&self) -> &str {
        self.database_name
            .as_deref()
            .unwrap_or_else(|| words::page(self.language).database_title)
    }
}

/// What flowy created in Notion.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub database_id: Option<String>,
    pub data_source_id: Option<String>,
    /// Which [`SCHEMA`] the database has; older ones get the new columns.
    #[serde(default)]
    pub schema: u32,
    /// The title last given to the database; databases of an older flowy
    /// have the default title of their language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whether views were set up as flowy did first (issue #156); kept so
    /// states from then still read, see [`State::view_layout`].
    #[serde(default)]
    pub views: bool,
    /// Which [`VIEWS`] the database has.
    #[serde(default)]
    pub view_layout: u32,
}

impl State {
    /// The [`VIEWS`] layout the database has; 0 for none.
    fn views_set_up(&self) -> u32 {
        self.view_layout.max(u32::from(self.views))
    }
}

/// Version of the views flowy sets up: 1 a view "flowy" first and "Tabelle"
/// (issue #156); 2 the view Notion made with the database, which opens
/// first, becomes "Flows", and "Tabelle" follows (issue #159).
const VIEWS: u32 = 2;

/// What layout 1 called the view with the columns to work with.
const FORMER_MAIN_VIEW: &str = "flowy";

/// Version of the database's columns, raised whenever [`schema`] gains one:
/// 2 added "Vorgang starten" (issue #143), 3 the average time (issue #145),
/// 4 "Nur Doku" (issue #153), 5 "Rollen" and renamed "Rolle" to "Besitzer"
/// (issue #156).
const SCHEMA: u32 = 5;

/// The columns of the view "Flows", which the database opens in (issues #156, #159).
const MAIN_VIEW: [Column; 4] = [Column::Name, Column::Open, Column::Tags, Column::Start];

pub struct Notion {
    https: Https,
    api: String,
    token: String,
    settings: Settings,
    state: State,
    public_url: String,
    last_request: Mutex<Option<Instant>>,
}

impl Notion {
    pub fn new(
        api: &str,
        token: String,
        settings: Settings,
        state: State,
        public_url: &str,
    ) -> Self {
        Self {
            https: Https::new(api.starts_with("http://")),
            api: api.trim_end_matches('/').to_owned(),
            token,
            settings,
            state,
            public_url: public_url.to_owned(),
            last_request: Mutex::new(None),
        }
    }

    /// One call to Notion, spaced and retried on rate limits; the JSON answer.
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, NotionError> {
        let body = body.map_or_else(Bytes::new, |json| Bytes::from(json.to_string()));
        self.send(method, path, "application/json", body).await
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Bytes,
    ) -> Result<Value, NotionError> {
        let url = format!("{}{path}", self.api);
        let authorization = format!("Bearer {}", self.token);
        let headers = [
            ("authorization", authorization.as_str()),
            ("notion-version", VERSION),
            ("content-type", content_type),
        ];
        for attempt in 1..=TRIES {
            self.wait_turn().await;
            let answer = self
                .https
                .send(method.clone(), &url, &headers, body.clone())
                .await
                .map_err(NotionError::Unreachable)?;
            if answer.status == StatusCode::TOO_MANY_REQUESTS && attempt < TRIES {
                let seconds = answer.retry_after.unwrap_or(1).min(30);
                tracing::info!(seconds, path, "notion asks to wait");
                tokio::time::sleep(Duration::from_secs(seconds)).await;
                continue;
            }
            return answered(&answer);
        }
        Err(NotionError::Failed(
            "Notion kept asking to wait.".to_owned(),
        ))
    }

    async fn wait_turn(&self) {
        let mut last = self.last_request.lock().await;
        if let Some(at) = *last {
            let wait = GAP.saturating_sub(at.elapsed());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        *last = Some(Instant::now());
    }

    fn data_source(&self) -> Result<&str, TargetError> {
        self.state
            .data_source_id
            .as_deref()
            .ok_or_else(|| TargetError("The Notion database is not created yet.".to_owned()))
    }

    async fn create_database(&mut self) -> Result<(), TargetError> {
        let parent = page_id(&self.settings.parent_page).ok_or_else(|| {
            TargetError("The Notion page is neither a page id nor a Notion link.".to_owned())
        })?;
        let title = self.settings.title().to_owned();
        let body = json!({
            "parent": { "type": "page_id", "page_id": parent },
            "title": [{ "text": { "content": title } }],
            "description": database_description(&self.public_url, self.settings.language),
            "is_inline": false,
            "initial_data_source": { "properties": schema(self.settings.language) },
        });
        let database = self
            .call(Method::POST, "/v1/databases", Some(&body))
            .await
            .map_err(|error| error.explain("creating the database"))?;
        let database_id = text(&database["id"])?;
        // The answer may be partial; then the database says which data source it has.
        let data_source_id = if let Some(id) = database["data_sources"][0]["id"].as_str() {
            id.to_owned()
        } else {
            let read = self
                .call(Method::GET, &format!("/v1/databases/{database_id}"), None)
                .await
                .map_err(|error| error.explain("reading the database"))?;
            text(&read["data_sources"][0]["id"])?
        };
        tracing::info!(%database_id, "notion database created");
        self.state = State {
            database_id: Some(database_id),
            data_source_id: Some(data_source_id),
            // Created with every column of today.
            schema: SCHEMA,
            title: Some(title),
            views: false,
            view_layout: 0,
        };
        Ok(())
    }

    /// Title and note of the database, e.g. after the name or flowy's
    /// address changed.
    async fn update_database(&self, database: &str) -> Result<(), NotionError> {
        let body = json!({
            "title": [{ "text": { "content": self.settings.title() } }],
            "description": database_description(&self.public_url, self.settings.language),
        });
        self.call(
            Method::PATCH,
            &format!("/v1/databases/{database}"),
            Some(&body),
        )
        .await
        .map(|_| ())
    }

    /// The database's columns by name, with the ids views refer to them by.
    async fn column_ids(&self) -> Result<BTreeMap<String, String>, TargetError> {
        let source = self.data_source()?;
        let read = self
            .call(Method::GET, &format!("/v1/data_sources/{source}"), None)
            .await
            .map_err(|error| error.explain("reading the columns"))?;
        Ok(read["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, column)| Some((name.clone(), column["id"].as_str()?.to_owned())))
            .collect())
    }

    /// Brings a database of an older flowy up to [`SCHEMA`]: "Rolle" becomes
    /// "Besitzer" (issue #156), then the columns it lacks are added.
    async fn upgrade_columns(&self) -> Result<(), TargetError> {
        let language = self.settings.language;
        let former = words::former_owner_column(language);
        let owner = words::column(language, Column::Owner);
        let columns = self.column_ids().await?;
        if columns.contains_key(former) && !columns.contains_key(owner) {
            self.call(
                Method::PATCH,
                &format!("/v1/data_sources/{}", self.data_source()?),
                Some(&json!({ "properties": { former: { "name": owner } } })),
            )
            .await
            .map_err(|error| error.explain("renaming the owner column"))?;
        }
        self.add_columns().await
    }

    /// The views of the database: "Flows" first, with the columns to work
    /// with, and "Tabelle" with every column (issues #156, #159). The view
    /// Notion made with the database becomes "Flows", since Notion opens the
    /// first view; a database with views of its own gets "Flows" in front.
    /// `from` is the layout the database has, see [`VIEWS`].
    async fn set_up_views(&self, from: u32) -> Result<(), TargetError> {
        let database = self
            .state
            .database_id
            .as_deref()
            .ok_or_else(|| TargetError("The Notion database is not created yet.".to_owned()))?;
        let source = self.data_source()?;
        let words = words::page(self.settings.language);
        let columns = self.column_ids().await?;
        let mut views = self.view_ids(database).await?;
        let first = if from == 0 {
            (views.len() == 1).then(|| views[0].clone())
        } else {
            // Layout 1 made Notion's own view "Tabelle" and put "flowy" in front.
            if let Some(former) = self.find_view(&views, FORMER_MAIN_VIEW).await? {
                self.call(Method::DELETE, &format!("/v1/views/{former}"), None)
                    .await
                    .map_err(|error| error.explain("removing the view flowy"))?;
                views.retain(|view| *view != former);
            }
            self.find_view(&views, words.table_view).await?
        };
        let main = view_columns(&columns, self.settings.language, &MAIN_VIEW);
        if let Some(first) = first {
            let body = json!({ "name": words.main_view, "configuration": main });
            self.call(Method::PATCH, &format!("/v1/views/{first}"), Some(&body))
                .await
                .map_err(|error| error.explain("setting up the view Flows"))?;
        } else {
            let body = new_view(database, source, words.main_view, &main, "start");
            self.call(Method::POST, "/v1/views", Some(&body))
                .await
                .map_err(|error| error.explain("creating the view Flows"))?;
        }
        let table = view_columns(&columns, self.settings.language, &COLUMNS);
        let body = new_view(database, source, words.table_view, &table, "end");
        self.call(Method::POST, "/v1/views", Some(&body))
            .await
            .map_err(|error| error.explain("creating the table view"))?;
        Ok(())
    }

    /// Sets up the views, or changes them from an older [`VIEWS`] layout.
    /// Views only help reading: the flows are exported without them, and the
    /// next round tries again.
    async fn bring_views_up_to_date(&mut self) {
        let views = self.state.views_set_up();
        if views >= VIEWS {
            return;
        }
        match self.set_up_views(views).await {
            Ok(()) => {
                self.state.views = true;
                self.state.view_layout = VIEWS;
            }
            Err(error) => tracing::warn!(%error, "notion views cannot be set up"),
        }
    }

    /// The ids of the database's views, in the order of their tabs.
    async fn view_ids(&self, database: &str) -> Result<Vec<String>, TargetError> {
        let listed = self
            .call(
                Method::GET,
                &format!("/v1/views?database_id={database}&page_size=100"),
                None,
            )
            .await
            .map_err(|error| error.explain("reading the views"))?;
        Ok(listed["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|view| view["id"].as_str().map(str::to_owned))
            .collect())
    }

    /// The first of `views` called `name`; the list holds only ids.
    async fn find_view(&self, views: &[String], name: &str) -> Result<Option<String>, TargetError> {
        for view in views {
            let read = self
                .call(Method::GET, &format!("/v1/views/{view}"), None)
                .await
                .map_err(|error| error.explain("reading a view"))?;
            if read["name"].as_str() == Some(name) {
                return Ok(Some(view.clone()));
            }
        }
        Ok(None)
    }

    /// Creates a page for the flow, or updates the one it had; a page someone
    /// deleted in Notion is created anew.
    async fn page_for(&self, doc: &FlowDoc, remote: Option<&str>) -> Result<String, TargetError> {
        let properties = properties(doc, self.settings.language);
        if let Some(page) = remote {
            let body = json!({ "properties": properties, "in_trash": false });
            match self
                .call(Method::PATCH, &format!("/v1/pages/{page}"), Some(&body))
                .await
            {
                Ok(_) => return Ok(page.to_owned()),
                Err(NotionError::Gone) => {}
                Err(error) => return Err(error.explain("updating the page")),
            }
        }
        let body = json!({
            "parent": { "type": "data_source_id", "data_source_id": self.data_source()? },
            "properties": properties,
        });
        let page = self
            .call(Method::POST, "/v1/pages", Some(&body))
            .await
            .map_err(|error| error.explain("creating the page"))?;
        text(&page["id"])
    }

    /// Gives a database made by an older flowy the columns it lacks; Notion
    /// keeps the ones it has, also columns people added themselves.
    async fn add_columns(&self) -> Result<(), TargetError> {
        let source = self.state.data_source_id.as_deref().unwrap_or_default();
        let mut columns = schema(self.settings.language);
        // The title column cannot be sent again; the database has it from the start.
        if let Some(columns) = columns.as_object_mut() {
            columns.remove(words::column(self.settings.language, Column::Name));
        }
        self.call(
            Method::PATCH,
            &format!("/v1/data_sources/{source}"),
            Some(&json!({ "properties": columns })),
        )
        .await
        .map_err(|error| error.explain("adding the new columns"))?;
        Ok(())
    }

    /// The diagram as an image and the BPMN as a file below the heading
    /// "Diagramm": the image for people, the file for tools and programs.
    async fn add_files(&self, page: &str, doc: &FlowDoc) -> Result<(), TargetError> {
        let mut blocks = Vec::new();
        if let Some(svg) = &doc.diagram {
            let upload = self
                .upload("diagramm.svg", "image/svg+xml", svg.as_bytes())
                .await
                .map_err(|error| error.explain("uploading the diagram"))?;
            blocks.push(json!({
                "object": "block",
                "type": "image",
                "image": { "type": "file_upload", "file_upload": { "id": upload } },
            }));
        }
        if let Some(bpmn) = &doc.bpmn {
            // Notion takes XML; the content type tells it what a .bpmn file is.
            let upload = self
                .upload(
                    &format!("{}.bpmn", doc.key),
                    "application/xml",
                    bpmn.as_bytes(),
                )
                .await
                .map_err(|error| error.explain("uploading the BPMN file"))?;
            let caption = words::page(self.settings.language).bpmn_file;
            blocks.push(json!({
                "object": "block",
                "type": "file",
                "file": {
                    "type": "file_upload",
                    "file_upload": { "id": upload },
                    "caption": [{ "type": "text", "text": { "content": caption } }],
                },
            }));
        }
        if blocks.is_empty() {
            return Ok(());
        }
        let children = self
            .call(
                Method::GET,
                &format!("/v1/blocks/{page}/children?page_size=100"),
                None,
            )
            .await
            .map_err(|error| error.explain("reading the page"))?;
        // Below its heading; Notion's Markdown cannot refer to an upload.
        let position = heading_block(&children, words::page(self.settings.language).diagram)
            .map_or_else(
                || json!({ "type": "end" }),
                |id| json!({ "type": "after_block", "after_block": { "id": id } }),
            );
        let body = json!({ "children": blocks, "position": position });
        self.call(
            Method::PATCH,
            &format!("/v1/blocks/{page}/children"),
            Some(&body),
        )
        .await
        .map_err(|error| error.explain("adding the diagram"))?;
        Ok(())
    }

    /// Uploads a file; returns the id a block refers to.
    async fn upload(
        &self,
        filename: &str,
        content_type: &str,
        data: &[u8],
    ) -> Result<String, NotionError> {
        let start =
            json!({ "mode": "single_part", "filename": filename, "content_type": content_type });
        let upload = self
            .call(Method::POST, "/v1/file_uploads", Some(&start))
            .await?;
        let upload_id = upload["id"]
            .as_str()
            .ok_or_else(|| {
                NotionError::Failed("Notion's answer lacks the upload's id.".to_owned())
            })?
            .to_owned();
        let (multipart, body) = multipart_file("file", filename, content_type, data);
        self.send(
            Method::POST,
            &format!("/v1/file_uploads/{upload_id}/send"),
            &multipart,
            body,
        )
        .await?;
        Ok(upload_id)
    }
}

impl Target for Notion {
    fn language(&self) -> Language {
        self.settings.language
    }

    async fn prepare(&mut self, refresh: bool) -> Result<Option<Value>, TargetError> {
        let before = self.state.clone();
        if self.state.data_source_id.is_none() {
            self.create_database().await?;
        } else {
            if self.state.schema < SCHEMA {
                self.upgrade_columns().await?;
                self.state.schema = SCHEMA;
            }
            let default_title = words::page(self.settings.language).database_title;
            let renamed =
                self.state.title.as_deref().unwrap_or(default_title) != self.settings.title();
            if let Some(database) = self
                .state
                .database_id
                .clone()
                .filter(|_| refresh || renamed)
            {
                match self.update_database(&database).await {
                    Ok(()) => self.state.title = Some(self.settings.title().to_owned()),
                    Err(NotionError::Gone) => {
                        // Someone deleted the database: start over with a new one.
                        self.state = State::default();
                        self.create_database().await?;
                    }
                    Err(error) => return Err(error.explain("updating the database")),
                }
            }
        }
        self.bring_views_up_to_date().await;
        Ok((self.state != before).then(|| serde_json::to_value(&self.state).unwrap_or_default()))
    }

    async fn write(&self, doc: &FlowDoc, remote: Option<&str>) -> Result<String, TargetError> {
        let page = self.page_for(doc, remote).await?;
        let body = json!({
            "type": "replace_content",
            "replace_content": { "new_str": markdown(doc, self.settings.language), "allow_deleting_content": true },
            "markdown_version": "v2",
        });
        self.call(
            Method::PATCH,
            &format!("/v1/pages/{page}/markdown"),
            Some(&body),
        )
        .await
        .map_err(|error| error.explain("writing the page"))?;
        self.add_files(&page, doc).await?;
        Ok(page)
    }

    async fn remove(&self, remote: &str) -> Result<(), TargetError> {
        let body = json!({ "in_trash": true });
        match self
            .call(Method::PATCH, &format!("/v1/pages/{remote}"), Some(&body))
            .await
        {
            Ok(_) | Err(NotionError::Gone) => Ok(()),
            Err(error) => Err(error.explain("moving the page to the trash")),
        }
    }
}

#[derive(Debug)]
enum NotionError {
    /// The page or database no longer exists, or is not shared with the integration.
    Gone,
    Unreachable(String),
    Failed(String),
}

impl NotionError {
    fn explain(self, doing: &str) -> TargetError {
        TargetError(match self {
            Self::Gone => format!("Notion does not know the page or database anymore ({doing})."),
            Self::Unreachable(reason) => format!("Notion cannot be reached ({doing}): {reason}"),
            Self::Failed(reason) => format!("Notion refused {doing}: {reason}"),
        })
    }
}

fn answered(answer: &Answer) -> Result<Value, NotionError> {
    let json: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
    if answer.status.is_success() {
        return Ok(json);
    }
    let code = json["code"].as_str().unwrap_or_default();
    if answer.status == StatusCode::NOT_FOUND || code == "object_not_found" {
        return Err(NotionError::Gone);
    }
    let message = json["message"].as_str().unwrap_or("no reason given");
    Err(NotionError::Failed(match answer.status {
        StatusCode::UNAUTHORIZED => format!("the token is not valid ({message})"),
        StatusCode::FORBIDDEN => {
            format!("the integration has no access; share the page with it ({message})")
        }
        status => format!("{status} {code}: {message}"),
    }))
}

fn text(value: &Value) -> Result<String, TargetError> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| TargetError("Notion answered without an id.".to_owned()))
}

/// The page id in a Notion link or as given: the last 32 hex digits of the
/// last path segment, where Notion puts it (`…/Ablaeufe-1a2b…`).
pub fn page_id(given: &str) -> Option<String> {
    let path = given
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let segment = path.rsplit('/').next().unwrap_or_default();
    let hex: Vec<char> = segment.chars().filter(char::is_ascii_hexdigit).collect();
    let id: String = hex.get(hex.len().checked_sub(32)?..)?.iter().collect();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &id[..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..]
    ))
}

/// The note on the database page: exported by flowy, edits are overwritten, link to flowy.
fn database_description(public_url: &str, language: Language) -> Value {
    let (before, after) = words::page(language).database_note;
    json!([
        { "type": "text", "text": { "content": before } },
        { "type": "text", "text": { "content": "flowy", "link": { "url": format!("{public_url}/") } } },
        { "type": "text", "text": { "content": after } },
    ])
}

/// The columns of the database, named in its language.
fn schema(language: Language) -> Value {
    let columns = COLUMNS
        .iter()
        .map(|column| {
            (
                words::column(language, *column).to_owned(),
                column_type(*column),
            )
        })
        .collect();
    Value::Object(columns)
}

/// What Notion keeps in a column.
fn column_type(column: Column) -> Value {
    match column {
        Column::Name => json!({ "type": "title", "title": {} }),
        Column::Owner | Column::Visibility => json!({ "type": "select", "select": {} }),
        Column::Roles | Column::Tags => json!({ "type": "multi_select", "multi_select": {} }),
        Column::Version | Column::Throughput | Column::Average => {
            json!({ "type": "number", "number": { "format": "number" } })
        }
        Column::Published => json!({ "type": "date", "date": {} }),
        Column::Key => json!({ "type": "rich_text", "rich_text": {} }),
        Column::Open | Column::Start => json!({ "type": "url", "url": {} }),
        Column::DocumentationOnly => json!({ "type": "checkbox", "checkbox": {} }),
    }
}

/// A table view's columns: every column of the database in [`COLUMNS`]
/// order, those in `shown` visible. Columns people added stay as they are.
fn view_columns(ids: &BTreeMap<String, String>, language: Language, shown: &[Column]) -> Value {
    let properties: Vec<Value> = COLUMNS
        .iter()
        .filter_map(|column| {
            let id = ids.get(words::column(language, *column))?;
            Some(json!({ "property_id": id, "visible": shown.contains(column) }))
        })
        .collect();
    json!({ "type": "table", "properties": properties })
}

/// A new table view on the database, at the `start` or `end` of its tabs.
fn new_view(
    database: &str,
    source: &str,
    name: &str,
    configuration: &Value,
    position: &str,
) -> Value {
    json!({
        "database_id": database,
        "data_source_id": source,
        "name": name,
        "type": "table",
        "configuration": configuration,
        "position": { "type": position },
    })
}

/// A flow's values for the columns; a locked flow only names itself.
pub fn properties(doc: &FlowDoc, language: Language) -> Value {
    let full = doc.shown == Shown::Full;
    let version = doc.version.as_ref().filter(|_| full);
    let name = |column| words::column(language, column).to_owned();
    let mut values = serde_json::Map::new();
    values.insert(
        name(Column::Name),
        json!({ "title": [{ "text": { "content": clip(&doc.name, 2000) } }] }),
    );
    values.insert(
        name(Column::Owner),
        json!({ "select": doc.owner_role.as_ref().filter(|_| full).map(|role| json!({ "name": option(role) })) }),
    );
    values.insert(
        name(Column::Roles),
        json!({ "multi_select": doc.roles.iter().filter(|_| full).map(|role| json!({ "name": option(role) })).collect::<Vec<_>>() }),
    );
    values.insert(
        name(Column::Tags),
        json!({ "multi_select": doc.tags.iter().filter(|_| full).map(|tag| json!({ "name": option(tag) })).collect::<Vec<_>>() }),
    );
    values.insert(
        name(Column::Version),
        json!({ "number": version.map(|version| version.number) }),
    );
    values.insert(
        name(Column::Published),
        json!({ "date": version.map(|version| json!({ "start": version.date })) }),
    );
    values.insert(
        name(Column::Throughput),
        json!({ "number": version.and_then(|version| version.throughput_days) }),
    );
    values.insert(
        name(Column::Average),
        json!({ "number": doc.average_days.filter(|_| full) }),
    );
    values.insert(
        name(Column::Visibility),
        json!({ "select": { "name": doc.visibility } }),
    );
    values.insert(
        name(Column::Key),
        json!({ "rich_text": [{ "text": { "content": clip(&doc.key, 2000) } }] }),
    );
    values.insert(name(Column::Open), json!({ "url": doc.link }));
    values.insert(name(Column::Start), json!({ "url": doc.start_link }));
    values.insert(
        name(Column::DocumentationOnly),
        json!({ "checkbox": doc.documentation_only }),
    );
    Value::Object(values)
}

/// A select option: Notion allows no commas and at most 100 characters.
fn option(name: &str) -> String {
    clip(&name.replace(',', " "), 100)
}

fn clip(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

/// The page content as Notion-flavored Markdown (v2).
pub fn markdown(doc: &FlowDoc, language: Language) -> String {
    let words = words::page(language);
    let mut out = String::new();
    let start = doc
        .start_link
        .as_ref()
        .map_or_else(String::new, |link| format!("[{}]({link}) · ", words.start));
    let _ = write!(
        out,
        "<callout color=\"gray_bg\">{} {start}[{}]({})</callout>\n\n",
        words.note, words.open, doc.link
    );
    if doc.documentation_only {
        let _ = write!(out, "{}\n\n", words.documentation_only);
    }
    if doc.shown == Shown::NameOnly {
        let _ = writeln!(out, "{}", words.locked);
        return out;
    }
    let _ = write!(out, "## {}\n\n", words.description);
    if doc.description.trim().is_empty() {
        let _ = write!(out, "{}\n\n", words.no_description);
    }
    for paragraph in doc
        .description
        .lines()
        .filter(|line| !line.trim().is_empty())
    {
        let _ = write!(out, "{}\n\n", escape(paragraph.trim()));
    }
    let _ = write!(out, "## {}\n\n", words.diagram);
    if doc.diagram.is_none() {
        let _ = write!(out, "{}\n\n", words.no_diagram);
    }
    write_steps(&mut out, &doc.steps, language);
    write_fields(&mut out, &doc.fields, language);
    out
}

fn write_steps(out: &mut String, steps: &[Step], language: Language) {
    let words = words::page(language);
    let _ = write!(out, "## {}\n\n", words.steps);
    if steps.is_empty() {
        let _ = write!(out, "{}\n\n", words.not_deployed);
    }
    for (number, step) in steps.iter().enumerate() {
        let _ = write!(out, "### {}. {}\n\n", number + 1, escape(&step.title));
        if let Some(who) = &step.who {
            let _ = write!(out, "{}: {}\n\n", words.who, escape(who));
        }
        for detail in &step.details {
            let _ = writeln!(out, "- {}", escape(detail));
        }
        for (label, target) in &step.ways {
            let _ = writeln!(
                out,
                "- {}",
                words::way(language, &escape(label), &escape(target))
            );
        }
        if !step.details.is_empty() || !step.ways.is_empty() {
            out.push('\n');
        }
    }
}

fn write_fields(out: &mut String, fields: &[FieldUse], language: Language) {
    if fields.is_empty() {
        return;
    }
    let words = words::page(language);
    let _ = write!(
        out,
        "## {}\n\n{}\n| --- | --- | --- | --- |\n",
        words.fields, words.table_head
    );
    for field in fields {
        for (task, use_) in &field.uses {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                cell(&field.label),
                field.kind,
                cell(task),
                use_
            );
        }
    }
}

/// Text from people as plain text in Markdown: no formatting, links or tags.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(
            character,
            '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>' | '|' | '#' | '~' | '$'
        ) {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

fn cell(text: &str) -> String {
    escape(&text.replace(['\n', '\r'], " "))
}

/// The id of the heading with this text among a page's blocks.
fn heading_block(children: &Value, heading: &str) -> Option<String> {
    children["results"].as_array()?.iter().find_map(|block| {
        let kind = block["type"].as_str()?;
        if !kind.starts_with("heading_") {
            return None;
        }
        let words: String = block[kind]["rich_text"]
            .as_array()?
            .iter()
            .filter_map(|part| part["plain_text"].as_str())
            .collect();
        (words.trim() == heading).then(|| block["id"].as_str().map(str::to_owned))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::VersionFacts;
    use uuid::Uuid;

    fn doc(shown: Shown) -> FlowDoc {
        FlowDoc {
            id: Uuid::nil(),
            key: "urlaub".to_owned(),
            name: "Urlaub, Reise & mehr".to_owned(),
            link: "https://flowy.example.com/?flow=1".to_owned(),
            start_link: Some("https://flowy.example.com/?flow=1&start=1".to_owned()),
            shown,
            visibility: if shown == Shown::Full {
                "öffentlich"
            } else {
                "gesperrt"
            },
            description: "Für *alle* Urlaube.\n\nAuch <b>Sonderurlaub</b>.".to_owned(),
            owner_role: Some("Mitarbeitende".to_owned()),
            roles: vec!["Mitarbeitende".to_owned(), "Vorgesetzter".to_owned()],
            tags: vec!["Personal, intern".to_owned()],
            version: Some(VersionFacts {
                number: 3,
                date: "2026-12-15".to_owned(),
                throughput_days: Some(5.0),
            }),
            average_days: Some(3.5),
            documentation_only: false,
            steps: vec![
                Step {
                    title: "Antrag stellen".to_owned(),
                    who: Some("Mitarbeitende".to_owned()),
                    details: vec!["1 Arbeitstag".to_owned()],
                    ways: vec![],
                },
                Step {
                    title: "Genehmigt?".to_owned(),
                    who: None,
                    details: vec![],
                    ways: vec![("ja".to_owned(), "Kalender".to_owned())],
                },
            ],
            fields: vec![FieldUse {
                label: "Beginn | Ende".to_owned(),
                kind: "Datum",
                uses: vec![("Antrag stellen".to_owned(), "erfasst (Pflicht)".to_owned())],
            }],
            diagram: Some("<svg/>".to_owned()),
            bpmn: Some("<bpmn:definitions/>".to_owned()),
        }
    }

    #[test]
    fn full_pages_describe_the_flow_with_escaped_text() {
        let text = markdown(&doc(Shown::Full), Language::De);
        assert!(
            text.starts_with("<callout color=\"gray_bg\">Diese Seite wird von flowy exportiert."),
            "{text}"
        );
        assert!(text.contains(
            "[▶ Vorgang starten](https://flowy.example.com/?flow=1&start=1) · [In flowy öffnen](https://flowy.example.com/?flow=1)"
        ));
        assert!(
            text.contains("Für \\*alle\\* Urlaube.\n\nAuch \\<b\\>Sonderurlaub\\</b\\>."),
            "{text}"
        );
        assert!(
            text.contains("## Diagramm\n\n## Ablauf"),
            "the image goes right after the heading: {text}"
        );
        assert!(text.contains("### 1. Antrag stellen\n\nWer: Mitarbeitende\n\n- 1 Arbeitstag\n"));
        assert!(text.contains("### 2. Genehmigt?\n\n- Weg „ja“ führt zu: Kalender\n"));
        assert!(
            text.contains("| Beginn \\| Ende | Datum | Antrag stellen | erfasst (Pflicht) |"),
            "{text}"
        );
    }

    #[test]
    fn locked_pages_say_nothing_but_that() {
        let text = markdown(&doc(Shown::NameOnly), Language::De);
        assert!(text.contains("Dieser Flow ist gesperrt."));
        assert!(
            !text.contains("Beschreibung") && !text.contains("Ablauf") && !text.contains("Urlaube")
        );
        let columns = properties(&doc(Shown::NameOnly), Language::De);
        assert_eq!(columns["Besitzer"]["select"], Value::Null);
        assert_eq!(columns["Rollen"]["multi_select"], json!([]));
        assert_eq!(columns["Tags"]["multi_select"], json!([]));
        assert_eq!(columns["Version"]["number"], Value::Null);
        assert_eq!(columns["Sichtbarkeit"]["select"]["name"], "gesperrt");
    }

    #[test]
    fn columns_hold_the_settings_of_a_flow() {
        let columns = properties(&doc(Shown::Full), Language::De);
        assert_eq!(
            columns["Name"]["title"][0]["text"]["content"],
            "Urlaub, Reise & mehr"
        );
        assert_eq!(columns["Besitzer"]["select"]["name"], "Mitarbeitende");
        assert_eq!(
            columns["Rollen"]["multi_select"],
            json!([{ "name": "Mitarbeitende" }, { "name": "Vorgesetzter" }])
        );
        assert_eq!(
            columns["Tags"]["multi_select"],
            json!([{ "name": "Personal  intern" }]),
            "no commas in options"
        );
        assert_eq!(columns["Version"]["number"], 3);
        assert_eq!(columns["Veröffentlicht"]["date"]["start"], "2026-12-15");
        assert_eq!(columns["Durchlaufzeit (Arbeitstage)"]["number"], 5.0);
        assert_eq!(columns["Ø Laufzeit (Arbeitstage)"]["number"], 3.5);
        let locked = properties(&doc(Shown::NameOnly), Language::De);
        assert_eq!(
            locked["Ø Laufzeit (Arbeitstage)"]["number"],
            Value::Null,
            "{locked}"
        );
        assert_eq!(
            columns["In flowy öffnen"]["url"],
            "https://flowy.example.com/?flow=1"
        );
        assert_eq!(
            columns["Vorgang starten"]["url"],
            "https://flowy.example.com/?flow=1&start=1"
        );
        assert_eq!(
            schema(Language::De).as_object().unwrap().len(),
            columns.as_object().unwrap().len()
        );
    }

    #[test]
    fn english_exports_name_columns_and_headings_in_english() {
        let text = markdown(&doc(Shown::Full), Language::En);
        assert!(text.starts_with("<callout color=\"gray_bg\">flowy exports this page."));
        assert!(text.contains("[▶ Start case]("), "{text}");
        assert!(text.contains("## Diagram\n\n## Steps"), "{text}");
        assert!(
            text.contains("Who: Mitarbeitende"),
            "role names stay as written: {text}"
        );
        assert!(text.contains("- Way “ja” leads to: Kalender\n"), "{text}");
        assert!(
            text.contains("| Data field | Kind | Task | Use |"),
            "{text}"
        );
        let locked = markdown(&doc(Shown::NameOnly), Language::En);
        assert!(locked.contains("This flow is locked."), "{locked}");

        let columns = properties(&doc(Shown::Full), Language::En);
        let names: Vec<&String> = columns.as_object().unwrap().keys().collect();
        let schema = schema(Language::En);
        assert_eq!(
            names,
            schema.as_object().unwrap().keys().collect::<Vec<_>>()
        );
        assert_eq!(columns["Owner"]["select"]["name"], "Mitarbeitende");
        assert_eq!(columns["Roles"]["multi_select"][1]["name"], "Vorgesetzter");
        assert_eq!(
            columns["Start case"]["url"],
            "https://flowy.example.com/?flow=1&start=1"
        );
    }

    #[test]
    fn flows_only_documented_say_so_and_offer_no_start() {
        let only = FlowDoc {
            documentation_only: true,
            start_link: None,
            ..doc(Shown::Full)
        };
        let text = markdown(&only, Language::De);
        assert!(text.contains("Dieser Flow ist nur dokumentiert"), "{text}");
        assert!(!text.contains("Vorgang starten"), "{text}");
        let columns = properties(&only, Language::De);
        assert_eq!(columns["Nur Doku"]["checkbox"], true);
        assert_eq!(columns["Vorgang starten"]["url"], Value::Null);
        assert_eq!(
            properties(&doc(Shown::Full), Language::En)["Documentation only"]["checkbox"],
            false
        );
    }

    #[test]
    fn views_show_every_column_or_those_to_work_with_in_order() {
        let ids: BTreeMap<String, String> = COLUMNS
            .iter()
            .enumerate()
            .map(|(number, column)| {
                (
                    words::column(Language::De, *column).to_owned(),
                    format!("p{number}"),
                )
            })
            .chain([("Eigene Spalte".to_owned(), "own".to_owned())])
            .collect();
        let table = view_columns(&ids, Language::De, &COLUMNS);
        let properties = table["properties"].as_array().unwrap();
        assert_eq!(
            properties.len(),
            COLUMNS.len(),
            "columns people added stay as they are"
        );
        assert!(
            properties
                .iter()
                .all(|property| property["visible"] == true)
        );
        assert_eq!(properties[0]["property_id"], "p0");

        let main = view_columns(&ids, Language::De, &MAIN_VIEW);
        let visible: Vec<&str> = main["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|property| property["visible"] == true)
            .filter_map(|property| property["property_id"].as_str())
            .collect();
        let expected: Vec<String> = [Column::Name, Column::Tags, Column::Open, Column::Start]
            .iter()
            .map(|column| ids[words::column(Language::De, *column)].clone())
            .collect();
        assert_eq!(visible, expected);
        assert_eq!(main["type"], "table");
    }

    #[test]
    fn a_new_database_name_keeps_the_place() {
        let settings = Settings {
            credential_key: "notion".to_owned(),
            parent_page: "1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d".to_owned(),
            language: Language::De,
            database_name: None,
        };
        assert_eq!(settings.title(), "flowy – Abläufe");
        let named = Settings {
            database_name: Some("Prozesse".to_owned()),
            ..settings.clone()
        };
        assert_eq!(named.title(), "Prozesse");
        assert!(settings.same_place(&named));
        let english = Settings {
            language: Language::En,
            ..settings.clone()
        };
        assert!(!settings.same_place(&english));
        assert_eq!(english.title(), "flowy – Flows");
    }

    #[test]
    fn pages_are_found_by_id_or_link() {
        let id = "1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d";
        let expected = Some("1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d".to_owned());
        assert_eq!(page_id(id), expected);
        assert_eq!(page_id("1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d"), expected);
        assert_eq!(
            page_id(&format!("https://www.notion.so/team/Ablaeufe-{id}?pvs=4")),
            expected
        );
        assert_eq!(
            page_id(&format!("https://www.notion.so/{id}#abc")),
            expected
        );
        assert_eq!(
            page_id(&format!("https://www.notion.so/team/Ablaeufe-{id}/")),
            expected
        );
        assert_eq!(page_id("https://www.notion.so/team/Ablaeufe"), None);
    }

    #[test]
    fn the_diagram_goes_after_its_heading() {
        let children = json!({ "results": [
            { "id": "b1", "type": "heading_2", "heading_2": { "rich_text": [{ "plain_text": "Beschreibung" }] } },
            { "id": "b2", "type": "paragraph", "paragraph": { "rich_text": [{ "plain_text": "Diagramm" }] } },
            { "id": "b3", "type": "heading_2", "heading_2": { "rich_text": [{ "plain_text": "Diagramm" }] } },
        ]});
        assert_eq!(heading_block(&children, "Diagramm").as_deref(), Some("b3"));
        assert_eq!(heading_block(&json!({ "results": [] }), "Diagramm"), None);
    }

    #[test]
    fn the_database_page_says_flowy_exports_it_and_links_flowy() {
        let note = database_description("https://flowy.example.com", Language::De);
        let words: String = note
            .as_array()
            .unwrap()
            .iter()
            .map(|part| part["text"]["content"].as_str().unwrap())
            .collect();
        assert!(
            words.starts_with("Diese Datenbank wird von flowy exportiert."),
            "{words}"
        );
        assert_eq!(note[1]["text"]["link"]["url"], "https://flowy.example.com/");
    }
}
