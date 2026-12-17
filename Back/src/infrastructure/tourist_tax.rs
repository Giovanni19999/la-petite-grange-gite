//! Tourist tax in `MariaDB` (F011, ADR-0025).

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::calendar::CottageId;
use crate::application::health::BoxFuture;
use crate::application::quote::SITE_CHANNEL;
use crate::application::tourist_tax::{
    Platform, RateChange, StayRef, StoredStay, TouristTaxRepository,
};
use crate::domain::auth::UserId;
use crate::domain::tourist_tax::{
    TaxGuests, TaxMethod, TaxRate, TaxRates, TaxReceipt, TaxRecord, TaxSettings,
};

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

/// Columns of a record, joined as `r`.
macro_rules! record_columns {
    () => {
        "r.adults AS r_adults, r.exempt_adults, r.exemption_reason, r.children AS r_children, \
         r.no_stay, r.received_amount, r.received_method, r.received_on "
    };
}

/// Direct bookings in force with their record; the argument ends the query.
macro_rules! direct_query {
    ($rest:literal) => {
        concat!(
            "SELECT TRUE AS direct, b.id, NULL AS platform, b.reference, b.arrival, b.departure, \
             b.adults, b.children, FALSE AS collected, b.tourist_tax AS amount, ",
            record_columns!(),
            "FROM bookings b LEFT JOIN tourist_tax_records r ON r.booking_id = b.id \
             WHERE b.cottage_id = ? \
             AND b.status NOT IN ('annulee', 'paiement_abandonne', 'en_paiement') ",
            $rest
        )
    };
}

/// Platform stays with their record; the argument ends the query.
macro_rules! platform_query {
    ($rest:literal) => {
        concat!(
            "SELECT FALSE AS direct, s.id, c.name AS platform, NULL AS reference, \
             s.start_date AS arrival, s.end_date AS departure, NULL AS adults, \
             NULL AS children, c.collects_tourist_tax AS collected, NULL AS amount, ",
            record_columns!(),
            "FROM imported_stays s JOIN channels c ON c.id = s.channel_id \
             LEFT JOIN tourist_tax_records r ON r.imported_stay_id = s.id \
             WHERE s.cottage_id = ? ",
            $rest
        )
    };
}

/// Rates, settings, stays and records in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbTouristTax {
    pool: MySqlPool,
}

impl MariaDbTouristTax {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct RateRow {
    valid_from: Date,
    per_adult_night: u64,
    additional_bp: u16,
}

#[derive(FromRow)]
struct SettingsRow {
    exempt_under: u8,
    methods: String,
    classification_stars: Option<u8>,
    classified_on: Option<Date>,
    registration_number: String,
    renewal_alert_days: u16,
}

#[derive(FromRow)]
struct PlatformRow {
    code: String,
    name: String,
    collects_tourist_tax: bool,
}

#[derive(FromRow)]
struct StayRow {
    direct: bool,
    id: u64,
    platform: Option<String>,
    reference: Option<String>,
    arrival: Date,
    departure: Date,
    adults: Option<u8>,
    children: Option<u8>,
    collected: bool,
    amount: Option<u64>,
    r_adults: Option<u8>,
    exempt_adults: Option<u8>,
    exemption_reason: Option<String>,
    r_children: Option<u8>,
    no_stay: Option<bool>,
    received_amount: Option<u64>,
    received_method: Option<String>,
    received_on: Option<Date>,
}

impl TryFrom<StayRow> for StoredStay {
    type Error = anyhow::Error;

