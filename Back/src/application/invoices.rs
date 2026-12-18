//! VAT regimes and invoices (F012, ADR-0029).

use std::fmt;
use std::sync::Arc;

use time::{Date, Duration, Month, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::bookings::{Booking, BookingError, BookingService};
use crate::application::health::BoxFuture;
use crate::application::spreadsheet;
use crate::application::statistics::{StatisticsError, StatisticsService};
use crate::domain::booking::BookingStatus;
use crate::domain::calendar::paris_date;
use crate::domain::invoice::{InvoiceContent, InvoiceKind, InvoiceSource, Issuer, IssuerError};
use crate::domain::vat::{VatRegime, VatRegimeError, regime_on};

/// Longest period of an export.
const MAX_EXPORT_DAYS: i64 = 366 * 2;
/// The alert share of the threshold when none is typed: 90 %.
pub const DEFAULT_ALERT_BP: u16 = 9000;

/// Port: the dated VAT regimes.
pub trait VatRegimeRepository: Send + Sync {
    /// Every regime, oldest first.
    fn regimes(&self) -> BoxFuture<'_, anyhow::Result<Vec<VatRegime>>>;
    /// `false` when a regime already starts that day.
    fn add_regime<'a>(
        &'a self,
        regime: &'a VatRegime,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// `false` when no regime starts that day.
    fn delete_regime(&self, starts_on: Date) -> BoxFuture<'_, anyhow::Result<bool>>;
}

/// Port: writes the PDF of a document.
pub trait InvoicePrinter: Send + Sync {
    fn print(
        &self,
        kind: InvoiceKind,
        number: &str,
        issued_on: Date,
        content: &InvoiceContent,
    ) -> Vec<u8>;
}

/// Issuer and threshold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceSettings {
    pub issuer: Issuer,
    /// Yearly turnover followed, in cents.
    pub threshold: Option<u64>,
    /// Share of the threshold that raises the alert, in basis points.
    pub alert_bp: u16,
}

/// A document to issue; its number is given when it is stored.
#[derive(Debug, Clone)]
pub struct NewInvoice {
    pub kind: InvoiceKind,
    pub booking: u64,
    pub issued_on: Date,
    pub content: InvoiceContent,
    /// Credit note: the invoice it cancels.
    pub cancels: Option<u64>,
    pub created_at: OffsetDateTime,
}

/// An issued document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredInvoice {
    pub id: u64,
    pub kind: InvoiceKind,
    pub number: String,
    pub booking: u64,
    pub issued_on: Date,
    pub content: InvoiceContent,
    /// Number of the credit note that cancelled this invoice.
    pub cancelled_by: Option<String>,
}

/// What storing a document gave.
#[derive(Debug, Clone)]
pub enum Issued {
    Done(Box<StoredInvoice>),
    /// The booking already has an invoice that is not cancelled.
    AlreadyInvoiced,
    /// The invoice already has its credit note.
    AlreadyCancelled,
}

/// Port: the invoices and their settings.
pub trait InvoiceRepository: Send + Sync {
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<InvoiceSettings>>;
    fn save_settings<'a>(
        &'a self,
        settings: &'a InvoiceSettings,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Bookings fully paid that never had an invoice.
    fn uninvoiced_paid(&self) -> BoxFuture<'_, anyhow::Result<Vec<u64>>>;
    /// Gives the next number of the kind and year, writes the PDF and stores the document in
    /// one transaction, the booking locked.
    fn issue<'a>(
        &'a self,
        invoice: &'a NewInvoice,
        printer: &'a dyn InvoicePrinter,
    ) -> BoxFuture<'a, anyhow::Result<Issued>>;
    /// Documents issued from `from` to `to` included, in the order of their numbers.
    fn issued_between(
        &self,
        from: Date,
        to: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<StoredInvoice>>>;
    fn of_booking(&self, booking: u64) -> BoxFuture<'_, anyhow::Result<Vec<StoredInvoice>>>;
    fn find(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<StoredInvoice>>>;
    fn pdf(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<Vec<u8>>>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum InvoiceError {
    #[error("introuvable")]
    NotFound,
    #[error("contenu invalide")]
    Invalid(Vec<String>),
    #[error("renseignez d'abord le nom et l'adresse de l'émetteur des factures")]
    NoIssuer,
    #[error("seule une réservation confirmée, non annulée, peut être facturée")]
    NotInvoiceable,
    #[error("cette réservation a déjà une facture : annulez-la d'abord")]
    AlreadyInvoiced,
    #[error("cette facture est déjà annulée")]
    AlreadyCancelled,
    #[error("un avoir ne s'annule pas")]
    NotCancellable,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<BookingError> for InvoiceError {
    fn from(error: BookingError) -> Self {
        match error {
            BookingError::NotFound => Self::NotFound,
            other => Self::Internal(anyhow::Error::new(other)),
        }
    }
}

/// A regime and whether it has started (it can then no longer be deleted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatedRegime {
    pub regime: VatRegime,
    pub started: bool,
    pub current: bool,
}

/// The VAT and invoices screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VatOverview {
    pub regimes: Vec<DatedRegime>,
    pub settings: InvoiceSettings,
    /// Paid bookings waiting for the issuer to be invoiced.
    pub waiting: usize,
}

/// The year's turnover nears the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThresholdAlert {
    pub year: i32,
    pub threshold: u64,
    pub turnover: u64,
    pub alert_bp: u16,
}

/// The regime of a booking: frozen on it, or the one in force on its creation day.
#[must_use]
pub fn booking_regime(booking: &Booking, regimes: &[VatRegime]) -> VatRegime {
    booking.conditions.vat.clone().unwrap_or_else(|| {
        regime_on(regimes, paris_date(booking.created_at))
            .cloned()
            .unwrap_or_else(VatRegime::not_liable)
    })
}

/// VAT and invoices use cases.
#[derive(Clone)]
pub struct InvoiceService {
    regimes: Arc<dyn VatRegimeRepository>,
    repository: Arc<dyn InvoiceRepository>,
    printer: Arc<dyn InvoicePrinter>,
    bookings: Arc<BookingService>,
    statistics: Arc<StatisticsService>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for InvoiceService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InvoiceService").finish_non_exhaustive()
    }
}

