//! Platforms, exchanges with the channel manager, imported stays and history in `MariaDB`
//! (F013, ADR-0026).

use std::collections::BTreeMap;

use anyhow::Context;
use sqlx::{FromRow, MySql, MySqlPool, Transaction};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::calendar::CottageId;
use crate::application::channel_manager::{
    ChannelEvent, ChannelManagerRepository, Import, ManagerBooking, ManagerSettings, ManagerState,
    NewEvent, Platform, PlatformStay,
};
use crate::application::health::BoxFuture;
use crate::application::quote::SITE_CHANNEL;
use crate::domain::booking::date_text;
use crate::domain::calendar::{DateRange, paris_date};
use crate::domain::channel_sync::{Night, NightSpan, PlatformStatus};
use crate::domain::messaging::OutgoingMessage;
use crate::domain::page::Lang;
use crate::infrastructure::messaging::{Origin, insert_message};

type Tx<'c> = Transaction<'c, MySql>;

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

fn utc(value: Option<PrimitiveDateTime>) -> Option<OffsetDateTime> {
    value.map(PrimitiveDateTime::assume_utc)
}

/// Platforms, exchanges, imported stays and history in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbChannelManager {
    pool: MySqlPool,
}

impl MariaDbChannelManager {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    async fn begin(&self) -> anyhow::Result<Tx<'static>> {
        self.pool
            .begin()
            .await
            .context("cannot start a transaction")
    }
}

#[derive(FromRow)]
struct StateRow {
    last_attempt_at: Option<PrimitiveDateTime>,
    last_import_at: Option<PrimitiveDateTime>,
    last_sent_at: Option<PrimitiveDateTime>,
    error: Option<String>,
    failing_since: Option<PrimitiveDateTime>,
    alert_sent_at: Option<PrimitiveDateTime>,
    fallback: bool,
    other_bookings: u32,
}

#[derive(FromRow)]
struct PlatformRow {
    id: u64,
    code: String,
    name: String,
    status: String,
    linked: bool,
    price_number: u8,
    upcoming: i64,
    last_departure: Option<Date>,
}

#[derive(FromRow)]
struct RangeRow {
    start_date: Date,
    end_date: Option<Date>,
}

#[derive(FromRow)]
struct StayRow {
    platform: String,
    start_date: Date,
    end_date: Date,
    adults: Option<u8>,
    children: Option<u8>,
    amount: Option<u64>,
    commission: Option<u64>,
    booked_on: Option<Date>,
    cancelled: bool,
}

#[derive(FromRow)]
struct EventRow {
    description: String,
    email: Option<String>,
    at: PrimitiveDateTime,
}

/// A stay already stored for a platform.
#[derive(FromRow)]
struct KnownRow {
    id: u64,
    start_date: Date,
    end_date: Date,
}

fn ranges(rows: Vec<RangeRow>) -> Vec<DateRange> {
    rows.into_iter()
        .map(|row| DateRange {
            start: row.start_date,
            end: row.end_date,
        })
        .collect()
}

fn dates(start: Date, end: Date) -> String {
    format!(
        "du {} au {}",
        date_text(start, Lang::Fr),
        date_text(end, Lang::Fr)
    )
}

async fn insert_event(tx: &mut Tx<'_>, event: &NewEvent) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO channel_events (channel_id, description, author_id, at) VALUES (?, ?, ?, ?)",
    )
    .bind(event.channel)
    .bind(&event.description)
    .bind(event.author.map(|author| author.0))
    .bind(to_db(event.at))
    .execute(&mut **tx)
    .await
    .context("cannot record a platform event")?;
    Ok(())
}

async fn stay_event(
    tx: &mut Tx<'_>,
    channel: u64,
    text: String,
    now: OffsetDateTime,
) -> anyhow::Result<()> {
    let name: String = sqlx::query_scalar("SELECT name FROM channels WHERE id = ?")
        .bind(channel)
        .fetch_one(&mut **tx)
        .await
        .context("cannot read a platform")?;
    insert_event(
        tx,
        &NewEvent {
            channel: Some(channel),
            description: format!("{name} : {text}"),
            author: None,
            at: now,
        },
    )
    .await
}

