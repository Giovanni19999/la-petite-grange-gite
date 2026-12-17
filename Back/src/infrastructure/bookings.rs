//! Bookings in `MariaDB` (F007, ADR-0020): bookings, their payments, history and messages,
//! the nights they occupy, booking attempts, payment instructions, rental terms pages and
//! message templates.

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::bookings::{
    Booking, BookingAttempts, BookingEvent, BookingFilter, BookingRepository, Cancellation,
    Compose, CreateOutcome, Document, NewBooking, NewEvent, NewPayment, Payment, PaymentInfo,
    PaymentInfoRepository, TermsPage, TermsPages,
};
use crate::application::calendar::{CottageId, Stay, StayCalendar};
use crate::application::health::BoxFuture;
use crate::application::messaging::QueuedMessage;
use crate::domain::booking::{BookingStatus, CancelledBy, Guest, PaymentMode, reference};
use crate::domain::calendar::DateRange;
use crate::domain::page::{Lang, Localized};
use crate::domain::payment::TransferStep;
use crate::infrastructure::messaging::{Origin, booking_messages, insert_message};

pub(crate) fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

fn lang_code(lang: Lang) -> &'static str {
    match lang {
        Lang::Fr => "fr",
        Lang::En => "en",
    }
}

fn parse_lang(code: &str) -> anyhow::Result<Lang> {
    match code {
        "fr" => Ok(Lang::Fr),
        "en" => Ok(Lang::En),
        other => anyhow::bail!("unknown language stored: {other}"),
    }
}

/// Reads whole bookings ([`BookingRow`]); the argument is the rest of the query.
macro_rules! booking_query {
    ($rest:literal) => {
        concat!(
            "SELECT id, reference, token, status, payment_mode, lang, arrival, departure, \
             adults, children, first_name, last_name, email, phone, street, postcode, town, \
             country, arrival_time, message, conditions, tourist_tax, paid_total, created_at, \
             cancelled_at, cancel_reason, deposit_alert_sent_at, balance_due, \
             balance_reminded_on, balance_late_alert_sent_at, cancelled_by, refund_due, \
             refunded_total, hold_until, transfer_due, transfer_reminded_at, \
             transfer_alert_sent_at FROM bookings ",
            $rest
        )
    };
}
pub(crate) use booking_query;

/// Bookings and what belongs to them in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbBookings {
    pub(crate) pool: MySqlPool,
}

impl MariaDbBookings {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
pub(crate) struct BookingRow {
    id: u64,
    reference: String,
    token: String,
    status: String,
    payment_mode: String,
    lang: String,
    arrival: Date,
    departure: Date,
    adults: u8,
    children: u8,
    first_name: String,
    last_name: String,
    email: String,
    phone: String,
    street: String,
    postcode: String,
    town: String,
    country: String,
    arrival_time: u16,
    message: String,
    conditions: String,
    tourist_tax: u64,
    paid_total: u64,
    created_at: PrimitiveDateTime,
    cancelled_at: Option<PrimitiveDateTime>,
    cancel_reason: Option<String>,
    deposit_alert_sent_at: Option<PrimitiveDateTime>,
    balance_due: Option<Date>,
    balance_reminded_on: Option<Date>,
    balance_late_alert_sent_at: Option<PrimitiveDateTime>,
    cancelled_by: Option<String>,
    refund_due: Option<u64>,
    refunded_total: u64,
    hold_until: Option<PrimitiveDateTime>,
    transfer_due: Option<Date>,
    transfer_reminded_at: Option<PrimitiveDateTime>,
    transfer_alert_sent_at: Option<PrimitiveDateTime>,
}

impl TryFrom<BookingRow> for Booking {
    type Error = anyhow::Error;

