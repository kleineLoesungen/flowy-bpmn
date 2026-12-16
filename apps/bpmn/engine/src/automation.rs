//! Runs automatic tasks (ADR 18): webhooks, mails and documents.
//!
//! The worker takes due tasks one by one (`FOR UPDATE SKIP LOCKED`, so several
//! engines may run), fills the templates with the data pool and values about
//! the instance and does the work. A failed attempt is tried again after 1 and
//! after 5 minutes; after the third the flow goes on anyway and the history
//! notes the error. Then the task is completed by `flowy` like a person would
//! complete it: values of a webhook's answer, the event and the next tasks are
//! written in one transaction.

use crate::words::{self, Texts};
use std::collections::HashMap;
use std::time::Duration;

use flowy_bpmn_model::automation::{Document, Mail, Webhook, WebhookAuth};
use flowy_bpmn_model::fields::DataField;
use flowy_bpmn_model::templates::{Escape, render};
use flowy_bpmn_model::{Automation, ProcessModel};
use flowy_runtime::BoxError;
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::{self, Context};
use crate::data;
use crate::db::{self, DueTask, NewDocument, TaskRow};
use crate::flow::{self, Choices};
use crate::notifier::{MailOutcome, Notify};
use crate::services::{Directory, Store};
use crate::web::{self, Web};

/// Who completes automatic tasks in the history.
pub const ACTOR: &str = "flowy";

/// Attempts before the flow goes on with a note.
pub const MAX_ATTEMPTS: i32 = 3;

/// How often the worker looks for due tasks.
const INTERVAL: Duration = Duration::from_secs(2);

/// What the worker needs.
#[derive(Clone)]
pub struct Worker {
    pub pool: PgPool,
    pub store: Store,
    pub directory: Directory,
    /// `None`: mails are not set up.
    pub notify: Option<Notify>,
    pub web: Web,
    /// Address of the app for `{{vorgang.link}}`, without trailing slash.
    pub public_url: String,
}

pub fn spawn(worker: Worker) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            if let Err(error) = worker.run_due().await {
                tracing::warn!(%error, "running automatic tasks failed; trying again");
            }
        }
    });
}

impl Worker {
    /// Runs every task that is due now.
    pub async fn run_due(&self) -> Result<(), BoxError> {
        while let Some(due) = db::claim_due_task(&self.pool).await? {
            self.run(&due).await?;
        }
        Ok(())
    }

    async fn run(&self, due: &DueTask) -> Result<(), BoxError> {
        let Some(task) = db::find_task(&self.pool, due.id).await? else {
            return Ok(());
        };
        let xml = db::definition_xml(&self.pool, task.process_id, task.version)
            .await?
            .ok_or("definition of a running instance is missing")?;
        let model = api::model_of(&xml).map_err(|error| error.to_string())?;
        let definitions =
            db::definition_data_fields(&self.pool, task.process_id, task.version).await?;
        if task.action.as_deref() == Some("call") {
            return self.run_call(&task, &model, &definitions, due).await;
        }
        let Some(automation) = model
            .node(&task.node_id)
            .and_then(|node| node.automation.clone())
        else {
            return Err("an automatic task has no settings".into());
        };

        let prepared = match self.prepare(&task, &model).await {
            Ok(prepared) => prepared,
            Err(reason) => {
                tracing::warn!(task = %task.id, %reason, "an automatic task waits");
                db::postpone_task(&self.pool, task.id, &reason).await?;
                return Ok(());
            }
        };
        let result = match &automation {
            Automation::Document(document) => Ok(self.document(document, &prepared.values)),
            Automation::Webhook(webhook) => self.webhook(&task, webhook, &prepared.values).await,
            Automation::Mail(mail) => self.mail(&task, mail, &prepared.values).await,
        };
        let outcome = match result {
            Ok(done) => Outcome { done, error: None },
            Err(failure) if failure.retry && due.attempts < MAX_ATTEMPTS => {
                tracing::info!(task = %task.id, attempt = due.attempts, error = %failure.message, "an automatic task failed; trying again");
                db::set_task_error(&self.pool, task.id, &failure.message).await?;
                return Ok(());
            }
            Err(failure) => {
                tracing::warn!(task = %task.id, error = %failure.message, "an automatic task failed; the flow goes on");
                Outcome {
                    done: Done::default(),
                    error: Some(failure.message),
                }
            }
        };
        self.complete(
            &task,
            &model,
            &definitions,
            automation.action(),
            due,
            outcome,
            &prepared,
        )
        .await
    }