/// Adds or updates a stay in force.
async fn keep_stay(
    tx: &mut Tx<'_>,
    cottage: CottageId,
    channel: u64,
    booking: &ManagerBooking,
    now: OffsetDateTime,
) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM cancelled_stays WHERE channel_id = ? AND uid = ?")
        .bind(channel)
        .bind(&booking.id)
        .execute(&mut **tx)
        .await
        .context("cannot restore a cancelled stay")?;
    // The same booking, else the iCal stay of the same dates, with what was noted about it.
    let known: Option<KnownRow> = sqlx::query_as(
        "SELECT id, start_date, end_date FROM imported_stays WHERE channel_id = ? \
         AND (uid = ? OR (source = 'ical' AND start_date = ? AND end_date = ?)) \
         ORDER BY uid = ? DESC LIMIT 1",
    )
    .bind(channel)
    .bind(&booking.id)
    .bind(booking.start)
    .bind(booking.end)
    .bind(&booking.id)
    .fetch_optional(&mut **tx)
    .await
    .context("cannot read an imported stay")?;
    let Some(known) = known else {
        sqlx::query(
            "INSERT INTO imported_stays (cottage_id, channel_id, uid, start_date, end_date, \
             first_seen_at, source, adults, children, amount, commission, booked_on) \
             VALUES (?, ?, ?, ?, ?, ?, 'manager', ?, ?, ?, ?, ?)",
        )
        .bind(cottage.0)
        .bind(channel)
        .bind(&booking.id)
        .bind(booking.start)
        .bind(booking.end)
        .bind(to_db(now))
        .bind(booking.adults)
        .bind(booking.children)
        .bind(booking.amount)
        .bind(booking.commission)
        .bind(booking.booked_on)
        .execute(&mut **tx)
        .await
        .context("cannot store an imported stay")?;
        return Ok(());
    };
    let moved = known.start_date != booking.start || known.end_date != booking.end;
    if moved {
        let text = format!(
            "séjour {} déplacé {}",
            dates(known.start_date, known.end_date),
            dates(booking.start, booking.end)
        );
        stay_event(tx, channel, text, now).await?;
    }
    // New dates may make a new conflict: the alert can be sent again.
    sqlx::query(
        "UPDATE imported_stays SET uid = ?, source = 'manager', start_date = ?, end_date = ?, \
         adults = ?, children = ?, amount = ?, commission = ?, booked_on = ?, \
         conflict_alert_sent_at = IF(?, NULL, conflict_alert_sent_at) WHERE id = ?",
    )
    .bind(&booking.id)
    .bind(booking.start)
    .bind(booking.end)
    .bind(booking.adults)
    .bind(booking.children)
    .bind(booking.amount)
    .bind(booking.commission)
    .bind(booking.booked_on)
    .bind(moved)
    .bind(known.id)
    .execute(&mut **tx)
    .await
    .context("cannot update an imported stay")?;
    Ok(())
}

/// Frees the nights of the stay `uid` and keeps it among the cancelled ones.
async fn free_stay(tx: &mut Tx<'_>, uid: &str, now: OffsetDateTime) -> anyhow::Result<()> {
    let stay: Option<(u64, u64, Date, Date)> = sqlx::query_as(
        "SELECT id, channel_id, start_date, end_date FROM imported_stays \
         WHERE uid = ? AND source = 'manager'",
    )
    .bind(uid)
    .fetch_optional(&mut **tx)
    .await
    .context("cannot read a cancelled stay")?;
    let Some((id, channel, start, end)) = stay else {
        return Ok(());
    };
    sqlx::query(
        "INSERT IGNORE INTO cancelled_stays (cottage_id, channel_id, uid, start_date, end_date, \
         adults, children, amount, commission, booked_on, cancelled_at) \
         SELECT cottage_id, channel_id, uid, start_date, end_date, adults, children, amount, \
         commission, booked_on, ? FROM imported_stays WHERE id = ?",
    )
    .bind(to_db(now))
    .bind(id)
    .execute(&mut **tx)
    .await
    .context("cannot keep a cancelled stay")?;
    sqlx::query("DELETE FROM imported_stays WHERE id = ?")
        .bind(id)
        .execute(&mut **tx)
        .await
        .context("cannot free a cancelled stay")?;
    stay_event(
        tx,
        channel,
        format!("séjour {} annulé", dates(start, end)),
        now,
    )
    .await
}

