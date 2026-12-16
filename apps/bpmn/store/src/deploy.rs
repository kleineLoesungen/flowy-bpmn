//! Deploying a draft as a new, immutable version (ADR 4).

use flowy_bpmn_model::Problem;
use flowy_bpmn_model::fields::DataField;
use flowy_runtime::ApiError;
use sqlx::PgPool;
use uuid::Uuid;

use crate::check::Known;
use crate::db::{self, VersionRow};

#[derive(Debug)]
pub enum DeployError {
    ProcessNotFound,
    NoDraft,
    /// The draft uses something the engine cannot run.
    Invalid(Vec<Problem>),
    /// The draft and its data fields equal the latest version, so a new version would add nothing.
    Unchanged,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for DeployError {
    fn from(cause: sqlx::Error) -> Self {
        Self::Database(cause)
    }
}

impl From<DeployError> for ApiError {
    fn from(error: DeployError) -> Self {
        match error {
            DeployError::ProcessNotFound => crate::api::process_not_found(),
            DeployError::NoDraft => {
                ApiError::conflict("draft_missing", "Save a draft before deploying.")
            }
            DeployError::Invalid(problems) => ApiError::unprocessable(
                "invalid_bpmn",
                "The model uses elements or structures the engine cannot run.",
            )
            .with_details(&problems),
            DeployError::Unchanged => ApiError::conflict(
                "draft_unchanged",
                "The draft is identical to the latest version.",
            ),
            DeployError::Database(cause) => ApiError::internal(&cause),
        }
    }
}

/// Validates the draft of a process and stores it as the next version.
///
/// Lanes and tasks must refer to existing roles and catalog elements (`known`).
pub async fn deploy(
    pool: &PgPool,
    process_id: Uuid,
    user: &str,
    known: &Known<'_>,
) -> Result<VersionRow, DeployError> {
    let mut transaction = pool.begin().await?;

    // Locking the process row serialises deploys of one process, so version numbers never collide.
    let draft = db::lock_draft(&mut transaction, process_id)
        .await?
        .ok_or(DeployError::ProcessNotFound)?
        .ok_or(DeployError::NoDraft)?;
    // Read under the row lock, so locking and deploying cannot overtake each other.
    let locked = db::visibility(&mut transaction, process_id)
        .await?
        .is_closed();
    let known = Known { locked, ..*known };
    let model = crate::check::check(&draft, &known).map_err(DeployError::Invalid)?;

    // The version keeps the definitions of its data fields as they are now (ADR 16).
    let definitions = db::data_field_definitions(&mut transaction).await?;
    let data_fields: Vec<DataField> = model
        .data_fields()
        .into_iter()
        .filter_map(|key| definitions.iter().find(|field| field.key == key).cloned())
        .collect();

    let latest = db::latest_version(&mut transaction, process_id).await?;
    if latest
        .as_ref()
        .is_some_and(|(_, xml, fields)| *xml == draft && fields.0 == data_fields)
    {
        return Err(DeployError::Unchanged);
    }
    let number = latest.map_or(1, |(number, ..)| number + 1);

    // Hours count with the working day as it is now, kept with the version (issue #151).
    let day_minutes = crate::working_hours::load(&mut *transaction)
        .await?
        .day_minutes();
    let version = db::insert_version(
        &mut transaction,
        process_id,
        number,
        &draft,
        &data_fields,
        user,
        day_minutes,
    )
    .await?;
    let references = flowy_bpmn_model::references(&draft);
    let usage = db::VersionUsage {
        references: &references,
        throughput: model.throughput(|call| known.called_days(&call.process), day_minutes),
        start_role: model.start_role(),
    };
    db::set_version_usage(&mut transaction, process_id, &usage).await?;
    transaction.commit().await?;
    Ok(version)
}
