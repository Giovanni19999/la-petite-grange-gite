//! Direct booking use cases (F007, F009, F027): booking from the site, paid by card or offline,
//! the guest's tracking page, the owners' screen (payments, cancellation, details), the
//! payment instructions and the alert when the deposit is late.
//!
//! Prices are always recomputed here ([`QuoteService`]); the dates are locked and checked
//! again by [`BookingRepository::create`] in the transaction that stores the booking and
//! queues its messages.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use base64::Engine;
use time::{Date, Duration, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::calendar::{CottageId, CottageRepository};
use crate::application::channel_manager::ChannelManagerService;
use crate::application::health::BoxFuture;
use crate::application::house_rules::HouseRulesService;
use crate::application::messaging::{DocumentStore, MessagingService, QueuedMessage};
use crate::application::online_payments::Composer;
use crate::application::payment_gateway::{GatewayError, OnlinePaymentRepository, PaymentGateway};
use crate::application::quote::{QuoteError, QuoteResult, QuoteService};
use crate::application::templates::{Layout, StoredTemplate, TemplatesService, content, pick};
use crate::domain::auth::UserId;
use crate::domain::booking::{
    BookedOption, BookingRuleError, BookingStatus, CancelledBy, Conditions, Guest, MAX_MESSAGE,
    MAX_NOTE, PaymentMode, TermsAcceptance, balance_reminder_due, cancellation_text, date_text,
    free_cancellation_until, money_text, refund_due, valid_arrival_time,
};
use crate::domain::calendar::paris_date;
use crate::domain::house_rules::{HouseRules, clock_time};
use crate::domain::messaging::{Channel, Content, MessagingSettings, OutgoingMessage};
use crate::domain::page::{Lang, Localized, sanitize_rich_text};
use crate::domain::payment::{
    PaymentChoice, PaymentStanding, PaymentTerms, TransferStep, checkout_end, payment_terms,
    payment_text,
};
use crate::domain::quote::StayRequest;
use crate::domain::templates::{MessageValues, Recipient, TemplateKind, html_to_text};

/// Largest bank details document.
pub const MAX_DOCUMENT_BYTES: usize = 5 * 1024 * 1024;
/// Most payment methods, and their longest name.
const MAX_METHODS: usize = 20;
const MAX_METHOD: usize = 100;

/// A booking as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booking {
    pub id: u64,
    pub reference: String,
    pub token: String,
    pub status: BookingStatus,
    pub payment_mode: PaymentMode,
    pub lang: Lang,
    pub arrival: Date,
    pub departure: Date,
    pub adults: u8,
    pub children: u8,
    pub guest: Guest,
    /// Expected arrival time, minutes after midnight.
    pub arrival_time: u16,
    pub message: String,
    pub conditions: Conditions,
    /// Tourist tax at the rates in force during the stay, for the guests who came (F011); the
    /// conditions keep the amount announced at booking.
    pub tourist_tax: u64,
    pub paid_total: u64,
    pub created_at: OffsetDateTime,
    pub cancelled_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    pub deposit_alert_sent_at: Option<OffsetDateTime>,
    /// Balance due date in force: the one of the conditions, or the one granted by the owners
    /// (F008); `None` when everything was due at booking.
    pub balance_due: Option<Date>,
    /// Day of the last balance reminder (F008).
    pub balance_reminded_on: Option<Date>,
    pub balance_late_alert_sent_at: Option<OffsetDateTime>,
    /// Who cancelled it (F010).
    pub cancelled_by: Option<CancelledBy>,
    /// Refund due computed at the cancellation (F010).
    pub refund_due: Option<u64>,
    /// Refunds recorded by the owners (F010).
    pub refunded_total: u64,
    /// Until when the dates are held for a payment by card (F027).
    pub hold_until: Option<OffsetDateTime>,
    /// Deadline of a last-minute transfer, and when the guest and the owners were told (F009).
    pub transfer_due: Option<Date>,
    pub transfer_reminded_at: Option<OffsetDateTime>,
    pub transfer_alert_sent_at: Option<OffsetDateTime>,
}

impl Booking {
    /// The deposit is still expected after its due date… or just expected.
    #[must_use]
    pub fn deposit_expected(&self) -> bool {
        self.status.open().is_ok() && self.paid_total < self.conditions.deposit
    }
}

/// A booking to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBooking {
    pub cottage: CottageId,
    pub token: String,
    pub status: BookingStatus,
    pub payment_mode: PaymentMode,
    pub lang: Lang,
    pub stay: StayRequest,
    pub guest: Guest,
    pub arrival_time: u16,
    pub message: String,
    pub conditions: Conditions,
    pub created_at: OffsetDateTime,
    /// First line of the history.
    pub event: String,
    pub hold_until: Option<OffsetDateTime>,
    pub transfer_due: Option<Date>,
}

/// A line of the history of a booking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingEvent {
    pub description: String,
    /// Email of the owner who did it; `None` for the guest or the site.
    pub author: Option<String>,
    pub at: OffsetDateTime,
}

/// A line of history to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    pub description: String,
    pub author: Option<UserId>,
    pub at: OffsetDateTime,
}

/// A payment recorded by the owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    /// A refund to the guest (F010) rather than a payment received.
    pub refund: bool,
    pub amount: u64,
    pub paid_on: Date,
    pub method: String,
    pub note: String,
    pub author: Option<String>,
    pub created_at: OffsetDateTime,
}

/// A payment to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPayment {
    pub amount: u64,
    pub paid_on: Date,
    pub method: String,
    pub note: String,
    pub author: UserId,
    pub created_at: OffsetDateTime,
}

/// A cancellation decided by the owners (F010).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cancellation {
    pub reason: String,
    pub by: CancelledBy,
    pub refund_due: u64,
}

/// What the owners see before confirming a cancellation (F010).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancellationPreview {
    pub paid: u64,
    pub refund_due: u64,
    pub free_until: Date,
    pub policy: String,
}

/// What became of a booking attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(Box<Booking>),
    /// A night is taken by another booking or a blocked period.
    Unavailable,
}

/// Filter of the owners' list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BookingFilter {
    pub status: Option<BookingStatus>,
    /// Stays ending after this date.
    pub from: Option<Date>,
    /// Stays starting before this date.
    pub to: Option<Date>,
}

/// Messages of a new booking, composed once its id and reference are known.
pub type Compose<'a> = dyn Fn(&Booking) -> anyhow::Result<Vec<OutgoingMessage>> + Send + Sync + 'a;

