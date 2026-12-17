//! iCal adapters (F014, ADR-0022): feeds, imported stays and settings in `MariaDB`, and the
//! download of the platforms' feeds with `reqwest`.

use std::sync::Arc;
use std::time::Duration as StdDuration;

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::calendar::CottageId;
use crate::application::health::BoxFuture;
use crate::application::ical::{Feed, FeedFetcher, IcalRepository, IcalSettings, ImportedStay};
use crate::domain::calendar::{DateRange, paris_date};
use crate::domain::channel_sync::PlatformStatus;
use crate::domain::ical::{ExportEvent, FeedError, FeedEvent, MAX_FEED_BYTES};
use crate::domain::messaging::OutgoingMessage;
use crate::infrastructure::messaging::{Origin, insert_message};

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

/// Feeds, imported stays and settings in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbIcal {
    pool: MySqlPool,
}

impl MariaDbIcal {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct FeedRow {
    channel_id: u64,
    code: String,
    name: String,
    status: String,
    linked: bool,
    fallback: bool,
    import_url: Option<String>,
    export_token: Option<String>,
    last_attempt_at: Option<PrimitiveDateTime>,
    last_success_at: Option<PrimitiveDateTime>,
    last_error: Option<String>,
    stays_read: Option<u32>,
    failing_since: Option<PrimitiveDateTime>,
    failure_alert_sent_at: Option<PrimitiveDateTime>,
}

impl From<FeedRow> for Feed {
    fn from(row: FeedRow) -> Self {
        Self {
            channel_id: row.channel_id,
            code: row.code,
            name: row.name,
            status: PlatformStatus::parse(&row.status).unwrap_or(PlatformStatus::Active),
            linked: row.linked,
            fallback: row.fallback,
            import_url: row.import_url,
            export_token: row.export_token,
            last_attempt_at: row.last_attempt_at.map(PrimitiveDateTime::assume_utc),
            last_success_at: row.last_success_at.map(PrimitiveDateTime::assume_utc),
            last_error: row.last_error.as_deref().and_then(FeedError::parse),
            stays_read: row.stays_read.unwrap_or(0),
            failing_since: row.failing_since.map(PrimitiveDateTime::assume_utc),
            failure_alert_sent_at: row.failure_alert_sent_at.map(PrimitiveDateTime::assume_utc),
        }
    }
}

#[derive(FromRow)]
struct StayRow {
    id: u64,
    channel_id: u64,
    platform: String,
    start_date: Date,
    end_date: Date,
    certain: bool,
    first_seen_at: PrimitiveDateTime,
    conflict_alert_sent_at: Option<PrimitiveDateTime>,
}

#[derive(FromRow)]
struct RangeRow {
    start_date: Date,
    end_date: Date,
}

#[derive(FromRow)]
struct ExportRow {
    uid: String,
    start_date: Date,
    end_date: Date,
}

impl IcalRepository for MariaDbIcal {
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<IcalSettings>> {
        Box::pin(async move {
            let (poll_minutes, alert_after_minutes): (u16, u16) = sqlx::query_as(
                "SELECT poll_minutes, alert_after_minutes FROM ical_settings WHERE id = 1",
            )
            .fetch_one(&self.pool)
            .await
            .context("cannot read the iCal settings")?;
            Ok(IcalSettings {
                poll_minutes,
                alert_after_minutes,
            })
        })
    }