    /// The instance a call task started has ended (ADR 19). Completed: its
    /// values for the fields the task enters and its documents come back, and
    /// the flow goes on. Withdrawn or cancelled: the task can be started again.
    async fn run_call(
        &self,
        task: &TaskRow,
        model: &ProcessModel,
        definitions: &[DataField],
        due: &DueTask,
    ) -> Result<(), BoxError> {
        let child = match task.child_instance_id {
            Some(child) => db::find_instance(&self.pool, child).await?,
            None => None,
        };
        let Some(child) = child.filter(|child| child.completed_at.is_some()) else {
            // Woken without an ended instance: nothing to do until one ends.
            db::sleep_task(&self.pool, task.id).await?;
            return Ok(());
        };
        if child.end_reason.as_deref() != Some("completed") {
            return self.reset_call(task, &child).await;
        }
        let prepared = match self.prepare(task, model).await {
            Ok(prepared) => prepared,
            Err(reason) => {
                db::postpone_task(&self.pool, task.id, &reason).await?;
                return Ok(());
            }
        };
        let outcome = Outcome {
            done: self.call_result(task, model, definitions, &child).await?,
            error: None,
        };
        self.complete(task, model, definitions, "call", due, outcome, &prepared)
            .await
    }

    /// The started instance was withdrawn or cancelled: the call task can be started again.
    async fn reset_call(&self, task: &TaskRow, child: &db::InstanceRow) -> Result<(), BoxError> {
        let mut transaction = self.pool.begin().await?;
        db::lock_instance(&mut transaction, task.instance_id).await?;
        db::reset_call_task(&mut transaction, task.id).await?;
        db::insert_event(
            &mut transaction,
            task.instance_id,
            ACTOR,
            "call_ended",
            Some((task.id, &task.node_id)),
            &json!({ "child": child.id, "reason": child.end_reason }),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// What comes back from a finished instance: into the fields the call task
    /// enters, the values with the same key or mapped to them (issue #72), and
    /// the documents it wrote itself.
    async fn call_result(
        &self,
        task: &TaskRow,
        model: &ProcessModel,
        definitions: &[DataField],
        child: &db::InstanceRow,
    ) -> Result<Done, BoxError> {
        let node = model.node(&task.node_id);
        let entered: Vec<DataField> = definitions
            .iter()
            .filter(|field| {
                node.is_some_and(|node| {
                    node.data.iter().any(|data| {
                        data.field == field.key && data.data_use == flowy_bpmn_model::DataUse::Enter
                    })
                })
            })
            .cloned()
            .collect();
        let receive = node
            .and_then(|node| node.call.as_ref())
            .map_or(&[][..], |call| &call.receive[..]);
        let mut connection = self.pool.acquire().await?;
        let values = api::current_values(&mut connection, child.id)
            .await
            .map_err(|error| error.to_string())?;
        drop(connection);
        let answer = flowy_bpmn_model::call::hand_over(&values, &entered, receive)
            .into_iter()
            .collect();
        // Not the copies it got from here.
        let documents = db::documents_of(&self.pool, child.id)
            .await?
            .into_iter()
            .filter(|document| document.from_instance_id != Some(task.instance_id))
            .map(|document| {
                (
                    document.name,
                    document.media_type,
                    document.content,
                    Some(child.id),
                )
            })
            .collect();
        Ok(Done {
            details: json!({ "child": child.id, "process": child.process_name }),
            answer,
            documents,
        })
    }

    /// The values for templates and, if the next step needs it, the
    /// supervisor; `Err` if that cannot be found out right now.
    async fn prepare(&self, task: &TaskRow, model: &ProcessModel) -> Result<Prepared, Texts> {
        let mut connection = self.pool.acquire().await.map_err(Texts::technical)?;
        let mut joins = db::joins_of(&mut connection, task.instance_id)
            .await
            .map_err(Texts::technical)?;
        let step = flow::advance(
            model,
            &flow::outgoing_ids(model, &task.node_id),
            &Choices::default(),
            &mut joins,
        )
        .map_err(words::note_path_open)?;
        let supervisor = self.supervisor_for(task, model, &step).await?;

        let mut values: HashMap<String, Value> =
            api::current_values(&mut connection, task.instance_id)
                .await
                .map_err(Texts::technical)?;
        for (key, value) in self.context(task).await? {
            values.insert(key.to_owned(), Value::String(value));
        }
        Ok(Prepared { values, supervisor })
    }

    /// The creator's supervisor, if the next step opens a task for them.
    async fn supervisor_for(
        &self,
        task: &TaskRow,
        model: &ProcessModel,
        step: &flow::Step,
    ) -> Result<Option<String>, Texts> {
        if !api::opens_person_task(model, step) {
            return Ok(None);
        }
        let supervisor = self
            .directory
            .supervisor_of(&task.instance_created_by)
            .await
            .map_err(Texts::technical)?;
        Ok(Some(supervisor.ok_or_else(words::note_no_supervisor)?))
    }

    /// The values about the instance templates may use, besides the data fields.
    async fn context(&self, task: &TaskRow) -> Result<Vec<(&'static str, String)>, Texts> {
        let creator = self
            .directory
            .contact(&task.instance_created_by)
            .await
            .map_err(Texts::technical)?;
        let worker = match db::opened_by(&self.pool, task.id, ACTOR)
            .await
            .map_err(Texts::technical)?
        {
            Some(user) => self
                .directory
                .contact(&user)
                .await
                .map_err(Texts::technical)?,
            None => crate::services::Contact::default(),
        };
        let today = OffsetDateTime::now_utc().date();
        let context = [
            ("vorgang.id", Some(task.instance_id.to_string())),
            (
                "vorgang.link",
                Some(format!(
                    "{}/#instance?id={}",
                    self.public_url, task.instance_id
                )),
            ),
            ("flow.name", Some(task.process_name.clone())),
            ("flow.version", Some(task.version.to_string())),
            (
                "ersteller.name",
                creator
                    .name
                    .or_else(|| task.instance_created_by_name.clone()),
            ),
            ("ersteller.email", creator.email),
            ("bearbeiter.name", worker.name),
            ("bearbeiter.email", worker.email),
            (
                "heute",
                Some(format!(
                    "{:04}-{:02}-{:02}",
                    today.year(),
                    u8::from(today.month()),
                    today.day()
                )),
            ),
        ];
        Ok(context
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect())
    }

    fn document(&self, document: &Document, values: &HashMap<String, Value>) -> Done {
        let _ = self;
        let media_type = Document::media_type(&document.name).unwrap_or("text/plain");
        let name = file_name(
            &render(&document.name, values, Escape::None),
            &document.name,
        );
        let content = render(&document.body, values, Escape::for_media_type(media_type));
        Done {
            details: json!({ "document": name }),
            documents: vec![(name, media_type.to_owned(), content, None)],
            ..Done::default()
        }
    }

    /// The body and its media type: none for GET, a document or the rendered template.
    async fn webhook_body(
        &self,
        task: &TaskRow,
        webhook: &Webhook,
        values: &HashMap<String, Value>,
    ) -> Result<(Option<String>, Option<String>), Failure> {
        if webhook.method == "GET" {
            return Ok((None, None));
        }
        if let Some(node) = &webhook.document {
            let document = self
                .document_of(task.instance_id, node)
                .await?
                .ok_or_else(|| Failure::final_(words::note_document_missing(node)))?;
            return Ok((Some(document.content), Some(document.media_type)));
        }
        let body = render(
            &webhook.body,
            values,
            Escape::for_media_type(&webhook.content_type),
        );
        Ok((Some(body), Some(webhook.content_type.clone())))
    }

    /// The header that proves where the call comes from: the credential or an HMAC of the body.
    async fn auth_header(
        &self,
        webhook: &Webhook,
        body: Option<&str>,
    ) -> Result<Option<(String, String)>, Failure> {
        if webhook.auth == WebhookAuth::None {
            return Ok(None);
        }
        let key = webhook.credential.as_deref().unwrap_or_default();
        let secret = self
            .store
            .credential(key)
            .await
            .map_err(|error| Failure::retry(Texts::technical(error)))?
            .ok_or_else(|| Failure::final_(words::note_credential_gone(key)))?;
        Ok(match webhook.auth {
            WebhookAuth::Header => Some((
                webhook
                    .header
                    .clone()
                    .unwrap_or_else(|| "Authorization".to_owned()),
                secret,
            )),
            WebhookAuth::Hmac => Some((
                "x-flowy-signature".to_owned(),
                web::signature(&secret, body.unwrap_or_default()),
            )),
            WebhookAuth::None => None,
        })
    }

    async fn webhook(
        &self,
        task: &TaskRow,
        webhook: &Webhook,
        values: &HashMap<String, Value>,
    ) -> Result<Done, Failure> {
        let url = render(&webhook.url, values, Escape::Url);
        let (body, content_type) = self.webhook_body(task, webhook, values).await?;
        let mut headers = Vec::new();
        if let Some(content_type) = content_type {
            headers.push(("content-type".to_owned(), content_type));
        }
        headers.extend(self.auth_header(webhook, body.as_deref()).await?);
        let response = self
            .web
            .send(web::Request {
                method: &webhook.method,
                url: &url,
                headers,
                body,
            })
            .await
            .map_err(Failure::retry)?;
        if !(200..300).contains(&response.status) {
            let message = words::note_answer(response.status, &snippet(&response.body));
            // A client error stays one: trying again does not help.
            return Err(
                if response.status == 408 || response.status == 429 || response.status >= 500 {
                    Failure::retry(message)
                } else {
                    Failure::final_(message)
                },
            );
        }
        let answer = answer_values(response.content_type.as_deref(), &response.body);
        Ok(Done {
            details: json!({ "status": response.status }),
            answer,
            ..Done::default()
        })
    }

    async fn mail(
        &self,
        task: &TaskRow,
        mail: &Mail,
        values: &HashMap<String, Value>,
    ) -> Result<Done, Failure> {
        let Some(notify) = &self.notify else {
            return Err(Failure::final_(words::note_mail_not_set_up()));
        };
        let to: Vec<String> = render(&mail.to, values, Escape::None)
            .split([',', ';', ' ', '\n', '\t'])
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(str::to_owned)
            .collect();
        if to.is_empty() {
            return Err(Failure::final_(words::note_no_recipients()));
        }
        let subject = render(&mail.subject, values, Escape::None).replace(['\r', '\n'], " ");
        let text = render(&mail.body, values, Escape::None);
        let mut attachments = Vec::new();
        let mut missing = Vec::new();
        for node in &mail.attachments {
            match self.document_of(task.instance_id, node).await? {
                Some(document) => attachments.push(json!({
                    "name": document.name,
                    "contentType": document.media_type,
                    "content": document.content,
                })),
                None => missing.push(node.clone()),
            }
        }
        let request = json!({
            "to": to,
            "subject": subject,
            "text": text,
            "attachments": attachments,
        });
        match notify.mail(&request).await {
            MailOutcome::Sent => Ok(Done {
                details: json!({
                    "recipients": to.len(),
                    "attachments": attachments.len(),
                    "missingAttachments": missing,
                }),
                ..Done::default()
            }),
            MailOutcome::Refused(message) => Err(Failure::final_(message)),
            MailOutcome::Retry(message) => Err(Failure::retry(message)),
        }
    }

    async fn document_of(
        &self,
        instance_id: Uuid,
        node: &str,
    ) -> Result<Option<db::DocumentRow>, Failure> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|error| Failure::retry(Texts::technical(error)))?;
        db::latest_document(&mut connection, instance_id, node)
            .await
            .map_err(|error| Failure::retry(Texts::technical(error)))
    }

