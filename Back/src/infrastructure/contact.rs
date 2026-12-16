//! Contact messages in `MariaDB` (F017).

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::contact::{ContactRepository, ReceivedMessage};
use crate::application::health::BoxFuture;
use crate::domain::contact::ContactMessage;
use crate::domain::messaging::OutgoingMessage;
use crate::domain::page::Lang;
use crate::infrastructure::messaging::{Origin, insert_message};

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

/// Contact messages, their retention and the attempts per address.
#[derive(Debug, Clone)]
pub struct MariaDbContact {
    pool: MySqlPool,
}

impl MariaDbContact {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct ContactRow {
    id: u64,
    name: String,
    email: String,
    arrival: Option<Date>,
    departure: Option<Date>,
    body: String,
    lang: String,
    created_at: PrimitiveDateTime,
    is_read: bool,
}

impl From<ContactRow> for ReceivedMessage {
    fn from(row: ContactRow) -> Self {
        Self {
            id: row.id,
            message: ContactMessage {
                name: row.name,
                email: row.email,
                arrival: row.arrival,
                departure: row.departure,
                body: row.body,
                // The column only holds "fr" or "en" (CHECK constraint).
                lang: if row.lang == "en" { Lang::En } else { Lang::Fr },
            },
            created_at: row.created_at.assume_utc(),
            read: row.is_read,
        }
    }
}

impl ContactRepository for MariaDbContact {
    fn save<'a>(
        &'a self,
        message: &'a ContactMessage,
        emails: &'a [OutgoingMessage],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let id = sqlx::query(
                "INSERT INTO contact_messages \
                 (name, email, arrival, departure, body, lang, created_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&message.name)
            .bind(&message.email)
            .bind(message.arrival)
            .bind(message.departure)
            .bind(&message.body)
            .bind(message.lang.to_string())
            .bind(to_db(now))
            .execute(&mut *tx)
            .await
            .context("cannot save the contact message")?
            .last_insert_id();
            for email in emails {
                insert_message(&mut *tx, email, now, Origin::Contact(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the contact message")?;
            Ok(())
        })
    }

    fn all(&self) -> BoxFuture<'_, anyhow::Result<Vec<ReceivedMessage>>> {
        Box::pin(async move {
            let rows: Vec<ContactRow> = sqlx::query_as(
                "SELECT id, name, email, arrival, departure, body, lang, created_at, is_read \
                 FROM contact_messages ORDER BY created_at DESC, id DESC",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the contact messages")?;
            Ok(rows.into_iter().map(ReceivedMessage::from).collect())
        })
    }

    fn unread(&self) -> BoxFuture<'_, anyhow::Result<u64>> {
        Box::pin(async move {
            let count: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM contact_messages WHERE is_read = FALSE")
                    .fetch_one(&self.pool)
                    .await
                    .context("cannot count the unread messages")?;
            Ok(u64::try_from(count).unwrap_or(0))
        })
    }

    fn mark_read(&self, id: u64, read: bool) -> BoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move {
            sqlx::query("UPDATE contact_messages SET is_read = ? WHERE id = ?")
                .bind(read)
                .bind(id)
                .execute(&self.pool)
                .await
                .context("cannot mark the contact message")?;
            // No row is affected when it was already so: look for the message itself.
            let found: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM contact_messages WHERE id = ?")
                    .bind(id)
                    .fetch_one(&self.pool)
                    .await
                    .context("cannot read the contact message")?;
            Ok(found == 1)
        })
    }

    fn delete(&self, id: u64) -> BoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM contact_messages WHERE id = ?")
                .bind(id)
                .execute(&self.pool)
                .await
                .context("cannot delete the contact message")?;
            Ok(result.rows_affected() == 1)
        })
    }

    fn delete_before(&self, day: Date) -> BoxFuture<'_, anyhow::Result<u64>> {
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM contact_messages WHERE created_at < ?")
                .bind(day.midnight())
                .execute(&self.pool)
                .await
                .context("cannot delete the old contact messages")?;
            Ok(result.rows_affected())
        })
    }

    fn retention_months(&self) -> BoxFuture<'_, anyhow::Result<u8>> {
        Box::pin(async move {
            sqlx::query_scalar("SELECT retention_months FROM contact_settings WHERE id = 1")
                .fetch_one(&self.pool)
                .await
                .context("cannot read the retention of the contact messages")
        })
    }

    fn save_retention_months(&self, months: u8) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("UPDATE contact_settings SET retention_months = ? WHERE id = 1")
                .bind(months)
                .execute(&self.pool)
                .await
                .context("cannot save the retention of the contact messages")?;
            Ok(())
        })
    }

    fn record_attempt<'a>(
        &'a self,
        ip: &'a str,
        now: OffsetDateTime,
        since: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<u32>> {
        Box::pin(async move {
            sqlx::query("DELETE FROM contact_attempts WHERE at < ?")
                .bind(to_db(since))
                .execute(&self.pool)
                .await
                .context("cannot forget the old contact attempts")?;
            sqlx::query("INSERT INTO contact_attempts (ip, at) VALUES (?, ?)")
                .bind(ip)
                .bind(to_db(now))
                .execute(&self.pool)
                .await
                .context("cannot record the contact attempt")?;
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM contact_attempts WHERE ip = ? AND at >= ?",
            )
            .bind(ip)
            .bind(to_db(since))
            .fetch_one(&self.pool)
            .await
            .context("cannot count the contact attempts")?;
            Ok(u32::try_from(count).unwrap_or(u32::MAX))
        })
    }
}