impl InvoiceService {
    #[must_use]
    pub fn new(
        regimes: Arc<dyn VatRegimeRepository>,
        repository: Arc<dyn InvoiceRepository>,
        printer: Arc<dyn InvoicePrinter>,
        bookings: Arc<BookingService>,
        statistics: Arc<StatisticsService>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            regimes,
            repository,
            printer,
            bookings,
            statistics,
            clock,
        }
    }

    fn today(&self) -> Date {
        paris_date(self.clock.now())
    }

    /// Regimes, issuer and threshold.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn overview(&self) -> anyhow::Result<VatOverview> {
        let today = self.today();
        let regimes = self.regimes.regimes().await?;
        let current = regime_on(&regimes, today).map(|regime| regime.starts_on);
        let settings = self.repository.settings().await?;
        let waiting = if settings.issuer.is_complete() {
            0
        } else {
            self.repository.uninvoiced_paid().await?.len()
        };
        Ok(VatOverview {
            regimes: regimes
                .into_iter()
                .map(|regime| DatedRegime {
                    started: regime.starts_on <= today,
                    current: Some(regime.starts_on) == current,
                    regime,
                })
                .collect(),
            settings,
            waiting,
        })
    }

    /// The regime in force today, frozen on the bookings made now.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn regime_today(&self) -> anyhow::Result<VatRegime> {
        let regimes = self.regimes.regimes().await?;
        Ok(regime_on(&regimes, self.today())
            .cloned()
            .unwrap_or_else(VatRegime::not_liable))
    }

    /// Adds a regime starting today or later.
    ///
    /// # Errors
    ///
    /// Rules not met, a regime already starting that day, infrastructure.
    pub async fn add_regime(&self, regime: VatRegime) -> Result<(), InvoiceError> {
        let regime = VatRegime {
            vat_number: regime.vat_number.trim().to_owned(),
            mention: regime.mention.trim().to_owned(),
            ..regime
        };
        let known = self.regimes.regimes().await?;
        regime
            .check(self.today(), &known)
            .map_err(|errors| messages(&errors))?;
        if self.regimes.add_regime(&regime, self.clock.now()).await? {
            Ok(())
        } else {
            Err(InvoiceError::Invalid(vec![
                VatRegimeError::SameStart.to_string(),
            ]))
        }
    }

    /// Deletes a regime that has not started.
    ///
    /// # Errors
    ///
    /// Started or unknown regime, infrastructure.
    pub async fn delete_regime(&self, starts_on: Date) -> Result<(), InvoiceError> {
        if starts_on <= self.today() {
            return Err(InvoiceError::Invalid(vec![
                VatRegimeError::Started.to_string(),
            ]));
        }
        if self.regimes.delete_regime(starts_on).await? {
            Ok(())
        } else {
            Err(InvoiceError::NotFound)
        }
    }

    /// Saves the issuer and the threshold, then issues the invoices that waited for them.
    ///
    /// # Errors
    ///
    /// Invalid issuer or alert share, infrastructure.
    pub async fn save_settings(&self, settings: InvoiceSettings) -> Result<(), InvoiceError> {
        let mut errors = Vec::new();
        let issuer = settings.issuer.checked().map_err(|found| {
            errors.extend(found.iter().map(IssuerError::to_string));
        });
        if settings.alert_bp == 0 || settings.alert_bp > 10_000 {
            errors.push("seuil d'alerte : entre 1 % et 100 % du seuil".to_owned());
        }
        if settings.threshold == Some(0) {
            errors.push("seuil : un montant positif, ou aucun".to_owned());
        }
        let Ok(issuer) = issuer else {
            return Err(InvoiceError::Invalid(errors));
        };
        if !errors.is_empty() {
            return Err(InvoiceError::Invalid(errors));
        }
        self.repository
            .save_settings(&InvoiceSettings { issuer, ..settings }, self.clock.now())
            .await?;
        self.issue_due().await?;
        Ok(())
    }

    /// Issues the invoice of every booking fully paid that never had one, once the issuer is
    /// known; returns how many.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn issue_due(&self) -> anyhow::Result<usize> {
        let settings = self.repository.settings().await?;
        if !settings.issuer.is_complete() {
            return Ok(0);
        }
        let mut issued = 0;
        for id in self.repository.uninvoiced_paid().await? {
            match self.issue(id).await {
                Ok(_) => issued += 1,
                Err(InvoiceError::AlreadyInvoiced) => {}
                Err(InvoiceError::Internal(error)) => return Err(error),
                Err(error) => tracing::warn!(booking = id, %error, "invoice not issued"),
            }
        }
        Ok(issued)
    }

    /// Issues the invoice of a booking.
    ///
    /// # Errors
    ///
    /// Unknown booking, not confirmed or cancelled, already invoiced, no issuer,
    /// infrastructure.
    pub async fn issue(&self, booking_id: u64) -> Result<StoredInvoice, InvoiceError> {
        let booking = self.bookings.find(booking_id).await?;
        if !matches!(
            booking.status,
            BookingStatus::Confirmed | BookingStatus::DepositReceived | BookingStatus::Paid
        ) {
            return Err(InvoiceError::NotInvoiceable);
        }
        let settings = self.repository.settings().await?;
        if !settings.issuer.is_complete() {
            return Err(InvoiceError::NoIssuer);
        }
        let regimes = self.regimes.regimes().await?;
        let content = InvoiceContent::build(source(&booking, settings.issuer, &regimes));
        let now = self.clock.now();
        self.store(NewInvoice {
            kind: InvoiceKind::Invoice,
            booking: booking.id,
            issued_on: paris_date(now),
            content,
            cancels: None,
            created_at: now,
        })
        .await
    }

    /// Cancels an invoice with a credit note of the same amounts.
    ///
    /// # Errors
    ///
    /// Unknown invoice, a credit note, already cancelled, infrastructure.
    pub async fn cancel(&self, id: u64) -> Result<StoredInvoice, InvoiceError> {
        let invoice = self
            .repository
            .find(id)
            .await?
            .ok_or(InvoiceError::NotFound)?;
        if invoice.kind != InvoiceKind::Invoice {
            return Err(InvoiceError::NotCancellable);
        }
        if invoice.cancelled_by.is_some() {
            return Err(InvoiceError::AlreadyCancelled);
        }
        let now = self.clock.now();
        self.store(NewInvoice {
            kind: InvoiceKind::CreditNote,
            booking: invoice.booking,
            issued_on: paris_date(now),
            content: invoice.content.credit_note(&invoice.number),
            cancels: Some(invoice.id),
            created_at: now,
        })
        .await
    }

    async fn store(&self, invoice: NewInvoice) -> Result<StoredInvoice, InvoiceError> {
        match self
            .repository
            .issue(&invoice, self.printer.as_ref())
            .await?
        {
            Issued::Done(stored) => Ok(*stored),
            Issued::AlreadyInvoiced => Err(InvoiceError::AlreadyInvoiced),
            Issued::AlreadyCancelled => Err(InvoiceError::AlreadyCancelled),
        }
    }

    /// Documents of a booking, in the order they were issued.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn of_booking(&self, booking: u64) -> anyhow::Result<Vec<StoredInvoice>> {
        self.repository.of_booking(booking).await
    }

    /// Documents issued in a period.
    ///
    /// # Errors
    ///
    /// Invalid period, infrastructure.
    pub async fn issued_between(
        &self,
        from: Date,
        to: Date,
    ) -> Result<Vec<StoredInvoice>, InvoiceError> {
        if to < from || to - from > Duration::days(MAX_EXPORT_DAYS) {
            return Err(InvoiceError::Invalid(vec![
                "période : la fin après le début, deux ans au plus".to_owned(),
            ]));
        }
        Ok(self.repository.issued_between(from, to).await?)
    }

    /// The documents of a period as a CSV file for the accountant.
    ///
    /// # Errors
    ///
    /// Invalid period, infrastructure.
    pub async fn export(&self, from: Date, to: Date) -> Result<String, InvoiceError> {
        let invoices = self.issued_between(from, to).await?;
        Ok(spreadsheet::file(
            EXPORT_HEADERS,
            invoices.iter().map(export_row),
        ))
    }

    /// The PDF of a document, and its number.
    ///
    /// # Errors
    ///
    /// Unknown document, infrastructure.
    pub async fn pdf(&self, id: u64) -> Result<(String, Vec<u8>), InvoiceError> {
        let invoice = self
            .repository
            .find(id)
            .await?
            .ok_or(InvoiceError::NotFound)?;
        let pdf = self
            .repository
            .pdf(id)
            .await?
            .ok_or(InvoiceError::NotFound)?;
        Ok((invoice.number, pdf))
    }

    /// The PDF of a document of the booking of a tracking link.
    ///
    /// # Errors
    ///
    /// Unknown link or document of another booking, infrastructure.
    pub async fn guest_pdf(&self, token: &str, id: u64) -> Result<(String, Vec<u8>), InvoiceError> {
        let (booking, _) = self.bookings.track(token).await?;
        let invoice = self
            .repository
            .find(id)
            .await?
            .filter(|invoice| invoice.booking == booking.id)
            .ok_or(InvoiceError::NotFound)?;
        let pdf = self
            .repository
            .pdf(invoice.id)
            .await?
            .ok_or(InvoiceError::NotFound)?;
        Ok((invoice.number, pdf))
    }

    /// The alert of the threshold, when the year's turnover reached its share.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn threshold_alert(&self) -> anyhow::Result<Option<ThresholdAlert>> {
        let settings = self.repository.settings().await?;
        let Some(threshold) = settings.threshold else {
            return Ok(None);
        };
        let year = self.today().year();
        let (Ok(from), Ok(to)) = (
            Date::from_calendar_date(year, Month::January, 1),
            Date::from_calendar_date(year, Month::December, 31),
        ) else {
            return Ok(None);
        };
        let turnover = match self.statistics.report(from, to, None).await {
            Ok(report) => report.current.figures.gross,
            Err(StatisticsError::Internal(error)) => return Err(error),
            Err(error) => return Err(anyhow::Error::new(error)),
        };
        let reached =
            u128::from(turnover) * 10_000 >= u128::from(threshold) * u128::from(settings.alert_bp);
        Ok(reached.then_some(ThresholdAlert {
            year,
            threshold,
            turnover,
            alert_bp: settings.alert_bp,
        }))
    }
}

