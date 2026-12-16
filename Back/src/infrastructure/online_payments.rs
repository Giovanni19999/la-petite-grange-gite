//! Online payments in `MariaDB` (F027, ADR-0024). A settlement locks the cottage, then the
//! booking, then the payment: the same order as a new booking, so that a late payment and
//! another visitor can never take the same dates.

use anyhow::Context;
use sqlx::{FromRow, MySqlConnection};
use time::{OffsetDateTime, PrimitiveDateTime};

use crate::application::bookings::{Booking, NewEvent, NewPayment};
use crate::application::calendar::CottageId;
use crate::application::health::BoxFuture;
use crate::application::payment_gateway::{
    ComposePaid, NewOnlinePayment, OnlinePayment, OnlinePaymentRepository, OnlinePaymentStatus,
    Receipt, Settled,
};
use crate::domain::booking::{BookingStatus, money_text};
use crate::domain::calendar::paris_date;
use crate::domain::messaging::OutgoingMessage;
use crate::domain::page::Lang;
use crate::infrastructure::bookings::{
    BookingRow, MariaDbBookings, booking_query, dates_taken, insert_event, to_db,
};
use crate::infrastructure::messaging::{Origin, insert_message};

#[derive(FromRow)]
struct OnlinePaymentRow {
    id: u64,
    booking_id: u64,
    session_id: String,
    url: String,
    amount: u64,
    status: String,
    payment_ref: Option<String>,
    refunded: u64,
    expires_at: PrimitiveDateTime,
}

impl TryFrom<OnlinePaymentRow> for OnlinePayment {
    type Error = anyhow::Error;

    fn try_from(row: OnlinePaymentRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: row.id,
            booking: row.booking_id,
            session: row.session_id,
            url: row.url,
            amount: row.amount,
            status: OnlinePaymentStatus::parse(&row.status)
                .context("unknown online payment status stored")?,
            reference: row.payment_ref,
            refunded: row.refunded,
            expires_at: row.expires_at.assume_utc(),
        })
    }
}

fn payments(rows: Vec<OnlinePaymentRow>) -> anyhow::Result<Vec<OnlinePayment>> {
    rows.into_iter().map(OnlinePayment::try_from).collect()
}

async fn lock_status(tx: &mut MySqlConnection, payment: u64) -> anyhow::Result<String> {
    sqlx::query_scalar("SELECT status FROM online_payments WHERE id = ? FOR UPDATE")
        .bind(payment)
        .fetch_one(tx)
        .await
        .context("cannot lock the online payment")
}

/// The booking and its cottage, locked for the transaction, cottage first.
async fn lock_booking(
    tx: &mut MySqlConnection,
    booking: u64,
) -> anyhow::Result<(CottageId, Booking)> {
    let cottage: u64 = sqlx::query_scalar("SELECT cottage_id FROM bookings WHERE id = ?")
        .bind(booking)
        .fetch_one(&mut *tx)
        .await
        .context("cannot find the booking of the payment")?;
    sqlx::query("SELECT id FROM cottages WHERE id = ? FOR UPDATE")
        .bind(cottage)
        .execute(&mut *tx)
        .await
        .context("cannot lock the cottage")?;
    let row: BookingRow = sqlx::query_as(booking_query!("WHERE id = ? FOR UPDATE"))
        .bind(booking)
        .fetch_one(tx)
        .await
        .context("cannot lock the booking")?;
    Ok((CottageId(cottage), Booking::try_from(row)?))
}

/// A booking never paid: its dates are free again; nothing happens if it is not waiting for a
/// payment.
async fn abandon(
    tx: &mut MySqlConnection,
    booking: u64,
    now: OffsetDateTime,
) -> anyhow::Result<bool> {
    let updated = sqlx::query(
        "UPDATE bookings SET status = 'paiement_abandonne', hold_until = NULL \
         WHERE id = ? AND status = 'en_paiement'",
    )
    .bind(booking)
    .execute(&mut *tx)
    .await
    .context("cannot release the booking")?;
    if updated.rows_affected() != 1 {
        return Ok(false);
    }
    insert_event(
        tx,
        booking,
        &NewEvent {
            description: "Paiement par carte non abouti : les dates sont libérées".to_owned(),
            author: None,
            at: now,
        },
    )
    .await?;
    Ok(true)
}