/// Keeps a stay cancelled before the site knew it.
async fn keep_cancelled(
    tx: &mut Tx<'_>,
    cottage: CottageId,
    channel: u64,
    booking: &ManagerBooking,
    now: OffsetDateTime,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT IGNORE INTO cancelled_stays (cottage_id, channel_id, uid, start_date, end_date, \
         adults, children, amount, commission, booked_on, cancelled_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(cottage.0)
    .bind(channel)
    .bind(&booking.id)
    .bind(booking.start)
    .bind(booking.end)
    .bind(booking.adults)
    .bind(booking.children)
    .bind(booking.amount)
    .bind(booking.commission)
    .bind(booking.booked_on)
    .bind(to_db(now))
    .execute(&mut **tx)
    .await
    .context("cannot store a cancelled stay")?;
    Ok(())
}

impl ChannelManagerRepository for MariaDbChannelManager {
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<ManagerSettings>> {
        Box::pin(async move {
            let (import_minutes, alert_after_minutes): (u16, u16) = sqlx::query_as(
                "SELECT import_minutes, alert_after_minutes FROM channel_manager WHERE id = 1",
            )
            .fetch_one(&self.pool)
            .await
            .context("cannot read the channel manager settings")?;
            Ok(ManagerSettings {
                import_minutes,
                alert_after_minutes,
            })
        })
    }

    fn save_settings(&self, settings: ManagerSettings) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE channel_manager SET import_minutes = ?, alert_after_minutes = ? \
                 WHERE id = 1",
            )
            .bind(settings.import_minutes)
            .bind(settings.alert_after_minutes)
            .execute(&self.pool)
            .await
            .context("cannot save the channel manager settings")?;
            Ok(())
        })
    }

    fn state(&self) -> BoxFuture<'_, anyhow::Result<ManagerState>> {
        Box::pin(async move {
            let row: StateRow = sqlx::query_as(
                "SELECT last_attempt_at, last_import_at, last_sent_at, error, failing_since, \
                 alert_sent_at, fallback, other_bookings FROM channel_manager WHERE id = 1",
            )
            .fetch_one(&self.pool)
            .await
            .context("cannot read the channel manager state")?;
            Ok(ManagerState {
                last_attempt_at: utc(row.last_attempt_at),
                last_import_at: utc(row.last_import_at),
                last_sent_at: utc(row.last_sent_at),
                error: row.error,
                failing_since: utc(row.failing_since),
                alert_sent_at: utc(row.alert_sent_at),
                fallback: row.fallback,
                other_bookings: row.other_bookings,
            })
        })
    }

    fn set_mode<'a>(&'a self, code: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            let changed = sqlx::query(
                "UPDATE channel_manager SET mode = ?, error = NULL, failing_since = NULL, \
                 alert_sent_at = NULL, last_import_at = NULL, fallback = TRUE \
                 WHERE id = 1 AND mode <> ?",
            )
            .bind(code)
            .bind(code)
            .execute(&mut *tx)
            .await
            .context("cannot record the channel manager mode")?;
            if changed.rows_affected() > 0 {
                sqlx::query("DELETE FROM channel_manager_nights")
                    .execute(&mut *tx)
                    .await
                    .context("cannot forget the sent nights")?;
            }
            tx.commit().await.context("cannot commit the mode")?;
            Ok(())
        })
    }

    fn fall_back(&self) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("UPDATE channel_manager SET fallback = TRUE WHERE id = 1 AND NOT fallback")
                .execute(&self.pool)
                .await
                .context("cannot go back to iCal")?;
            Ok(())
        })
    }

    fn platforms(&self, today: Date) -> BoxFuture<'_, anyhow::Result<Vec<Platform>>> {
        Box::pin(async move {
            let rows: Vec<PlatformRow> = sqlx::query_as(
                "SELECT c.id, c.code, c.name, c.status, c.linked, c.price_number, \
                 COUNT(s.id) AS upcoming, MAX(s.end_date) AS last_departure \
                 FROM channels c LEFT JOIN imported_stays s \
                 ON s.channel_id = c.id AND s.end_date > ? \
                 WHERE c.code <> ? GROUP BY c.id, c.code, c.name, c.status, c.linked, \
                 c.price_number, c.position ORDER BY c.position, c.id",
            )
            .bind(today)
            .bind(SITE_CHANNEL)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the platforms")?;
            rows.into_iter()
                .map(|row| {
                    Ok(Platform {
                        id: row.id,
                        code: row.code,
                        name: row.name,
                        status: PlatformStatus::parse(&row.status)
                            .context("unknown platform status stored")?,
                        linked: row.linked,
                        price_number: row.price_number,
                        upcoming: u32::try_from(row.upcoming).unwrap_or(u32::MAX),
                        last_departure: row.last_departure,
                    })
                })
                .collect()
        })
    }

    fn link<'a>(
        &'a self,
        platform: u64,
        price_number: u8,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            sqlx::query("UPDATE channels SET linked = TRUE, price_number = ? WHERE id = ?")
                .bind(price_number)
                .bind(platform)
                .execute(&mut *tx)
                .await
                .context("cannot link a platform")?;
            insert_event(&mut tx, event).await?;
            tx.commit().await.context("cannot commit the link")?;
            Ok(())
        })
    }

    fn unlink<'a>(
        &'a self,
        platform: u64,
        today: Date,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            sqlx::query("UPDATE channels SET linked = FALSE WHERE id = ?")
                .bind(platform)
                .execute(&mut *tx)
                .await
                .context("cannot unlink a platform")?;
            sqlx::query(
                "UPDATE imported_stays SET source = 'ical' WHERE channel_id = ? AND end_date > ?",
            )
            .bind(platform)
            .bind(today)
            .execute(&mut *tx)
            .await
            .context("cannot give the stays back to iCal")?;
            insert_event(&mut tx, event).await?;
            tx.commit().await.context("cannot commit the end of link")?;
            Ok(())
        })
    }

    fn set_status<'a>(
        &'a self,
        platform: u64,
        status: PlatformStatus,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            sqlx::query("UPDATE channels SET status = ? WHERE id = ?")
                .bind(status.as_str())
                .bind(platform)
                .execute(&mut *tx)
                .await
                .context("cannot change the status of a platform")?;
            insert_event(&mut tx, event).await?;
            tx.commit().await.context("cannot commit the status")?;
            Ok(())
        })
    }

    fn taken<'a>(
        &'a self,
        cottage: CottageId,
        from: Date,
        except: &'a [u64],
    ) -> BoxFuture<'a, anyhow::Result<Vec<DateRange>>> {
        Box::pin(async move {
            let mut taken: Vec<RangeRow> = sqlx::query_as(
                "SELECT arrival AS start_date, departure AS end_date FROM bookings \
                 WHERE cottage_id = ? AND status NOT IN ('annulee', 'paiement_abandonne') \
                 AND departure > ? \
                 UNION ALL SELECT start_date, end_date FROM blocked_periods \
                 WHERE cottage_id = ? AND (end_date IS NULL OR end_date > ?)",
            )
            .bind(cottage.0)
            .bind(from)
            .bind(cottage.0)
            .bind(from)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the nights taken on the site")?;
            let stays: Vec<(u64, Date, Date)> = sqlx::query_as(
                "SELECT channel_id, start_date, end_date FROM imported_stays \
                 WHERE cottage_id = ? AND end_date > ?",
            )
            .bind(cottage.0)
            .bind(from)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the nights taken on the platforms")?;
            taken.extend(
                stays
                    .into_iter()
                    .filter(|(channel, _, _)| !except.contains(channel))
                    .map(|(_, start_date, end)| RangeRow {
                        start_date,
                        end_date: Some(end),
                    }),
            );
            Ok(ranges(taken))
        })
    }

    fn ical_stays(
        &self,
        platform: u64,
        today: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<DateRange>>> {
        Box::pin(async move {
            let rows: Vec<RangeRow> = sqlx::query_as(
                "SELECT start_date, end_date FROM imported_stays \
                 WHERE channel_id = ? AND source = 'ical' AND end_date > ? ORDER BY start_date",
            )
            .bind(platform)
            .bind(today)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the iCal stays of a platform")?;
            Ok(ranges(rows))
        })
    }

    fn imported_ids(&self, today: Date) -> BoxFuture<'_, anyhow::Result<Vec<String>>> {
        Box::pin(async move {
            sqlx::query_scalar(
                "SELECT uid FROM imported_stays WHERE source = 'manager' AND end_date > ?",
            )
            .bind(today)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the ids of the imported stays")
        })
    }

    fn store<'a>(
        &'a self,
        cottage: CottageId,
        import: &'a Import,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            for (_, booking) in &import.cancelled {
                free_stay(&mut tx, &booking.id, now).await?;
            }
            for uid in &import.gone {
                free_stay(&mut tx, uid, now).await?;
            }
            for (channel, booking) in &import.kept {
                keep_stay(&mut tx, cottage, *channel, booking, now).await?;
            }
            for (channel, booking) in &import.cancelled {
                keep_cancelled(&mut tx, cottage, *channel, booking, now).await?;
            }
            for channel in &import.linked {
                // Copies of the site's own closures, or stays confirmed unknown to the service.
                sqlx::query(
                    "DELETE FROM imported_stays \
                     WHERE channel_id = ? AND source = 'ical' AND end_date > ?",
                )
                .bind(channel)
                .bind(paris_date(now))
                .execute(&mut *tx)
                .await
                .context("cannot drop the iCal stays of a linked platform")?;
            }
            sqlx::query(
                "UPDATE channel_manager SET last_import_at = ?, other_bookings = ? WHERE id = 1",
            )
            .bind(to_db(now))
            .bind(import.other_bookings)
            .execute(&mut *tx)
            .await
            .context("cannot record the import")?;
            tx.commit().await.context("cannot commit the import")?;
            Ok(())
        })
    }

    fn sent(&self) -> BoxFuture<'_, anyhow::Result<BTreeMap<Date, Night>>> {
        Box::pin(async move {
            let rows: Vec<(Date, String)> =
                sqlx::query_as("SELECT night, CAST(state AS CHAR) FROM channel_manager_nights")
                    .fetch_all(&self.pool)
                    .await
                    .context("cannot read the sent nights")?;
            rows.into_iter()
                .map(|(night, state)| {
                    let state = serde_json::from_str(&state).context("invalid night stored")?;
                    Ok((night, state))
                })
                .collect()
        })
    }

    fn save_sent<'a>(
        &'a self,
        spans: &'a [NightSpan],
        today: Date,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            for span in spans {
                let state = serde_json::to_string(&span.night)?;
                let mut night = span.first;
                while night <= span.last {
                    sqlx::query(
                        "INSERT INTO channel_manager_nights (night, state) VALUES (?, ?) \
                         ON DUPLICATE KEY UPDATE state = VALUES(state)",
                    )
                    .bind(night)
                    .bind(&state)
                    .execute(&mut *tx)
                    .await
                    .context("cannot store a sent night")?;
                    match night.next_day() {
                        Some(next) => night = next,
                        None => break,
                    }
                }
            }
            sqlx::query("DELETE FROM channel_manager_nights WHERE night < ?")
                .bind(today)
                .execute(&mut *tx)
                .await
                .context("cannot forget the past nights")?;
            sqlx::query("UPDATE channel_manager SET last_sent_at = ? WHERE id = 1")
                .bind(to_db(now))
                .execute(&mut *tx)
                .await
                .context("cannot record the sending")?;
            tx.commit().await.context("cannot commit the sent nights")?;
            Ok(())
        })
    }

    fn forget_sent(&self) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("DELETE FROM channel_manager_nights")
                .execute(&self.pool)
                .await
                .context("cannot forget the sent nights")?;
            Ok(())
        })
    }

    fn record_success<'a>(
        &'a self,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            sqlx::query(
                "UPDATE channel_manager SET last_attempt_at = ?, error = NULL, \
                 failing_since = NULL, alert_sent_at = NULL, fallback = FALSE WHERE id = 1",
            )
            .bind(to_db(now))
            .execute(&mut *tx)
            .await
            .context("cannot record the exchange")?;
            if !messages.is_empty() {
                insert_event(&mut tx, &general("Échanges rétablis".to_owned(), now)).await?;
            }
            for message in messages {
                insert_message(&mut *tx, message, now, Origin::Site).await?;
            }
            tx.commit().await.context("cannot commit the exchange")?;
            Ok(())
        })
    }

    fn record_failure<'a>(
        &'a self,
        error: &'a str,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let error: String = error.chars().take(300).collect();
            sqlx::query(
                "UPDATE channel_manager SET last_attempt_at = ?, error = ?, \
                 failing_since = COALESCE(failing_since, ?) WHERE id = 1",
            )
            .bind(to_db(now))
            .bind(error)
            .bind(to_db(now))
            .execute(&self.pool)
            .await
            .context("cannot record the failure of the channel manager")?;
            Ok(())
        })
    }

    fn mark_alert<'a>(
        &'a self,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self.begin().await?;
            sqlx::query(
                "UPDATE channel_manager SET alert_sent_at = ?, fallback = TRUE WHERE id = 1",
            )
            .bind(to_db(now))
            .execute(&mut *tx)
            .await
            .context("cannot record the alert")?;
            let text = "Échanges interrompus : propriétaires alertés, retour à iCal".to_owned();
            insert_event(&mut tx, &general(text, now)).await?;
            for message in messages {
                insert_message(&mut *tx, message, now, Origin::Site).await?;
            }
            tx.commit().await.context("cannot commit the alert")?;
            Ok(())
        })
    }

    fn stays(&self, from: Date) -> BoxFuture<'_, anyhow::Result<Vec<PlatformStay>>> {
        Box::pin(async move {
            let rows: Vec<StayRow> = sqlx::query_as(
                "SELECT c.name AS platform, s.start_date, s.end_date, s.adults, s.children, \
                 s.amount, s.commission, s.booked_on, FALSE AS cancelled \
                 FROM imported_stays s JOIN channels c ON c.id = s.channel_id \
                 WHERE s.end_date > ? \
                 UNION ALL SELECT c.name, s.start_date, s.end_date, s.adults, s.children, \
                 s.amount, s.commission, s.booked_on, TRUE \
                 FROM cancelled_stays s JOIN channels c ON c.id = s.channel_id \
                 WHERE s.end_date > ? ORDER BY start_date, cancelled, platform",
            )
            .bind(from)
            .bind(from)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the stays of the platforms")?;
            Ok(rows
                .into_iter()
                .map(|row| PlatformStay {
                    platform: row.platform,
                    start: row.start_date,
                    end: row.end_date,
                    adults: row.adults,
                    children: row.children,
                    amount: row.amount,
                    commission: row.commission,
                    booked_on: row.booked_on,
                    cancelled: row.cancelled,
                })
                .collect())
        })
    }

    fn events(&self, limit: u32) -> BoxFuture<'_, anyhow::Result<Vec<ChannelEvent>>> {
        Box::pin(async move {
            let rows: Vec<EventRow> = sqlx::query_as(
                "SELECT e.description, u.email, e.at FROM channel_events e \
                 LEFT JOIN users u ON u.id = e.author_id ORDER BY e.at DESC, e.id DESC LIMIT ?",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the history of the platforms")?;
            Ok(rows
                .into_iter()
                .map(|row| ChannelEvent {
                    description: row.description,
                    author_email: row.email,
                    at: row.at.assume_utc(),
                })
                .collect())
        })
    }
}

/// An event about the service itself.
fn general(description: String, at: OffsetDateTime) -> NewEvent {
    NewEvent {
        channel: None,
        description,
        author: None,
        at,
    }
}
