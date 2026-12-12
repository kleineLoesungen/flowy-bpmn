//! Data fields of the catalog and the values entered for them (ADR 15, ADR 16).
//!
//! A data field is defined once: key, label, type and the options of a choice.
//! Tasks use it in a process with `flowy:data` (enter or show), so the same
//! field keeps its type in every process. The Store checks the definitions,
//! the Engine checks the values. Both use this module, so the rules are the
//! same everywhere. No I/O.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest field key, in characters.
pub const MAX_FIELD_KEY_CHARS: usize = 40;
/// Longest field label, in characters.
pub const MAX_LABEL_CHARS: usize = 200;
/// Most options of a choice.
pub const MAX_OPTIONS: usize = 50;
/// Longest option, in characters.
pub const MAX_OPTION_CHARS: usize = 100;
/// Longest one-line text, in characters.
pub const MAX_TEXT_CHARS: usize = 500;
/// Longest multi-line text, in characters.
pub const MAX_LONG_TEXT_CHARS: usize = 5000;
/// Largest number or amount, either sign.
pub const MAX_NUMBER: f64 = 1e15;

/// What kind of value a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldType {
    /// One line of text.
    Text,
    /// Several lines of text.
    LongText,
    /// Any number.
    Number,
    /// Euros with at most two decimals.
    Amount,
    /// A calendar day, `YYYY-MM-DD`.
    Date,
    /// One of the field's options.
    Choice,
    /// Yes or no.
    YesNo,
}

impl FieldType {
    /// The type as in JSON, e.g. `yes-no`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::LongText => "long-text",
            Self::Number => "number",
            Self::Amount => "amount",
            Self::Date => "date",
            Self::Choice => "choice",
            Self::YesNo => "yes-no",
        }
    }
}

/// A data field of the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataField {
    /// Stable name in templates and in the instance's data: lowercase letters,
    /// digits and hyphens.
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    /// The choices of a `choice` field; empty for every other type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// Why a data field is not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub message: String,
}

/// Checks a data field and returns it tidied up: label and options trimmed,
/// no options for types other than `choice`.
///
/// # Errors
///
/// A bad key, an empty or long label, or a choice without (distinct) options.
pub fn check_data_field(field: DataField) -> Result<DataField, FieldError> {
    let problem = |message: String| FieldError { message };
    if !valid_key(&field.key) {
        return Err(problem(format!(
            "A field key has 1 to {MAX_FIELD_KEY_CHARS} lowercase letters, digits or hyphens and starts with a letter."
        )));
    }
    let label = field.label.trim().to_owned();
    if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
        return Err(problem(format!(
            "A field label has 1 to {MAX_LABEL_CHARS} characters."
        )));
    }
    let options = if field.field_type == FieldType::Choice {
        let options: Vec<String> = field
            .options
            .iter()
            .map(|option| option.trim().to_owned())
            .collect();
        let distinct = options
            .iter()
            .enumerate()
            .all(|(index, option)| !options[..index].contains(option));
        let fine = !options.is_empty()
            && options.len() <= MAX_OPTIONS
            && distinct
            && options
                .iter()
                .all(|option| !option.is_empty() && option.chars().count() <= MAX_OPTION_CHARS);
        if !fine {
            return Err(problem(format!(
                "A choice has 1 to {MAX_OPTIONS} distinct options of 1 to {MAX_OPTION_CHARS} characters."
            )));
        }
        options
    } else {
        Vec::new()
    };
    Ok(DataField {
        label,
        options,
        ..field
    })
}

