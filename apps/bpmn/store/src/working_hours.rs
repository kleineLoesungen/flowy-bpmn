//! The working hours of the organisation (issue #151): admins set when a
//! working day starts and ends, Monday to Friday. Their length turns hours
//! into working days for durations and throughput times, fixed with each
//! version when it is deployed; the engine measures real run times within them
//! (issue #152).

use axum::Json;
use axum::extract::State;
use flowy_runtime::{ApiError, Identity};
use serde::{Deserialize, Serialize};
use sqlx::PgExecutor;

use crate::api::AppState;

/// From when to when people work, in minutes after midnight of `TIME_ZONE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct WorkingHours {
    pub start_minute: i32,
    pub end_minute: i32,
}

impl WorkingHours {
    /// How long a working day is, in minutes.
    pub fn day_minutes(self) -> u32 {
        u32::try_from(self.end_minute - self.start_minute)
            .unwrap_or(1)
            .max(1)
    }

    pub fn start(self) -> String {
        clock(self.start_minute)
    }

    pub fn end(self) -> String {
        clock(self.end_minute)
    }
}

fn clock(minute: i32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// `HH:MM` as minutes after midnight; `None` for anything else.
fn minute_of(text: &str) -> Option<i32> {
    let (hours, minutes) = text.split_once(':')?;
    let both_two_digits = hours.len() == 2 && minutes.len() == 2;
    let (hours, minutes) = (hours.parse::<i32>().ok()?, minutes.parse::<i32>().ok()?);
    (both_two_digits && (0..24).contains(&hours) && (0..60).contains(&minutes))
        .then_some(hours * 60 + minutes)
}

pub async fn load(executor: impl PgExecutor<'_>) -> Result<WorkingHours, sqlx::Error> {
    sqlx::query_as("SELECT start_minute, end_minute FROM working_hours")
        .fetch_one(executor)
        .await
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shown {
    /// When a working day starts, `HH:MM`.
    start: String,
    /// When it ends, `HH:MM`, after the start.
    end: String,
    /// How long a working day is, in minutes; only in answers.
    #[serde(default, skip_deserializing)]
    day_minutes: u32,
}

impl From<WorkingHours> for Shown {
    fn from(hours: WorkingHours) -> Self {
        Self {
            start: hours.start(),
            end: hours.end(),
            day_minutes: hours.day_minutes(),
        }
    }
}

/// `GET /settings/working-hours`: everyone, since durations are shown with them.
pub async fn get(
    State(state): State<AppState>,
    _caller: Identity,
) -> Result<Json<Shown>, ApiError> {
    Ok(Json(load(&state.pool).await?.into()))
}

/// `PUT /settings/working-hours`: admins only.
pub async fn put(
    State(state): State<AppState>,
    caller: Identity,
    Json(wanted): Json<Shown>,
) -> Result<Json<Shown>, ApiError> {
    if !caller.is_admin {
        return Err(ApiError::forbidden("Only admins set the working hours."));
    }
    let hours = checked(&wanted)?;
    sqlx::query("UPDATE working_hours SET start_minute = $1, end_minute = $2, updated_at = now(), updated_by = $3")
        .bind(hours.start_minute)
        .bind(hours.end_minute)
        .bind(&caller.user_id)
        .execute(&state.pool)
        .await?;
    Ok(Json(hours.into()))
}

/// A working day starts and ends at a quarter of an hour and lasts at least one hour.
fn checked(wanted: &Shown) -> Result<WorkingHours, ApiError> {
    let invalid = || {
        ApiError::unprocessable(
            "invalid_working_hours",
            "Start and end are `HH:MM` at a quarter of an hour, the end at least an hour after the start.",
        )
    };
    let start_minute = minute_of(&wanted.start).ok_or_else(invalid)?;
    let end_minute = minute_of(&wanted.end).ok_or_else(invalid)?;
    let quarters = start_minute % 15 == 0 && end_minute % 15 == 0;
    if !quarters || end_minute - start_minute < 60 {
        return Err(invalid());
    }
    Ok(WorkingHours {
        start_minute,
        end_minute,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(start: &str, end: &str) -> Shown {
        Shown {
            start: start.to_owned(),
            end: end.to_owned(),
            day_minutes: 0,
        }
    }

    #[test]
    fn working_hours_are_quarter_hours_with_the_end_after_the_start() {
        let hours = checked(&shown("07:30", "16:15")).unwrap();
        assert_eq!(hours.day_minutes(), 525);
        assert_eq!(
            (hours.start(), hours.end()),
            ("07:30".to_owned(), "16:15".to_owned())
        );
        for (start, end) in [
            ("8:00", "16:00"),
            ("08:00", "08:30"),
            ("16:00", "08:00"),
            ("08:10", "16:00"),
            ("24:00", "25:00"),
            ("08:00", "x"),
        ] {
            assert!(checked(&shown(start, end)).is_err(), "{start}–{end}");
        }
    }
}