    fn save_settings(&self, settings: IcalSettings) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE ical_settings SET poll_minutes = ?, alert_after_minutes = ? WHERE id = 1",
            )
            .bind(settings.poll_minutes)
            .bind(settings.alert_after_minutes)
            .execute(&self.pool)
            .await
            .context("cannot save the iCal settings")?;
            Ok(())
        })
    }

    fn feeds(&self) -> BoxFuture<'_, anyhow::Result<Vec<Feed>>> {
        Box::pin(async move {
            let rows: Vec<FeedRow> = sqlx::query_as(
                "SELECT c.id AS channel_id, c.code, c.name, c.status, c.linked, \
                 (SELECT fallback FROM channel_manager) AS fallback, f.import_url, \
                 f.export_token, \
                 f.last_attempt_at, f.last_success_at, f.last_error, f.stays_read, \
                 f.failing_since, f.failure_alert_sent_at \
                 FROM channels c LEFT JOIN ical_feeds f ON f.channel_id = c.id \
                 WHERE c.code <> 'direct' ORDER BY c.position, c.id",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the iCal feeds")?;
            Ok(rows.into_iter().map(Feed::from).collect())
        })
    }

    fn create_feed<'a>(
        &'a self,
        channel_id: u64,
        token: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("INSERT IGNORE INTO ical_feeds (channel_id, export_token) VALUES (?, ?)")
                .bind(channel_id)
                .bind(token)
                .execute(&self.pool)
                .await
                .context("cannot create the iCal feed")?;
            Ok(())
        })
    }

    fn set_import_url<'a>(
        &'a self,
        channel_id: u64,
        url: Option<&'a str>,
        today: Date,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            // A new address starts afresh: no failure, read at the next round.
            sqlx::query(
                "UPDATE ical_feeds SET import_url = ?, last_attempt_at = NULL, last_error = NULL, \
                 failing_since = NULL, failure_alert_sent_at = NULL WHERE channel_id = ?",
            )
            .bind(url)
            .bind(channel_id)
            .execute(&self.pool)
            .await
            .context("cannot save the iCal address")?;
            if url.is_none() {
                // The ended stays are kept for the tourist tax (F011, ADR-0025).
                sqlx::query(
                    "DELETE FROM imported_stays \
                     WHERE channel_id = ? AND end_date > ? AND source = 'ical'",
                )
                .bind(channel_id)
                .bind(today)
                .execute(&self.pool)
                .await
                .context("cannot remove the imported stays")?;
            }
            Ok(())
        })
    }

    fn set_token<'a>(
        &'a self,
        channel_id: u64,
        token: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("UPDATE ical_feeds SET export_token = ? WHERE channel_id = ?")
                .bind(token)
                .bind(channel_id)
                .execute(&self.pool)
                .await
                .context("cannot change the export link")?;
            Ok(())
        })
    }

    fn feed_by_token<'a>(&'a self, token: &'a str) -> BoxFuture<'a, anyhow::Result<Option<Feed>>> {
        Box::pin(async move {
            let row: Option<FeedRow> = sqlx::query_as(
                "SELECT c.id AS channel_id, c.code, c.name, c.status, c.linked, \
                 (SELECT fallback FROM channel_manager) AS fallback, f.import_url, \
                 f.export_token, \
                 f.last_attempt_at, f.last_success_at, f.last_error, f.stays_read, \
                 f.failing_since, f.failure_alert_sent_at \
                 FROM ical_feeds f JOIN channels c ON c.id = f.channel_id \
                 WHERE f.export_token = ?",
            )
            .bind(token)
            .fetch_optional(&self.pool)
            .await
            .context("cannot read the iCal feed")?;
            Ok(row.map(Feed::from))
        })
    }

    fn replace_stays<'a>(
        &'a self,
        cottage: CottageId,
        channel_id: u64,
        events: &'a [FeedEvent],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let known: Vec<String> = sqlx::query_scalar(
                "SELECT uid FROM imported_stays WHERE channel_id = ? AND source = 'ical'",
            )
            .bind(channel_id)
            .fetch_all(&mut *tx)
            .await
            .context("cannot read the imported stays")?;
            let managed: Vec<RangeRow> = sqlx::query_as(
                "SELECT start_date, end_date FROM imported_stays \
                 WHERE channel_id = ? AND source = 'manager'",
            )
            .bind(channel_id)
            .fetch_all(&mut *tx)
            .await
            .context("cannot read the stays of the channel manager")?;
            for uid in known
                .iter()
                .filter(|uid| !events.iter().any(|event| &event.uid == *uid))
            {
                // The ended stays are kept for the tourist tax (F011, ADR-0025).
                sqlx::query(
                    "DELETE FROM imported_stays WHERE channel_id = ? AND uid = ? \
                     AND end_date > ?",
                )
                .bind(channel_id)
                .bind(uid)
                .bind(paris_date(now))
                .execute(&mut *tx)
                .await
                .context("cannot remove an imported stay")?;
            }
            for event in events.iter().filter(|event| {
                !managed
                    .iter()
                    .any(|stay| stay.start_date == event.start && stay.end_date == event.end)
            }) {
                // New dates may make a new conflict: the alert can be sent again.
                sqlx::query(
                    "INSERT INTO imported_stays \
                     (cottage_id, channel_id, uid, start_date, end_date, first_seen_at) \
                     VALUES (?, ?, ?, ?, ?, ?) \
                     ON DUPLICATE KEY UPDATE \
                     conflict_alert_sent_at = IF(start_date = VALUES(start_date) \
                     AND end_date = VALUES(end_date), conflict_alert_sent_at, NULL), \
                     start_date = VALUES(start_date), end_date = VALUES(end_date)",
                )
                .bind(cottage.0)
                .bind(channel_id)
                .bind(&event.uid)
                .bind(event.start)
                .bind(event.end)
                .bind(to_db(now))
                .execute(&mut *tx)
                .await
                .context("cannot store an imported stay")?;
            }
            sqlx::query(
                "UPDATE ical_feeds SET last_attempt_at = ?, last_success_at = ?, \
                 last_error = NULL, stays_read = ?, failing_since = NULL, \
                 failure_alert_sent_at = NULL WHERE channel_id = ?",
            )
            .bind(to_db(now))
            .bind(to_db(now))
            .bind(u32::try_from(events.len()).unwrap_or(u32::MAX))
            .bind(channel_id)
            .execute(&mut *tx)
            .await
            .context("cannot record the iCal read")?;
            tx.commit().await.context("cannot commit the iCal read")?;
            Ok(())
        })
    }

    fn record_failure(
        &self,
        channel_id: u64,
        error: FeedError,
        now: OffsetDateTime,
    ) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE ical_feeds SET last_attempt_at = ?, last_error = ?, \
                 failing_since = COALESCE(failing_since, ?) WHERE channel_id = ?",
            )
            .bind(to_db(now))
            .bind(error.as_str())
            .bind(to_db(now))
            .bind(channel_id)
            .execute(&self.pool)
            .await
            .context("cannot record the iCal failure")?;
            Ok(())
        })
    }

    fn mark_failure_alert<'a>(
        &'a self,
        channel_id: u64,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE ical_feeds SET failure_alert_sent_at = ? \
                 WHERE channel_id = ? AND failure_alert_sent_at IS NULL",
            )
            .bind(to_db(now))
            .bind(channel_id)
            .execute(&mut *tx)
            .await
            .context("cannot record the iCal alert")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            for message in messages {
                insert_message(&mut *tx, message, now, Origin::Site).await?;
            }
            tx.commit().await.context("cannot commit the iCal alert")?;
            Ok(true)
        })
    }

    fn stays(
        &self,
        cottage: CottageId,
        from: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<ImportedStay>>> {
        Box::pin(async move {
            let rows: Vec<StayRow> = sqlx::query_as(
                "SELECT s.id, s.channel_id, c.name AS platform, s.start_date, s.end_date, \
                 s.source = 'manager' AS certain, s.first_seen_at, s.conflict_alert_sent_at \
                 FROM imported_stays s JOIN channels c ON c.id = s.channel_id \
                 WHERE s.cottage_id = ? AND s.end_date > ? ORDER BY s.start_date, s.id",
            )
            .bind(cottage.0)
            .bind(from)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the imported stays")?;
            Ok(rows
                .into_iter()
                .map(|row| ImportedStay {
                    id: row.id,
                    channel_id: row.channel_id,
                    platform: row.platform,
                    start: row.start_date,
                    end: row.end_date,
                    certain: row.certain,
                    first_seen_at: row.first_seen_at.assume_utc(),
                    conflict_alert_sent_at: row
                        .conflict_alert_sent_at
                        .map(PrimitiveDateTime::assume_utc),
                })
                .collect())
        })
    }

    fn overlapping<'a>(
        &'a self,
        cottage: CottageId,
        stay: &'a ImportedStay,
        until: Date,
    ) -> BoxFuture<'a, anyhow::Result<Vec<DateRange>>> {
        Box::pin(async move {
            let rows: Vec<RangeRow> = sqlx::query_as(
                "SELECT arrival AS start_date, departure AS end_date FROM bookings \
                 WHERE cottage_id = ? AND status NOT IN ('annulee', \
                 'paiement_abandonne') AND arrival < ? AND departure > ? \
                 UNION ALL SELECT start_date, COALESCE(end_date, ?) FROM blocked_periods \
                 WHERE cottage_id = ? AND start_date < ? AND (end_date IS NULL OR end_date > ?) \
                 AND NOT (? AND start_date = ? AND end_date <=> ?) \
                 UNION ALL SELECT start_date, end_date FROM imported_stays \
                 WHERE cottage_id = ? AND channel_id <> ? AND start_date < ? AND end_date > ? \
                 AND NOT (? AND source = 'ical' AND start_date = ? AND end_date = ?)",
            )
            .bind(cottage.0)
            .bind(stay.end)
            .bind(stay.start)
            .bind(until)
            .bind(cottage.0)
            .bind(stay.end)
            .bind(stay.start)
            .bind(stay.certain)
            .bind(stay.start)
            .bind(stay.end)
            .bind(cottage.0)
            .bind(stay.channel_id)
            .bind(stay.end)
            .bind(stay.start)
            .bind(stay.certain)
            .bind(stay.start)
            .bind(stay.end)
            .fetch_all(&self.pool)
            .await
            .context("cannot read what overlaps an imported stay")?;
            Ok(rows
                .into_iter()
                .map(|row| DateRange {
                    start: row.start_date,
                    end: Some(row.end_date),
                })
                .collect())
        })
    }

    fn mark_conflict_alert<'a>(
        &'a self,
        stay_id: u64,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE imported_stays SET conflict_alert_sent_at = ? \
                 WHERE id = ? AND conflict_alert_sent_at IS NULL",
            )
            .bind(to_db(now))
            .bind(stay_id)
            .execute(&mut *tx)
            .await
            .context("cannot record the conflict alert")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            for message in messages {
                insert_message(&mut *tx, message, now, Origin::Site).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the conflict alert")?;
            Ok(true)
        })
    }

    fn export_events(
        &self,
        cottage: CottageId,
        channel_id: u64,
        from: Date,
        until: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<ExportEvent>>> {
        Box::pin(async move {
            let rows: Vec<ExportRow> = sqlx::query_as(
                "SELECT CONCAT('booking-', id, '@la-petite-grange') AS uid, \
                 arrival AS start_date, departure AS end_date FROM bookings \
                 WHERE cottage_id = ? AND status NOT IN ('annulee', \
                 'paiement_abandonne') AND departure > ? \
                 UNION ALL SELECT CONCAT('period-', id, '@la-petite-grange'), start_date, \
                 COALESCE(end_date, ?) FROM blocked_periods \
                 WHERE cottage_id = ? AND (end_date IS NULL OR end_date > ?) AND start_date < ? \
                 UNION ALL SELECT CONCAT('stay-', id, '@la-petite-grange'), start_date, end_date \
                 FROM imported_stays WHERE cottage_id = ? AND channel_id <> ? AND end_date > ? \
                 ORDER BY start_date",
            )
            .bind(cottage.0)
            .bind(from)
            .bind(until)
            .bind(cottage.0)
            .bind(from)
            .bind(until)
            .bind(cottage.0)
            .bind(channel_id)
            .bind(from)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the nights to export")?;
            Ok(rows
                .into_iter()
                .map(|row| ExportEvent {
                    uid: row.uid,
                    start: row.start_date,
                    end: row.end_date,
                })
                .collect())
        })
    }
}

