//! VAT regimes and invoices in `MariaDB` (F012, ADR-0029).

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::health::BoxFuture;
use crate::application::invoices::{
    InvoicePrinter, InvoiceRepository, InvoiceSettings, Issued, NewInvoice, StoredInvoice,
    VatRegimeRepository,
};
use crate::domain::invoice::{InvoiceContent, InvoiceKind, Issuer};
use crate::domain::vat::VatRegime;

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

/// Regimes, settings and invoices in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbInvoices {
    pool: MySqlPool,
}

impl MariaDbInvoices {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct RegimeRow {
    starts_on: Date,
    liable: bool,
    rate_bp: u16,
    vat_number: String,
    mention: String,
}

#[derive(FromRow)]
struct SettingsRow {
    issuer_name: String,
    issuer_address: String,
    issuer_siret: String,
    issuer_email: String,
    threshold: Option<u64>,
    alert_bp: u16,
}

#[derive(FromRow)]
struct InvoiceRow {
    id: u64,
    kind: String,
    number: String,
    booking_id: u64,
    issued_on: Date,
    content: String,
    cancelled_by: Option<String>,
}

impl TryFrom<InvoiceRow> for StoredInvoice {
    type Error = anyhow::Error;

    fn try_from(row: InvoiceRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: row.id,
            kind: InvoiceKind::from_code(&row.kind).context("unknown kind of invoice")?,
            number: row.number,
            booking: row.booking_id,
            issued_on: row.issued_on,
            content: serde_json::from_str::<InvoiceContent>(&row.content)
                .context("unreadable invoice content")?,
            cancelled_by: row.cancelled_by,
        })
    }
}

/// Documents `i` with the number of their credit note; the argument ends the query.
macro_rules! invoice_query {
    ($rest:literal) => {
        concat!(
            "SELECT i.id, i.kind, i.number, i.booking_id, i.issued_on, \
             CAST(i.content AS CHAR) AS content, c.number AS cancelled_by \
             FROM invoices i LEFT JOIN invoices c ON c.cancels_id = i.id ",
            $rest
        )
    };
}

fn stored(rows: Vec<InvoiceRow>) -> anyhow::Result<Vec<StoredInvoice>> {
    rows.into_iter().map(StoredInvoice::try_from).collect()
}

impl VatRegimeRepository for MariaDbInvoices {
    fn regimes(&self) -> BoxFuture<'_, anyhow::Result<Vec<VatRegime>>> {
        Box::pin(async move {
            let rows: Vec<RegimeRow> = sqlx::query_as(
                "SELECT starts_on, liable, rate_bp, vat_number, mention FROM vat_regimes \
                 ORDER BY starts_on",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the VAT regimes")?;
            Ok(rows
                .into_iter()
                .map(|row| VatRegime {
                    starts_on: row.starts_on,
                    liable: row.liable,
                    rate_bp: row.rate_bp,
                    vat_number: row.vat_number,
                    mention: row.mention,
                })
                .collect())
        })
    }

    fn add_regime<'a>(
        &'a self,
        regime: &'a VatRegime,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let result = sqlx::query(
                "INSERT IGNORE INTO vat_regimes \
                 (starts_on, liable, rate_bp, vat_number, mention, created_at) \
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(regime.starts_on)
            .bind(regime.liable)
            .bind(regime.rate_bp)
            .bind(&regime.vat_number)
            .bind(&regime.mention)
            .bind(to_db(now))
            .execute(&self.pool)
            .await
            .context("cannot add the VAT regime")?;
            Ok(result.rows_affected() == 1)
        })
    }

    fn delete_regime(&self, starts_on: Date) -> BoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM vat_regimes WHERE starts_on = ?")
                .bind(starts_on)
                .execute(&self.pool)
                .await
                .context("cannot delete the VAT regime")?;
            Ok(result.rows_affected() == 1)
        })
    }
}

impl InvoiceRepository for MariaDbInvoices {
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<InvoiceSettings>> {
        Box::pin(async move {
            let row: SettingsRow = sqlx::query_as(
                "SELECT issuer_name, issuer_address, issuer_siret, issuer_email, threshold, \
                 alert_bp FROM invoice_settings WHERE id = 1",
            )
            .fetch_one(&self.pool)
            .await
            .context("cannot read the invoice settings")?;
            Ok(InvoiceSettings {
                issuer: Issuer {
                    name: row.issuer_name,
                    address: row.issuer_address,
                    siret: row.issuer_siret,
                    email: row.issuer_email,
                },
                threshold: row.threshold,
                alert_bp: row.alert_bp,
            })
        })
    }