    /// Completes the task and moves the tokens on, in one transaction.
    #[allow(clippy::too_many_arguments)]
    async fn complete(
        &self,
        task: &TaskRow,
        model: &ProcessModel,
        definitions: &[DataField],
        action: &str,
        due: &DueTask,
        outcome: Outcome,
        prepared: &Prepared,
    ) -> Result<(), BoxError> {
        let mut transaction = self.pool.begin().await?;
        db::lock_instance(&mut transaction, task.instance_id).await?;
        let current = api::current_values(&mut transaction, task.instance_id)
            .await
            .map_err(|error| error.to_string())?;
        let (changes, ignored) =
            answer_changes(model, task, definitions, &current, &outcome.done.answer)?;
        let mut joins = db::joins_of(&mut transaction, task.instance_id).await?;
        let step = flow::advance(
            model,
            &flow::outgoing_ids(model, &task.node_id),
            &Choices::default(),
            &mut joins,
        )
        .map_err(|error| format!("{error:?}"))?;
        if !db::complete_task(&mut transaction, task.id, ACTOR, None).await? {
            return Ok(());
        }
        api::write_changes(
            &mut transaction,
            task.instance_id,
            Some(task.id),
            ACTOR,
            &changes,
        )
        .await?;
        let mut details = details_of(action, due.attempts, &outcome, &ignored);
        let written = write_documents(&mut transaction, task, &outcome.done.documents).await?;
        note_documents(&mut details, &written);
        db::insert_event(
            &mut transaction,
            task.instance_id,
            ACTOR,
            "task_completed",
            Some((task.id, &task.node_id)),
            &json!({
                "choices": step.used,
                "comment": null,
                "passed": step.passed,
                "flows": step.flows,
                "values": changes,
                "automation": details,
            }),
        )
        .await?;
        move_on(
            &mut transaction,
            model,
            task,
            &step,
            &joins,
            prepared.supervisor.as_deref(),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }
}

/// Opens the next tasks and ends the instance if nothing is left, as `flowy`.
async fn move_on(
    transaction: &mut sqlx::PgConnection,
    model: &ProcessModel,
    task: &TaskRow,
    step: &flow::Step,
    joins: &flow::Joins,
    supervisor: Option<&str>,
) -> Result<(), BoxError> {
    let mut context = Context {
        connection: transaction,
        model,
        instance_id: task.instance_id,
        actor: ACTOR,
        creator: &task.instance_created_by,
        supervisor,
    };
    api::move_on(&mut context, step, joins)
        .await
        .map_err(|error| error.to_string().into())
}

/// The data pool changes an answer makes: it fills what the task enters,
/// nothing is required of a machine. Keys that fit no field are listed.
fn answer_changes(
    model: &ProcessModel,
    task: &TaskRow,
    definitions: &[DataField],
    current: &HashMap<String, Value>,
    answer: &Map<String, Value>,
) -> Result<(Vec<data::ValueChange>, Vec<String>), BoxError> {
    let mut fields = data::task_fields(model, &task.node_id, definitions, current);
    for field in &mut fields {
        field.required = false;
    }
    let mut ignored = Vec::new();
    let mut entered = HashMap::new();
    for (key, value) in answer {
        let single = Map::from_iter([(key.clone(), value.clone())]);
        match data::entered_values(&fields, &single, current) {
            Ok(values) => entered.extend(values),
            Err(_) => ignored.push(key.clone()),
        }
    }
    let changes =
        data::changed_values(&fields, &entered, current).map_err(|error| error.to_string())?;
    Ok((changes, ignored))
}

/// One written document is linked from the event; several are counted.
fn note_documents(details: &mut Value, written: &[Uuid]) {
    if let [id] = written {
        details["documentId"] = json!(id);
    } else if !written.is_empty() {
        details["documents"] = json!(written.len());
    }
}

/// Stores what a run produced at the task's instance; returns the new ids.
async fn write_documents(
    transaction: &mut sqlx::PgConnection,
    task: &TaskRow,
    documents: &[(String, String, String, Option<Uuid>)],
) -> Result<Vec<Uuid>, sqlx::Error> {
    let mut written = Vec::new();
    for (name, media_type, content, from) in documents {
        written.push(
            db::insert_document(
                transaction,
                &NewDocument {
                    instance_id: task.instance_id,
                    task_id: Some(task.id),
                    from_instance_id: *from,
                    node_id: &task.node_id,
                    name,
                    media_type,
                    content,
                },
            )
            .await?,
        );
    }
    Ok(written)
}

/// What the history shows about the run.
fn details_of(action: &str, attempts: i32, outcome: &Outcome, ignored: &[String]) -> Value {
    let mut details = json!({
        "action": action,
        "ok": outcome.error.is_none(),
        "attempts": attempts,
    });
    if let Some(error) = &outcome.error {
        // `error` in German as before; `errors` in every language (issue #78).
        details["error"] = json!(error.de);
        details["errors"] = json!(error);
    }
    if !ignored.is_empty() {
        details["ignored"] = json!(ignored);
    }
    if let (Value::Object(target), Value::Object(extra)) = (&mut details, &outcome.done.details) {
        target.extend(extra.clone());
    }
    details
}

struct Prepared {
    values: HashMap<String, Value>,
    supervisor: Option<String>,
}

/// What a successful run gives.
#[derive(Default)]
struct Done {
    /// Shown in the history, e.g. the status of a webhook.
    details: Value,
    /// Object of a webhook's JSON answer.
    answer: Map<String, Value>,
    /// Name, media type, content and the instance it came from.
    documents: Vec<(String, String, String, Option<Uuid>)>,
}

struct Outcome {
    done: Done,
    error: Option<Texts>,
}

struct Failure {
    message: Texts,
    retry: bool,
}

impl Failure {
    fn retry(message: Texts) -> Self {
        Self {
            message,
            retry: true,
        }
    }

