//! Templates of automatic tasks (ADR 18): text with placeholders such as
//! `{{urlaubstage}}` or `{{ersteller.name}}`, filled when the task runs.
//! No I/O; the engine supplies the values.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::BuildHasher;

use serde_json::Value;

/// Values about the instance that every template may use, besides data fields.
pub const CONTEXT_KEYS: &[&str] = &[
    "vorgang.id",
    "vorgang.link",
    "flow.name",
    "flow.version",
    "ersteller.name",
    "ersteller.email",
    "bearbeiter.name",
    "bearbeiter.email",
    "heute",
];

/// How values are written into the text around them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escape {
    /// As they are: plain text, Markdown, YAML, CSV, mails.
    None,
    /// Inside a JSON string: quotes, backslashes and control characters escaped.
    Json,
    /// XML text and attributes: `&`, `<`, `>`, quotes escaped.
    Xml,
    /// Part of a URL: everything but unreserved characters percent-encoded.
    Url,
}

impl Escape {
    /// The escaping that fits a media type such as `application/json`.
    #[must_use]
    pub fn for_media_type(media_type: &str) -> Self {
        let media_type = media_type.to_ascii_lowercase();
        if media_type.contains("json") {
            Self::Json
        } else if media_type.contains("xml") {
            Self::Xml
        } else {
            Self::None
        }
    }
}

/// The keys of all placeholders in a template, in order, without duplicates.
#[must_use]
pub fn placeholders(template: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for (key, _) in spans(template) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Fills the placeholders with `values`; unknown keys become empty.
#[must_use]
pub fn render<S: BuildHasher>(
    template: &str,
    values: &HashMap<String, Value, S>,
    escape: Escape,
) -> String {
    let mut out = String::with_capacity(template.len());
    let mut last = 0;
    for (key, range) in spans(template) {
        out.push_str(&template[last..range.start]);
        if let Some(value) = values.get(&key) {
            out.push_str(&escaped(&plain(value), escape));
        }
        last = range.end;
    }
    out.push_str(&template[last..]);
    out
}

/// A value as text: strings as they are, numbers and booleans as in JSON, null empty.
fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn escaped(text: &str, escape: Escape) -> String {
    match escape {
        Escape::None => text.to_owned(),
        Escape::Json => {
            let quoted = Value::from(text).to_string();
            quoted[1..quoted.len() - 1].to_owned()
        }
        Escape::Xml => text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;"),
        Escape::Url => {
            let mut encoded = String::with_capacity(text.len());
            for byte in text.bytes() {
                if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                    encoded.push(char::from(byte));
                } else {
                    let _ = write!(encoded, "%{byte:02X}");
                }
            }
            encoded
        }
    }
}

/// Every `{{ key }}` with its key and byte range. A key has lowercase letters,
/// digits, hyphens and dots and starts with a letter; anything else is text.
fn spans(template: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = template[from..].find("{{").map(|at| at + from) {
        let Some(close) = template[open + 2..].find("}}").map(|at| at + open + 2) else {
            break;
        };
        let key = template[open + 2..close].trim();
        let valid = key.starts_with(|first: char| first.is_ascii_lowercase())
            && key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
        if valid {
            found.push((key.to_owned(), open..close + 2));
            from = close + 2;
        } else {
            from = open + 2;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values() -> HashMap<String, Value> {
        HashMap::from([
            ("urlaubstage".to_owned(), json!(3)),
            (
                "notiz".to_owned(),
                json!("Sagt \"Hallo\"\nund <tschüss> & mehr"),
            ),
            ("ok".to_owned(), json!(true)),
            ("ersteller.name".to_owned(), json!("Ada Lovelace")),
        ])
    }

    #[test]
    fn finds_placeholders() {
        assert_eq!(
            placeholders("{{urlaubstage}} {{ ersteller.name }} {{urlaubstage}} {{Nope}} {{x"),
            ["urlaubstage", "ersteller.name"]
        );
    }

    #[test]
    fn fills_and_escapes_by_target() {
        let template = "Tage: {{urlaubstage}}, ok: {{ok}}, {{notiz}}, {{fehlt}}.";
        assert_eq!(
            render(template, &values(), Escape::None),
            "Tage: 3, ok: true, Sagt \"Hallo\"\nund <tschüss> & mehr, ."
        );
        assert_eq!(
            render(
                r#"{"notiz": "{{notiz}}", "tage": {{urlaubstage}}}"#,
                &values(),
                Escape::Json
            ),
            r#"{"notiz": "Sagt \"Hallo\"\nund <tschüss> & mehr", "tage": 3}"#
        );
        assert_eq!(
            render("<n>{{notiz}}</n>", &values(), Escape::Xml),
            "<n>Sagt &quot;Hallo&quot;\nund &lt;tschüss&gt; &amp; mehr</n>"
        );
        assert_eq!(
            render("https://x/?von={{ersteller.name}}", &values(), Escape::Url),
            "https://x/?von=Ada%20Lovelace"
        );
        assert_eq!(
            Escape::for_media_type("application/json; charset=utf-8"),
            Escape::Json
        );
        assert_eq!(Escape::for_media_type("text/xml"), Escape::Xml);
        assert_eq!(Escape::for_media_type("text/plain"), Escape::None);
    }
}