    fn try_from(row: BookingRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: row.id,
            reference: row.reference,
            token: row.token,
            status: BookingStatus::parse(&row.status).context("unknown booking status stored")?,
            payment_mode: PaymentMode::parse(&row.payment_mode)
                .context("unknown payment mode stored")?,
            lang: parse_lang(&row.lang)?,
            arrival: row.arrival,
            departure: row.departure,
            adults: row.adults,
            children: row.children,
            guest: Guest {
                first_name: row.first_name,
                last_name: row.last_name,
                email: row.email,
                phone: row.phone,
                street: row.street,
                postcode: row.postcode,
                town: row.town,
                country: row.country,
            },
            arrival_time: row.arrival_time,
            message: row.message,
            conditions: serde_json::from_str(&row.conditions)
                .context("invalid booking conditions stored")?,
            tourist_tax: row.tourist_tax,
            paid_total: row.paid_total,
            created_at: row.created_at.assume_utc(),
            cancelled_at: row.cancelled_at.map(PrimitiveDateTime::assume_utc),
            cancel_reason: row.cancel_reason,
            deposit_alert_sent_at: row.deposit_alert_sent_at.map(PrimitiveDateTime::assume_utc),
            balance_due: row.balance_due,
            balance_reminded_on: row.balance_reminded_on,
            balance_late_alert_sent_at: row
                .balance_late_alert_sent_at
                .map(PrimitiveDateTime::assume_utc),
            cancelled_by: row.cancelled_by.as_deref().and_then(CancelledBy::parse),
            refund_due: row.refund_due,
            refunded_total: row.refunded_total,
            hold_until: row.hold_until.map(PrimitiveDateTime::assume_utc),
            transfer_due: row.transfer_due,
            transfer_reminded_at: row.transfer_reminded_at.map(PrimitiveDateTime::assume_utc),
            transfer_alert_sent_at: row
                .transfer_alert_sent_at
                .map(PrimitiveDateTime::assume_utc),
        })
    }
}

fn bookings(rows: Vec<BookingRow>) -> anyhow::Result<Vec<Booking>> {
    rows.into_iter().map(Booking::try_from).collect()
}

#[derive(FromRow)]
struct PaymentRow {
    kind: String,
    amount: u64,
    paid_on: Date,
    method: String,
    note: String,
    author: Option<String>,
    created_at: PrimitiveDateTime,
}

#[derive(FromRow)]
struct EventRow {
    description: String,
    author: Option<String>,
    at: PrimitiveDateTime,
}

pub(crate) async fn insert_event<'e>(
    executor: impl sqlx::MySqlExecutor<'e>,
    booking: u64,
    event: &NewEvent,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO booking_events (booking_id, description, author_id, at) VALUES (?, ?, ?, ?)",
    )
    .bind(booking)
    .bind(&event.description)
    .bind(event.author.map(|author| author.0))
    .bind(to_db(event.at))
    .execute(executor)
    .await
    .context("cannot record the booking history")?;
    Ok(())
}

/// Inserts the booking row; returns its id.
async fn insert_booking<'e>(
    executor: impl sqlx::MySqlExecutor<'e>,
    booking: &NewBooking,
    reference: &str,
    year: i32,
    number: u32,
) -> anyhow::Result<u64> {
    let stay = &booking.stay;
    let guest = &booking.guest;
    let conditions = &booking.conditions;
    let result = sqlx::query(
        "INSERT INTO bookings (cottage_id, reference, reference_year, reference_number, \
         token, status, payment_mode, lang, arrival, departure, adults, children, \
         first_name, last_name, email, phone, street, postcode, town, country, \
         arrival_time, message, conditions, stay_total, deposit, balance_due, \
         paid_total, created_at, hold_until, transfer_due, tourist_tax) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, \
         ?, ?, ?, 0, ?, ?, ?, ?)",
    )
    .bind(booking.cottage.0)
    .bind(reference)
    .bind(year)
    .bind(number)
    .bind(&booking.token)
    .bind(booking.status.as_str())
    .bind(booking.payment_mode.as_str())
    .bind(lang_code(booking.lang))
    .bind(stay.arrival)
    .bind(stay.departure)
    .bind(stay.adults)
    .bind(stay.children)
    .bind(&guest.first_name)
    .bind(&guest.last_name)
    .bind(&guest.email)
    .bind(&guest.phone)
    .bind(&guest.street)
    .bind(&guest.postcode)
    .bind(&guest.town)
    .bind(&guest.country)
    .bind(booking.arrival_time)
    .bind(&booking.message)
    .bind(serde_json::to_string(conditions)?)
    .bind(conditions.stay_total)
    .bind(conditions.deposit)
    .bind(conditions.balance_due)
    .bind(to_db(booking.created_at))
    .bind(booking.hold_until.map(to_db))
    .bind(booking.transfer_due)
    .bind(conditions.tourist_tax)
    .execute(executor)
    .await
    .context("cannot store the booking")?;
    Ok(result.last_insert_id())
}

