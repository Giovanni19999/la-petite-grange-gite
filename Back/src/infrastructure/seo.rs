//! Search engine settings in `MariaDB` (F028): the `seo_settings` row and its history.

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::health::BoxFuture;
use crate::application::seo::{SearchChange, SearchSettingsRepository};
use crate::domain::auth::UserId;
use crate::domain::page::MediaId;
use crate::domain::seo::{Coordinates, SearchSettings};

/// Coordinates are stored in millionths of a degree.
const MICRO: f64 = 1_000_000.0;

/// Search engine settings in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbSearchSettings {
    pool: MySqlPool,
}

impl MariaDbSearchSettings {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct SettingsRow {
    street: String,
    postal_code: String,
    locality: String,
    region: String,
    country: String,
    latitude_e6: Option<i32>,
    longitude_e6: Option<i32>,
    telephone: String,
    price_range: String,
    share_image_id: Option<u64>,
}

impl From<SettingsRow> for SearchSettings {
    fn from(row: SettingsRow) -> Self {
        Self {
            street: row.street,
            postal_code: row.postal_code,
            locality: row.locality,
            region: row.region,
            country: row.country,
            coordinates: row
                .latitude_e6
                .zip(row.longitude_e6)
                .map(|(latitude, longitude)| Coordinates {
                    latitude: f64::from(latitude) / MICRO,
                    longitude: f64::from(longitude) / MICRO,
                }),
            telephone: row.telephone,
            price_range: row.price_range,
            share_image: row.share_image_id.map(MediaId),
        }
    }
}

/// Millionths of a degree; the domain keeps degrees within ±180.
#[allow(clippy::cast_possible_truncation)]
fn micro(degrees: f64) -> i32 {
    (degrees * MICRO).round() as i32
}

#[derive(FromRow)]
struct ChangeRow {
    description: String,
    before_value: Option<String>,
    after_value: String,
    author_id: Option<u64>,
    author_email: Option<String>,
    at: PrimitiveDateTime,
}

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

fn parse_settings(json: &str) -> anyhow::Result<SearchSettings> {
    serde_json::from_str(json).context("invalid search settings history stored")
}

impl SearchSettingsRepository for MariaDbSearchSettings {
    fn load(&self) -> BoxFuture<'_, anyhow::Result<SearchSettings>> {
        Box::pin(async move {
            let row: SettingsRow = sqlx::query_as(
                "SELECT street, postal_code, locality, region, country, latitude_e6, \
                 longitude_e6, telephone, price_range, share_image_id \
                 FROM seo_settings WHERE id = 1",
            )
            .fetch_one(&self.pool)
            .await
            .context("cannot read the search settings")?;
            Ok(row.into())
        })
    }

    fn save<'a>(&'a self, change: &'a SearchChange) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let settings = &change.after;
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query(
                "UPDATE seo_settings SET street = ?, postal_code = ?, locality = ?, region = ?, \
                 country = ?, latitude_e6 = ?, longitude_e6 = ?, telephone = ?, \
                 price_range = ?, share_image_id = ?, updated_at = ? WHERE id = 1",
            )
            .bind(&settings.street)
            .bind(&settings.postal_code)
            .bind(&settings.locality)
            .bind(&settings.region)
            .bind(&settings.country)
            .bind(settings.coordinates.map(|point| micro(point.latitude)))
            .bind(settings.coordinates.map(|point| micro(point.longitude)))
            .bind(&settings.telephone)
            .bind(&settings.price_range)
            .bind(settings.share_image.map(|id| id.0))
            .bind(to_db(change.at))
            .execute(&mut *tx)
            .await
            .context("cannot save the search settings")?;
            sqlx::query(
                "INSERT INTO seo_setting_changes \
                 (description, before_value, after_value, author_id, at) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(&change.description)
            .bind(
                change
                    .before
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            )
            .bind(serde_json::to_string(&change.after)?)
            .bind(change.author.map(|author| author.0))
            .bind(to_db(change.at))
            .execute(&mut *tx)
            .await
            .context("cannot record the search settings change")?;
            tx.commit()
                .await
                .context("cannot commit the search settings")?;
            Ok(())
        })
    }

    fn history(&self, limit: u32) -> BoxFuture<'_, anyhow::Result<Vec<SearchChange>>> {
        Box::pin(async move {
            sqlx::query_as::<_, ChangeRow>(
                "SELECT h.description, h.before_value, h.after_value, h.author_id, \
                 u.email AS author_email, h.at \
                 FROM seo_setting_changes h LEFT JOIN users u ON u.id = h.author_id \
                 ORDER BY h.at DESC, h.id DESC LIMIT ?",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the search settings history")?
            .into_iter()
            .map(|row| {
                Ok(SearchChange {
                    description: row.description,
                    before: row
                        .before_value
                        .as_deref()
                        .map(parse_settings)
                        .transpose()?,
                    after: parse_settings(&row.after_value)?,
                    author: row.author_id.map(UserId),
                    author_email: row.author_email,
                    at: row.at.assume_utc(),
                })
            })
            .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_round_to_the_millionth() {
        assert_eq!(micro(45.123_456_7), 45_123_457);
        assert_eq!(micro(-180.0), -180_000_000);
    }
}