/// Port: bookings in the database.
pub trait BookingRepository: Send + Sync {
    /// Locks the cottage, checks that no booking blocking the dates nor blocked period shares a
    /// night with the stay, gives the next reference of the arrival year, stores the booking,
    /// its first history line and its messages, in one transaction.
    fn create<'a>(
        &'a self,
        booking: &'a NewBooking,
        compose: &'a Compose<'a>,
    ) -> BoxFuture<'a, anyhow::Result<CreateOutcome>>;
    fn find(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<Booking>>>;
    fn by_token<'a>(&'a self, token: &'a str) -> BoxFuture<'a, anyhow::Result<Option<Booking>>>;
    /// Stays to come first, then the past ones.
    fn list<'a>(
        &'a self,
        cottage: CottageId,
        filter: &'a BookingFilter,
        today: Date,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Booking>>>;
    fn payments(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Vec<Payment>>>;
    /// Latest first.
    fn events(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Vec<BookingEvent>>>;
    fn messages(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Vec<QueuedMessage>>>;
    /// Records the payment if the paid total is still `paid_before`, and queues `messages`;
    /// false otherwise.
    fn add_payment<'a>(
        &'a self,
        id: u64,
        payment: &'a NewPayment,
        paid_before: u64,
        status: BookingStatus,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Cancels the booking with the refund due and queues `messages`; false if it is already
    /// cancelled.
    fn cancel<'a>(
        &'a self,
        id: u64,
        cancellation: &'a Cancellation,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Records a refund if the refunded total is still `refunded_before`; false otherwise.
    fn add_refund<'a>(
        &'a self,
        id: u64,
        refund: &'a NewPayment,
        refunded_before: u64,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Replaces the guest's details and arrival time, records the event, queues `messages`.
    fn update_guest<'a>(
        &'a self,
        id: u64,
        guest: &'a Guest,
        arrival_time: u16,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Bookings not cancelled whose stay ends on or after `from` and starts on or before `to`
    /// (F016).
    fn active_stays(
        &self,
        cottage: CottageId,
        from: Date,
        to: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>>;
    /// Queues messages of a booking; when at least one is new, records `event`. True if one
    /// was new.
    fn queue_messages<'a>(
        &'a self,
        id: u64,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Whether a message of the booking has a key starting with `prefix`.
    fn has_message<'a>(&'a self, id: u64, prefix: &'a str) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Confirmed bookings whose deposit is not covered and whose alert was not sent.
    fn deposit_alert_candidates(
        &self,
        cottage: CottageId,
    ) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>>;
    /// Bookings not cancelled whose balance is still expected (F008).
    fn balance_candidates(&self, cottage: CottageId)
    -> BoxFuture<'_, anyhow::Result<Vec<Booking>>>;
    /// Records the balance reminder of `today` and queues its messages; false if a reminder was
    /// already recorded that day.
    fn mark_balance_reminder<'a>(
        &'a self,
        id: u64,
        today: Date,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Marks the late balance alert sent and queues its messages; false if already sent.
    fn mark_balance_late<'a>(
        &'a self,
        id: u64,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Sets a new balance due date, resets the reminders and the late alert; false if the
    /// booking is cancelled.
    fn set_balance_due<'a>(
        &'a self,
        id: u64,
        due: Date,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Bookings waiting for a last-minute transfer (F009).
    fn awaiting_transfer(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<Vec<Booking>>>;
    /// Marks a step of a transfer done and queues its messages; false if it already was.
    fn mark_transfer<'a>(
        &'a self,
        id: u64,
        step: TransferStep,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Sets a new deadline for a transfer and forgets its reminder and alert; false if the
    /// booking does not wait for one any more.
    fn set_transfer_due<'a>(
        &'a self,
        id: u64,
        due: Date,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Marks the alert sent and queues its messages; false if it was already sent.
    fn mark_deposit_alert<'a>(
        &'a self,
        id: u64,
        event: &'a NewEvent,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
}

/// The bank details document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub name: String,
    pub content_type: String,
    /// Name in the private directory.
    pub file: String,
}

/// How to pay offline (house rules screen, F007).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaymentInfo {
    /// Sanitised HTML.
    pub instructions: Localized,
    pub methods: Vec<String>,
    pub document: Option<Document>,
}

/// Port: payment instructions of the cottage.
pub trait PaymentInfoRepository: Send + Sync {
    fn load(&self, cottage: CottageId) -> BoxFuture<'_, anyhow::Result<PaymentInfo>>;
    fn save<'a>(
        &'a self,
        cottage: CottageId,
        info: &'a PaymentInfo,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// The published page of the rental terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermsPage {
    pub id: u64,
    pub slug: Localized,
    pub title: Localized,
    /// Number of its published version.
    pub version: u32,
}

/// Port: pages that can hold the rental terms.
pub trait TermsPages: Send + Sync {
    /// The page if it is published.
    fn published(&self, page: u64) -> BoxFuture<'_, anyhow::Result<Option<TermsPage>>>;
}

/// Port: booking attempts per IP address.
pub trait BookingAttempts: Send + Sync {
    /// Records an attempt and returns how many there were from `ip` since `since`, this one
    /// included; forgets the older ones.
    fn record<'a>(
        &'a self,
        ip: &'a str,
        now: OffsetDateTime,
        since: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<u32>>;
}

/// Technical settings of the bookings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingSettings {
    /// Public address of the site, for the links of the messages.
    pub site_url: String,
    /// Most booking attempts per IP address within `attempt_window`.
    pub max_attempts: u32,
    pub attempt_window: Duration,
}

/// Adapters of the booking use cases.
#[derive(Clone)]
pub struct BookingPorts {
    pub bookings: Arc<dyn BookingRepository>,
    pub payment_info: Arc<dyn PaymentInfoRepository>,
    pub terms: Arc<dyn TermsPages>,
    pub attempts: Arc<dyn BookingAttempts>,
    pub documents: Arc<dyn DocumentStore>,
    pub payments: Arc<dyn PaymentGateway>,
    pub online: Arc<dyn OnlinePaymentRepository>,
    pub cottages: Arc<dyn CottageRepository>,
    pub clock: Arc<dyn Clock>,
}

/// Use cases the bookings rely on.
#[derive(Clone)]
pub struct BookingServices {
    pub quotes: Arc<QuoteService>,
    pub rules: Arc<HouseRulesService>,
    pub messaging: Arc<MessagingService>,
    pub templates: Arc<TemplatesService>,
    /// Reads the platforms' stays just before a booking (F013, F014).
    pub channels: Arc<ChannelManagerService>,
}

impl fmt::Debug for BookingPorts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BookingPorts").finish_non_exhaustive()
    }
}

impl fmt::Debug for BookingServices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BookingServices").finish_non_exhaustive()
    }
}

/// What a visitor sends to book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingRequest {
    pub stay: StayRequest,
    pub lang: Lang,
    pub guest: Guest,
    pub arrival_time: u16,
    pub message: String,
    pub terms_accepted: bool,
    /// May be missing when a single choice is offered.
    pub payment: Option<PaymentChoice>,
}

/// Answer to a booking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingCreated {
    pub reference: String,
    /// Tracking token of the guest's link.
    pub token: String,
    /// Page where the guest pays by card.
    pub payment_url: Option<String>,
}

