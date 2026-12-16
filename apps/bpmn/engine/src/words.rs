//! What the engine tells people, in every language flowy speaks (issue #78).
//! Notifications carry all wordings; notify picks each reader's. Names
//! people gave (flows, tasks) and comments stay as written.

use flowy_runtime::Language;
use serde::Serialize;

/// One wording per language, sent as `{"de": …, "en": …}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Texts {
    pub de: String,
    pub en: String,
}

impl Texts {
    /// The wordings `say` gives for each language.
    pub fn of(say: impl Fn(Language) -> String) -> Self {
        Self {
            de: say(Language::De),
            en: say(Language::En),
        }
    }

    /// A text that is the same in every language, e.g. what another system answered.
    pub fn same(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            de: text.clone(),
            en: text,
        }
    }

    /// A technical error, as it is.
    pub fn technical(error: impl std::fmt::Display) -> Self {
        Self::same(error.to_string())
    }

    fn two(de: String, en: String) -> Self {
        Self { de, en }
    }
}

/// Logs show the English wording.
impl std::fmt::Display for Texts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.en)
    }
}

// Notes on automatic tasks that did not work, shown in the history (ADR 18).

pub fn note_path_open(error: impl std::fmt::Debug) -> Texts {
    Texts::two(
        format!("Der Weg nach der Aufgabe ist offen: {error:?}"),
        format!("The way after the task is open: {error:?}"),
    )
}

pub fn note_no_supervisor() -> Texts {
    Texts::two(
        "Die nächste Aufgabe geht an die Führungskraft der Person, die gestartet hat, aber es ist keine eingetragen.".to_owned(),
        "The next task goes to the supervisor of whoever started, but none is set.".to_owned(),
    )
}

pub fn note_document_missing(node: &str) -> Texts {
    Texts::two(
        format!("Das Dokument von {node:?} gibt es in diesem Vorgang noch nicht."),
        format!("The document of {node:?} does not exist in this case yet."),
    )
}

pub fn note_credential_gone(key: &str) -> Texts {
    Texts::two(
        format!("Die Zugangsdaten {key:?} gibt es nicht mehr."),
        format!("The credentials {key:?} no longer exist."),
    )
}

pub fn note_answer(status: u16, body: &str) -> Texts {
    Texts::two(
        format!("Antwort {status}: {body}"),
        format!("Answer {status}: {body}"),
    )
}

pub fn note_mail_not_set_up() -> Texts {
    Texts::two(
        "Mails sind nicht eingerichtet.".to_owned(),
        "Mail is not set up.".to_owned(),
    )
}

pub fn note_no_recipients() -> Texts {
    Texts::two(
        "Die Mail hat keine Empfänger: das Datenfeld ist leer.".to_owned(),
        "The mail has no recipients: the data field is empty.".to_owned(),
    )
}

pub fn note_notify_unreachable(error: impl std::fmt::Display) -> Texts {
    Texts::two(
        format!("notify ist nicht erreichbar: {error}"),
        format!("notify cannot be reached: {error}"),
    )
}

pub fn note_smtp_not_set_up() -> Texts {
    Texts::two(
        "Mails sind nicht eingerichtet (SMTP).".to_owned(),
        "Mail is not set up (SMTP).".to_owned(),
    )
}

pub fn note_mail_invalid(message: &str) -> Texts {
    Texts::two(
        format!("Die Mail ist ungültig: {message}"),
        format!("The mail is invalid: {message}"),
    )
}

pub fn note_sending_failed(status: impl std::fmt::Display, message: &str) -> Texts {
    Texts::two(
        format!("Versand fehlgeschlagen ({status}): {message}"),
        format!("Sending failed ({status}): {message}"),
    )
}

pub fn note_invalid_address(url: &str) -> Texts {
    Texts::two(
        format!("Die Adresse {url:?} ist ungültig."),
        format!("The address {url:?} is invalid."),
    )
}

pub fn note_address_scheme(url: &str) -> Texts {
    Texts::two(
        format!("Die Adresse {url:?} muss mit http:// oder https:// beginnen."),
        format!("The address {url:?} must start with http:// or https://."),
    )
}

pub fn note_invalid_request(error: impl std::fmt::Display) -> Texts {
    Texts::two(
        format!("Die Anfrage ist ungültig: {error}"),
        format!("The request is invalid: {error}"),
    )
}

pub fn note_no_answer(seconds: u64) -> Texts {
    Texts::two(
        format!("Keine Antwort nach {seconds} Sekunden."),
        format!("No answer after {seconds} seconds."),
    )
}