fn messages(errors: &[VatRegimeError]) -> InvoiceError {
    InvoiceError::Invalid(errors.iter().map(ToString::to_string).collect())
}

/// What the invoice of a booking is made from.
fn source(booking: &Booking, issuer: Issuer, regimes: &[VatRegime]) -> InvoiceSource {
    let conditions = &booking.conditions;
    let guest = &booking.guest;
    InvoiceSource {
        issuer,
        guest_name: format!("{} {}", guest.first_name, guest.last_name)
            .trim()
            .to_owned(),
        guest_address: [
            guest.street.clone(),
            format!("{} {}", guest.postcode, guest.town)
                .trim()
                .to_owned(),
            guest.country.clone(),
        ]
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .collect(),
        booking: booking.reference.clone(),
        arrival: booking.arrival,
        departure: booking.departure,
        nights: conditions.nights,
        nights_total: conditions.nights_total,
        discount: conditions.discount,
        promotion: conditions
            .promotion
            .as_ref()
            .map(|promotion| promotion.name.fr.clone()),
        cleaning_fee: conditions.cleaning_fee,
        options: conditions
            .options
            .iter()
            .map(|booked| (booked.option.name.fr.clone(), booked.price))
            .collect(),
        tourist_tax: booking.tourist_tax,
        paid: booking.paid_total,
        regime: booking_regime(booking, regimes),
    }
}

const EXPORT_HEADERS: [&str; 11] = [
    "Numéro",
    "Date",
    "Type",
    "Réservation",
    "Client",
    "HT",
    "TVA",
    "TTC",
    "Taxe de séjour",
    "Annule",
    "Mention",
];

/// Cents, signed, "-11,22".
fn signed(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}", spreadsheet::decimal(cents.unsigned_abs()))
}

fn export_row(invoice: &StoredInvoice) -> [String; 11] {
    let content = &invoice.content;
    [
        spreadsheet::cell(&invoice.number),
        spreadsheet::day(invoice.issued_on),
        spreadsheet::cell(invoice.kind.name()),
        spreadsheet::cell(&content.booking),
        spreadsheet::cell(&content.guest_name),
        signed(content.excluded),
        signed(content.vat),
        signed(content.included),
        signed(content.tourist_tax),
        spreadsheet::cell(content.cancels.as_deref().unwrap_or("")),
        spreadsheet::cell(&content.mention),
    ]
}