/// Whether a night is taken by a booking, a blocked period or a stay of a platform; the
/// cottage must be locked by the transaction.
pub(crate) async fn dates_taken(
    tx: &mut sqlx::MySqlConnection,
    cottage: CottageId,
    arrival: Date,
    departure: Date,
) -> anyhow::Result<bool> {
    let taken: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM bookings WHERE cottage_id = ? \
         AND status NOT IN ('annulee', 'paiement_abandonne') \
         AND arrival < ? AND departure > ?) \
         + (SELECT COUNT(*) FROM blocked_periods WHERE cottage_id = ? \
         AND start_date < ? AND (end_date IS NULL OR end_date > ?)) \
         + (SELECT COUNT(*) FROM imported_stays WHERE cottage_id = ? \
         AND start_date < ? AND end_date > ?)",
    )
    .bind(cottage.0)
    .bind(departure)
    .bind(arrival)
    .bind(cottage.0)
    .bind(departure)
    .bind(arrival)
    .bind(cottage.0)
    .bind(departure)
    .bind(arrival)
    .fetch_one(tx)
    .await
    .context("cannot check the availability")?;
    Ok(taken > 0)
}

/// The booking just stored.
fn created_booking(booking: &NewBooking, id: u64, reference: String) -> Booking {
    let stay = &booking.stay;
    Booking {
        id,
        reference,
        token: booking.token.clone(),
        status: booking.status,
        payment_mode: booking.payment_mode,
        lang: booking.lang,
        arrival: stay.arrival,
        departure: stay.departure,
        adults: stay.adults,
        children: stay.children,
        guest: booking.guest.clone(),
        arrival_time: booking.arrival_time,
        message: booking.message.clone(),
        conditions: booking.conditions.clone(),
        tourist_tax: booking.conditions.tourist_tax,
        paid_total: 0,
        created_at: booking.created_at,
        cancelled_at: None,
        cancel_reason: None,
        deposit_alert_sent_at: None,
        balance_due: booking.conditions.balance_due,
        balance_reminded_on: None,
        balance_late_alert_sent_at: None,
        cancelled_by: None,
        refund_due: None,
        refunded_total: 0,
        hold_until: booking.hold_until,
        transfer_due: booking.transfer_due,
        transfer_reminded_at: None,
        transfer_alert_sent_at: None,
    }
}