pub fn note_unreachable(cause: impl std::fmt::Display) -> Texts {
    Texts::two(
        format!("Nicht erreichbar: {cause}"),
        format!("Not reachable: {cause}"),
    )
}

pub fn note_answer_incomplete() -> Texts {
    Texts::two(
        "Die Antwort kam nicht vollständig an.".to_owned(),
        "The answer did not arrive in full.".to_owned(),
    )
}

pub fn note_answer_too_large() -> Texts {
    Texts::two(
        "Die Antwort ist zu groß oder brach ab.".to_owned(),
        "The answer is too large or broke off.".to_owned(),
    )
}

pub fn new_task(language: Language, task: &str) -> String {
    match language {
        Language::De => format!("Neue Aufgabe: {task}"),
        Language::En => format!("New task: {task}"),
    }
}

pub fn assigned_to_you(language: Language, task: &str) -> String {
    match language {
        Language::De => format!("Dir zugewiesen: {task}"),
        Language::En => format!("Assigned to you: {task}"),
    }
}

pub fn due_today(language: Language, task: &str) -> String {
    match language {
        Language::De => format!("Heute fällig: {task}"),
        Language::En => format!("Due today: {task}"),
    }
}

/// `due_on` as `yyyy-mm-dd`, shown as people write dates in the language.
pub fn overdue_since(language: Language, due_on: &str, task: &str) -> Option<String> {
    let mut parts = due_on.splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    Some(match language {
        Language::De => format!("Überfällig seit {day}.{month}.{year}: {task}"),
        Language::En => format!("Overdue since {year}-{month}-{day}: {task}"),
    })
}

/// The body of messages about a task: which flow, and who started it.
pub fn started_by(language: Language, flow: &str, starter: &str) -> String {
    match language {
        Language::De => format!("{flow} · gestartet von {starter}"),
        Language::En => format!("{flow} · started by {starter}"),
    }
}

pub fn completed(language: Language, flow: &str) -> String {
    match language {
        Language::De => format!("Vorgang abgeschlossen: {flow}"),
        Language::En => format!("Case completed: {flow}"),
    }
}

pub fn all_tasks_done(language: Language) -> String {
    match language {
        Language::De => "Alle Aufgaben sind erledigt.",
        Language::En => "All tasks are done.",
    }
    .to_owned()
}

/// `withdrawn` or else cancelled.
pub fn ended(language: Language, withdrawn: bool, flow: &str) -> String {
    match (language, withdrawn) {
        (Language::De, true) => format!("Vorgang zurückgezogen: {flow}"),
        (Language::De, false) => format!("Vorgang abgebrochen: {flow}"),
        (Language::En, true) => format!("Case withdrawn: {flow}"),
        (Language::En, false) => format!("Case cancelled: {flow}"),
    }
}

/// Why it ended, as whoever ended it wrote, or that they gave no reason.
pub fn reason(language: Language, comment: Option<&str>) -> String {
    match (language, comment) {
        (Language::De, Some(comment)) => format!("Grund: {comment}"),
        (Language::De, None) => "Ohne Angabe eines Grundes.".to_owned(),
        (Language::En, Some(comment)) => format!("Reason: {comment}"),
        (Language::En, None) => "No reason given.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_comes_in_every_language() {
        let both = Texts::of(|language| new_task(language, "Prüfen"));
        assert_eq!(
            both,
            Texts {
                de: "Neue Aufgabe: Prüfen".to_owned(),
                en: "New task: Prüfen".to_owned()
            }
        );
        assert_eq!(
            serde_json::to_value(&both).unwrap(),
            serde_json::json!({ "de": "Neue Aufgabe: Prüfen", "en": "New task: Prüfen" })
        );
        assert_eq!(
            overdue_since(Language::De, "2026-12-07", "A").as_deref(),
            Some("Überfällig seit 07.12.2026: A")
        );
        assert_eq!(
            overdue_since(Language::En, "2026-12-07", "A").as_deref(),
            Some("Overdue since 2026-12-07: A")
        );
        assert_eq!(overdue_since(Language::En, "gestern", "A"), None);
        assert_eq!(
            ended(Language::En, true, "Urlaub"),
            "Case withdrawn: Urlaub"
        );
        assert_eq!(reason(Language::En, None), "No reason given.");
        assert_eq!(
            reason(Language::De, Some("Doch nicht")),
            "Grund: Doch nicht"
        );
    }
}
