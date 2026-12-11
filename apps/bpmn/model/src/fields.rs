//! Fields of catalog elements and the values entered for them (ADR 15).
//!
//! An element of the catalog can ask for data when its task is completed:
//! text, numbers, amounts, dates, a choice or yes/no. The Store checks the
//! definitions, the Engine checks the values. Both use this module, so the
//! rules are the same everywhere. No I/O.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Most fields one element may have.
pub const MAX_FIELDS: usize = 30;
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

/// A field of a catalog element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    /// Stable name in the instance's data: lowercase letters, digits and
    /// hyphens. Elements that share a key share the value.
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    /// Must have a value when the task is completed.
    #[serde(default)]
    pub required: bool,
    /// The choices of a `choice` field; empty for every other type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// Why a list of fields is not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// Key of the field, if the problem is with one field.
    pub key: Option<String>,
    pub message: String,
}

/// Checks the fields of one element and returns them tidied up: labels and
/// options trimmed, no options for types other than `choice`.
///
/// # Errors
///
/// The first problem found: too many fields, a bad or repeated key, an empty
/// or long label, or a choice without (distinct) options.
pub fn check_fields(fields: Vec<Field>) -> Result<Vec<Field>, FieldError> {
    if fields.len() > MAX_FIELDS {
        return Err(FieldError {
            key: None,
            message: format!("An element may have at most {MAX_FIELDS} fields."),
        });
    }
    let mut seen: Vec<String> = Vec::new();
    let mut checked = Vec::with_capacity(fields.len());
    for field in fields {
        let problem = |message: String| FieldError {
            key: Some(field.key.clone()),
            message,
        };
        if !valid_key(&field.key) {
            return Err(problem(format!(
                "A field key has 1 to {MAX_FIELD_KEY_CHARS} lowercase letters, digits or hyphens and starts with a letter."
            )));
        }
        if seen.contains(&field.key) {
            return Err(problem("Every field key may appear only once.".to_owned()));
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
        seen.push(field.key.clone());
        checked.push(Field {
            label,
            options,
            ..field
        });
    }
    Ok(checked)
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
pub fn check_value(field: &Field, value: &Value) -> Result<Option<Value>, String> {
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

    fn field(key: &str, field_type: FieldType) -> Field {
        Field {
            key: key.to_owned(),
            label: key.to_owned(),
            field_type,
            required: false,
            options: Vec::new(),
        }
    }

    #[test]
    fn fields_are_read_and_written_in_camel_case() {
        let parsed: Vec<Field> = serde_json::from_value(json!([
            { "key": "betrag", "label": "Betrag", "type": "amount", "required": true },
            { "key": "art", "label": "Art", "type": "choice", "options": ["Urlaub", "Sonderurlaub"] },
            { "key": "ok", "label": "Ok?", "type": "yes-no" },
            { "key": "notiz", "label": "Notiz", "type": "long-text" }
        ]))
        .unwrap();
        assert_eq!(parsed[0].field_type, FieldType::Amount);
        assert!(parsed[0].required);
        assert_eq!(parsed[2].field_type, FieldType::YesNo);
        assert_eq!(
            serde_json::to_value(&parsed[0]).unwrap(),
            json!({ "key": "betrag", "label": "Betrag", "type": "amount", "required": true })
        );
    }

    #[test]
    fn definitions_are_tidied_up_and_checked() {
        let mut choice = field("art", FieldType::Choice);
        choice.options = vec![" Urlaub ".to_owned(), "Sonderurlaub".to_owned()];
        choice.label = "  Art  ".to_owned();
        let mut text = field("grund", FieldType::Text);
        text.options = vec!["ignored".to_owned()];
        let checked = check_fields(vec![choice.clone(), text]).unwrap();
        assert_eq!(checked[0].label, "Art");
        assert_eq!(checked[0].options, ["Urlaub", "Sonderurlaub"]);
        assert_eq!(checked[1].options, Vec::<String>::new());

        let twice = check_fields(vec![
            field("a", FieldType::Text),
            field("a", FieldType::Date),
        ]);
        assert_eq!(twice.unwrap_err().key.as_deref(), Some("a"));
        for key in ["", "Groß", "1st", "a_b"] {
            assert!(
                check_fields(vec![field(key, FieldType::Text)]).is_err(),
                "{key}"
            );
        }
        assert!(check_fields(vec![field("art", FieldType::Choice)]).is_err());
        let mut repeated = choice;
        repeated.options = vec!["A".to_owned(), " A".to_owned()];
        assert!(check_fields(vec![repeated]).is_err());
        let mut unlabelled = field("x", FieldType::Text);
        unlabelled.label = " ".to_owned();
        assert!(check_fields(vec![unlabelled]).is_err());
        let many = (0..=MAX_FIELDS)
            .map(|n| field(&format!("f{n}"), FieldType::Text))
            .collect();
        assert!(check_fields(many).is_err());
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
}