    fn final_(message: Texts) -> Self {
        Self {
            message,
            retry: false,
        }
    }
}

/// A rendered file name without path parts or control characters; the
/// template's name if nothing usable is left.
fn file_name(rendered: &str, template: &str) -> String {
    let cleaned: String = rendered
        .chars()
        .map(|character| {
            if character.is_control() || matches!(character, '/' | '\\' | ':' | '"') {
                '-'
            } else {
                character
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_owned();
    if cleaned.is_empty() || Document::media_type(&cleaned).is_none() {
        template.replace(['/', '\\'], "-")
    } else {
        cleaned.chars().take(200).collect()
    }
}

/// The start of an answer for the history.
fn snippet(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    if text.chars().count() > 200 {
        format!("{}…", text.chars().take(200).collect::<String>())
    } else if text.is_empty() {
        "ohne Inhalt".to_owned()
    } else {
        text.to_owned()
    }
}

/// The keys of a JSON object answer; anything else fills nothing.
fn answer_values(content_type: Option<&str>, body: &[u8]) -> Map<String, Value> {
    let json_like = content_type.is_some_and(|value| value.contains("json"))
        || body.trim_ascii_start().first() == Some(&b'{');
    if !json_like {
        return Map::new();
    }
    match serde_json::from_slice(body) {
        Ok(Value::Object(object)) => object,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_keeps_why_an_automatic_task_failed_in_every_language() {
        let outcome = Outcome {
            done: Done::default(),
            error: Some(words::note_mail_not_set_up()),
        };
        let details = details_of("mail", 1, &outcome, &[]);
        assert_eq!(details["ok"], false);
        // `error` in German as before, for whoever reads only that.
        assert_eq!(details["error"], "Mails sind nicht eingerichtet.");
        assert_eq!(
            details["errors"],
            json!({ "de": "Mails sind nicht eingerichtet.", "en": "Mail is not set up." })
        );
        // What another system answered stays as it came.
        let answer = Outcome {
            done: Done::default(),
            error: Some(words::note_answer(500, "boom")),
        };
        assert_eq!(
            details_of("webhook", 3, &answer, &[])["errors"]["en"],
            "Answer 500: boom"
        );
        let fine = Outcome {
            done: Done::default(),
            error: None,
        };
        assert_eq!(details_of("mail", 1, &fine, &[]).get("errors"), None);
    }

    #[test]
    fn file_names_stay_file_names() {
        assert_eq!(
            file_name("antrag-Max.json", "antrag-{{x}}.json"),
            "antrag-Max.json"
        );
        assert_eq!(
            file_name("../../etc/passwd.json", "a.json"),
            "-..-etc-passwd.json"
        );
        assert_eq!(file_name("antrag", "antrag.txt"), "antrag.txt");
        assert_eq!(file_name("   ", "antrag.md"), "antrag.md");
    }

    #[test]
    fn only_json_objects_fill_data_fields() {
        let filled = answer_values(Some("application/json"), br#"{"status":"ok","tage":3}"#);
        assert_eq!(filled.len(), 2);
        assert_eq!(answer_values(None, br#"{"a":1}"#).len(), 1);
        assert_eq!(answer_values(Some("text/plain"), b"ok"), Map::new());
        assert_eq!(
            answer_values(Some("application/json"), b"[1,2]"),
            Map::new()
        );
    }
}
