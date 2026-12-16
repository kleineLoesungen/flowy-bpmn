//! How long flows and their tasks really take (issues #145 and #152), next
//! to the planned durations of ADR 22: averages of working time, counted only
//! within the working hours the Store passes on (Monday to Friday, clock of
//! `TIME_ZONE`), in working days and in hours.
//!
//! Only completed instances count for a flow; withdrawn, cancelled and
//! trashed ones do not. Every completed pass of a task done by people or of a
//! call task counts for that task, also in instances that ended otherwise;
//! automatic tasks take seconds and are left out.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use flowy_runtime::ApiError;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::{Date, PrimitiveDateTime, Time, Weekday};
use uuid::Uuid;

use crate::api::AppState;
use crate::due::Settings;

/// An average in working days and hours and how many cases or passes it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Average {
    pub days: f64,
    pub hours: f64,
    pub count: u64,
}

/// A flow's averages: of its completed instances, and of each task by element id.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct RunTimes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instances: Option<Average>,
    pub tasks: BTreeMap<String, Average>,
}

#[derive(Deserialize)]
pub struct Filter {
    process: Option<Uuid>,
    /// When a working day starts and ends, `HH:MM`; 08:00 to 16:00 if not given.
    start: Option<String>,
    end: Option<String>,
}

/// When people work, as times of day.
#[derive(Debug, Clone, Copy)]
pub struct Window {
    start: Time,
    end: Time,
}

impl Window {
    fn minutes(self) -> i64 {
        (self.end - self.start).whole_minutes()
    }

    fn of(filter: &Filter) -> Option<Self> {
        let read = |text: Option<&str>, default: &str| {
            let format = time::macros::format_description!("[hour]:[minute]");
            Time::parse(text.unwrap_or(default), &format).ok()
        };
        let window = Self {
            start: read(filter.start.as_deref(), "08:00")?,
            end: read(filter.end.as_deref(), "16:00")?,
        };
        (window.minutes() > 0).then_some(window)
    }
}

/// `GET /internal/run-times[?process=<id>][&start=HH:MM&end=HH:MM]`: by flow, only those with something done.
pub async fn run_times(
    State(state): State<AppState>,
    filter: Result<Query<Filter>, QueryRejection>,
) -> Result<Json<BTreeMap<Uuid, RunTimes>>, ApiError> {
    let invalid = || {
        crate::api::invalid_query(
            "process is a flow id, start and end are HH:MM with the end after the start",
        )
    };
    let Query(filter) = filter.map_err(|_| invalid())?;
    let window = Window::of(&filter).ok_or_else(invalid)?;
    let zone = &Settings::get().time_zone;
    Ok(Json(
        collect(&state.pool, zone, filter.process, window).await?,
    ))
}

/// From when to when a case or task ran, on the clock of `TIME_ZONE`.
#[derive(sqlx::FromRow)]
struct Span {
    process_id: Uuid,
    node_id: Option<String>,
    from_time: PrimitiveDateTime,
    to_time: PrimitiveDateTime,
}

async fn collect(
    pool: &PgPool,
    zone: &str,
    process: Option<Uuid>,
    window: Window,
) -> Result<BTreeMap<Uuid, RunTimes>, sqlx::Error> {
    let mut by_flow: BTreeMap<Uuid, RunTimes> = BTreeMap::new();
    for (node, minutes) in group(spans(pool, zone, process).await?, window) {
        let average = average(&minutes, window);
        let times = by_flow.entry(node.0).or_default();
        match node.1 {
            Some(node_id) => {
                times.tasks.insert(node_id, average);
            }
            None => times.instances = Some(average),
        }
    }
    Ok(by_flow)
}

/// Spans of completed instances (no node) and of completed tasks (their node).
async fn spans(pool: &PgPool, zone: &str, process: Option<Uuid>) -> Result<Vec<Span>, sqlx::Error> {
    sqlx::query_as(
        "SELECT process_id, NULL::text AS node_id,
                created_at AT TIME ZONE $1 AS from_time,
                completed_at AT TIME ZONE $1 AS to_time
         FROM instances
         WHERE end_reason = 'completed' AND deleted_at IS NULL
           AND ($2::uuid IS NULL OR process_id = $2)
         UNION ALL
         SELECT i.process_id, t.node_id,
                t.opened_at AT TIME ZONE $1, t.completed_at AT TIME ZONE $1
         FROM tasks t JOIN instances i ON i.id = t.instance_id
         WHERE t.completed_at IS NOT NULL AND (t.action IS NULL OR t.action = 'call')
           AND i.deleted_at IS NULL AND ($2::uuid IS NULL OR i.process_id = $2)",
    )
    .bind(zone)
    .bind(process)
    .fetch_all(pool)
    .await
}

type Node = (Uuid, Option<String>);

/// Working minutes of every span, by flow and node.
fn group(spans: Vec<Span>, window: Window) -> BTreeMap<Node, Vec<i64>> {
    let mut grouped: BTreeMap<Node, Vec<i64>> = BTreeMap::new();
    for span in spans {
        let minutes = working_minutes(span.from_time, span.to_time, window);
        grouped
            .entry((span.process_id, span.node_id))
            .or_default()
            .push(minutes);
    }
    grouped
}

