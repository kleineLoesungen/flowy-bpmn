//! How long flows and their tasks really take (issue #145), next to the
//! planned durations of ADR 22: averages in working days (Monday to Friday,
//! dates of `TIME_ZONE`), counted like due dates, so a case that ends on the
//! day it started took 0 days.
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
use time::{Date, Weekday};
use uuid::Uuid;

use crate::api::AppState;
use crate::due::Settings;

/// An average in working days and how many cases or passes it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Average {
    pub days: f64,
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
}

/// `GET /internal/run-times[?process=<id>]`: by flow, only those with something done.
pub async fn run_times(
    State(state): State<AppState>,
    filter: Result<Query<Filter>, QueryRejection>,
) -> Result<Json<BTreeMap<Uuid, RunTimes>>, ApiError> {
    let Query(filter) = filter.map_err(|_| crate::api::invalid_query("process is a flow id"))?;
    let zone = &Settings::get().time_zone;
    Ok(Json(collect(&state.pool, zone, filter.process).await?))
}

/// Days from one date to another, start and end the same: a row stands for `count` of them.
#[derive(sqlx::FromRow)]
struct Span {
    process_id: Uuid,
    node_id: Option<String>,
    from_day: Date,
    to_day: Date,
    count: i64,
}

async fn collect(
    pool: &PgPool,
    zone: &str,
    process: Option<Uuid>,
) -> Result<BTreeMap<Uuid, RunTimes>, sqlx::Error> {
    let mut by_flow: BTreeMap<Uuid, RunTimes> = BTreeMap::new();
    for (node, spans) in group(spans(pool, zone, process).await?) {
        let average = average(&spans);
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
                (created_at AT TIME ZONE $1)::date AS from_day,
                (completed_at AT TIME ZONE $1)::date AS to_day, count(*) AS count
         FROM instances
         WHERE end_reason = 'completed' AND deleted_at IS NULL
           AND ($2::uuid IS NULL OR process_id = $2)
         GROUP BY 1, 2, 3, 4
         UNION ALL
         SELECT i.process_id, t.node_id,
                (t.opened_at AT TIME ZONE $1)::date,
                (t.completed_at AT TIME ZONE $1)::date, count(*)
         FROM tasks t JOIN instances i ON i.id = t.instance_id
         WHERE t.completed_at IS NOT NULL AND (t.action IS NULL OR t.action = 'call')
           AND i.deleted_at IS NULL AND ($2::uuid IS NULL OR i.process_id = $2)
         GROUP BY 1, 2, 3, 4",
    )
    .bind(zone)
    .bind(process)
    .fetch_all(pool)
    .await
}

type Node = (Uuid, Option<String>);

fn group(spans: Vec<Span>) -> BTreeMap<Node, Vec<(u32, u64)>> {
    let mut grouped: BTreeMap<Node, Vec<(u32, u64)>> = BTreeMap::new();
    for span in spans {
        let days = working_days_between(span.from_day, span.to_day);
        let count = u64::try_from(span.count).unwrap_or(0);
        grouped
            .entry((span.process_id, span.node_id))
            .or_default()
            .push((days, count));
    }
    grouped
}

/// The mean of `(days, how often)`, to a tenth of a day.
fn average(spans: &[(u32, u64)]) -> Average {
    let count: u64 = spans.iter().map(|(_, count)| count).sum();
    let total: u64 = spans
        .iter()
        .map(|(days, count)| u64::from(*days) * count)
        .sum();
    #[allow(clippy::cast_precision_loss)] // counts of cases stay far below 2^52
    let days = if count == 0 {
        0.0
    } else {
        total as f64 / count as f64
    };
    Average {
        days: (days * 10.0).round() / 10.0,
        count,
    }
}

/// Working days after `from` up to and including `to`: the inverse of
/// [`crate::due::add_working_days`]; 0 when `to` is not later.
pub fn working_days_between(from: Date, to: Date) -> u32 {
    let days = u32::try_from((to - from).whole_days()).unwrap_or(0);
    let mut count = days / 7 * 5;
    let mut date = from;
    for _ in 0..days % 7 {
        date = date.next_day().unwrap_or(date);
        if !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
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

    #[test]
    fn averages_weigh_how_often_and_round_to_a_tenth() {
        assert_eq!(
            average(&[(1, 2), (2, 1)]),
            Average {
                days: 1.3,
                count: 3
            }
        );
        assert_eq!(
            average(&[(0, 4)]),
            Average {
                days: 0.0,
                count: 4
            }
        );
        assert_eq!(
            average(&[]),
            Average {
                days: 0.0,
                count: 0
            }
        );
    }
}
