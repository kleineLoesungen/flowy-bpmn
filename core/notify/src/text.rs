//! Texts in the language of whom they go to (issue #78).

use std::collections::BTreeMap;

use flowy_runtime::Language;
use serde::Deserialize;

/// A title or text of a notification: the same for everyone, or one per
/// language. German is the fallback, so a text per language needs it.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Text {
    Plain(String),
    Translated(BTreeMap<Language, String>),
}

impl Text {
    /// The wording for someone who reads `language`, trimmed.
    pub fn in_language(&self, language: Language) -> &str {
        match self {
            Self::Plain(text) => text.trim(),
            Self::Translated(texts) => texts
                .get(&language)
                .or_else(|| texts.get(&Language::De))
                .map_or("", |text| text.trim()),
        }
    }

    /// Every wording has `min` to `max` characters; a text per language has German.
    pub fn check(&self, min: usize, max: usize) -> Result<(), String> {
        let fits = |text: &str| (min..=max).contains(&text.trim().chars().count());
        match self {
            Self::Plain(text) if fits(text) => Ok(()),
            Self::Translated(texts) if !texts.contains_key(&Language::De) => {
                Err("A text per language needs German (\"de\").".to_owned())
            }
            Self::Translated(texts) if texts.values().all(|text| fits(text)) => Ok(()),
            _ => Err(format!("Every wording has {min} to {max} characters.")),
        }
    }
}

/// What notify itself writes, in each language.
pub struct Own {
    pub test_title: &'static str,
    pub test_body: &'static str,
    /// Subject of a digest with several messages.
    pub digest_subject: fn(usize) -> String,
    /// Closes every digest.
    pub digest_footer: &'static str,
}

pub fn own(language: Language) -> Own {
    match language {
        Language::De => Own {
            test_title: "Test von flowy",
            test_body: "So sehen Benachrichtigungen aus.",
            digest_subject: |count| format!("{count} Neuigkeiten in flowy"),
            digest_footer: "Du bekommst diese Mail, weil du in flowy unter Mehr → Benachrichtigungen \
                            Mails gewählt hast. Dort kannst du sie auch abschalten.\n",
        },
        Language::En => Own {
            test_title: "Test from flowy",
            test_body: "This is what notifications look like.",
            digest_subject: |count| format!("{count} updates in flowy"),
            digest_footer: "You get this mail because you chose mails in flowy under More → \
                            Notifications. You can switch them off there too.\n",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(json: &str) -> Text {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn each_reader_gets_their_wording_and_german_is_the_fallback() {
        let plain = text(r#"" Neue Aufgabe ""#);
        assert_eq!(plain.in_language(Language::En), "Neue Aufgabe");
        let both = text(r#"{ "de": "Neue Aufgabe", "en": "New task" }"#);
        assert_eq!(both.in_language(Language::De), "Neue Aufgabe");
        assert_eq!(both.in_language(Language::En), "New task");
        let german = text(r#"{ "de": "Neue Aufgabe" }"#);
        assert_eq!(german.in_language(Language::En), "Neue Aufgabe");
    }

    #[test]
    fn wordings_are_checked() {
        assert!(text(r#"{ "de": "A", "en": "B" }"#).check(1, 5).is_ok());
        assert!(
            text(r#"{ "en": "B" }"#)
                .check(1, 5)
                .unwrap_err()
                .contains("German")
        );
        assert!(text(r#"{ "de": "A", "en": "" }"#).check(1, 5).is_err());
        assert!(text(r#""toolong""#).check(1, 5).is_err());
        assert!(text(r#""""#).check(0, 5).is_ok());
        // A language flowy does not speak is no text at all.
        assert!(serde_json::from_str::<Text>(r#"{ "de": "A", "fr": "B" }"#).is_err());
    }
}
