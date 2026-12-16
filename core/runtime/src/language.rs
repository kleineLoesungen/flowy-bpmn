//! Languages flowy speaks (issue #78): its fixed texts, not what people name
//! things. A person picks one; without a pick the browser's language counts,
//! and German when flowy does not speak that.

use serde::{Deserialize, Serialize};

/// A language of flowy's fixed texts.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    De,
    En,
}

impl Language {
    /// Every language, the default first.
    pub const ALL: [Self; 2] = [Self::De, Self::En];

    /// The ISO 639-1 code, as stored and sent: `de` or `en`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::De => "de",
            Self::En => "en",
        }
    }

    /// The language of a code; `None` for one flowy does not speak.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    /// The language a browser prefers among those flowy speaks, from its
    /// `Accept-Language` header (`en-US,en;q=0.9,de;q=0.8`): the highest
    /// weight wins, the first listed on a tie; `None` if flowy speaks none.
    #[must_use]
    pub fn from_accept_language(header: &str) -> Option<Self> {
        let mut best: Option<(Self, f32)> = None;
        for entry in header.split(',') {
            let mut parts = entry.split(';').map(str::trim);
            let tag = parts.next().unwrap_or_default().to_ascii_lowercase();
            let weight = parts
                .find_map(|part| part.strip_prefix("q="))
                .map_or(Some(1.0), |q| q.parse::<f32>().ok())
                .unwrap_or(0.0);
            let primary = tag.split('-').next().unwrap_or_default();
            if let Some(language) = Self::from_code(primary)
                && weight > 0.0
                && best.is_none_or(|(_, top)| weight > top)
            {
                best = Some((language, weight));
            }
        }
        best.map(|(language, _)| language)
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn codes_go_both_ways() {
        for language in Language::ALL {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
        assert_eq!(Language::from_code("fr"), None);
        assert_eq!(Language::from_code("DE"), None);
        assert_eq!(Language::default(), Language::De);
        assert_eq!(serde_json::to_string(&Language::En).unwrap(), "\"en\"");
    }

    #[test]
    fn browsers_say_which_language_they_prefer() {
        let prefers = Language::from_accept_language;
        assert_eq!(prefers("en-US,en;q=0.9,de;q=0.8"), Some(Language::En));
        assert_eq!(
            prefers("de-DE,de;q=0.9,en-US;q=0.8,en;q=0.7"),
            Some(Language::De)
        );
        assert_eq!(
            prefers("fr-FR,fr;q=0.9,en;q=0.5,de;q=0.6"),
            Some(Language::De)
        );
        assert_eq!(prefers("en;q=0.5, DE-at"), Some(Language::De));
        assert_eq!(prefers("de;q=0, en;q=0.1"), Some(Language::En));
        for none in ["", "fr-FR,it", "*", "de;q=0", "de;q=abc"] {
            assert_eq!(prefers(none), None, "{none}");
        }
    }
}