fn valid_key(key: &str) -> bool {
    key.chars().count() <= MAX_FIELD_KEY_CHARS
        && key.starts_with(|first: char| first.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Checks one value for a field and returns it in its stored form, or `None`
/// for "no value" (`null`, or text that is empty after trimming).
///
/// Text is trimmed, amounts are rounded to cents.
///
/// # Errors
///
/// A message in English if the value does not fit the field's type.
pub fn check_value(field: &DataField, value: &Value) -> Result<Option<Value>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let checked = match field.field_type {
        FieldType::Text | FieldType::LongText => {
            let limit = if field.field_type == FieldType::Text {
                MAX_TEXT_CHARS
            } else {
                MAX_LONG_TEXT_CHARS
            };
            let text = value.as_str().ok_or("Expected text.")?.trim();
            if text.is_empty() {
                return Ok(None);
            }
            if field.field_type == FieldType::Text && text.contains('\n') {
                return Err("Expected one line of text.".to_owned());
            }
            if text.chars().count() > limit {
                return Err(format!("At most {limit} characters."));
            }
            Value::from(text)
        }
        FieldType::Number | FieldType::Amount => {
            let number = value
                .as_f64()
                .filter(|number| number.is_finite() && number.abs() <= MAX_NUMBER)
                .ok_or("Expected a number.")?;
            if field.field_type == FieldType::Amount {
                let cents = (number * 100.0).round();
                if (number * 100.0 - cents).abs() > 1e-6 {
                    return Err("An amount has at most two decimals.".to_owned());
                }
                Value::from(cents / 100.0)
            } else {
                value.clone()
            }
        }
        FieldType::Date => {
            let text = value.as_str().ok_or("Expected a date.")?;
            if text.is_empty() {
                return Ok(None);
            }
            if !valid_date(text) {
                return Err("Expected a date as YYYY-MM-DD.".to_owned());
            }
            Value::from(text)
        }
        FieldType::Choice => {
            let text = value.as_str().ok_or("Expected one of the options.")?;
            if text.is_empty() {
                return Ok(None);
            }
            if !field.options.iter().any(|option| option == text) {
                return Err("Expected one of the options.".to_owned());
            }
            Value::from(text)
        }
        FieldType::YesNo => Value::from(value.as_bool().ok_or("Expected yes or no.")?),
    };
    Ok(Some(checked))
}

/// How far a call task moves a value it hands over (issue #72), in
/// hundredths: days for dates, the value itself for numbers and amounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offset(pub i64);

impl Offset {
    /// `-7`, `2.5` or `+0.25`; at most two decimals.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let digit = |part: &str| part.chars().all(|c| c.is_ascii_digit());
        if whole.is_empty()
            || whole.len() > 12
            || fraction.len() > 2
            || !digit(whole)
            || !digit(fraction)
        {
            return None;
        }
        let hundredths =
            whole.parse::<i64>().ok()? * 100 + format!("{fraction:0<2}").parse::<i64>().ok()?;
        Some(Self(if negative { -hundredths } else { hundredths }))
    }

    /// Whole days, if the offset has no fraction.
    #[must_use]
    pub fn days(self) -> Option<i64> {
        (self.0 % 100 == 0).then_some(self.0 / 100)
    }

    /// Whether a field of this type can be moved by this offset; `Err` says why not.
    ///
    /// # Errors
    ///
    /// A message in English for text, choices, yes/no and days with a fraction.
    pub fn fits(self, field_type: FieldType) -> Result<(), String> {
        match field_type {
            FieldType::Number | FieldType::Amount => Ok(()),
            FieldType::Date if self.days().is_some() => Ok(()),
            FieldType::Date => Err("A date moves by whole days.".to_owned()),
            _ => Err(format!(
                "Only dates, numbers and amounts have an offset, not {}.",
                field_type.as_str()
            )),
        }
    }

    /// `value`, a stored value of a field of `field_type`, moved by this offset.
    ///
    /// # Errors
    ///
    /// A message in English if the offset does not fit the type (see
    /// [`Offset::fits`]) or the value is no stored value of it.
    pub fn apply(self, field_type: FieldType, value: &Value) -> Result<Value, String> {
        self.fits(field_type)?;
        if field_type == FieldType::Date {
            let date = value
                .as_str()
                .filter(|text| valid_date(text))
                .ok_or("Expected a date.")?;
            let days = self.days().unwrap_or_default();
            return Ok(Value::from(date_of(day_number(date) + days)));
        }
        let number = value.as_f64().ok_or("Expected a number.")?;
        #[expect(clippy::cast_precision_loss, reason = "offsets have at most 14 digits")]
        let moved = number + self.0 as f64 / 100.0;
        Ok(serde_json::Number::from_f64(moved).map_or(Value::Null, Value::Number))
    }
}

/// Days since 0000-03-01 of a valid `YYYY-MM-DD` (Howard Hinnant's algorithm).
fn day_number(date: &str) -> i64 {
    let part = |range: std::ops::Range<usize>| date[range].parse::<i64>().unwrap_or_default();
    let (year, month, day) = (part(0..4), part(5..7), part(8..10));
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era
}

