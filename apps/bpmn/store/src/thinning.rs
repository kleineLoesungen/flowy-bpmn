//! Thins out old versions of flows (issue #106): who looks back weeks needs the
//! state of a day or a week, not every version published in between.

use std::time::Duration;

use sqlx::PgPool;
use time::OffsetDateTime;

use crate::db;

/// How often versions are thinned; a version ages by hours, so more often
/// changes nothing.
const INTERVAL: Duration = Duration::from_hours(6);

pub fn spawn(pool: PgPool) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            match db::thin_versions(&pool, OffsetDateTime::now_utc()).await {
                Ok(0) => {}
                Ok(deleted) => tracing::info!(deleted, "thinned out old versions"),
                Err(error) => tracing::warn!(%error, "thinning versions failed; trying again"),
            }
        }
    });
}
