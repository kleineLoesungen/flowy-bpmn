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