/// The mean, in working days and hours, each to a tenth.
fn average(minutes: &[i64], window: Window) -> Average {
    let count = minutes.len();
    #[allow(clippy::cast_precision_loss)] // minutes and counts stay far below 2^52
    let mean = if count == 0 {
        0.0
    } else {
        minutes.iter().sum::<i64>() as f64 / count as f64
    };
    let tenth = |value: f64| (value * 10.0).round() / 10.0;
    #[allow(clippy::cast_precision_loss)]
    let day = window.minutes() as f64;
    Average {
        days: tenth(mean / day),
        hours: tenth(mean / 60.0),
        count: u64::try_from(count).unwrap_or(u64::MAX),
    }
}

/// Minutes from `from` to `to` that lie within the working hours of a weekday.
pub fn working_minutes(from: PrimitiveDateTime, to: PrimitiveDateTime, window: Window) -> i64 {
    if to <= from {
        return 0;
    }
    let within = |day: Date| -> i64 {
        if is_weekend(day) {
            return 0;
        }
        let start = from.max(PrimitiveDateTime::new(day, window.start));
        let end = to.min(PrimitiveDateTime::new(day, window.end));
        (end - start).whole_minutes().max(0)
    };
    let (first, last) = (from.date(), to.date());
    if first == last {
        return within(first);
    }
    // Whole working days in between, then the first and the last day.
    let between = i64::from(working_days_between(first, last)) - i64::from(!is_weekend(last));
    within(first) + between * window.minutes() + within(last)
}

fn is_weekend(day: Date) -> bool {
    matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday)
}

/// Working days after `from` up to and including `to`: the inverse of
/// [`crate::due::add_working_days`]; 0 when `to` is not later.
pub fn working_days_between(from: Date, to: Date) -> u32 {
    let days = u32::try_from((to - from).whole_days()).unwrap_or(0);
    let mut count = days / 7 * 5;
    let mut date = from;
    for _ in 0..days % 7 {
        date = date.next_day().unwrap_or(date);
        if !is_weekend(date) {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::due::add_working_days;
    use time::Month;

    fn day(month: Month, day: u8) -> Date {
        Date::from_calendar_date(2026, month, day).unwrap()
    }

    #[test]
    fn working_days_count_like_due_dates() {
        let monday = day(Month::December, 7);
        assert_eq!(working_days_between(monday, monday), 0, "the same day");
        assert_eq!(working_days_between(monday, day(Month::December, 8)), 1);
        assert_eq!(
            working_days_between(day(Month::December, 11), day(Month::December, 14)),
            1,
            "Friday to Monday"
        );
        assert_eq!(
            working_days_between(day(Month::December, 12), day(Month::December, 13)),
            0,
            "a weekend"
        );
        assert_eq!(
            working_days_between(day(Month::December, 8), monday),
            0,
            "backwards"
        );
        for from in 0..7 {
            let start = monday.saturating_add(time::Duration::days(from));
            for days in 0..30 {
                assert_eq!(
                    working_days_between(start, add_working_days(start, days)),
                    days
                );
            }
        }
    }

    fn at(month: Month, date: u8, hour: u8, minute: u8) -> PrimitiveDateTime {
        PrimitiveDateTime::new(day(month, date), Time::from_hms(hour, minute, 0).unwrap())
    }

    fn eight_to_four() -> Window {
        Window {
            start: Time::from_hms(8, 0, 0).unwrap(),
            end: Time::from_hms(16, 0, 0).unwrap(),
        }
    }

    #[test]
    fn only_time_within_the_working_hours_counts() {
        let window = eight_to_four();
        let minutes = |from, to| working_minutes(from, to, window);
        let monday = |hour, minute| at(Month::December, 7, hour, minute);
        assert_eq!(minutes(monday(9, 0), monday(12, 30)), 210);
        assert_eq!(minutes(monday(6, 0), monday(20, 0)), 480, "only 8 to 4");
        assert_eq!(minutes(monday(17, 0), monday(18, 0)), 0, "after work");
        assert_eq!(
            minutes(monday(15, 0), at(Month::December, 8, 9, 0)),
            120,
            "overnight: 1 + 1 hours"
        );
        // Friday 15:00 to Monday 9:00: the weekend does not count.
        assert_eq!(
            minutes(
                at(Month::December, 11, 15, 0),
                at(Month::December, 14, 9, 0)
            ),
            120
        );
        // Monday 9:00 to Thursday 16:00: 7 + 8 + 8 + 8 hours.
        assert_eq!(
            minutes(monday(9, 0), at(Month::December, 10, 16, 0)),
            31 * 60
        );
        assert_eq!(minutes(monday(12, 0), monday(9, 0)), 0, "backwards");
        // Saturday to Sunday.
        assert_eq!(
            minutes(
                at(Month::December, 12, 9, 0),
                at(Month::December, 13, 15, 0)
            ),
            0
        );
    }

    #[test]
    fn averages_come_in_days_and_hours_to_a_tenth() {
        let window = eight_to_four();
        assert_eq!(
            average(&[240, 120], window),
            Average {
                days: 0.4,
                hours: 3.0,
                count: 2
            }
        );
        assert_eq!(
            average(&[31 * 60], window),
            Average {
                days: 3.9,
                hours: 31.0,
                count: 1
            }
        );
        assert_eq!(
            average(&[], window),
            Average {
                days: 0.0,
                hours: 0.0,
                count: 0
            }
        );
    }
}
