//! Published theme in `MariaDB` (F020).

use anyhow::Context;
use sqlx::MySqlPool;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::appearance::AppearanceRepository;
use crate::application::health::BoxFuture;

/// The single row of `appearance`.
#[derive(Debug, Clone)]
pub struct MariaDbAppearance {
    pool: MySqlPool,
}

impl MariaDbAppearance {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

impl AppearanceRepository for MariaDbAppearance {
    fn theme(&self) -> BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move {
            sqlx::query_scalar("SELECT theme FROM appearance WHERE id = 1")
                .fetch_one(&self.pool)
                .await
                .context("cannot read the published theme")
        })
    }

    fn save_theme(&self, code: &str, now: OffsetDateTime) -> BoxFuture<'_, anyhow::Result<()>> {
        let code = code.to_owned();
        Box::pin(async move {
            let utc = now.to_offset(UtcOffset::UTC);
            sqlx::query("UPDATE appearance SET theme = ?, updated_at = ? WHERE id = 1")
                .bind(code)
                .bind(PrimitiveDateTime::new(utc.date(), utc.time()))
                .execute(&self.pool)
                .await
                .context("cannot save the published theme")?;
            Ok(())
        })
    }
}
