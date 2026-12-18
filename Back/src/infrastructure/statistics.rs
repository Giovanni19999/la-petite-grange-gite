//! Stays of every source, reviews and history for the statistics, in `MariaDB` (F018).

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, PrimitiveDateTime};

use crate::application::calendar::CottageId;
use crate::application::health::BoxFuture;
use crate::application::quote::SITE_CHANNEL;
use crate::application::statistics::{
    HistoryCount, HistoryImport, ScoredReview, StatisticsRepository,
};
use crate::domain::calendar::paris_date;
use crate::domain::review::{Rating, ReviewSource};
use crate::domain::stats::{KnownStay, Period, StaySource, StayState};
use crate::domain::stay_history::HistoryLine;

/// Whether the guest of the booking `b` had stayed before: an earlier booking of the same
/// address in force, or what was written when the guest was anonymised (ADR-0027).
macro_rules! returning_guest {
    () => {
        "COALESCE(b.returning_guest, EXISTS(SELECT 1 FROM bookings e \
         WHERE e.cottage_id = b.cottage_id AND e.email = b.email AND e.arrival < b.arrival \
         AND e.status IN ('attente_virement', 'confirmee', 'acompte_recu', 'soldee'))) = TRUE"
    };
}
pub(crate) use returning_guest;

/// Statistics in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbStatistics {
    pool: MySqlPool,
}

impl MariaDbStatistics {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct BookingRow {
    status: String,
    reference: String,
    arrival: Date,
    departure: Date,
    adults: u8,
    children: u8,
    stay_total: u64,
    paid_total: u64,
    refund_due: Option<u64>,
    created_at: PrimitiveDateTime,
    country: String,
    is_returning: bool,
}

impl From<BookingRow> for KnownStay {
    fn from(row: BookingRow) -> Self {
        let state = match row.status.as_str() {
            "annulee" => StayState::Cancelled,
            "paiement_abandonne" => StayState::Abandoned,
            _ => StayState::Booked,
        };
        Self {
            source: StaySource::Direct,
            state,
            channel: SITE_CHANNEL.to_owned(),
            reference: Some(row.reference),
            arrival: row.arrival,
            departure: row.departure,
            guests: Some(u16::from(row.adults) + u16::from(row.children)),
            gross: Some(row.stay_total),
            commission: None,
            booked_on: Some(paris_date(row.created_at.assume_utc())),
            kept: if state == StayState::Cancelled {
                row.paid_total.saturating_sub(row.refund_due.unwrap_or(0))
            } else {
                0
            },
            no_stay: false,
            country: Some(row.country),
            returning: Some(row.is_returning),
        }
    }
}

#[derive(FromRow)]
struct PlatformRow {
    channel: String,
    source: String,
    cancelled: bool,
    arrival: Date,
    departure: Date,
    adults: Option<u8>,
    children: Option<u8>,
    amount: Option<u64>,
    commission: Option<u64>,
    booked_on: Option<Date>,
    no_stay: bool,
}

impl From<PlatformRow> for KnownStay {
    fn from(row: PlatformRow) -> Self {
        Self {
            source: if row.source == "manager" {
                StaySource::Manager
            } else {
                StaySource::Ical
            },
            state: state(row.cancelled),
            channel: row.channel,
            reference: None,
            arrival: row.arrival,
            departure: row.departure,
            guests: row
                .adults
                .map(|adults| u16::from(adults) + u16::from(row.children.unwrap_or(0))),
            gross: row.amount,
            commission: row.commission,
            booked_on: row.booked_on,
            kept: 0,
            no_stay: row.no_stay,
            country: None,
            returning: None,
        }
    }
}

#[derive(FromRow)]
struct HistoryRow {
    channel: String,
    reference: Option<String>,
    start_date: Date,
    end_date: Date,
    guests: Option<u16>,
    amount: Option<u64>,
    commission: Option<u64>,
    booked_on: Option<Date>,
    cancelled: bool,
}

impl From<HistoryRow> for KnownStay {
    fn from(row: HistoryRow) -> Self {
        Self {
            source: StaySource::History,
            state: state(row.cancelled),
            channel: row.channel,
            reference: row.reference,
            arrival: row.start_date,
            departure: row.end_date,
            guests: row.guests,
            gross: row.amount,
            commission: row.commission,
            booked_on: row.booked_on,
            kept: 0,
            no_stay: false,
            country: None,
            returning: None,
        }
    }
}

fn state(cancelled: bool) -> StayState {
    if cancelled {
        StayState::Cancelled
    } else {
        StayState::Booked
    }
}

#[derive(FromRow)]
struct ReviewRow {
    source: String,
    written_on: Date,
    score: u16,
    scale: u8,
}

#[derive(FromRow)]
struct CountRow {
    channel: String,
    stays: i64,
    first: Date,
    last: Date,
}

impl MariaDbStatistics {
    async fn bookings(
        &self,
        cottage: CottageId,
        period: Period,
    ) -> anyhow::Result<Vec<BookingRow>> {
        sqlx::query_as(concat!(
            "SELECT b.status, b.reference, b.arrival, b.departure, b.adults, b.children, \
             b.stay_total, b.paid_total, b.refund_due, b.created_at, b.country, ",
            returning_guest!(),
            " AS is_returning FROM bookings b WHERE b.cottage_id = ? AND b.arrival <= ? \
             AND b.departure > ? AND b.status <> 'en_paiement' ORDER BY b.arrival, b.id"
        ))
        .bind(cottage.0)
        .bind(period.to)
        .bind(period.from)
        .fetch_all(&self.pool)
        .await
        .context("cannot read the bookings of the statistics")
    }