/// What the booking page shows besides the quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingInfo {
    /// Booking is possible (rental terms page chosen and published).
    pub open: bool,
    pub rules: HouseRules,
    pub instructions: Localized,
    pub document: bool,
    pub terms: Option<TermsPage>,
}

/// A payment typed by the owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentInput {
    pub amount: u64,
    pub paid_on: Date,
    pub method: String,
    pub note: String,
}

/// Everything the detail screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingDetail {
    pub booking: Booking,
    pub payments: Vec<Payment>,
    pub events: Vec<BookingEvent>,
    pub messages: Vec<QueuedMessage>,
}

/// Why a booking use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum BookingError {
    /// Every reason, in French.
    #[error("réservation invalide")]
    Invalid(Vec<String>),
    #[error("ces dates ne sont plus disponibles")]
    Unavailable,
    #[error("la réservation en ligne n'est pas encore ouverte : contactez-nous")]
    Closed,
    #[error("trop de tentatives de réservation, réessayez plus tard")]
    TooManyAttempts,
    #[error("réservation introuvable")]
    NotFound,
    #[error("la réservation vient d'être modifiée : rechargez la page")]
    Changed,
    /// The manual message was already sent for this booking (F016).
    #[error("ce message a déjà été envoyé pour cette réservation")]
    AlreadySent,
    /// The payment provider does not answer or refuses.
    #[error(transparent)]
    Provider(#[from] GatewayError),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<BookingRuleError> for BookingError {
    fn from(error: BookingRuleError) -> Self {
        Self::Invalid(vec![error.to_string()])
    }
}

/// Direct booking use cases.
#[derive(Clone)]
pub struct BookingService {
    pub(crate) ports: BookingPorts,
    pub(crate) services: BookingServices,
    pub(crate) settings: BookingSettings,
}

impl fmt::Debug for BookingService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BookingService").finish_non_exhaustive()
    }
}

