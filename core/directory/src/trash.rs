//! Empties the trash of roles once an hour (issue #69, like ADR 17).

use std::time::Duration;

use sqlx::PgPool;

use crate::db;

pub fn spawn(pool: PgPool) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_hours(1));
        loop {
            ticks.tick().await;
            match db::purge_deleted_roles(&pool).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "removed roles from the trash for good"),
                Err(error) => tracing::warn!(%error, "emptying the trash of roles failed"),
            }
        }
    });
}