    fn try_from(row: StayRow) -> anyhow::Result<Self> {
        let receipt = match (row.received_amount, row.received_method, row.received_on) {
            (Some(amount), Some(method), Some(on)) => Some(TaxReceipt {
                amount,
                method: TaxMethod::parse(&method).context("unknown tax method stored")?,
                on,
            }),
            _ => None,
        };
        Ok(Self {
            origin: if row.direct {
                StayRef::Direct(row.id)
            } else {
                StayRef::Platform(row.id)
            },
            platform: row.platform,
            reference: row.reference,
            arrival: row.arrival,
            departure: row.departure,
            booked: row.adults.zip(row.children),
            collected: row.collected,
            amount: row.amount,
            record: row.r_adults.map(|adults| TaxRecord {
                guests: TaxGuests {
                    adults,
                    exempt_adults: row.exempt_adults.unwrap_or_default(),
                    exemption_reason: row.exemption_reason.unwrap_or_default(),
                    children: row.r_children.unwrap_or_default(),
                },
                no_stay: row.no_stay.unwrap_or_default(),
                receipt,
            }),
        })
    }
}

fn stays(rows: Vec<StayRow>) -> anyhow::Result<Vec<StoredStay>> {
    rows.into_iter().map(StoredStay::try_from).collect()
}

/// Keeps the tax in force on a booking.
async fn set_amount(
    tx: &mut sqlx::MySqlConnection,
    booking: u64,
    amount: u64,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE bookings SET tourist_tax = ? WHERE id = ?")
        .bind(amount)
        .bind(booking)
        .execute(tx)
        .await
        .context("cannot update the tourist tax of a booking")?;
    Ok(())
}

impl TouristTaxRepository for MariaDbTouristTax {
    fn rates(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<TaxRates>> {
        Box::pin(async move {
            let rows: Vec<RateRow> = sqlx::query_as(
                "SELECT valid_from, per_adult_night, additional_bp FROM tourist_tax_rates \
                 WHERE cottage_id = ? ORDER BY valid_from",
            )
            .bind(cottage.0)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the tourist tax rates")?;
            Ok(TaxRates(
                rows.into_iter()
                    .map(|row| TaxRate {
                        valid_from: row.valid_from,
                        per_adult_night: row.per_adult_night,
                        additional_bp: row.additional_bp,
                    })
                    .collect(),
            ))
        })
    }

    fn change_rate<'a>(
        &'a self,
        cottage: CottageId,
        change: RateChange,
        amounts: &'a [(u64, u64)],
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            match change {
                RateChange::Save(rate) => sqlx::query(
                    "INSERT INTO tourist_tax_rates \
                     (cottage_id, valid_from, per_adult_night, additional_bp) \
                     VALUES (?, ?, ?, ?) ON DUPLICATE KEY UPDATE \
                     per_adult_night = VALUES(per_adult_night), \
                     additional_bp = VALUES(additional_bp)",
                )
                .bind(cottage.0)
                .bind(rate.valid_from)
                .bind(rate.per_adult_night)
                .bind(rate.additional_bp),
                RateChange::Delete(date) => sqlx::query(
                    "DELETE FROM tourist_tax_rates WHERE cottage_id = ? AND valid_from = ?",
                )
                .bind(cottage.0)
                .bind(date),
            }
            .execute(&mut *tx)
            .await
            .context("cannot change a tourist tax rate")?;
            for (booking, amount) in amounts {
                set_amount(&mut tx, *booking, *amount).await?;
            }
            tx.commit().await.context("cannot commit the tax rate")?;
            Ok(())
        })
    }

    fn settings(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<TaxSettings>> {
        Box::pin(async move {
            let row: SettingsRow = sqlx::query_as(
                "SELECT exempt_under, methods, classification_stars, classified_on, \
                 registration_number, renewal_alert_days FROM tourist_tax_settings \
                 WHERE cottage_id = ?",
            )
            .bind(cottage.0)
            .fetch_one(&self.pool)
            .await
            .context("cannot read the tourist tax settings")?;
            Ok(TaxSettings {
                exempt_under: row.exempt_under,
                methods: serde_json::from_str(&row.methods)
                    .context("invalid tourist tax methods stored")?,
                classification_stars: row.classification_stars,
                classified_on: row.classified_on,
                registration_number: row.registration_number,
                renewal_alert_days: row.renewal_alert_days,
            })
        })
    }

    fn save_settings<'a>(
        &'a self,
        cottage: CottageId,
        settings: &'a TaxSettings,
        collecting: &'a [String],
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query(
                "UPDATE tourist_tax_settings SET exempt_under = ?, methods = ?, \
                 classification_stars = ?, classified_on = ?, registration_number = ?, \
                 renewal_alert_days = ? WHERE cottage_id = ?",
            )
            .bind(settings.exempt_under)
            .bind(serde_json::to_string(&settings.methods)?)
            .bind(settings.classification_stars)
            .bind(settings.classified_on)
            .bind(&settings.registration_number)
            .bind(settings.renewal_alert_days)
            .bind(cottage.0)
            .execute(&mut *tx)
            .await
            .context("cannot save the tourist tax settings")?;
            sqlx::query("UPDATE channels SET collects_tourist_tax = FALSE")
                .execute(&mut *tx)
                .await
                .context("cannot save the collecting platforms")?;
            for code in collecting {
                sqlx::query("UPDATE channels SET collects_tourist_tax = TRUE WHERE code = ?")
                    .bind(code)
                    .execute(&mut *tx)
                    .await
                    .context("cannot save a collecting platform")?;
            }
            tx.commit()
                .await
                .context("cannot commit the tax settings")?;
            Ok(())
        })
    }

    fn platforms(&self) -> BoxFuture<'_, anyhow::Result<Vec<Platform>>> {
        Box::pin(async move {
            let rows: Vec<PlatformRow> = sqlx::query_as(
                "SELECT code, name, collects_tourist_tax FROM channels WHERE code <> ? \
                 ORDER BY position, id",
            )
            .bind(SITE_CHANNEL)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the platforms")?;
            Ok(rows
                .into_iter()
                .map(|row| Platform {
                    code: row.code,
                    name: row.name,
                    collects: row.collects_tourist_tax,
                })
                .collect())
        })
    }

    fn stays(
        &self,
        cottage: CottageId,
        from: Date,
        to: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<StoredStay>>> {
        Box::pin(async move {
            let mut rows: Vec<StayRow> =
                sqlx::query_as(direct_query!("AND b.arrival BETWEEN ? AND ?"))
                    .bind(cottage.0)
                    .bind(from)
                    .bind(to)
                    .fetch_all(&self.pool)
                    .await
                    .context("cannot read the bookings of the tax summary")?;
            // A platform sends back what it read from the site (echo, ADR-0022): same dates as
            // a booking, a blocked period or a stay read before from another platform.
            let platform: Vec<StayRow> = sqlx::query_as(platform_query!(
                "AND s.start_date BETWEEN ? AND ? \
                 AND NOT EXISTS (SELECT 1 FROM bookings b WHERE b.cottage_id = s.cottage_id \
                 AND b.status NOT IN ('annulee', 'paiement_abandonne') \
                 AND b.arrival = s.start_date AND b.departure = s.end_date) \
                 AND NOT EXISTS (SELECT 1 FROM blocked_periods p \
                 WHERE p.cottage_id = s.cottage_id AND p.start_date = s.start_date \
                 AND p.end_date = s.end_date) \
                 AND NOT EXISTS (SELECT 1 FROM imported_stays o \
                 LEFT JOIN tourist_tax_records n ON n.imported_stay_id = o.id \
                 WHERE o.cottage_id = s.cottage_id AND o.channel_id <> s.channel_id \
                 AND o.start_date = s.start_date AND o.end_date = s.end_date AND o.id < s.id \
                 AND COALESCE(n.no_stay, FALSE) = FALSE)"
            ))
            .bind(cottage.0)
            .bind(from)
            .bind(to)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the platform stays of the tax summary")?;
            rows.extend(platform);
            rows.sort_by_key(|row| (row.arrival, row.direct, row.id));
            stays(rows)
        })
    }

    fn bookings_after(
        &self,
        cottage: CottageId,
        date: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<StoredStay>>> {
        Box::pin(async move {
            stays(
                sqlx::query_as(direct_query!("AND b.departure > ?"))
                    .bind(cottage.0)
                    .bind(date)
                    .fetch_all(&self.pool)
                    .await
                    .context("cannot read the bookings to compute again")?,
            )
        })
    }

    fn stay(
        &self,
        cottage: CottageId,
        origin: StayRef,
    ) -> BoxFuture<'_, anyhow::Result<Option<StoredStay>>> {
        Box::pin(async move {
            let (query, id) = match origin {
                StayRef::Direct(id) => (direct_query!("AND b.id = ?"), id),
                StayRef::Platform(id) => (platform_query!("AND s.id = ?"), id),
            };
            let row: Option<StayRow> = sqlx::query_as(query)
                .bind(cottage.0)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .context("cannot read the tax of a stay")?;
            row.map(StoredStay::try_from).transpose()
        })
    }

    fn save_record<'a>(
        &'a self,
        origin: StayRef,
        record: &'a TaxRecord,
        amount: u64,
        author: UserId,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let (booking, imported) = match origin {
                StayRef::Direct(id) => (Some(id), None),
                StayRef::Platform(id) => (None, Some(id)),
            };
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query(
                "INSERT INTO tourist_tax_records (booking_id, imported_stay_id, adults, \
                 exempt_adults, exemption_reason, children, no_stay, received_amount, \
                 received_method, received_on, author_id, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE \
                 adults = VALUES(adults), exempt_adults = VALUES(exempt_adults), \
                 exemption_reason = VALUES(exemption_reason), children = VALUES(children), \
                 no_stay = VALUES(no_stay), received_amount = VALUES(received_amount), \
                 received_method = VALUES(received_method), received_on = VALUES(received_on), \
                 author_id = VALUES(author_id), updated_at = VALUES(updated_at)",
            )
            .bind(booking)
            .bind(imported)
            .bind(record.guests.adults)
            .bind(record.guests.exempt_adults)
            .bind(&record.guests.exemption_reason)
            .bind(record.guests.children)
            .bind(record.no_stay)
            .bind(record.receipt.map(|receipt| receipt.amount))
            .bind(record.receipt.map(|receipt| receipt.method.as_str()))
            .bind(record.receipt.map(|receipt| receipt.on))
            .bind(author.0)
            .bind(to_db(now))
            .execute(&mut *tx)
            .await
            .context("cannot save the tax of a stay")?;
            if let Some(booking) = booking {
                set_amount(&mut tx, booking, amount).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the tax of a stay")?;
            Ok(())
        })
    }
}