impl BookingRepository for MariaDbBookings {
    fn create<'a>(
        &'a self,
        booking: &'a NewBooking,
        compose: &'a Compose<'a>,
    ) -> BoxFuture<'a, anyhow::Result<CreateOutcome>> {
        Box::pin(async move {
            let stay = &booking.stay;
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            // One booking at a time per cottage: the check below and the insert cannot race.
            sqlx::query("SELECT id FROM cottages WHERE id = ? FOR UPDATE")
                .bind(booking.cottage.0)
                .execute(&mut *tx)
                .await
                .context("cannot lock the cottage")?;
            if dates_taken(&mut tx, booking.cottage, stay.arrival, stay.departure).await? {
                return Ok(CreateOutcome::Unavailable);
            }
            let year = stay.arrival.year();
            let number: u64 = sqlx::query_scalar(
                "SELECT CAST(COALESCE(MAX(reference_number), 0) + 1 AS UNSIGNED) \
                 FROM bookings WHERE cottage_id = ? AND reference_year = ?",
            )
            .bind(booking.cottage.0)
            .bind(year)
            .fetch_one(&mut *tx)
            .await
            .context("cannot number the booking")?;
            let number = u32::try_from(number).context("too many bookings")?;
            let reference = reference(year, number);
            let id = insert_booking(&mut *tx, booking, &reference, year, number).await?;
            insert_event(
                &mut *tx,
                id,
                &NewEvent {
                    description: booking.event.clone(),
                    author: None,
                    at: booking.created_at,
                },
            )
            .await?;
            let created = created_booking(booking, id, reference);
            for message in compose(&created)? {
                insert_message(&mut *tx, &message, booking.created_at, Origin::Booking(id)).await?;
            }
            tx.commit().await.context("cannot commit the booking")?;
            Ok(CreateOutcome::Created(Box::new(created)))
        })
    }

    fn find(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<Booking>>> {
        Box::pin(async move {
            sqlx::query_as::<_, BookingRow>(booking_query!("WHERE id = ?"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .context("cannot read the booking")?
                .map(Booking::try_from)
                .transpose()
        })
    }

    fn by_token<'a>(&'a self, token: &'a str) -> BoxFuture<'a, anyhow::Result<Option<Booking>>> {
        Box::pin(async move {
            sqlx::query_as::<_, BookingRow>(booking_query!("WHERE token = ?"))
                .bind(token)
                .fetch_optional(&self.pool)
                .await
                .context("cannot read the booking")?
                .map(Booking::try_from)
                .transpose()
        })
    }

    fn list<'a>(
        &'a self,
        cottage: CottageId,
        filter: &'a BookingFilter,
        today: Date,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Booking>>> {
        Box::pin(async move {
            let status = filter.status.map(BookingStatus::as_str);
            let rows: Vec<BookingRow> = sqlx::query_as(
                booking_query!("WHERE cottage_id = ? AND IF(? IS NULL, status <> 'paiement_abandonne', status = ?) \
                 AND (? IS NULL OR departure > ?) AND (? IS NULL OR arrival < ?) \
                 ORDER BY departure < ? ASC, \
                 CASE WHEN departure >= ? THEN arrival END ASC, arrival DESC, id DESC"),
            )
            .bind(cottage.0)
            .bind(status)
            .bind(status)
            .bind(filter.from)
            .bind(filter.from)
            .bind(filter.to)
            .bind(filter.to)
            .bind(today)
            .bind(today)
            .fetch_all(&self.pool)
            .await
            .context("cannot list the bookings")?;
            bookings(rows)
        })
    }

    fn payments(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Vec<Payment>>> {
        Box::pin(async move {
            let rows: Vec<PaymentRow> = sqlx::query_as(
                "SELECT p.kind, p.amount, p.paid_on, p.method, p.note, u.email AS author, \
                 p.created_at \
                 FROM booking_payments p LEFT JOIN users u ON u.id = p.author_id \
                 WHERE p.booking_id = ? ORDER BY p.paid_on, p.id",
            )
            .bind(id)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the payments")?;
            Ok(rows
                .into_iter()
                .map(|row| Payment {
                    refund: row.kind == "refund",
                    amount: row.amount,
                    paid_on: row.paid_on,
                    method: row.method,
                    note: row.note,
                    author: row.author,
                    created_at: row.created_at.assume_utc(),
                })
                .collect())
        })
    }

    fn events(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Vec<BookingEvent>>> {
        Box::pin(async move {
            let rows: Vec<EventRow> = sqlx::query_as(
                "SELECT e.description, u.email AS author, e.at FROM booking_events e \
                 LEFT JOIN users u ON u.id = e.author_id WHERE e.booking_id = ? \
                 ORDER BY e.at DESC, e.id DESC",
            )
            .bind(id)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the booking history")?;
            Ok(rows
                .into_iter()
                .map(|row| BookingEvent {
                    description: row.description,
                    author: row.author,
                    at: row.at.assume_utc(),
                })
                .collect())
        })
    }

    fn messages(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Vec<QueuedMessage>>> {
        Box::pin(async move { booking_messages(&self.pool, id).await })
    }

    fn add_payment<'a>(
        &'a self,
        id: u64,
        payment: &'a NewPayment,
        paid_before: u64,
        status: BookingStatus,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET paid_total = paid_total + ?, status = ? \
                 WHERE id = ? AND paid_total = ? \
                 AND status NOT IN ('en_paiement', 'paiement_abandonne', 'annulee')",
            )
            .bind(payment.amount)
            .bind(status.as_str())
            .bind(id)
            .bind(paid_before)
            .execute(&mut *tx)
            .await
            .context("cannot record the payment")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            sqlx::query(
                "INSERT INTO booking_payments \
                 (booking_id, amount, paid_on, method, note, author_id, created_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(payment.amount)
            .bind(payment.paid_on)
            .bind(&payment.method)
            .bind(&payment.note)
            .bind(payment.author.0)
            .bind(to_db(payment.created_at))
            .execute(&mut *tx)
            .await
            .context("cannot record the payment")?;
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit().await.context("cannot commit the payment")?;
            Ok(true)
        })
    }

    fn cancel<'a>(
        &'a self,
        id: u64,
        cancellation: &'a Cancellation,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET status = 'annulee', cancelled_at = ?, cancel_reason = ?, \
                 cancelled_by = ?, refund_due = ? WHERE id = ? \
                 AND status NOT IN ('en_paiement', 'paiement_abandonne', 'annulee')",
            )
            .bind(to_db(event.at))
            .bind(&cancellation.reason)
            .bind(cancellation.by.as_str())
            .bind(cancellation.refund_due)
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot cancel the booking")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the cancellation")?;
            Ok(true)
        })
    }

    fn add_refund<'a>(
        &'a self,
        id: u64,
        refund: &'a NewPayment,
        refunded_before: u64,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET refunded_total = refunded_total + ? \
                 WHERE id = ? AND refunded_total = ? AND refunded_total + ? <= paid_total",
            )
            .bind(refund.amount)
            .bind(id)
            .bind(refunded_before)
            .bind(refund.amount)
            .execute(&mut *tx)
            .await
            .context("cannot record the refund")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            sqlx::query(
                "INSERT INTO booking_payments \
                 (booking_id, kind, amount, paid_on, method, note, author_id, created_at) \
                 VALUES (?, 'refund', ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(refund.amount)
            .bind(refund.paid_on)
            .bind(&refund.method)
            .bind(&refund.note)
            .bind(refund.author.0)
            .bind(to_db(refund.created_at))
            .execute(&mut *tx)
            .await
            .context("cannot record the refund")?;
            insert_event(&mut *tx, id, event).await?;
            tx.commit().await.context("cannot commit the refund")?;
            Ok(true)
        })
    }

    fn update_guest<'a>(
        &'a self,
        id: u64,
        guest: &'a Guest,
        arrival_time: u16,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query(
                "UPDATE bookings SET first_name = ?, last_name = ?, email = ?, phone = ?, \
                 street = ?, postcode = ?, town = ?, country = ?, arrival_time = ? WHERE id = ?",
            )
            .bind(&guest.first_name)
            .bind(&guest.last_name)
            .bind(&guest.email)
            .bind(&guest.phone)
            .bind(&guest.street)
            .bind(&guest.postcode)
            .bind(&guest.town)
            .bind(&guest.country)
            .bind(arrival_time)
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot change the booking")?;
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit().await.context("cannot commit the change")?;
            Ok(())
        })
    }

    fn deposit_alert_candidates(
        &self,
        cottage: CottageId,
    ) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>> {
        Box::pin(async move {
            let rows: Vec<BookingRow> = sqlx::query_as(booking_query!(
                "WHERE cottage_id = ? AND status = 'confirmee' AND paid_total < deposit \
                 AND deposit_alert_sent_at IS NULL ORDER BY created_at"
            ))
            .bind(cottage.0)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the bookings waiting for their deposit")?;
            bookings(rows)
        })
    }

    fn active_stays(
        &self,
        cottage: CottageId,
        from: Date,
        to: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>> {
        Box::pin(async move {
            let rows: Vec<BookingRow> = sqlx::query_as(
                booking_query!("WHERE cottage_id = ? AND status IN ('attente_virement', 'confirmee', 'acompte_recu', 'soldee') \
                 AND departure >= ? AND arrival <= ? ORDER BY arrival"),
            )
            .bind(cottage.0)
            .bind(from)
            .bind(to)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the stays around today")?;
            bookings(rows)
        })
    }

    fn queue_messages<'a>(
        &'a self,
        id: u64,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let mut new = false;
            for message in messages {
                new |= insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            if new {
                insert_event(&mut *tx, id, event).await?;
            }
            tx.commit().await.context("cannot commit the messages")?;
            Ok(new)
        })
    }

    fn has_message<'a>(&'a self, id: u64, prefix: &'a str) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM outgoing_messages WHERE booking_id = ? \
                 AND LEFT(message_key, CHAR_LENGTH(?)) = ?",
            )
            .bind(id)
            .bind(prefix)
            .bind(prefix)
            .fetch_one(&self.pool)
            .await
            .context("cannot read the messages of the booking")?;
            Ok(count > 0)
        })
    }

    fn balance_candidates(
        &self,
        cottage: CottageId,
    ) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>> {
        Box::pin(async move {
            let rows: Vec<BookingRow> = sqlx::query_as(booking_query!(
                "WHERE cottage_id = ? AND status IN ('confirmee', 'acompte_recu') \
                 AND balance_due IS NOT NULL AND paid_total < stay_total ORDER BY arrival"
            ))
            .bind(cottage.0)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the bookings waiting for their balance")?;
            bookings(rows)
        })
    }

    fn mark_balance_reminder<'a>(
        &'a self,
        id: u64,
        today: Date,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET balance_reminded_on = ? \
                 WHERE id = ? AND (balance_reminded_on IS NULL OR balance_reminded_on < ?)",
            )
            .bind(today)
            .bind(id)
            .bind(today)
            .execute(&mut *tx)
            .await
            .context("cannot record the balance reminder")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the balance reminder")?;
            Ok(true)
        })
    }

    fn mark_balance_late<'a>(
        &'a self,
        id: u64,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET balance_late_alert_sent_at = ? \
                 WHERE id = ? AND balance_late_alert_sent_at IS NULL",
            )
            .bind(to_db(event.at))
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot record the late balance alert")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the late balance alert")?;
            Ok(true)
        })
    }

    fn set_balance_due<'a>(
        &'a self,
        id: u64,
        due: Date,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET balance_due = ?, balance_reminded_on = NULL, \
                 balance_late_alert_sent_at = NULL WHERE id = ? \
                 AND status NOT IN ('en_paiement', 'paiement_abandonne', 'annulee')",
            )
            .bind(due)
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot change the balance due date")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            tx.commit()
                .await
                .context("cannot commit the balance due date")?;
            Ok(true)
        })
    }

    fn awaiting_transfer(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>> {
        Box::pin(async move {
            let rows: Vec<BookingRow> = sqlx::query_as(booking_query!(
                "WHERE cottage_id = ? AND status = 'attente_virement' ORDER BY transfer_due"
            ))
            .bind(cottage.0)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the bookings waiting for a transfer")?;
            bookings(rows)
        })
    }

    fn mark_transfer<'a>(
        &'a self,
        id: u64,
        step: TransferStep,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(match step {
                TransferStep::Remind => {
                    "UPDATE bookings SET transfer_reminded_at = ? WHERE id = ? \
                     AND transfer_reminded_at IS NULL AND status = 'attente_virement'"
                }
                TransferStep::Alert => {
                    "UPDATE bookings SET transfer_alert_sent_at = ? WHERE id = ? \
                     AND transfer_alert_sent_at IS NULL AND status = 'attente_virement'"
                }
            })
            .bind(to_db(event.at))
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot record the step of the transfer")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the step of the transfer")?;
            Ok(true)
        })
    }

    fn set_transfer_due<'a>(
        &'a self,
        id: u64,
        due: Date,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET transfer_due = ?, transfer_reminded_at = NULL, \
                 transfer_alert_sent_at = NULL WHERE id = ? AND status = 'attente_virement'",
            )
            .bind(due)
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot change the deadline of the transfer")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            tx.commit()
                .await
                .context("cannot commit the deadline of the transfer")?;
            Ok(true)
        })
    }

    fn mark_deposit_alert<'a>(
        &'a self,
        id: u64,
        event: &'a NewEvent,
        messages: &'a [crate::domain::messaging::OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE bookings SET deposit_alert_sent_at = ? \
                 WHERE id = ? AND deposit_alert_sent_at IS NULL",
            )
            .bind(to_db(event.at))
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot record the deposit alert")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, id, event).await?;
            for message in messages {
                insert_message(&mut *tx, message, event.at, Origin::Booking(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the deposit alert")?;
            Ok(true)
        })
    }
}