impl OnlinePaymentRepository for MariaDbBookings {
    fn add<'a>(&'a self, payment: &'a NewOnlinePayment) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO online_payments \
                 (booking_id, session_id, url, amount, status, expires_at, created_at) \
                 VALUES (?, ?, ?, ?, 'open', ?, ?)",
            )
            .bind(payment.booking)
            .bind(&payment.page.session)
            .bind(&payment.page.url)
            .bind(payment.amount)
            .bind(to_db(payment.expires_at))
            .bind(to_db(payment.created_at))
            .execute(&self.pool)
            .await
            .context("cannot store the online payment")?;
            Ok(())
        })
    }

    fn of_booking(&self, booking: u64) -> BoxFuture<'_, anyhow::Result<Vec<OnlinePayment>>> {
        Box::pin(async move {
            let rows: Vec<OnlinePaymentRow> = sqlx::query_as(
                "SELECT id, booking_id, session_id, url, amount, status, payment_ref, refunded, \
                 expires_at FROM online_payments WHERE booking_id = ? ORDER BY id DESC",
            )
            .bind(booking)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the online payments")?;
            payments(rows)
        })
    }

    fn by_session<'a>(
        &'a self,
        session: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<OnlinePayment>>> {
        Box::pin(async move {
            sqlx::query_as::<_, OnlinePaymentRow>(
                "SELECT id, booking_id, session_id, url, amount, status, payment_ref, refunded, \
                 expires_at FROM online_payments WHERE session_id = ?",
            )
            .bind(session)
            .fetch_optional(&self.pool)
            .await
            .context("cannot read the online payment")?
            .map(OnlinePayment::try_from)
            .transpose()
        })
    }

    fn unsettled(&self) -> BoxFuture<'_, anyhow::Result<Vec<OnlinePayment>>> {
        Box::pin(async move {
            let rows: Vec<OnlinePaymentRow> = sqlx::query_as(
                "SELECT id, booking_id, session_id, url, amount, status, payment_ref, refunded, \
                 expires_at FROM online_payments WHERE status IN ('open', 'to_refund') \
                 ORDER BY id",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the open online payments")?;
            payments(rows)
        })
    }

    fn settle<'a>(
        &'a self,
        receipt: Receipt<'a>,
        compose: &'a ComposePaid<'a>,
    ) -> BoxFuture<'a, anyhow::Result<Settled>> {
        Box::pin(async move {
            let payment = receipt.payment;
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let (cottage, mut booking) = lock_booking(&mut tx, payment.booking).await?;
            match lock_status(&mut tx, payment.id).await?.as_str() {
                "paid" | "returned" => return Ok(Settled::Already),
                "to_refund" => return Ok(Settled::TooLate),
                _ => {}
            }
            let before = booking.status;
            let late = match before {
                BookingStatus::Cancelled => true,
                BookingStatus::Abandoned => {
                    dates_taken(&mut tx, cottage, booking.arrival, booking.departure).await?
                }
                _ => false,
            };
            mark_settled(&mut tx, receipt, if late { "to_refund" } else { "paid" }).await?;
            if late {
                tx.commit().await.context("cannot commit the payment")?;
                return Ok(Settled::TooLate);
            }
            booking.paid_total += payment.amount;
            booking.hold_until = None;
            booking.status = before.after_payment(
                booking.paid_total,
                booking.conditions.deposit,
                booking.conditions.stay_total,
            );
            record_on_booking(&mut tx, receipt, &booking).await?;
            for message in compose(before, &booking)? {
                insert_message(&mut *tx, &message, receipt.at, Origin::Booking(booking.id)).await?;
            }
            tx.commit().await.context("cannot commit the payment")?;
            Ok(Settled::Recorded {
                before,
                booking: Box::new(booking),
            })
        })
    }

    fn release(&self, payment: u64, now: OffsetDateTime) -> BoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let booking: u64 =
                sqlx::query_scalar("SELECT booking_id FROM online_payments WHERE id = ?")
                    .bind(payment)
                    .fetch_one(&mut *tx)
                    .await
                    .context("cannot find the online payment")?;
            lock_booking(&mut tx, booking).await?;
            let closed = sqlx::query(
                "UPDATE online_payments SET status = 'closed', settled_at = ? \
                 WHERE id = ? AND status = 'open'",
            )
            .bind(to_db(now))
            .bind(payment)
            .execute(&mut *tx)
            .await
            .context("cannot close the online payment")?;
            if closed.rows_affected() != 1 {
                return Ok(false);
            }
            abandon(&mut tx, booking, now).await?;
            tx.commit().await.context("cannot commit the release")?;
            Ok(true)
        })
    }

    fn release_booking(
        &self,
        booking: u64,
        now: OffsetDateTime,
    ) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            abandon(&mut tx, booking, now).await?;
            tx.commit().await.context("cannot commit the release")?;
            Ok(())
        })
    }

    fn release_orphans(&self, now: OffsetDateTime) -> BoxFuture<'_, anyhow::Result<u64>> {
        Box::pin(async move {
            let orphans: Vec<u64> = sqlx::query_scalar(
                "SELECT b.id FROM bookings b WHERE b.status = 'en_paiement' \
                 AND b.hold_until <= ? AND NOT EXISTS (SELECT 1 FROM online_payments p \
                 WHERE p.booking_id = b.id AND p.status = 'open')",
            )
            .bind(to_db(now))
            .fetch_all(&self.pool)
            .await
            .context("cannot read the holds that are over")?;
            let mut released = 0;
            for booking in orphans {
                let mut tx = self
                    .pool
                    .begin()
                    .await
                    .context("cannot start a transaction")?;
                released += u64::from(abandon(&mut tx, booking, now).await?);
                tx.commit().await.context("cannot commit the release")?;
            }
            Ok(released)
        })
    }

    fn returned<'a>(
        &'a self,
        payment: &'a OnlinePayment,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE online_payments SET status = 'returned', refunded = amount \
                 WHERE id = ? AND status = 'to_refund'",
            )
            .bind(payment.id)
            .execute(&mut *tx)
            .await
            .context("cannot record the payment sent back")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            insert_event(&mut *tx, payment.booking, event).await?;
            for message in messages {
                insert_message(
                    &mut *tx,
                    message,
                    event.at,
                    Origin::Booking(payment.booking),
                )
                .await?;
            }
            tx.commit()
                .await
                .context("cannot commit the payment sent back")?;
            Ok(true)
        })
    }

    fn refunded<'a>(
        &'a self,
        payment: &'a OnlinePayment,
        refund: &'a NewPayment,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let updated = sqlx::query(
                "UPDATE online_payments SET refunded = refunded + ? \
                 WHERE id = ? AND refunded = ? AND refunded + ? <= amount",
            )
            .bind(refund.amount)
            .bind(payment.id)
            .bind(payment.refunded)
            .bind(refund.amount)
            .execute(&mut *tx)
            .await
            .context("cannot record the refund on the payment")?;
            if updated.rows_affected() != 1 {
                return Ok(false);
            }
            sqlx::query("UPDATE bookings SET refunded_total = refunded_total + ? WHERE id = ?")
                .bind(refund.amount)
                .bind(payment.booking)
                .execute(&mut *tx)
                .await
                .context("cannot record the refund on the booking")?;
            sqlx::query(
                "INSERT INTO booking_payments \
                 (booking_id, kind, amount, paid_on, method, note, author_id, created_at) \
                 VALUES (?, 'refund', ?, ?, ?, ?, ?, ?)",
            )
            .bind(payment.booking)
            .bind(refund.amount)
            .bind(refund.paid_on)
            .bind(&refund.method)
            .bind(&refund.note)
            .bind(refund.author.0)
            .bind(to_db(refund.created_at))
            .execute(&mut *tx)
            .await
            .context("cannot record the refund")?;
            insert_event(&mut *tx, payment.booking, event).await?;
            tx.commit().await.context("cannot commit the refund")?;
            Ok(true)
        })
    }
}