    fn save_settings<'a>(
        &'a self,
        settings: &'a InvoiceSettings,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE invoice_settings SET issuer_name = ?, issuer_address = ?, \
                 issuer_siret = ?, issuer_email = ?, threshold = ?, alert_bp = ?, \
                 updated_at = ? WHERE id = 1",
            )
            .bind(&settings.issuer.name)
            .bind(&settings.issuer.address)
            .bind(&settings.issuer.siret)
            .bind(&settings.issuer.email)
            .bind(settings.threshold)
            .bind(settings.alert_bp)
            .bind(to_db(now))
            .execute(&self.pool)
            .await
            .context("cannot save the invoice settings")?;
            Ok(())
        })
    }

    fn uninvoiced_paid(&self) -> BoxFuture<'_, anyhow::Result<Vec<u64>>> {
        Box::pin(async move {
            sqlx::query_scalar(
                "SELECT b.id FROM bookings b WHERE b.status = 'soldee' \
                 AND NOT EXISTS (SELECT 1 FROM invoices i WHERE i.booking_id = b.id) \
                 ORDER BY b.id",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the bookings to invoice")
        })
    }

    fn issue<'a>(
        &'a self,
        invoice: &'a NewInvoice,
        printer: &'a dyn InvoicePrinter,
    ) -> BoxFuture<'a, anyhow::Result<Issued>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start the invoice transaction")?;
            // One document of a booking at a time.
            sqlx::query("SELECT id FROM bookings WHERE id = ? FOR UPDATE")
                .bind(invoice.booking)
                .fetch_one(&mut *tx)
                .await
                .context("cannot lock the booking")?;
            let blocked: i64 = match invoice.cancels {
                None => sqlx::query_scalar(
                    "SELECT COUNT(*) FROM invoices i WHERE i.booking_id = ? \
                     AND i.kind = 'invoice' \
                     AND NOT EXISTS (SELECT 1 FROM invoices c WHERE c.cancels_id = i.id)",
                )
                .bind(invoice.booking),
                Some(cancelled) => {
                    sqlx::query_scalar("SELECT COUNT(*) FROM invoices WHERE cancels_id = ?")
                        .bind(cancelled)
                }
            }
            .fetch_one(&mut *tx)
            .await
            .context("cannot read the invoices of the booking")?;
            if blocked > 0 {
                return Ok(if invoice.cancels.is_some() {
                    Issued::AlreadyCancelled
                } else {
                    Issued::AlreadyInvoiced
                });
            }
            let year = invoice.issued_on.year();
            let kind = invoice.kind.code();
            // The counter row stays locked until the end of the transaction.
            sqlx::query(
                "INSERT INTO invoice_counters (kind, year, last) VALUES (?, ?, 1) \
                 ON DUPLICATE KEY UPDATE last = last + 1",
            )
            .bind(kind)
            .bind(year)
            .execute(&mut *tx)
            .await
            .context("cannot count the invoices")?;
            let sequence: u32 =
                sqlx::query_scalar("SELECT last FROM invoice_counters WHERE kind = ? AND year = ?")
                    .bind(kind)
                    .bind(year)
                    .fetch_one(&mut *tx)
                    .await
                    .context("cannot read the invoice counter")?;
            let number = invoice.kind.number(year, sequence);
            let pdf = printer.print(invoice.kind, &number, invoice.issued_on, &invoice.content);
            let content =
                serde_json::to_string(&invoice.content).context("cannot write the content")?;
            let id = sqlx::query(
                "INSERT INTO invoices (kind, number, booking_id, issued_on, content, total, pdf, \
                 cancels_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(kind)
            .bind(&number)
            .bind(invoice.booking)
            .bind(invoice.issued_on)
            .bind(content)
            .bind(invoice.content.total)
            .bind(pdf)
            .bind(invoice.cancels)
            .bind(to_db(invoice.created_at))
            .execute(&mut *tx)
            .await
            .context("cannot store the invoice")?
            .last_insert_id();
            tx.commit().await.context("cannot commit the invoice")?;
            Ok(Issued::Done(Box::new(StoredInvoice {
                id,
                kind: invoice.kind,
                number,
                booking: invoice.booking,
                issued_on: invoice.issued_on,
                content: invoice.content.clone(),
                cancelled_by: None,
            })))
        })
    }

    fn issued_between(
        &self,
        from: Date,
        to: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<StoredInvoice>>> {
        Box::pin(async move {
            let rows: Vec<InvoiceRow> = sqlx::query_as(invoice_query!(
                "WHERE i.issued_on BETWEEN ? AND ? ORDER BY i.issued_on, i.id"
            ))
            .bind(from)
            .bind(to)
            .fetch_all(&self.pool)
            .await
            .context("cannot read the invoices")?;
            stored(rows)
        })
    }

    fn of_booking(&self, booking: u64) -> BoxFuture<'_, anyhow::Result<Vec<StoredInvoice>>> {
        Box::pin(async move {
            let rows: Vec<InvoiceRow> =
                sqlx::query_as(invoice_query!("WHERE i.booking_id = ? ORDER BY i.id"))
                    .bind(booking)
                    .fetch_all(&self.pool)
                    .await
                    .context("cannot read the invoices of the booking")?;
            stored(rows)
        })
    }

    fn find(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<StoredInvoice>>> {
        Box::pin(async move {
            let row: Option<InvoiceRow> = sqlx::query_as(invoice_query!("WHERE i.id = ?"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .context("cannot read the invoice")?;
            row.map(StoredInvoice::try_from).transpose()
        })
    }

    fn pdf(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<Vec<u8>>>> {
        Box::pin(async move {
            sqlx::query_scalar("SELECT pdf FROM invoices WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .context("cannot read the PDF of the invoice")
        })
    }
}