    async fn platform_stays(
        &self,
        cottage: CottageId,
        period: Period,
    ) -> anyhow::Result<Vec<PlatformRow>> {
        let mut rows: Vec<PlatformRow> = sqlx::query_as(
            "SELECT c.code AS channel, s.source, FALSE AS cancelled, s.start_date AS arrival, \
             s.end_date AS departure, COALESCE(r.adults, s.adults) AS adults, \
             COALESCE(r.children, s.children) AS children, s.amount, s.commission, s.booked_on, \
             COALESCE(r.no_stay, FALSE) AS no_stay \
             FROM imported_stays s JOIN channels c ON c.id = s.channel_id \
             LEFT JOIN tourist_tax_records r ON r.imported_stay_id = s.id \
             WHERE s.cottage_id = ? AND s.start_date <= ? AND s.end_date > ? \
             ORDER BY s.start_date, s.id",
        )
        .bind(cottage.0)
        .bind(period.to)
        .bind(period.from)
        .fetch_all(&self.pool)
        .await
        .context("cannot read the platform stays of the statistics")?;
        let cancelled: Vec<PlatformRow> = sqlx::query_as(
            "SELECT c.code AS channel, 'manager' AS source, TRUE AS cancelled, \
             s.start_date AS arrival, s.end_date AS departure, s.adults, s.children, s.amount, \
             s.commission, s.booked_on, FALSE AS no_stay \
             FROM cancelled_stays s JOIN channels c ON c.id = s.channel_id \
             WHERE s.cottage_id = ? AND s.start_date <= ? AND s.end_date > ? \
             ORDER BY s.start_date, s.id",
        )
        .bind(cottage.0)
        .bind(period.to)
        .bind(period.from)
        .fetch_all(&self.pool)
        .await
        .context("cannot read the cancelled stays of the statistics")?;
        rows.extend(cancelled);
        Ok(rows)
    }
}

impl StatisticsRepository for MariaDbStatistics {
    fn stays(
        &self,
        cottage: CottageId,
        period: Period,
    ) -> BoxFuture<'_, anyhow::Result<Vec<KnownStay>>> {
        Box::pin(async move {
            let history: Vec<HistoryRow> = sqlx::query_as(
                "SELECT c.code AS channel, h.reference, h.start_date, h.end_date, h.guests, \
                 h.amount, h.commission, h.booked_on, h.cancelled \
                 FROM history_stays h JOIN channels c ON c.id = h.channel_id \
                 WHERE h.cottage_id = ? AND h.start_date <= ? AND h.end_date > ? \
                 ORDER BY h.start_date, h.id",
            )
            .bind(cottage.0)
            .bind(period.to)
            .bind(period.from)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the history stays")?;
            let bookings = self.bookings(cottage, period).await?;
            let platforms = self.platform_stays(cottage, period).await?;
            Ok(bookings
                .into_iter()
                .map(KnownStay::from)
                .chain(platforms.into_iter().map(KnownStay::from))
                .chain(history.into_iter().map(KnownStay::from))
                .collect())
        })
    }