async fn mark_settled(
    tx: &mut MySqlConnection,
    receipt: Receipt<'_>,
    status: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE online_payments SET status = ?, payment_ref = ?, settled_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(receipt.reference)
    .bind(to_db(receipt.at))
    .bind(receipt.payment.id)
    .execute(tx)
    .await
    .context("cannot settle the online payment")?;
    Ok(())
}

/// The payment, the new totals and the history line of a booking.
async fn record_on_booking(
    tx: &mut MySqlConnection,
    receipt: Receipt<'_>,
    booking: &Booking,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE bookings SET paid_total = ?, status = ?, hold_until = NULL WHERE id = ?")
        .bind(booking.paid_total)
        .bind(booking.status.as_str())
        .bind(booking.id)
        .execute(&mut *tx)
        .await
        .context("cannot record the payment on the booking")?;
    sqlx::query(
        "INSERT INTO booking_payments (booking_id, amount, paid_on, method, note, created_at) \
         VALUES (?, ?, ?, ?, '', ?)",
    )
    .bind(booking.id)
    .bind(receipt.payment.amount)
    .bind(paris_date(receipt.at))
    .bind(receipt.method)
    .bind(to_db(receipt.at))
    .execute(&mut *tx)
    .await
    .context("cannot record the payment")?;
    insert_event(
        tx,
        booking.id,
        &NewEvent {
            description: format!(
                "Paiement par carte reçu : {} (réservation {})",
                money_text(receipt.payment.amount, Lang::Fr),
                booking.status.label()
            ),
            author: None,
            at: receipt.at,
        },
    )
    .await
}