#[derive(FromRow)]
struct StayRow {
    reference: String,
    arrival: Date,
    departure: Date,
}

impl StayCalendar for MariaDbBookings {
    fn stays<'a>(
        &'a self,
        cottage: CottageId,
        range: &'a DateRange,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Stay>>> {
        Box::pin(async move {
            let rows: Vec<StayRow> = sqlx::query_as(
                "SELECT reference, arrival, departure FROM bookings WHERE cottage_id = ? \
                 AND status NOT IN ('annulee', 'paiement_abandonne') \
                 AND departure > ? AND (? IS NULL OR arrival < ?) \
                 UNION ALL SELECT CONCAT('séjour ', c.name) AS reference, \
                 s.start_date AS arrival, s.end_date AS departure \
                 FROM imported_stays s JOIN channels c ON c.id = s.channel_id \
                 WHERE s.cottage_id = ? AND s.end_date > ? AND (? IS NULL OR s.start_date < ?) \
                 ORDER BY arrival",
            )
            .bind(cottage.0)
            .bind(range.start)
            .bind(range.end)
            .bind(range.end)
            .bind(cottage.0)
            .bind(range.start)
            .bind(range.end)
            .bind(range.end)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the booked nights")?;
            Ok(rows
                .into_iter()
                .map(|row| Stay {
                    label: row.reference,
                    range: DateRange {
                        start: row.arrival,
                        end: Some(row.departure),
                    },
                })
                .collect())
        })
    }
}

