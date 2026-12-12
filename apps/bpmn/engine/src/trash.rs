//! Removes instances that were in the trash for a week (issue #66).

use std::time::Duration;

use sqlx::PgPool;

use crate::db;

/// How often the trash is emptied.
const INTERVAL: Duration = Duration::from_hours(1);

pub fn spawn(pool: PgPool) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            match db::purge_deleted_instances(&pool).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "removed deleted instances for good"),
                Err(error) => tracing::warn!(%error, "emptying the trash failed; trying again"),
            }
        }
    });
}
