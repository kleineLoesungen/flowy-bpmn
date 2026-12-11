//! Automatic tasks (ADR 18): a webhook, a mail or a document, run by the
//! engine instead of a person. In BPMN a webhook or a document is a
//! `serviceTask` with `flowy:action`, a mail a `sendTask`; their settings are
//! in the task's `extensionElements`:
//!
//! ```xml
//! <bpmn:serviceTask id="Hook" flowy:action="webhook">
//!   <bpmn:extensionElements>
//!     <flowy:webhook url="https://…" method="POST" auth="hmac" credential="hr-api">{"tage": {{urlaubstage}}}</flowy:webhook>
//!   </bpmn:extensionElements>
//! </bpmn:serviceTask>
//! <bpmn:sendTask id="Mail">
//!   <bpmn:extensionElements>
//!     <flowy:mail to="{{ersteller.email}}" subject="Urlaub" attachments="Doc">Hallo {{ersteller.name}}</flowy:mail>
//!   </bpmn:extensionElements>
//! </bpmn:sendTask>
//! <bpmn:serviceTask id="Doc" flowy:action="document">
//!   <bpmn:extensionElements><flowy:document name="antrag.json">{…}</flowy:document></bpmn:extensionElements>
//! </bpmn:serviceTask>
//! ```

use roxmltree::Node as XmlNode;
use serde::Serialize;

use crate::read::{flowy_attribute, flowy_extensions};
use crate::templates::{CONTEXT_KEYS, placeholders};
use crate::{NodeKind, Problem, ProblemCode, ProcessModel};

/// File extensions a document may have, with their media types.
pub const DOCUMENT_TYPES: &[(&str, &str)] = &[
    ("json", "application/json"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("txt", "text/plain"),
    ("md", "text/markdown"),
    ("xml", "application/xml"),
    ("csv", "text/csv"),
];

/// HTTP methods a webhook may use.
pub const METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE"];

/// What an automatic task does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Automation {
    Webhook(Webhook),
    Mail(Mail),
    Document(Document),
}

impl Automation {
    /// `webhook`, `mail` or `document`, as the engine stores it.
    #[must_use]
    pub fn action(&self) -> &'static str {
        match self {
            Self::Webhook(_) => "webhook",
            Self::Mail(_) => "mail",
            Self::Document(_) => "document",
        }
    }
}

/// How a webhook proves where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WebhookAuth {
    None,
    /// A header (e.g. `Authorization`) with the credential as value.
    Header,
    /// `X-Flowy-Signature: sha256=<hex>` over the body, keyed with the credential.
    Hmac,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Webhook {
    /// Template; values are URL-encoded.
    pub url: String,
    pub method: String,
    pub content_type: String,
    pub auth: WebhookAuth,
    /// Key of the credential (Store) for `Header` and `Hmac`.
    pub credential: Option<String>,
    /// Header name for `Header`.
    pub header: Option<String>,
    /// Template of the body; empty when `document` is set.
    pub body: String,
    /// Id of a document task whose document is sent as body.
    pub document: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mail {
    /// Template; addresses separated by commas or semicolons.
    pub to: String,
    pub subject: String,
    pub body: String,
    /// Ids of document tasks whose documents are attached.
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    /// File name template; its extension decides the type.
    pub name: String,
    pub body: String,
}

impl Document {
    /// The media type from the file name's extension, if it is allowed.
    #[must_use]
    pub fn media_type(name: &str) -> Option<&'static str> {
        let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
        DOCUMENT_TYPES
            .iter()
            .find(|(known, _)| *known == extension)
            .map(|(_, media)| *media)
    }
}