/// Downloads the platforms' feeds over HTTPS (rustls with the web roots, as ADR-0019).
#[derive(Debug, Clone)]
pub struct HttpFeeds {
    client: reqwest::Client,
}

impl HttpFeeds {
    /// # Errors
    ///
    /// The HTTP client cannot be built.
    pub fn new() -> anyhow::Result<Self> {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .context("cannot set up TLS")?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .user_agent("gite-api-ical")
            .build()
            .context("cannot build the HTTP client")?;
        Ok(Self { client })
    }
}

impl FeedFetcher for HttpFeeds {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        timeout: StdDuration,
    ) -> BoxFuture<'a, Result<Vec<u8>, FeedError>> {
        Box::pin(async move {
            let read = async {
                let mut response = self.client.get(url).send().await.map_err(|error| {
                    if error.is_timeout() {
                        FeedError::Timeout
                    } else {
                        FeedError::Unreachable
                    }
                })?;
                if !response.status().is_success() {
                    return Err(FeedError::Refused);
                }
                let mut bytes = Vec::new();
                while let Some(chunk) =
                    response.chunk().await.map_err(|_| FeedError::Unreachable)?
                {
                    bytes.extend_from_slice(&chunk);
                    if bytes.len() > MAX_FEED_BYTES {
                        return Err(FeedError::TooLarge);
                    }
                }
                Ok(bytes)
            };
            tokio::time::timeout(timeout, read)
                .await
                .unwrap_or(Err(FeedError::Timeout))
        })
    }
}