    fn reviews(&self, period: Period) -> BoxFuture<'_, anyhow::Result<Vec<ScoredReview>>> {
        Box::pin(async move {
            let rows: Vec<ReviewRow> = sqlx::query_as(
                "SELECT source, written_on, score, scale FROM reviews \
                 WHERE status <> 'refused' AND written_on BETWEEN ? AND ?",
            )
            .bind(period.from)
            .bind(period.to)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the reviews of the statistics")?;
            rows.into_iter()
                .map(|row| {
                    Ok(ScoredReview {
                        source: ReviewSource::parse(&row.source)
                            .context("unknown review source stored")?,
                        written_on: row.written_on,
                        rating: Rating {
                            score: row.score,
                            scale: row.scale,
                        },
                    })
                })
                .collect()
        })
    }

    fn history(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<Vec<HistoryCount>>> {
        Box::pin(async move {
            let rows: Vec<CountRow> = sqlx::query_as(
                "SELECT c.code AS channel, COUNT(*) AS stays, MIN(h.start_date) AS first, \
                 MAX(h.end_date) AS last \
                 FROM history_stays h JOIN channels c ON c.id = h.channel_id \
                 WHERE h.cottage_id = ? GROUP BY c.id, c.code, c.position \
                 ORDER BY c.position, c.id",
            )
            .bind(cottage.0)
            .fetch_all(&self.pool)
            .await
            .context("cannot count the history stays")?;
            Ok(rows
                .into_iter()
                .map(|row| HistoryCount {
                    channel: row.channel,
                    stays: u64::try_from(row.stays).unwrap_or(0),
                    first: row.first,
                    last: row.last,
                })
                .collect())
        })
    }

    fn save_history<'a>(
        &'a self,
        cottage: CottageId,
        lines: &'a [HistoryLine],
    ) -> BoxFuture<'a, anyhow::Result<HistoryImport>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let count = "SELECT COUNT(*) FROM history_stays WHERE cottage_id = ?";
            let before: i64 = sqlx::query_scalar(count)
                .bind(cottage.0)
                .fetch_one(&mut *tx)
                .await
                .context("cannot count the history stays")?;
            for line in lines {
                sqlx::query(
                    "INSERT INTO history_stays (cottage_id, channel_id, line_key, reference, \
                     start_date, end_date, guests, amount, commission, booked_on, cancelled) \
                     SELECT ?, id, ?, ?, ?, ?, ?, ?, ?, ?, ? FROM channels WHERE code = ? \
                     ON DUPLICATE KEY UPDATE reference = VALUES(reference), \
                     start_date = VALUES(start_date), end_date = VALUES(end_date), \
                     guests = VALUES(guests), amount = VALUES(amount), \
                     commission = VALUES(commission), booked_on = VALUES(booked_on), \
                     cancelled = VALUES(cancelled)",
                )
                .bind(cottage.0)
                .bind(line.key())
                .bind(&line.reference)
                .bind(line.arrival)
                .bind(line.departure)
                .bind(line.guests)
                .bind(line.amount)
                .bind(line.commission)
                .bind(line.booked_on)
                .bind(line.cancelled)
                .bind(&line.channel)
                .execute(&mut *tx)
                .await
                .context("cannot save a history stay")?;
            }
            let after: i64 = sqlx::query_scalar(count)
                .bind(cottage.0)
                .fetch_one(&mut *tx)
                .await
                .context("cannot count the history stays")?;
            tx.commit().await.context("cannot commit the history")?;
            let added = u64::try_from(after - before).unwrap_or(0);
            Ok(HistoryImport {
                added,
                updated: (lines.len() as u64).saturating_sub(added),
            })
        })
    }

    fn delete_history<'a>(
        &'a self,
        cottage: CottageId,
        channel: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<u64>> {
        Box::pin(async move {
            let result = sqlx::query(
                "DELETE FROM history_stays WHERE cottage_id = ? \
                 AND channel_id = (SELECT id FROM channels WHERE code = ?)",
            )
            .bind(cottage.0)
            .bind(channel)
            .execute(&self.pool)
            .await
            .context("cannot delete the history of a channel")?;
            Ok(result.rows_affected())
        })
    }
}