/// The `YYYY-MM-DD` of a day number from [`day_number`].
fn date_of(number: i64) -> String {
    let era = number.div_euclid(146_097);
    let day_of_era = number - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `YYYY-MM-DD` with a day that exists.
fn valid_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<u32>(),
        month.parse::<u32>(),
        day.parse::<u32>(),
    ) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field(key: &str, field_type: FieldType) -> DataField {
        DataField {
            key: key.to_owned(),
            label: key.to_owned(),
            field_type,
            options: Vec::new(),
        }
    }

    #[test]
    fn fields_are_read_and_written_in_camel_case() {
        let parsed: Vec<DataField> = serde_json::from_value(json!([
            { "key": "betrag", "label": "Betrag", "type": "amount" },
            { "key": "art", "label": "Art", "type": "choice", "options": ["Urlaub", "Sonderurlaub"] },
            { "key": "ok", "label": "Ok?", "type": "yes-no" },
            { "key": "notiz", "label": "Notiz", "type": "long-text" }
        ]))
        .unwrap();
        assert_eq!(parsed[0].field_type, FieldType::Amount);
        assert_eq!(parsed[2].field_type.as_str(), "yes-no");
        assert_eq!(parsed[3].field_type.as_str(), "long-text");
        assert_eq!(
            serde_json::to_value(&parsed[0]).unwrap(),
            json!({ "key": "betrag", "label": "Betrag", "type": "amount" })
        );
    }

    #[test]
    fn definitions_are_tidied_up_and_checked() {
        let mut choice = field("art", FieldType::Choice);
        choice.options = vec![" Urlaub ".to_owned(), "Sonderurlaub".to_owned()];
        choice.label = "  Art  ".to_owned();
        let checked = check_data_field(choice.clone()).unwrap();
        assert_eq!(checked.label, "Art");
        assert_eq!(checked.options, ["Urlaub", "Sonderurlaub"]);
        let mut text = field("grund", FieldType::Text);
        text.options = vec!["ignored".to_owned()];
        assert_eq!(
            check_data_field(text).unwrap().options,
            Vec::<String>::new()
        );

        for key in ["", "Groß", "1st", "a_b"] {
            assert!(
                check_data_field(field(key, FieldType::Text)).is_err(),
                "{key}"
            );
        }
        assert!(check_data_field(field("art", FieldType::Choice)).is_err());
        let mut repeated = choice;
        repeated.options = vec!["A".to_owned(), " A".to_owned()];
        assert!(check_data_field(repeated).is_err());
        let mut unlabelled = field("x", FieldType::Text);
        unlabelled.label = " ".to_owned();
        assert!(check_data_field(unlabelled).is_err());
    }

    #[test]
    fn values_must_fit_their_type() {
        let text = field("t", FieldType::Text);
        assert_eq!(
            check_value(&text, &json!("  Hallo ")),
            Ok(Some(json!("Hallo")))
        );
        assert_eq!(check_value(&text, &json!("  ")), Ok(None));
        assert_eq!(check_value(&text, &Value::Null), Ok(None));
        assert!(check_value(&text, &json!("a\nb")).is_err());
        assert!(check_value(&text, &json!(3)).is_err());
        let long = field("l", FieldType::LongText);
        assert_eq!(check_value(&long, &json!("a\nb")), Ok(Some(json!("a\nb"))));

        let number = field("n", FieldType::Number);
        assert_eq!(check_value(&number, &json!(-2.5)), Ok(Some(json!(-2.5))));
        assert!(check_value(&number, &json!("2")).is_err());
        assert!(check_value(&number, &json!(1e16)).is_err());
        let amount = field("a", FieldType::Amount);
        assert_eq!(check_value(&amount, &json!(12.5)), Ok(Some(json!(12.5))));
        assert_eq!(check_value(&amount, &json!(0.1)), Ok(Some(json!(0.1))));
        assert!(check_value(&amount, &json!(1.005)).is_err());

        let date = field("d", FieldType::Date);
        assert_eq!(
            check_value(&date, &json!("2024-02-29")),
            Ok(Some(json!("2024-02-29")))
        );
        for bad in ["2023-02-29", "2024-13-01", "24-01-01", "2024-1-01", "heute"] {
            assert!(check_value(&date, &json!(bad)).is_err(), "{bad}");
        }

        let mut choice = field("c", FieldType::Choice);
        choice.options = vec!["Ja".to_owned(), "Nein".to_owned()];
        assert_eq!(
            check_value(&choice, &json!("Nein")),
            Ok(Some(json!("Nein")))
        );
        assert!(check_value(&choice, &json!("Vielleicht")).is_err());
        let yes_no = field("y", FieldType::YesNo);
        assert_eq!(check_value(&yes_no, &json!(false)), Ok(Some(json!(false))));
        assert!(check_value(&yes_no, &json!("ja")).is_err());
    }

    #[test]
    fn offsets_move_dates_by_days_and_numbers_by_value() {
        assert_eq!(Offset::parse("-7"), Some(Offset(-700)));
        assert_eq!(Offset::parse("+2.5"), Some(Offset(250)));
        assert_eq!(Offset::parse("0.25"), Some(Offset(25)));
        for wrong in ["", "-", "7 Tage", "1.234", "1,5", ".5"] {
            assert_eq!(Offset::parse(wrong), None, "{wrong}");
        }

        let date = |offset: i64, from: &str| {
            Offset(offset * 100)
                .apply(FieldType::Date, &json!(from))
                .unwrap()
        };
        assert_eq!(date(-7, "2027-03-05"), json!("2027-02-26"));
        assert_eq!(date(1, "2024-02-28"), json!("2024-02-29"));
        assert_eq!(date(1, "2023-02-28"), json!("2023-03-01"));
        assert_eq!(date(1, "2026-12-31"), json!("2027-01-01"));
        assert_eq!(date(-366, "2025-01-01"), json!("2024-01-01"));
        assert_eq!(date(0, "2000-02-29"), json!("2000-02-29"));

        assert_eq!(
            Offset(-1050).apply(FieldType::Amount, &json!(100.25)),
            Ok(json!(89.75))
        );
        assert_eq!(
            Offset(300).apply(FieldType::Number, &json!(4)),
            Ok(json!(7.0))
        );
        assert!(
            Offset(50)
                .apply(FieldType::Date, &json!("2027-01-01"))
                .is_err()
        );
        assert!(Offset(100).apply(FieldType::Text, &json!("a")).is_err());
        assert!(Offset(100).fits(FieldType::YesNo).is_err());
    }
}