/// Random tracking token: 32 bytes, URL-safe base64.
fn new_token() -> String {
    let mut bytes = [0_u8; 32];
    rand::fill(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

impl BookingService {
    #[must_use]
    pub fn new(ports: BookingPorts, services: BookingServices, settings: BookingSettings) -> Self {
        Self {
            ports,
            services,
            settings,
        }
    }

    fn site(&self) -> &str {
        self.settings.site_url.trim_end_matches('/')
    }

    /// Public address of the site.
    #[must_use]
    pub fn site_url(&self) -> &str {
        self.site()
    }

    /// Today in the cottage's time zone.
    #[must_use]
    pub fn today(&self) -> Date {
        paris_date(self.ports.clock.now())
    }

    /// Link of the guest's tracking page.
    #[must_use]
    pub fn tracking_link(&self, booking: &Booking) -> String {
        match booking.lang {
            Lang::Fr => format!("{}/reservation/{}", self.site(), booking.token),
            Lang::En => format!("{}/en/booking/{}", self.site(), booking.token),
        }
    }

    fn review_link(&self, booking: &Booking) -> String {
        match booking.lang {
            Lang::Fr => format!("{}/avis/{}", self.site(), booking.token),
            Lang::En => format!("{}/en/review/{}", self.site(), booking.token),
        }
    }

    pub(crate) fn admin_link(&self, booking: &Booking) -> String {
        format!("{}/admin/reservations/{}", self.site(), booking.id)
    }

    /// Name of the online payment provider (`none`).
    #[must_use]
    pub fn payment_provider(&self) -> &'static str {
        self.ports.payments.name()
    }

    /// The published rental terms page of the rules, if any.
    async fn terms(&self, rules: &HouseRules) -> anyhow::Result<Option<TermsPage>> {
        match rules.terms_page {
            Some(page) => self.ports.terms.published(page).await,
            None => Ok(None),
        }
    }

    /// What the booking page shows besides the quote.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn info(&self) -> anyhow::Result<BookingInfo> {
        let cottage = self.ports.cottages.default_cottage().await?;
        let rules = self.services.rules.rules().await?;
        let payment = self.ports.payment_info.load(cottage.id).await?;
        let terms = self.terms(&rules).await?;
        Ok(BookingInfo {
            open: terms.is_some(),
            rules,
            instructions: payment.instructions,
            document: payment.document.is_some(),
            terms,
        })
    }

    /// The choices of a stay arriving on `arrival` and booked today (F009, F027).
    #[must_use]
    pub fn payment_terms(&self, rules: &HouseRules, arrival: Date) -> PaymentTerms {
        payment_terms(rules, arrival, self.today(), self.pays_online())
    }

    /// Books a stay from the site. Paid by card, it is confirmed once the provider says so
    /// (F027); otherwise at once, paid offline (ADR-0020), or by a transfer within a few days
    /// when it is last minute (F009).
    ///
    /// # Errors
    ///
    /// Too many attempts, booking closed, invalid details, stay or payment choice, dates
    /// taken meanwhile, payment provider unavailable, infrastructure.
    pub async fn create(
        &self,
        request: BookingRequest,
        ip: IpAddr,
    ) -> Result<BookingCreated, BookingError> {
        let now = self.ports.clock.now();
        let attempts = self
            .ports
            .attempts
            .record(&ip.to_string(), now, now - self.settings.attempt_window)
            .await?;
        if attempts > self.settings.max_attempts {
            return Err(BookingError::TooManyAttempts);
        }
        let cottage = self.ports.cottages.default_cottage().await?;
        let rules = self.services.rules.rules().await?;
        let Some(terms) = self.terms(&rules).await? else {
            return Err(BookingError::Closed);
        };

        // F014: the platforms' latest stays, read again; a platform that cannot be read does
        // not stop the booking (the owners are told).
        let unchecked = self.services.channels.refresh_before_booking().await;
        let (guest, quoted, message) = self.checked(&request, &rules).await?;
        let payment_terms = self.payment_terms(&rules, request.stay.arrival);
        let choice = chosen(request.payment, &payment_terms)?;
        let payment = self.ports.payment_info.load(cottage.id).await?;
        let hold_minutes = rules.payment_hold_minutes;
        let conditions = conditions_of(
            &quoted,
            rules,
            payment.instructions.clone(),
            TermsAcceptance {
                page: terms.id,
                version: terms.version,
                accepted_at: now,
            },
        );
        let mut booking = NewBooking {
            cottage: cottage.id,
            token: new_token(),
            status: BookingStatus::Confirmed,
            payment_mode: PaymentMode::Offline,
            lang: request.lang,
            stay: request.stay,
            guest,
            arrival_time: request.arrival_time,
            message,
            conditions,
            created_at: now,
            event: "Réservation faite en ligne par le voyageur, confirmée (paiement hors ligne)"
                .to_owned(),
            hold_until: None,
            transfer_due: None,
        };
        match choice {
            PaymentChoice::Offline => {}
            PaymentChoice::Card => {
                booking.status = BookingStatus::PendingPayment;
                booking.payment_mode = PaymentMode::Online;
                booking.hold_until = Some(checkout_end(now, hold_minutes));
                "Réservation commencée par le voyageur, paiement par carte en cours"
                    .clone_into(&mut booking.event);
            }
            PaymentChoice::Transfer => {
                booking.status = BookingStatus::AwaitingTransfer;
                booking.transfer_due = payment_terms.transfer_due;
                "Réservation de dernière minute faite en ligne par le voyageur, virement attendu"
                    .clone_into(&mut booking.event);
            }
        }
        let composer = self.composer().await?;
        let compose = |booking: &Booking| self.created_messages(booking, &composer);
        let created = match self.ports.bookings.create(&booking, &compose).await? {
            CreateOutcome::Created(created) => created,
            CreateOutcome::Unavailable => return Err(BookingError::Unavailable),
        };
        tracing::info!(booking = created.id, "direct booking created");
        let payment_url = if let Some(until) = created.hold_until {
            Some(self.first_checkout(&created, until, now).await?)
        } else {
            self.tell_unchecked(&created, &unchecked, &composer.settings)
                .await;
            None
        };
        Ok(BookingCreated {
            reference: created.reference,
            token: created.token,
            payment_url,
        })
    }

    /// Opens the payment page of a booking just made; if it cannot be, the dates are free
    /// again at once.
    async fn first_checkout(
        &self,
        booking: &Booking,
        until: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<String, BookingError> {
        let opened = self
            .open_checkout(booking, booking.conditions.deposit, until, now)
            .await;
        if opened.is_err() {
            self.ports.online.release_booking(booking.id, now).await?;
        }
        opened
    }

    /// Messages of a booking just made: none while the guest is paying by card.
    fn created_messages(
        &self,
        booking: &Booking,
        composer: &Composer,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        let kind = match booking.status {
            BookingStatus::PendingPayment => return Ok(Vec::new()),
            BookingStatus::AwaitingTransfer => TemplateKind::TransferWaiting,
            _ => TemplateKind::BookingConfirmed,
        };
        let mut messages = self.compose_with(booking, kind, composer)?;
        composer.attach(&mut messages);
        messages.extend(self.compose_with(booking, TemplateKind::NewBooking, composer)?);
        Ok(messages)
    }

    /// Tells the owners which platforms could not be read before a booking (F014).
    pub(crate) async fn tell_unchecked(
        &self,
        booking: &Booking,
        platforms: &[String],
        settings: &MessagingSettings,
    ) {
        if platforms.is_empty() {
            return;
        }
        let names = platforms.join(", ");
        for to in &settings.owner_emails {
            let message = OutgoingMessage {
                key: format!("booking:{}:unchecked:{to}", booking.id),
                recipient: to.clone(),
                content: Content::Email {
                    subject: format!("Vérifiez {names} pour la réservation {}", booking.reference),
                    text: format!(
                        "Le calendrier de {names} n'a pas pu être lu juste avant la réservation {}                          (du {} au {}). Vérifiez sur {names} que ces dates sont libres et bloquez-les : {}",
                        booking.reference,
                        date_text(booking.arrival, Lang::Fr),
                        date_text(booking.departure, Lang::Fr),
                        self.admin_link(booking)
                    ),
                    html: None,
                    attachments: Vec::new(),
                    reply_to: None,
                },
            };
            if let Err(error) = self.services.messaging.queue(&message).await {
                tracing::error!(%error, "cannot tell the owners about an unchecked platform");
            }
        }
    }

    /// The guest's details cleaned, the quote recomputed and the message trimmed, or every
    /// reason to refuse the booking.
    async fn checked(
        &self,
        request: &BookingRequest,
        rules: &HouseRules,
    ) -> Result<(Guest, QuoteResult, String), BookingError> {
        let mut errors = Vec::new();
        if !request.terms_accepted {
            errors.push(BookingRuleError::TermsNotAccepted.to_string());
        }
        let guest = match request.guest.clone().validated() {
            Ok(guest) => Some(guest),
            Err(guest_errors) => {
                errors.extend(guest_errors.iter().map(ToString::to_string));
                None
            }
        };
        if !valid_arrival_time(request.arrival_time, rules) {
            errors.push(BookingRuleError::ArrivalTime(rules.arrival_from).to_string());
        }
        let message = request.message.trim().to_owned();
        if message.chars().count() > MAX_MESSAGE {
            errors.push(BookingRuleError::MessageTooLong.to_string());
        }
        let quoted = match self.services.quotes.quote(request.stay.clone()).await {
            Ok(quoted) => Some(quoted),
            Err(QuoteError::Refused(reasons)) => {
                errors.extend(reasons.iter().map(ToString::to_string));
                None
            }
            Err(QuoteError::BadRange(reason)) => {
                errors.push(reason);
                None
            }
            Err(QuoteError::Internal(error)) => return Err(BookingError::Internal(error)),
        };
        match (guest, quoted, errors.is_empty()) {
            (Some(guest), Some(quoted), true) => Ok((guest, quoted, message)),
            _ => Err(BookingError::Invalid(errors)),
        }
    }

    /// Messages of a template for a booking: to the guest (their email and phone) or to the
    /// owners (the notification addresses and phones of F025).
    pub(crate) fn compose(
        &self,
        booking: &Booking,
        kind: TemplateKind,
        templates: &[StoredTemplate],
        settings: &MessagingSettings,
        layout: &Layout,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        self.compose_template(
            booking,
            kind.as_str(),
            kind.recipient(),
            templates,
            settings,
            layout,
        )
    }

    /// Messages of any template for a booking (F016), keyed by booking, template, channel and
    /// recipient.
    pub(crate) fn compose_template(
        &self,
        booking: &Booking,
        code: &str,
        recipient: Recipient,
        templates: &[StoredTemplate],
        settings: &MessagingSettings,
        layout: &Layout,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        let guest = recipient == Recipient::Guest;
        let lang = if guest { booking.lang } else { Lang::Fr };
        let values = self.values(booking, lang);
        let mut messages = Vec::new();
        for channel in [Channel::Email, Channel::Sms] {
            let Some(template) = pick(templates, code, channel, lang) else {
                continue;
            };
            let recipients: Vec<String> = match (guest, channel) {
                (true, Channel::Email) => vec![booking.guest.email.clone()],
                (true, Channel::Sms) => vec![booking.guest.phone.clone()],
                (false, Channel::Email) => settings.owner_emails.clone(),
                (false, Channel::Sms) => settings.owner_phones.clone(),
            };
            let content = content(template, &values, layout)?;
            for recipient in recipients {
                messages.push(OutgoingMessage {
                    key: format!(
                        "booking:{}:{code}:{}:{recipient}",
                        booking.id,
                        channel.as_str()
                    ),
                    recipient,
                    content: content.clone(),
                });
            }
        }
        Ok(messages)
    }

    /// Values of the variables for a booking, formatted in `lang`.
    #[must_use]
    pub fn values(&self, booking: &Booking, lang: Lang) -> MessageValues {
        let conditions = &booking.conditions;
        let english = lang == Lang::En;
        let at_booking = if english {
            "at booking"
        } else {
            "à la réservation"
        };
        let none = if english { "(none)" } else { "(aucun)" };
        let money = |cents| money_text(cents, lang);
        let texts = [
            ("voyageur.prenom", booking.guest.first_name.clone()),
            ("voyageur.nom", booking.guest.last_name.clone()),
            ("voyageur.email", booking.guest.email.clone()),
            ("voyageur.telephone", booking.guest.phone.clone()),
            (
                "voyageur.message",
                if booking.message.is_empty() {
                    none.to_owned()
                } else {
                    booking.message.clone()
                },
            ),
            ("sejour.reference", booking.reference.clone()),
            ("sejour.arrivee", date_text(booking.arrival, lang)),
            ("sejour.depart", date_text(booking.departure, lang)),
            ("sejour.nuits", conditions.nights.to_string()),
            (
                "sejour.voyageurs",
                (u16::from(booking.adults) + u16::from(booking.children)).to_string(),
            ),
            ("sejour.heure_arrivee", clock_time(booking.arrival_time)),
            ("sejour.paiement", payment_text(&standing(booking), lang)),
            ("montants.total", money(conditions.stay_total)),
            ("montants.paye", money(booking.paid_total)),
            (
                "montants.virement_echeance",
                booking
                    .transfer_due
                    .map_or_else(|| none.to_owned(), |due| date_text(due, lang)),
            ),
            ("montants.acompte", money(conditions.deposit)),
            ("montants.acompte_echeance", at_booking.to_owned()),
            ("montants.solde", money(conditions.balance)),
            (
                "montants.solde_echeance",
                match booking.balance_due {
                    Some(date) if english => format!("on {}", date_text(date, lang)),
                    Some(date) => format!("le {}", date_text(date, lang)),
                    None => at_booking.to_owned(),
                },
            ),
            ("montants.taxe_sejour", money(booking.tourist_tax)),
            (
                "montants.reste_a_payer",
                money(conditions.stay_total.saturating_sub(booking.paid_total)),
            ),
            (
                "montants.remboursement",
                money(booking.refund_due.unwrap_or(0)),
            ),
            (
                "regles.annulation",
                cancellation_text(&conditions.rules, booking.arrival, lang),
            ),
            (
                "regles.heure_arrivee",
                clock_time(conditions.rules.arrival_from),
            ),
            (
                "regles.heure_depart",
                clock_time(conditions.rules.departure_before),
            ),
            ("lien_suivi", self.tracking_link(booking)),
            ("lien_avis", self.review_link(booking)),
            ("lien_admin", self.admin_link(booking)),
        ];
        MessageValues {
            texts: texts.into_iter().collect(),
            payment_html: conditions.payment_instructions.get(lang).to_owned(),
        }
    }

    /// The guest's booking, from the token of their link.
    ///
    /// # Errors
    ///
    /// Unknown token, infrastructure.
    pub async fn track(&self, token: &str) -> Result<(Booking, bool), BookingError> {
        let booking = self
            .ports
            .bookings
            .by_token(token)
            .await?
            .ok_or(BookingError::NotFound)?;
        let changeable = self.arrival_time_changeable(&booking);
        Ok((booking, changeable))
    }

    fn arrival_time_changeable(&self, booking: &Booking) -> bool {
        booking.status.open().is_ok() && paris_date(self.ports.clock.now()) < booking.arrival
    }

    /// The guest changes their expected arrival time; the owners get an email.
    ///
    /// # Errors
    ///
    /// Unknown token, cancelled booking, arrival day reached, invalid time, infrastructure.
    pub async fn change_arrival_time(&self, token: &str, minutes: u16) -> Result<(), BookingError> {
        let (booking, changeable) = self.track(token).await?;
        booking.status.open()?;
        if !changeable {
            return Err(BookingRuleError::TooLateToChange.into());
        }
        if !valid_arrival_time(minutes, &booking.conditions.rules) {
            return Err(
                BookingRuleError::ArrivalTime(booking.conditions.rules.arrival_from).into(),
            );
        }
        if minutes == booking.arrival_time {
            return Ok(());
        }
        let now = self.ports.clock.now();
        let description = format!(
            "Heure d'arrivée changée par le voyageur : {} → {}",
            clock_time(booking.arrival_time),
            clock_time(minutes)
        );
        let settings = self.services.messaging.settings().await?;
        let text = format!(
            "{description}.\n\nRéservation {} ({} {}, du {} au {}) : {}",
            booking.reference,
            booking.guest.first_name,
            booking.guest.last_name,
            date_text(booking.arrival, Lang::Fr),
            date_text(booking.departure, Lang::Fr),
            self.admin_link(&booking)
        );
        let messages: Vec<OutgoingMessage> = settings
            .owner_emails
            .iter()
            .map(|address| OutgoingMessage {
                key: format!(
                    "booking:{}:arrival_time:{}:{address}",
                    booking.id,
                    now.unix_timestamp_nanos()
                ),
                recipient: address.clone(),
                content: Content::Email {
                    subject: format!("Heure d'arrivée changée : {}", booking.reference),
                    text: text.clone(),
                    html: None,
                    attachments: Vec::new(),
                    reply_to: None,
                },
            })
            .collect();
        self.ports
            .bookings
            .update_guest(
                booking.id,
                &booking.guest,
                minutes,
                &NewEvent {
                    description,
                    author: None,
                    at: now,
                },
                &messages,
            )
            .await?;
        Ok(())
    }

    /// The owners' list.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn list(&self, filter: BookingFilter) -> anyhow::Result<Vec<Booking>> {
        let cottage = self.ports.cottages.default_cottage().await?;
        let today = paris_date(self.ports.clock.now());
        self.ports.bookings.list(cottage.id, &filter, today).await
    }

    /// Detail of a booking for the owners.
    ///
    /// # Errors
    ///
    /// Unknown booking, infrastructure.
    pub async fn detail(&self, id: u64) -> Result<BookingDetail, BookingError> {
        let booking = self.find(id).await?;
        Ok(BookingDetail {
            payments: self.ports.bookings.payments(id).await?,
            events: self.ports.bookings.events(id).await?,
            messages: self.ports.bookings.messages(id).await?,
            booking,
        })
    }

    pub(crate) async fn find(&self, id: u64) -> Result<Booking, BookingError> {
        self.ports
            .bookings
            .find(id)
            .await?
            .ok_or(BookingError::NotFound)
    }

    /// The owners record a payment received; the status follows the paid total.
    ///
    /// # Errors
    ///
    /// Unknown or cancelled booking, invalid payment, concurrent change, infrastructure.
    pub async fn record_payment(
        &self,
        id: u64,
        input: PaymentInput,
        author: UserId,
    ) -> Result<BookingStatus, BookingError> {
        let mut booking = self.find(id).await?;
        booking.status.open()?;
        let cottage = self.ports.cottages.default_cottage().await?;
        let methods = self.ports.payment_info.load(cottage.id).await?.methods;
        let method = input.method.trim().to_owned();
        let note = input.note.trim().to_owned();
        let mut errors = Vec::new();
        if input.amount == 0 {
            errors.push(BookingRuleError::AmountZero.to_string());
        }
        if !methods.contains(&method) {
            errors.push(BookingRuleError::UnknownMethod(method.clone()).to_string());
        }
        if note.chars().count() > MAX_NOTE {
            errors.push(BookingRuleError::NoteTooLong.to_string());
        }
        if !errors.is_empty() {
            return Err(BookingError::Invalid(errors));
        }
        // The guest must not pay by card what the owners are recording.
        self.close_checkout(id).await?;
        let before = self.find(id).await?;
        if before.paid_total != booking.paid_total {
            return Err(BookingError::Changed);
        }
        let status = booking.status.after_payment(
            booking.paid_total + input.amount,
            booking.conditions.deposit,
            booking.conditions.stay_total,
        );
        let transferred =
            booking.status == BookingStatus::AwaitingTransfer && status == BookingStatus::Paid;
        booking.paid_total += input.amount;
        booking.status = status;
        let messages = if transferred {
            let composer = self.composer().await?;
            self.compose_with(&booking, TemplateKind::BookingPaid, &composer)?
        } else {
            Vec::new()
        };
        let now = self.ports.clock.now();
        let description = format!(
            "Paiement reçu : {} par {} le {} (réservation {})",
            money_text(input.amount, Lang::Fr),
            method,
            date_text(input.paid_on, Lang::Fr),
            status.label()
        );
        let recorded = self
            .ports
            .bookings
            .add_payment(
                id,
                &NewPayment {
                    amount: input.amount,
                    paid_on: input.paid_on,
                    method,
                    note,
                    author,
                    created_at: now,
                },
                before.paid_total,
                status,
                &NewEvent {
                    description,
                    author: Some(author),
                    at: now,
                },
                &messages,
            )
            .await?;
        if recorded {
            Ok(status)
        } else {
            Err(BookingError::Changed)
        }
    }

    /// The owners cancel a booking: its nights are free at once (refunds are done offline).
    ///
    /// # Errors
    ///
    /// Unknown or already cancelled booking, missing reason, infrastructure.
    pub async fn cancel(
        &self,
        id: u64,
        reason: &str,
        by: CancelledBy,
        notify_guest: bool,
        author: UserId,
    ) -> Result<(), BookingError> {
        let reason = reason.trim();
        if reason.is_empty() || reason.chars().count() > MAX_NOTE {
            return Err(BookingRuleError::CancelReason.into());
        }
        self.find(id).await?.status.open()?;
        self.close_checkout(id).await?;
        let mut booking = self.find(id).await?;
        let now = self.ports.clock.now();
        let refund = refund_due(
            &booking.conditions.rules,
            booking.paid_total,
            booking.arrival,
            paris_date(now),
            by,
        );
        booking.refund_due = Some(refund);
        let messages = if notify_guest {
            let cottage = self.ports.cottages.default_cottage().await?;
            let settings = self.services.messaging.settings().await?;
            let templates = self.services.templates.list().await?;
            let layout = Layout {
                cottage: cottage.name,
                site_url: self.settings.site_url.clone(),
            };
            self.compose(
                &booking,
                TemplateKind::BookingCancelled,
                &templates,
                &settings,
                &layout,
            )?
        } else {
            Vec::new()
        };
        let who = match by {
            CancelledBy::Guest => "à la demande du voyageur",
            CancelledBy::Owners => "par les propriétaires",
        };
        let told = if notify_guest {
            "voyageur prévenu"
        } else {
            "voyageur non prévenu"
        };
        let cancelled = self
            .ports
            .bookings
            .cancel(
                id,
                &Cancellation {
                    reason: reason.to_owned(),
                    by,
                    refund_due: refund,
                },
                &NewEvent {
                    description: format!(
                        "Réservation annulée {who} : {reason} (remboursement dû : {}, {told})",
                        money_text(refund, Lang::Fr)
                    ),
                    author: Some(author),
                    at: now,
                },
                &messages,
            )
            .await?;
        if cancelled {
            Ok(())
        } else {
            Err(BookingRuleError::Cancelled.into())
        }
    }

    /// The refund that a cancellation today would give (F010).
    ///
    /// # Errors
    ///
    /// Unknown booking, infrastructure.
    pub async fn cancellation_preview(
        &self,
        id: u64,
        by: CancelledBy,
    ) -> Result<CancellationPreview, BookingError> {
        let booking = self.find(id).await?;
        let rules = &booking.conditions.rules;
        Ok(CancellationPreview {
            paid: booking.paid_total,
            refund_due: refund_due(
                rules,
                booking.paid_total,
                booking.arrival,
                paris_date(self.ports.clock.now()),
                by,
            ),
            free_until: free_cancellation_until(rules, booking.arrival),
            policy: cancellation_text(rules, booking.arrival, Lang::Fr),
        })
    }

    /// The owners record a refund made to the guest (F010): never more than what was received.
    ///
    /// # Errors
    ///
    /// Unknown booking, invalid refund, concurrent change, infrastructure.
    pub async fn record_refund(
        &self,
        id: u64,
        input: PaymentInput,
        author: UserId,
    ) -> Result<u64, BookingError> {
        let booking = self.find(id).await?;
        let note = input.note.trim().to_owned();
        let method = input.method.trim().to_owned();
        let mut errors = Vec::new();
        if input.amount == 0 {
            errors.push(BookingRuleError::AmountZero.to_string());
        }
        if booking.refunded_total + input.amount > booking.paid_total {
            errors.push(format!(
                "remboursement : au plus {} (ce qui a été reçu et pas encore remboursé)",
                money_text(booking.paid_total - booking.refunded_total, Lang::Fr)
            ));
        }
        if method.is_empty() || method.chars().count() > 100 {
            errors.push("indiquez comment le remboursement a été fait".to_owned());
        }
        if note.chars().count() > MAX_NOTE {
            errors.push(BookingRuleError::NoteTooLong.to_string());
        }
        if !errors.is_empty() {
            return Err(BookingError::Invalid(errors));
        }
        let now = self.ports.clock.now();
        let gesture = booking
            .refund_due
            .is_none_or(|due| booking.refunded_total + input.amount > due);
        let description = format!(
            "Remboursement fait : {} par {} le {}{}",
            money_text(input.amount, Lang::Fr),
            method,
            date_text(input.paid_on, Lang::Fr),
            if gesture { " (geste commercial)" } else { "" }
        );
        let recorded = self
            .ports
            .bookings
            .add_refund(
                id,
                &NewPayment {
                    amount: input.amount,
                    paid_on: input.paid_on,
                    method,
                    note,
                    author,
                    created_at: now,
                },
                booking.refunded_total,
                &NewEvent {
                    description,
                    author: Some(author),
                    at: now,
                },
            )
            .await?;
        if recorded {
            Ok(booking.refunded_total + input.amount)
        } else {
            Err(BookingError::Changed)
        }
    }

    /// The owners correct the guest's details or expected arrival time.
    ///
    /// # Errors
    ///
    /// Unknown booking, invalid details, infrastructure.
    pub async fn update_guest(
        &self,
        id: u64,
        guest: Guest,
        arrival_time: u16,
        author: UserId,
    ) -> Result<(), BookingError> {
        let booking = self.find(id).await?;
        let mut errors = Vec::new();
        let guest = match guest.validated() {
            Ok(guest) => Some(guest),
            Err(guest_errors) => {
                errors.extend(guest_errors.iter().map(ToString::to_string));
                None
            }
        };
        if !valid_arrival_time(arrival_time, &booking.conditions.rules) {
            errors.push(
                BookingRuleError::ArrivalTime(booking.conditions.rules.arrival_from).to_string(),
            );
        }
        let (Some(guest), true) = (guest, errors.is_empty()) else {
            return Err(BookingError::Invalid(errors));
        };
        self.ports
            .bookings
            .update_guest(
                id,
                &guest,
                arrival_time,
                &NewEvent {
                    description: "Coordonnées du voyageur modifiées".to_owned(),
                    author: Some(author),
                    at: self.ports.clock.now(),
                },
                &[],
            )
            .await?;
        Ok(())
    }

    /// Alerts the owners, once, of every confirmed booking whose deposit is not received
    /// after the delay of the house rules; returns how many alerts were queued.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn alert_late_deposits(&self) -> anyhow::Result<usize> {
        let now = self.ports.clock.now();
        let cottage = self.ports.cottages.default_cottage().await?;
        let rules = self.services.rules.rules().await?;
        let delay = Duration::days(i64::from(rules.deposit_alert_days));
        let late: Vec<Booking> = self
            .ports
            .bookings
            .deposit_alert_candidates(cottage.id)
            .await?
            .into_iter()
            .filter(|booking| booking.deposit_expected() && booking.created_at + delay <= now)
            .collect();
        if late.is_empty() {
            return Ok(0);
        }
        let settings = self.services.messaging.settings().await?;
        let templates = self.services.templates.list().await?;
        let layout = Layout {
            cottage: cottage.name.clone(),
            site_url: self.settings.site_url.clone(),
        };
        let mut alerted = 0;
        for booking in late {
            let messages = self.compose(
                &booking,
                TemplateKind::DepositLate,
                &templates,
                &settings,
                &layout,
            )?;
            let event = NewEvent {
                description: "Alerte aux propriétaires : acompte non reçu".to_owned(),
                author: None,
                at: now,
            };
            if self
                .ports
                .bookings
                .mark_deposit_alert(booking.id, &event, &messages)
                .await?
            {
                alerted += 1;
            }
        }
        Ok(alerted)
    }

    /// Sends the balance reminders due today to the guests and alerts the owners once of
    /// every late balance (F008); returns how many messages were recorded.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn remind_balances(&self) -> anyhow::Result<usize> {
        let now = self.ports.clock.now();
        let today = paris_date(now);
        let cottage = self.ports.cottages.default_cottage().await?;
        let rules = self.services.rules.rules().await?;
        let candidates = self.ports.bookings.balance_candidates(cottage.id).await?;
        if candidates.is_empty() {
            return Ok(0);
        }
        let settings = self.services.messaging.settings().await?;
        let templates = self.services.templates.list().await?;
        let layout = Layout {
            cottage: cottage.name.clone(),
            site_url: self.settings.site_url.clone(),
        };
        let mut recorded = 0;
        for booking in candidates {
            let Some(due) = booking.balance_due else {
                continue;
            };
            if balance_reminder_due(
                today,
                due,
                rules.balance_reminder_days,
                rules.balance_reminder_interval,
                booking.balance_reminded_on,
            ) {
                let messages = self
                    .compose(
                        &booking,
                        TemplateKind::BalanceReminder,
                        &templates,
                        &settings,
                        &layout,
                    )?
                    .into_iter()
                    .map(|mut message| {
                        message.key = format!("{}:{today}", message.key);
                        message
                    })
                    .collect::<Vec<_>>();
                let event = NewEvent {
                    description: "Rappel de solde envoyé au voyageur".to_owned(),
                    author: None,
                    at: now,
                };
                if self
                    .ports
                    .bookings
                    .mark_balance_reminder(booking.id, today, &event, &messages)
                    .await?
                {
                    recorded += 1;
                }
            }
            if today > due && booking.balance_late_alert_sent_at.is_none() {
                let messages = self
                    .compose(
                        &booking,
                        TemplateKind::BalanceLate,
                        &templates,
                        &settings,
                        &layout,
                    )?
                    .into_iter()
                    .map(|mut message| {
                        message.key = format!("{}:{due}", message.key);
                        message
                    })
                    .collect::<Vec<_>>();
                let event = NewEvent {
                    description: "Alerte aux propriétaires : solde non reçu".to_owned(),
                    author: None,
                    at: now,
                };
                if self
                    .ports
                    .bookings
                    .mark_balance_late(booking.id, &event, &messages)
                    .await?
                {
                    recorded += 1;
                }
            }
        }
        Ok(recorded)
    }

    /// The owners grant more time to pay the balance (F008) or a last-minute transfer (F009).
    ///
    /// # Errors
    ///
    /// Unknown or cancelled booking, date before today or after the arrival, infrastructure.
    pub async fn grant_more_time(
        &self,
        id: u64,
        due: Date,
        author: UserId,
    ) -> Result<(), BookingError> {
        let booking = self.find(id).await?;
        booking.status.open()?;
        let today = paris_date(self.ports.clock.now());
        if due < today || due > booking.arrival {
            return Err(BookingRuleError::BalanceDue.into());
        }
        let transfer = booking.status == BookingStatus::AwaitingTransfer;
        let (what, previous) = if transfer {
            ("virement", booking.transfer_due)
        } else {
            ("solde", booking.balance_due)
        };
        let description = format!(
            "Délai accordé pour le {what} : {} → {}",
            previous.map_or_else(
                || "à la réservation".to_owned(),
                |date| date_text(date, Lang::Fr)
            ),
            date_text(due, Lang::Fr)
        );
        let event = NewEvent {
            description,
            author: Some(author),
            at: self.ports.clock.now(),
        };
        let bookings = &self.ports.bookings;
        let changed = if transfer {
            bookings.set_transfer_due(id, due, &event).await?
        } else {
            bookings.set_balance_due(id, due, &event).await?
        };
        if changed {
            Ok(())
        } else {
            Err(BookingRuleError::Cancelled.into())
        }
    }

    /// Payment instructions, methods and document.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn payment_info(&self) -> anyhow::Result<PaymentInfo> {
        let cottage = self.ports.cottages.default_cottage().await?;
        self.ports.payment_info.load(cottage.id).await
    }

    /// Replaces the payment instructions (sanitised) and methods.
    ///
    /// # Errors
    ///
    /// Invalid methods, infrastructure.
    pub async fn update_payment_info(
        &self,
        instructions: Localized,
        methods: Vec<String>,
    ) -> Result<(), BookingError> {
        let mut cleaned: Vec<String> = Vec::new();
        let mut errors = Vec::new();
        for method in methods {
            let method = method.trim().to_owned();
            if method.is_empty() {
                continue;
            }
            if method.chars().count() > MAX_METHOD {
                errors.push(format!(
                    "mode de paiement : {MAX_METHOD} caractères au maximum"
                ));
            } else if !cleaned.contains(&method) {
                cleaned.push(method);
            }
        }
        if cleaned.is_empty() {
            errors.push("indiquez au moins un mode de paiement".to_owned());
        }
        if cleaned.len() > MAX_METHODS {
            errors.push(format!("{MAX_METHODS} modes de paiement au maximum"));
        }
        if !errors.is_empty() {
            return Err(BookingError::Invalid(errors));
        }
        let clean_html = |html: &str| {
            let html = sanitize_rich_text(html);
            if html_to_text(&html).trim().is_empty() {
                String::new()
            } else {
                html
            }
        };
        let cottage = self.ports.cottages.default_cottage().await?;
        let mut info = self.ports.payment_info.load(cottage.id).await?;
        info.instructions = Localized {
            fr: clean_html(&instructions.fr),
            en: clean_html(&instructions.en),
        };
        info.methods = cleaned;
        self.ports.payment_info.save(cottage.id, &info).await?;
        Ok(())
    }

    /// Stores the bank details document (PDF or image), replacing the previous one.
    ///
    /// # Errors
    ///
    /// Not a PDF nor an image, too large, infrastructure.
    pub async fn set_document(&self, name: &str, bytes: &[u8]) -> Result<(), BookingError> {
        if bytes.len() > MAX_DOCUMENT_BYTES {
            return Err(BookingError::Invalid(vec![format!(
                "document : {} Mo au maximum",
                MAX_DOCUMENT_BYTES / 1024 / 1024
            )]));
        }
        let Some((extension, content_type)) = document_kind(bytes) else {
            return Err(BookingError::Invalid(vec![
                "document : un PDF ou une image (JPEG, PNG, WebP)".to_owned(),
            ]));
        };
        let stem: String = name
            .rsplit_once('.')
            .map_or(name, |(stem, _)| stem)
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .take(100)
            .collect();
        let stem = if stem.trim().is_empty() {
            "RIB".to_owned()
        } else {
            stem.trim().to_owned()
        };
        let file = self.ports.documents.save(bytes, extension).await?;
        let cottage = self.ports.cottages.default_cottage().await?;
        let mut info = self.ports.payment_info.load(cottage.id).await?;
        let previous = info.document.replace(Document {
            name: format!("{stem}.{extension}"),
            content_type: content_type.to_owned(),
            file,
        });
        self.ports.payment_info.save(cottage.id, &info).await?;
        if let Some(previous) = previous {
            self.remove_file_later(previous.file);
        }
        Ok(())
    }

    /// Removes the bank details document.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn remove_document(&self) -> anyhow::Result<()> {
        let cottage = self.ports.cottages.default_cottage().await?;
        let mut info = self.ports.payment_info.load(cottage.id).await?;
        if let Some(previous) = info.document.take() {
            self.ports.payment_info.save(cottage.id, &info).await?;
            self.remove_file_later(previous.file);
        }
        Ok(())
    }

    /// The bank details document, for the owners to check it.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn document(&self) -> anyhow::Result<Option<(Document, Vec<u8>)>> {
        let info = self.payment_info().await?;
        let Some(document) = info.document else {
            return Ok(None);
        };
        Ok(self
            .ports
            .documents
            .read(&document.file)
            .await?
            .map(|bytes| (document, bytes)))
    }

    /// Queued emails may still attach an old document: it is kept a day before removal.
    fn remove_file_later(&self, file: String) {
        let documents = self.ports.documents.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
            if let Err(error) = documents.delete(&file).await {
                tracing::warn!(%error, "cannot remove an old document");
            }
        });
    }
}