impl BookingAttempts for MariaDbBookings {
    fn record<'a>(
        &'a self,
        ip: &'a str,
        now: OffsetDateTime,
        since: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<u32>> {
        Box::pin(async move {
            sqlx::query("DELETE FROM booking_attempts WHERE at < ?")
                .bind(to_db(since))
                .execute(&self.pool)
                .await
                .context("cannot forget the old booking attempts")?;
            sqlx::query("INSERT INTO booking_attempts (ip, at) VALUES (?, ?)")
                .bind(ip)
                .bind(to_db(now))
                .execute(&self.pool)
                .await
                .context("cannot record the booking attempt")?;
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM booking_attempts WHERE ip = ? AND at >= ?",
            )
            .bind(ip)
            .bind(to_db(since))
            .fetch_one(&self.pool)
            .await
            .context("cannot count the booking attempts")?;
            Ok(u32::try_from(count).unwrap_or(u32::MAX))
        })
    }
}

#[derive(FromRow)]
struct PaymentInfoRow {
    instructions_fr: String,
    instructions_en: String,
    methods: String,
    document_name: Option<String>,
    document_type: Option<String>,
    document_file: Option<String>,
}

impl PaymentInfoRepository for MariaDbBookings {
    fn load(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<PaymentInfo>> {
        Box::pin(async move {
            let row: PaymentInfoRow = sqlx::query_as(
                "SELECT instructions_fr, instructions_en, methods, document_name, \
                 document_type, document_file FROM payment_settings WHERE cottage_id = ?",
            )
            .bind(cottage.0)
            .fetch_one(&self.pool)
            .await
            .context("cannot read the payment instructions")?;
            Ok(PaymentInfo {
                instructions: Localized {
                    fr: row.instructions_fr,
                    en: row.instructions_en,
                },
                methods: serde_json::from_str(&row.methods)
                    .context("invalid payment methods stored")?,
                document: match (row.document_name, row.document_type, row.document_file) {
                    (Some(name), Some(content_type), Some(file)) => Some(Document {
                        name,
                        content_type,
                        file,
                    }),
                    _ => None,
                },
            })
        })
    }

    fn save<'a>(
        &'a self,
        cottage: CottageId,
        info: &'a PaymentInfo,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let document = info.document.as_ref();
            sqlx::query(
                "UPDATE payment_settings SET instructions_fr = ?, instructions_en = ?, \
                 methods = ?, document_name = ?, document_type = ?, document_file = ? \
                 WHERE cottage_id = ?",
            )
            .bind(&info.instructions.fr)
            .bind(&info.instructions.en)
            .bind(serde_json::to_string(&info.methods)?)
            .bind(document.map(|document| document.name.as_str()))
            .bind(document.map(|document| document.content_type.as_str()))
            .bind(document.map(|document| document.file.as_str()))
            .bind(cottage.0)
            .execute(&self.pool)
            .await
            .context("cannot save the payment instructions")?;
            Ok(())
        })
    }
}