/// Reads the settings of a `serviceTask` or `sendTask`; `Err` explains what is missing.
pub(crate) fn read(task: XmlNode) -> Result<Automation, String> {
    let text = |element: XmlNode| element.text().unwrap_or_default().trim().to_owned();
    let attribute = |element: XmlNode, name: &str| {
        element
            .attribute(name)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    if task.tag_name().name() == "sendTask" {
        let mail = flowy_extensions(task, "mail")
            .next()
            .ok_or("A mail task needs `flowy:mail` with recipients, subject and text.")?;
        return Ok(Automation::Mail(Mail {
            to: attribute(mail, "to").unwrap_or_default(),
            subject: attribute(mail, "subject").unwrap_or_default(),
            body: text(mail),
            attachments: attribute(mail, "attachments")
                .map(|ids| ids.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default(),
        }));
    }
    match flowy_attribute(task, "action") {
        Some("webhook") => {
            let hook = flowy_extensions(task, "webhook")
                .next()
                .ok_or("A webhook needs `flowy:webhook` with a URL.")?;
            let auth = match attribute(hook, "auth").as_deref() {
                None | Some("none") => WebhookAuth::None,
                Some("header") => WebhookAuth::Header,
                Some("hmac") => WebhookAuth::Hmac,
                Some(other) => {
                    return Err(format!(
                        "Unknown webhook auth `{other}`; use none, header or hmac."
                    ));
                }
            };
            Ok(Automation::Webhook(Webhook {
                url: attribute(hook, "url").unwrap_or_default(),
                method: attribute(hook, "method")
                    .map_or_else(|| "POST".to_owned(), |method| method.to_ascii_uppercase()),
                content_type: attribute(hook, "contentType")
                    .unwrap_or_else(|| "application/json".to_owned()),
                auth,
                credential: attribute(hook, "credential"),
                header: attribute(hook, "header"),
                body: text(hook),
                document: attribute(hook, "document"),
            }))
        }
        Some("document") => {
            let document = flowy_extensions(task, "document")
                .next()
                .ok_or("A document task needs `flowy:document` with a file name and content.")?;
            Ok(Automation::Document(Document {
                name: attribute(document, "name").unwrap_or_default(),
                body: text(document),
            }))
        }
        Some(other) => Err(format!(
            "Unknown `flowy:action` `{other}`; use webhook or document."
        )),
        None => Err("A service task needs `flowy:action` webhook or document.".to_owned()),
    }
}

/// Checks the settings of every automatic task: what is required, document
/// references, known placeholders, and no choice right after it, because
/// nobody would be there to make it.
pub(crate) fn check(model: &ProcessModel, problems: &mut Vec<Problem>) {
    let documents: Vec<&str> = model
        .nodes
        .iter()
        .filter(|node| matches!(node.automation, Some(Automation::Document(_))))
        .map(|node| node.id.as_str())
        .collect();
    let fields = model.data_fields();
    for node in &model.nodes {
        let Some(automation) = &node.automation else {
            continue;
        };
        let mut invalid = |message: String| {
            problems.push(Problem::new(
                ProblemCode::InvalidAutomation,
                Some(&node.id),
                message,
            ));
        };
        let mut templates: Vec<&str> = Vec::new();
        match automation {
            Automation::Webhook(hook) => {
                if hook.url.is_empty() {
                    invalid("The webhook needs a URL.".to_owned());
                }
                if !METHODS.contains(&hook.method.as_str()) {
                    invalid(format!("The method must be one of {}.", METHODS.join(", ")));
                }
                if hook.auth != WebhookAuth::None && hook.credential.is_none() {
                    invalid("Header and HMAC need a credential.".to_owned());
                }
                if hook.auth == WebhookAuth::Header && hook.header.is_none() {
                    invalid("Header auth needs the header name, e.g. Authorization.".to_owned());
                }
                match &hook.document {
                    Some(document) if !documents.contains(&document.as_str()) => {
                        invalid(format!("`{document}` is no document task of this process."));
                    }
                    None if hook.body.is_empty() && hook.method != "GET" => {
                        invalid("The webhook needs a body: a template or a document.".to_owned());
                    }
                    _ => {}
                }
                templates.extend([hook.url.as_str(), hook.body.as_str()]);
            }
            Automation::Mail(mail) => {
                if mail.to.is_empty() || mail.subject.is_empty() || mail.body.is_empty() {
                    invalid("The mail needs recipients, a subject and a text.".to_owned());
                }
                for attachment in mail
                    .attachments
                    .iter()
                    .filter(|id| !documents.contains(&id.as_str()))
                {
                    invalid(format!(
                        "`{attachment}` is no document task of this process."
                    ));
                }
                templates.extend([mail.to.as_str(), mail.subject.as_str(), mail.body.as_str()]);
            }
            Automation::Document(document) => {
                if Document::media_type(&document.name).is_none() {
                    let allowed: Vec<&str> = DOCUMENT_TYPES
                        .iter()
                        .map(|(extension, _)| *extension)
                        .collect();
                    invalid(format!(
                        "The file name needs one of the extensions {}.",
                        allowed.join(", ")
                    ));
                }
                if document.body.is_empty() {
                    invalid("The document needs content.".to_owned());
                }
                templates.extend([document.name.as_str(), document.body.as_str()]);
            }
        }
        for key in templates.into_iter().flat_map(placeholders) {
            if !CONTEXT_KEYS.contains(&key.as_str()) && !fields.contains(&key.as_str()) {
                problems.push(Problem::new(
                    ProblemCode::UnknownPlaceholder,
                    Some(&node.id),
                    format!(
                        "`{{{{{key}}}}}` is neither a data field of this process nor a known value."
                    ),
                ));
            }
        }
        // Nobody could choose at a gateway reached right after this task.
        for flow in model.outgoing(&node.id) {
            if model.node(&flow.target).is_some_and(|target| {
                target.kind == NodeKind::ExclusiveGateway && model.outgoing(&target.id).count() > 1
            }) {
                problems.push(Problem::new(
                    ProblemCode::ChoiceAfterAutomation,
                    Some(&node.id),
                    "A choice right after an automatic task has nobody to make it; put a task in between.",
                ));
            }
        }
    }
}
