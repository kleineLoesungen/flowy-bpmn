//! The data pool of an instance (ADR 15, ADR 16): which data fields a task
//! enters or shows, the check of entered values and what a completed task
//! changes. The fields and their definitions come from the deployed version,
//! so they never change while an instance runs.

use std::collections::HashMap;

use flowy_bpmn_model::fields::{self, DataField};
use flowy_bpmn_model::{DataUse, ProcessModel};
use flowy_runtime::ApiError;
use serde::Serialize;
use serde_json::{Map, Value};

/// A data field as a task uses it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskField {
    #[serde(flatten)]
    pub field: DataField,
    #[serde(rename = "use")]
    pub data_use: DataUse,
    /// The task cannot be completed without a value.
    pub required: bool,
    /// Fixed in this process and already entered: shown, not changed.
    pub fixed: bool,
}

/// A data field of the version, for the instance view: also the empty ones,
/// so it shows what is still missing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionField {
    #[serde(flatten)]
    pub field: DataField,
    /// Cannot change once entered (`flowy:fixed`).
    pub fixed: bool,
}

/// A change of the data pool by a completed task, also kept in its event.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValueChange {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    /// `None` when the value was cleared.
    pub value: Option<Value>,
    pub previous: Option<Value>,
}

/// The data fields of a task, in the order of the process, with their
/// definitions from the version. Fields without a definition are skipped:
/// the Store refuses to deploy them, so this only guards against old data.
pub fn task_fields(
    model: &ProcessModel,
    node_id: &str,
    definitions: &[DataField],
    current: &HashMap<String, Value>,
) -> Vec<TaskField> {
    let Some(node) = model.node(node_id) else {
        return Vec::new();
    };
    node.data
        .iter()
        .filter_map(|data| {
            let field = definitions.iter().find(|field| field.key == data.field)?;
            Some(TaskField {
                field: field.clone(),
                data_use: data.data_use,
                required: data.required,
                fixed: model.fixed.contains(&data.field) && current.contains_key(&data.field),
            })
        })
        .collect()
}

/// Every data field of the version, in order of first use.
pub fn version_fields(model: &ProcessModel, definitions: &[DataField]) -> Vec<VersionField> {
    model
        .data_fields()
        .into_iter()
        .filter_map(|key| {
            let field = definitions.iter().find(|field| field.key == key)?;
            Some(VersionField {
                field: field.clone(),
                fixed: model.fixed.iter().any(|fixed| fixed == key),
            })
        })
        .collect()
}

#[derive(Serialize)]
struct Invalid<'a> {
    key: &'a str,
    message: String,
}

/// The values entered for the task's fields, checked; `None` clears a value.
///
/// Only fields the task enters accept values. A fixed field keeps its value:
/// sending the same value again is fine, another one is refused.
pub fn entered_values(
    fields: &[TaskField],
    values: &Map<String, Value>,
    current: &HashMap<String, Value>,
) -> Result<HashMap<String, Option<Value>>, ApiError> {
    let mut entered = HashMap::new();
    for (key, value) in values {
        let Some(task_field) = fields
            .iter()
            .find(|field| &field.field.key == key && field.data_use == DataUse::Enter)
        else {
            return Err(ApiError::unprocessable(
                "unknown_field",
                format!("This task does not enter the data field {key:?}."),
            )
            .with_details(&Invalid {
                key,
                message: "Unknown field.".to_owned(),
            }));
        };
        let field = &task_field.field;
        let checked = fields::check_value(field, value).map_err(|message| {
            ApiError::unprocessable(
                "invalid_value",
                format!("The value of {:?} does not fit: {message}", field.label),
            )
            .with_details(&Invalid { key, message })
        })?;
        if task_field.fixed {
            if checked.as_ref() != current.get(key) {
                return Err(ApiError::unprocessable(
                    "fixed_value",
                    format!(
                        "{:?} is fixed in this process and cannot change.",
                        field.label
                    ),
                )
                .with_details(&Invalid {
                    key,
                    message: "Fixed.".to_owned(),
                }));
            }
            continue;
        }
        entered.insert(key.clone(), checked);
    }
    Ok(entered)
}

/// What the task changes in the pool; required fields must have a value
/// afterwards, entered now or kept from an earlier task.
///
/// # Errors
///
/// `missing_value` with the keys of required fields without a value.
pub fn changed_values(
    fields: &[TaskField],
    entered: &HashMap<String, Option<Value>>,
    current: &HashMap<String, Value>,
) -> Result<Vec<ValueChange>, ApiError> {
    #[derive(Serialize)]
    struct Missing<'a> {
        keys: Vec<&'a str>,
    }
    let missing: Vec<&str> = fields
        .iter()
        .filter(|field| field.required && field.data_use == DataUse::Enter)
        .filter(|field| match entered.get(&field.field.key) {
            Some(value) => value.is_none(),
            None => !current.contains_key(&field.field.key),
        })
        .map(|field| field.field.key.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(ApiError::unprocessable(
            "missing_value",
            "Fill in every required field listed in the details.",
        )
        .with_details(&Missing { keys: missing }));
    }
    Ok(fields
        .iter()
        .filter_map(|task_field| {
            let field = &task_field.field;
            let value = entered.get(&field.key)?;
            let previous = current.get(&field.key);
            (value.as_ref() != previous).then(|| ValueChange {
                key: field.key.clone(),
                label: field.label.clone(),
                field_type: field.field_type.as_str().to_owned(),
                value: value.clone(),
                previous: previous.cloned(),
            })
        })
        .collect())
}
