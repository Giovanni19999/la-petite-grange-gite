//! Retention of the guests' data in `MariaDB` (F018, ADR-0027).

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::guest_data::GuestDataRepository;
use crate::application::health::BoxFuture;
use crate::infrastructure::statistics::returning_guest;

/// Shown instead of the name of an anonymised guest.
const FIRST_NAME: &str = "Voyageur";
const LAST_NAME: &str = "anonymisé";

/// Guests' data and their retention.
#[derive(Debug, Clone)]
pub struct MariaDbGuestData {
    pool: MySqlPool,
}

impl MariaDbGuestData {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct OldBooking {
    id: u64,
    is_returning: bool,
}

/// Texts where the guest of a booking may be named, beside the booking itself.
const ERASE: [&str; 6] = [
    // Their keys are kept: no message is ever queued again.
    "UPDATE outgoing_messages SET recipient = '', subject = '', body_text = '', \
     body_html = NULL WHERE booking_id = ?",
    "UPDATE outgoing_messages SET recipient = '', subject = '', body_text = '', \
     body_html = NULL WHERE review_id IN (SELECT id FROM reviews WHERE booking_id = ?)",
    "UPDATE booking_payments SET note = '' WHERE booking_id = ?",
    "UPDATE online_payments SET url = '' WHERE booking_id = ?",
    "UPDATE tourist_tax_records SET exemption_reason = '' WHERE booking_id = ?",
    "DELETE FROM booking_events WHERE booking_id = ?",
];

impl MariaDbGuestData {
    /// Anonymises every booking of a guest, in one transaction.
    async fn anonymise(&self, email: &str, now: OffsetDateTime) -> anyhow::Result<()> {
        let utc = now.to_offset(UtcOffset::UTC);
        let now = PrimitiveDateTime::new(utc.date(), utc.time());
        let mut tx = self
            .pool
            .begin()
            .await
            .context("cannot start a transaction")?;
        // Before anything is erased: the address is what tells a returning guest.
        let bookings: Vec<OldBooking> = sqlx::query_as(concat!(
            "SELECT b.id, ",
            returning_guest!(),
            " AS is_returning FROM bookings b WHERE b.email = ?"
        ))
        .bind(email)
        .fetch_all(&mut *tx)
        .await
        .context("cannot read the bookings of a guest")?;
        for booking in bookings {
            for query in ERASE {
                sqlx::query(query)
                    .bind(booking.id)
                    .execute(&mut *tx)
                    .await
                    .context("cannot erase the texts of a guest")?;
            }
            sqlx::query(
                "UPDATE reviews SET first_name = ?, private_body = '' WHERE booking_id = ?",
            )
            .bind(FIRST_NAME)
            .bind(booking.id)
            .execute(&mut *tx)
            .await
            .context("cannot erase the name of a review")?;
            sqlx::query(
                "INSERT INTO booking_events (booking_id, description, author_id, at) \
                 VALUES (?, 'coordonnées du voyageur effacées (durée de conservation)', NULL, ?)",
            )
            .bind(booking.id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .context("cannot record the anonymisation")?;
            // A new random token: the link of the guest no longer opens anything.
            sqlx::query(
                "UPDATE bookings SET first_name = ?, last_name = ?, email = '', phone = '', \
                 street = '', postcode = '', town = '', message = '', cancel_reason = NULL, \
                 token = LOWER(HEX(RANDOM_BYTES(32))), returning_guest = ?, anonymised_at = ? \
                 WHERE id = ?",
            )
            .bind(FIRST_NAME)
            .bind(LAST_NAME)
            .bind(booking.is_returning)
            .bind(now)
            .bind(booking.id)
            .execute(&mut *tx)
            .await
            .context("cannot anonymise a booking")?;
        }
        tx.commit()
            .await
            .context("cannot commit the anonymisation of a guest")?;
        Ok(())
    }
}

impl GuestDataRepository for MariaDbGuestData {
    fn retention_years(&self) -> BoxFuture<'_, anyhow::Result<u8>> {
        Box::pin(async move {
            sqlx::query_scalar("SELECT retention_years FROM guest_data_settings WHERE id = 1")
                .fetch_one(&self.pool)
                .await
                .context("cannot read the retention of the guests' data")
        })
    }

    fn save_retention_years(&self, years: u8) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("UPDATE guest_data_settings SET retention_years = ? WHERE id = 1")
                .bind(years)
                .execute(&self.pool)
                .await
                .context("cannot save the retention of the guests' data")?;
            Ok(())
        })
    }

    fn anonymise_before(
        &self,
        day: Date,
        now: OffsetDateTime,
    ) -> BoxFuture<'_, anyhow::Result<u64>> {
        Box::pin(async move {
            let emails: Vec<String> = sqlx::query_scalar(
                "SELECT email FROM bookings WHERE anonymised_at IS NULL \
                 GROUP BY email HAVING MAX(departure) < ?",
            )
            .bind(day)
            .fetch_all(&self.pool)
            .await
            .context("cannot look for the guests to anonymise")?;
            for email in &emails {
                self.anonymise(email, now).await?;
            }
            Ok(emails.len() as u64)
        })
    }
}