#[derive(FromRow)]
struct TermsRow {
    id: u64,
    slug_fr: Option<String>,
    slug_en: Option<String>,
    title_fr: Option<String>,
    title_en: Option<String>,
    version: Option<u32>,
}

impl TermsPages for MariaDbBookings {
    fn published(&self, page: u64) -> BoxFuture<'_, anyhow::Result<Option<TermsPage>>> {
        Box::pin(async move {
            let row: Option<TermsRow> = sqlx::query_as(
                "SELECT p.id, p.published_slug_fr AS slug_fr, p.published_slug_en AS slug_en, \
                 JSON_UNQUOTE(JSON_EXTRACT(p.published, '$.settings.title.fr')) AS title_fr, \
                 JSON_UNQUOTE(JSON_EXTRACT(p.published, '$.settings.title.en')) AS title_en, \
                 (SELECT MAX(v.number) FROM page_versions v WHERE v.page_id = p.id) AS version \
                 FROM pages p WHERE p.id = ? AND p.published IS NOT NULL",
            )
            .bind(page)
            .fetch_optional(&self.pool)
            .await
            .context("cannot read the rental terms page")?;
            Ok(row.and_then(|row| {
                Some(TermsPage {
                    id: row.id,
                    slug: Localized {
                        fr: row.slug_fr?,
                        en: row.slug_en.unwrap_or_default(),
                    },
                    title: Localized {
                        fr: row.title_fr.unwrap_or_default(),
                        en: row.title_en.unwrap_or_default(),
                    },
                    version: row.version.unwrap_or(1),
                })
            }))
        })
    }
}