/// The payment choice of the guest, checked against what is offered for the stay.
fn chosen(
    asked: Option<PaymentChoice>,
    terms: &PaymentTerms,
) -> Result<PaymentChoice, BookingRuleError> {
    match (asked, terms.choices.as_slice()) {
        (_, []) => Err(BookingRuleError::TooLateToPay),
        (None, [only]) => Ok(*only),
        (None, _) => Err(BookingRuleError::PaymentNotChosen),
        (Some(choice), choices) if choices.contains(&choice) => Ok(choice),
        (Some(_), _) => Err(BookingRuleError::PaymentNotOffered),
    }
}

/// Where the payment of a booking stands.
fn standing(booking: &Booking) -> PaymentStanding {
    PaymentStanding {
        status: booking.status,
        paid: booking.paid_total,
        deposit: booking.conditions.deposit,
        stay_total: booking.conditions.stay_total,
        balance_due: booking.balance_due,
        transfer_due: booking.transfer_due,
    }
}

/// Copy of the quote, rules, payment instructions and terms in force, kept on the booking.
fn conditions_of(
    quoted: &QuoteResult,
    rules: HouseRules,
    payment_instructions: Localized,
    terms: TermsAcceptance,
) -> Conditions {
    let quote = &quoted.quote;
    Conditions {
        nights: quote.nights,
        nights_total: quote.nights_total,
        discount: quote.discount,
        promotion: quoted.promotion.clone(),
        cleaning_fee: quote.cleaning_fee,
        options: quoted
            .options
            .iter()
            .filter(|(quoted, _)| quoted.selected)
            .map(|(quoted, option)| BookedOption {
                option: option.clone(),
                price: quoted.price,
            })
            .collect(),
        options_total: quote.options_total,
        stay_total: quote.stay_total,
        deposit: quote.deposit,
        balance: quote.balance,
        balance_due: quote.balance_due,
        tourist_tax: quote.tourist_tax,
        rules,
        payment_instructions,
        terms,
        vat: Some(quoted.vat.clone()),
    }
}

/// Extension and content type of a PDF or an image, from its first bytes.
#[must_use]
pub fn document_kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"%PDF-") {
        Some(("pdf", "application/pdf"))
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "bookings_tests.rs"]
mod tests;
