//! Due dates in working days and reminders on their morning (ADR 22, issue #82).
//!
//! Working days are Monday to Friday. Dates are those of `TIME_ZONE` (default
//! `Europe/Berlin`), which PostgreSQL knows, so the engine needs no time zone
//! data of its own.

use std::sync::OnceLock;
use std::time::Duration;

use sqlx::{PgConnection, PgPool};
use time::{Date, Weekday};

use crate::db;

/// How often the worker looks for tasks due today.
const INTERVAL: Duration = Duration::from_mins(5);

/// Time zone and hour of reminders, from the environment.
#[derive(Debug, Clone)]
pub struct Settings {
    pub time_zone: String,
    /// Reminders go out from this hour of the due day on (0–23, default 7).
    pub hour: u8,
}

impl Settings {
    pub fn get() -> &'static Self {
        static SETTINGS: OnceLock<Settings> = OnceLock::new();
        SETTINGS.get_or_init(|| Self {
            time_zone: std::env::var("TIME_ZONE")
                .ok()
                .map(|zone| zone.trim().to_owned())
                .filter(|zone| !zone.is_empty())
                .unwrap_or_else(|| "Europe/Berlin".to_owned()),
            hour: std::env::var("REMINDER_HOUR")
                .ok()
                .and_then(|hour| hour.trim().parse().ok())
                .filter(|hour| *hour < 24)
                .unwrap_or(7),
        })
    }
}

/// The day `days` working days after `from`; counting starts on the next
/// working day, so a task opened on a weekend counts from Monday.
#[must_use]
pub fn add_working_days(from: Date, days: u32) -> Date {
    let mut date = from;
    let mut left = days;
    while left > 0 {
        date = date.next_day().unwrap_or(date);
        if !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
            left -= 1;
        }
    }
    date
}

/// Today in the configured time zone.
pub async fn today(connection: &mut PgConnection) -> Result<Date, sqlx::Error> {
    db::today(connection, &Settings::get().time_zone).await
}

pub fn spawn(pool: PgPool) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            match remind(&pool, Settings::get()).await {
                Ok(0) => {}
                Ok(reminded) => tracing::info!(reminded, "reminded of tasks due today"),
                Err(error) => tracing::warn!(%error, "reminding failed; trying again"),
            }
        }
    });
}

/// Reminds once of every open task due today or before, from the configured
/// hour on: a `reminded` event, which notify passes on (ADR 13).
pub async fn remind(pool: &PgPool, settings: &Settings) -> Result<u64, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let due = db::take_due_tasks(&mut transaction, &settings.time_zone, settings.hour).await?;
    let today = db::today(&mut transaction, &settings.time_zone).await?;
    for task in &due {
        db::insert_event(
            &mut transaction,
            task.instance_id,
            crate::automation::ACTOR,
            "reminded",
            Some((task.id, task.node_id.as_str())),
            &serde_json::json!({ "dueOn": task.due_on.to_string(), "overdue": task.due_on < today }),
        )
        .await?;
    }
    transaction.commit().await?;
    Ok(u64::try_from(due.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use time::Month;

    use super::*;

    fn day(month: Month, day: u8) -> Date {
        Date::from_calendar_date(2026, month, day).unwrap()
    }

    #[test]
    fn counts_monday_to_friday() {
        // Monday 14 December.
        assert_eq!(
            add_working_days(day(Month::December, 14), 1),
            day(Month::December, 15)
        );
        assert_eq!(
            add_working_days(day(Month::December, 14), 5),
            day(Month::December, 21)
        );
        // Friday + 1 is Monday; Saturday + 1 is Monday too.
        assert_eq!(
            add_working_days(day(Month::December, 18), 1),
            day(Month::December, 21)
        );
        assert_eq!(
            add_working_days(day(Month::December, 19), 1),
            day(Month::December, 21)
        );
        assert_eq!(
            add_working_days(day(Month::December, 20), 2),
            day(Month::December, 22)
        );
        // Holidays count (ADR 22): 25 December is a Friday.
        assert_eq!(
            add_working_days(day(Month::December, 24), 1),
            day(Month::December, 25)
        );
        assert_eq!(
            add_working_days(day(Month::December, 14), 0),
            day(Month::December, 14)
        );
    }
}
