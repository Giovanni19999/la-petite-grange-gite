//! Channel manager use cases (F013, ADR-0026): prices and closures sent by difference, bookings
//! of the platforms imported, outages, platforms linked and stopped.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration as StdDuration;

use time::{Date, Duration, OffsetDateTime};
use tokio::sync::Mutex;

use crate::application::auth::Clock;
use crate::application::calendar::{Cottage, CottageId, CottageRepository};
use crate::application::health::BoxFuture;
use crate::application::ical::IcalService;
use crate::application::messaging::MessagingService;
use crate::application::pricing::{PricingService, night_prices};
use crate::domain::auth::UserId;
use crate::domain::booking::date_text;
use crate::domain::calendar::{DateRange, paris_date, unavailable_nights};
use crate::domain::channel_sync::{
    Night, NightSpan, PRICE_NUMBERS, PlatformNight, PlatformStatus, changes, unknown_stays,
};
use crate::domain::messaging::{Content, OutgoingMessage};
use crate::domain::page::Lang;

/// Wait between two tries during an outage.
const RETRY: Duration = Duration::minutes(1);
/// Time allowed to the import just before a direct booking.
const BOOKING_TIMEOUT: StdDuration = StdDuration::from_secs(8);
/// Lines of the history on the screen.
const HISTORY: u32 = 50;

/// Why the service did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManagerError {
    #[error("le service ne répond pas")]
    Unavailable,
    #[error("la clé d'accès est refusée, il faut en créer une nouvelle")]
    Unauthorized,
    #[error("le service a refusé la demande : {0}")]
    Refused(String),
}

/// A booking of a platform, as the service gives it. Never the identity of the guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagerBooking {
    /// Unique among every service (`beds24:123`).
    pub id: String,
    /// Channel code of the platform, or anything else for a booking typed in the service.
    pub channel: String,
    pub start: Date,
    pub end: Date,
    pub cancelled: bool,
    pub adults: Option<u8>,
    pub children: Option<u8>,
    /// Cents.
    pub amount: Option<u64>,
    pub commission: Option<u64>,
    pub booked_on: Option<Date>,
}

impl ManagerBooking {
    fn range(&self) -> DateRange {
        DateRange {
            start: self.start,
            end: Some(self.end),
        }
    }
}

/// Port: the channel manager.
pub trait ChannelManager: Send + Sync {
    /// Code of the service, kept with what was sent.
    fn code(&self) -> &'static str;
    /// Name shown to the owners.
    fn name(&self) -> &'static str;
    /// Address of its control panel.
    fn panel_url(&self) -> &'static str;
    /// Sets the state of these nights; sending them again changes nothing.
    fn push<'a>(&'a self, spans: &'a [NightSpan]) -> BoxFuture<'a, Result<(), ManagerError>>;
    /// Every booking leaving after `from`, the cancelled ones included.
    fn bookings(&self, from: Date) -> BoxFuture<'_, Result<Vec<ManagerBooking>, ManagerError>>;
    /// These bookings, whatever their state; the unknown ones are left out.
    fn find<'a>(
        &'a self,
        ids: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<ManagerBooking>, ManagerError>>;
}

/// The service and how it is used.
#[derive(Clone)]
pub enum ManagerMode {
    /// No channel manager: iCal only.
    None,
    /// Nothing is called; the changes are counted and logged.
    Trial {
        name: &'static str,
        panel_url: &'static str,
    },
    Live(Arc<dyn ChannelManager>),
}

impl fmt::Debug for ManagerMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl ManagerMode {
    fn code(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Trial { .. } => "trial",
            Self::Live(manager) => manager.code(),
        }
    }
}

/// A platform and its link to the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    pub id: u64,
    pub code: String,
    pub name: String,
    pub status: PlatformStatus,
    pub linked: bool,
    pub price_number: u8,
    /// Stays that have not ended.
    pub upcoming: u32,
    pub last_departure: Option<Date>,
}

/// Settings of the owners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManagerSettings {
    pub import_minutes: u16,
    pub alert_after_minutes: u16,
}

impl ManagerSettings {
    fn validated(self) -> Result<Self, Vec<String>> {
        let mut errors = Vec::new();
        if !(2..=1440).contains(&self.import_minutes) {
            errors.push("import : toutes les 2 à 1 440 minutes".to_owned());
        }
        if !(5..=10_080).contains(&self.alert_after_minutes) {
            errors.push("alerte : après 5 minutes à 7 jours (10 080 minutes)".to_owned());
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

/// State of the exchanges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagerState {
    pub last_attempt_at: Option<OffsetDateTime>,
    pub last_import_at: Option<OffsetDateTime>,
    pub last_sent_at: Option<OffsetDateTime>,
    /// Last failure, in French.
    pub error: Option<String>,
    pub failing_since: Option<OffsetDateTime>,
    pub alert_sent_at: Option<OffsetDateTime>,
    /// The linked platforms are read with iCal for now.
    pub fallback: bool,
    /// Bookings of the service that are not of a linked platform.
    pub other_bookings: u32,
}

/// A stay of a platform, with its figures when the service gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformStay {
    pub platform: String,
    pub start: Date,
    pub end: Date,
    pub adults: Option<u8>,
    pub children: Option<u8>,
    pub amount: Option<u64>,
    pub commission: Option<u64>,
    pub booked_on: Option<Date>,
    pub cancelled: bool,
}

/// A line of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelEvent {
    pub description: String,
    pub author_email: Option<String>,
    pub at: OffsetDateTime,
}

/// A line to add to the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    pub channel: Option<u64>,
    pub description: String,
    pub author: Option<UserId>,
    pub at: OffsetDateTime,
}

/// What an import changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Import {
    /// Bookings in force, with the id of their platform.
    pub kept: Vec<(u64, ManagerBooking)>,
    pub cancelled: Vec<(u64, ManagerBooking)>,
    /// Ids the service no longer knows at all.
    pub gone: Vec<String>,
    /// Platforms whose iCal stays to come are dropped.
    pub linked: Vec<u64>,
    pub other_bookings: u32,
}

/// Port: platforms, exchanges, imported stays and history in the database.
pub trait ChannelManagerRepository: Send + Sync {
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<ManagerSettings>>;
    fn save_settings(&self, settings: ManagerSettings) -> BoxFuture<'_, anyhow::Result<()>>;
    fn state(&self) -> BoxFuture<'_, anyhow::Result<ManagerState>>;
    /// Another service or mode than before: nothing is known to be sent any more.
    fn set_mode<'a>(&'a self, code: &'a str) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Linked platforms read with iCal until the next success.
    fn fall_back(&self) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Every channel but the site.
    fn platforms(&self, today: Date) -> BoxFuture<'_, anyhow::Result<Vec<Platform>>>;
    /// Links a platform, or changes its price number.
    fn link<'a>(
        &'a self,
        platform: u64,
        price_number: u8,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// The platform is read with iCal again: its imported stays to come become iCal stays.
    fn unlink<'a>(
        &'a self,
        platform: u64,
        today: Date,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    fn set_status<'a>(
        &'a self,
        platform: u64,
        status: PlatformStatus,
        event: &'a NewEvent,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Nights taken from `from` on: direct bookings, blocked periods, stays of the platforms
    /// that are not in `except`.
    fn taken<'a>(
        &'a self,
        cottage: CottageId,
        from: Date,
        except: &'a [u64],
    ) -> BoxFuture<'a, anyhow::Result<Vec<DateRange>>>;
    /// Stays of a platform to come read with iCal.
    fn ical_stays(
        &self,
        platform: u64,
        today: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<DateRange>>>;
    /// Ids of the stays to come imported from the service.
    fn imported_ids(&self, today: Date) -> BoxFuture<'_, anyhow::Result<Vec<String>>>;
    /// Stores an import, with its changes in the history, in one transaction.
    fn store<'a>(
        &'a self,
        cottage: CottageId,
        import: &'a Import,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Last state of each night accepted by the service.
    fn sent(&self) -> BoxFuture<'_, anyhow::Result<BTreeMap<Date, Night>>>;
    fn save_sent<'a>(
        &'a self,
        spans: &'a [NightSpan],
        today: Date,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Every night will be sent again.
    fn forget_sent(&self) -> BoxFuture<'_, anyhow::Result<()>>;
    /// The service answered: end of the outage, with its messages when the owners were alerted.
    fn record_success<'a>(
        &'a self,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Keeps the start of the outage.
    fn record_failure<'a>(
        &'a self,
        error: &'a str,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Marks the owners alerted, queues the messages and goes back to iCal.
    fn mark_alert<'a>(
        &'a self,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Stays to come, the cancelled ones included, by date.
    fn stays(&self, from: Date) -> BoxFuture<'_, anyhow::Result<Vec<PlatformStay>>>;
    /// Latest first.
    fn events(&self, limit: u32) -> BoxFuture<'_, anyhow::Result<Vec<ChannelEvent>>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum ChannelManagerError {
    #[error("réglages invalides")]
    Invalid(Vec<String>),
    #[error("plateforme introuvable")]
    NotFound,
    #[error(transparent)]
    Manager(#[from] ManagerError),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

fn invalid(message: &str) -> ChannelManagerError {
    ChannelManagerError::Invalid(vec![message.to_owned()])
}

/// Result of linking a platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linking {
    Linked,
    /// Stays read with iCal that the service does not have: to confirm.
    ToConfirm(Vec<DateRange>),
}

/// What the screen shows.
#[derive(Debug, Clone)]
pub struct ManagerScreen {
    /// Name of the service and address of its control panel; `None`: not configured.
    pub service: Option<(&'static str, &'static str)>,
    pub trial: bool,
    pub settings: ManagerSettings,
    pub state: ManagerState,
    /// With the number of open nights without price.
    pub platforms: Vec<(Platform, usize)>,
    /// Nights whose state is not yet known by the service.
    pub to_send: usize,
    pub stays: Vec<PlatformStay>,
    pub events: Vec<ChannelEvent>,
}

/// Ports and use cases the channel manager relies on.
#[derive(Clone)]
pub struct ChannelManagerPorts {
    pub repository: Arc<dyn ChannelManagerRepository>,
    pub cottages: Arc<dyn CottageRepository>,
    pub pricing: Arc<PricingService>,
    pub messaging: Arc<MessagingService>,
    pub ical: Arc<IcalService>,
    pub clock: Arc<dyn Clock>,
}

impl fmt::Debug for ChannelManagerPorts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelManagerPorts")
            .finish_non_exhaustive()
    }
}

/// Channel manager use cases.
pub struct ChannelManagerService {
    ports: ChannelManagerPorts,
    mode: ManagerMode,
    site_url: String,
    /// One exchange at a time: the task, the owners and a direct booking may meet.
    exchange: Mutex<()>,
    /// Nights to send last logged in trial mode.
    logged: AtomicUsize,
}

impl fmt::Debug for ChannelManagerService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelManagerService")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

/// Number of nights of these groups.
fn count(spans: &[NightSpan]) -> usize {
    spans
        .iter()
        .map(|span| usize::try_from(span.nights()).unwrap_or_default())
        .sum()
}

impl ChannelManagerService {
    #[must_use]
    pub fn new(ports: ChannelManagerPorts, mode: ManagerMode, site_url: &str) -> Self {
        Self {
            ports,
            mode,
            site_url: site_url.trim_end_matches('/').to_owned(),
            exchange: Mutex::new(()),
            logged: AtomicUsize::new(0),
        }
    }

    fn now(&self) -> OffsetDateTime {
        self.ports.clock.now()
    }

    fn today(&self) -> Date {
        paris_date(self.now())
    }

    fn event(&self, platform: &Platform, description: String, author: Option<UserId>) -> NewEvent {
        NewEvent {
            channel: Some(platform.id),
            description,
            author,
            at: self.now(),
        }
    }

    async fn platform(&self, code: &str) -> Result<Platform, ChannelManagerError> {
        self.ports
            .repository
            .platforms(self.today())
            .await?
            .into_iter()
            .find(|platform| platform.code == code)
            .ok_or(ChannelManagerError::NotFound)
    }

    /// State wanted for every night from today on, on the linked platforms; without service
    /// called, as if every platform were linked.
    async fn wanted(
        &self,
        cottage: &Cottage,
        platforms: &[Platform],
        sent: &BTreeMap<Date, Night>,
    ) -> anyhow::Result<BTreeMap<Date, Night>> {
        let today = self.today();
        let linked: Vec<&Platform> = platforms.iter().filter(|p| p.linked).collect();
        let except: Vec<u64> = linked.iter().map(|platform| platform.id).collect();
        let shown: Vec<&Platform> = if matches!(self.mode, ManagerMode::Live(_)) {
            linked
        } else {
            platforms.iter().collect()
        };
        let horizon = cottage.horizon.first_closed_night(today);
        // A shorter horizon closes the nights sent before.
        let until = sent
            .last_key_value()
            .and_then(|(night, _)| night.next_day())
            .map_or(horizon, |end| end.max(horizon));
        let taken = self
            .ports
            .repository
            .taken(cottage.id, today, &except)
            .await?;
        let closed: BTreeSet<Date> =
            unavailable_nights(today, until, &[], &taken, cottage.horizon, today)
                .into_iter()
                .collect();
        let book = self.ports.pricing.book().await?;
        Ok(night_prices(&book, today, until)
            .into_iter()
            .map(|night| {
                let on_platform = |platform: &&Platform| {
                    let listed = night
                        .prices
                        .get(&platform.code)
                        .copied()
                        .flatten()
                        .map(|price| price.listed);
                    PlatformNight {
                        price_number: platform.price_number,
                        price: listed.filter(|_| platform.status == PlatformStatus::Active),
                    }
                };
                let state = Night {
                    closed: closed.contains(&night.date),
                    min_nights: night.min_nights,
                    platforms: shown
                        .iter()
                        .map(|platform| (platform.code.clone(), on_platform(platform)))
                        .collect(),
                };
                (night.date, state)
            })
            .collect())
    }

    /// Everything the screen shows.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn screen(&self) -> anyhow::Result<ManagerScreen> {
        let repository = &self.ports.repository;
        let today = self.today();
        let cottage = self.ports.cottages.default_cottage().await?;
        let platforms = repository.platforms(today).await?;
        let sent = repository.sent().await?;
        let wanted = self.wanted(&cottage, &platforms, &sent).await?;
        let sends = match self.mode {
            ManagerMode::None => false,
            ManagerMode::Trial { .. } => true,
            ManagerMode::Live(_) => platforms.iter().any(|platform| platform.linked),
        };
        Ok(ManagerScreen {
            service: match &self.mode {
                ManagerMode::None => None,
                ManagerMode::Trial { name, panel_url } => Some((name, panel_url)),
                ManagerMode::Live(manager) => Some((manager.name(), manager.panel_url())),
            },
            trial: matches!(self.mode, ManagerMode::Trial { .. }),
            settings: repository.settings().await?,
            state: repository.state().await?,
            to_send: if sends {
                count(&changes(&sent, &wanted))
            } else {
                0
            },
            platforms: platforms
                .into_iter()
                .map(|platform| {
                    let unpriced = unpriced_nights(&platform, &wanted);
                    (platform, unpriced)
                })
                .collect(),
            stays: repository.stays(today).await?,
            events: repository.events(HISTORY).await?,
        })
    }

    /// Whether the owners have to look: the service has been failing for long enough.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn outage(&self) -> anyhow::Result<bool> {
        Ok(matches!(self.mode, ManagerMode::Live(_))
            && self.ports.repository.state().await?.alert_sent_at.is_some())
    }

    /// Replaces the settings.
    ///
    /// # Errors
    ///
    /// Values out of bounds, infrastructure.
    pub async fn update_settings(
        &self,
        settings: ManagerSettings,
    ) -> Result<(), ChannelManagerError> {
        let settings = settings.validated().map_err(ChannelManagerError::Invalid)?;
        self.ports.repository.save_settings(settings).await?;
        Ok(())
    }

    /// Feeds a platform with the service instead of iCal, or changes its price number.
    ///
    /// # Errors
    ///
    /// Unknown or stopped platform, invalid price number, no service, service error,
    /// infrastructure.
    pub async fn link(
        &self,
        code: &str,
        price_number: u8,
        confirmed: bool,
        author: UserId,
    ) -> Result<Linking, ChannelManagerError> {
        let ManagerMode::Live(manager) = &self.mode else {
            return Err(invalid("aucun service branché : rien ne peut être relié"));
        };
        let platforms = self.ports.repository.platforms(self.today()).await?;
        let platform = platforms
            .iter()
            .find(|platform| platform.code == code)
            .ok_or(ChannelManagerError::NotFound)?;
        if platform.status != PlatformStatus::Active {
            return Err(invalid("cette plateforme est arrêtée : réactivez-la"));
        }
        if !PRICE_NUMBERS.contains(&price_number) {
            return Err(invalid("numéro de prix : de 1 à 16"));
        }
        if platforms.iter().any(|other| {
            other.linked && other.id != platform.id && other.price_number == price_number
        }) {
            return Err(invalid(
                "ce numéro de prix est déjà celui d'une autre plateforme",
            ));
        }
        if !platform.linked && !confirmed {
            let unknown = self.unknown_to(manager.as_ref(), platform).await?;
            if !unknown.is_empty() {
                return Ok(Linking::ToConfirm(unknown));
            }
        }
        let description = if platform.linked {
            format!("{} : prix n° {price_number}", platform.name)
        } else {
            format!(
                "{} relié à {} (prix n° {price_number})",
                platform.name,
                manager.name()
            )
        };
        self.ports
            .repository
            .link(
                platform.id,
                price_number,
                &self.event(platform, description, Some(author)),
            )
            .await?;
        self.round(true).await?;
        Ok(Linking::Linked)
    }

    /// Stays of the platform read with iCal that the service does not have.
    async fn unknown_to(
        &self,
        manager: &dyn ChannelManager,
        platform: &Platform,
    ) -> Result<Vec<DateRange>, ChannelManagerError> {
        let today = self.today();
        let repository = &self.ports.repository;
        let bookings: Vec<DateRange> = manager
            .bookings(today)
            .await?
            .iter()
            .filter(|booking| !booking.cancelled && booking.channel == platform.code)
            .map(ManagerBooking::range)
            .collect();
        let cottage = self.ports.cottages.default_cottage().await?;
        Ok(unknown_stays(
            &repository.ical_stays(platform.id, today).await?,
            &bookings,
            &repository.taken(cottage.id, today, &[platform.id]).await?,
        ))
    }

    /// Feeds a platform with iCal again.
    ///
    /// # Errors
    ///
    /// Unknown platform, infrastructure.
    pub async fn unlink(&self, code: &str, author: UserId) -> Result<(), ChannelManagerError> {
        let _one = self.exchange.lock().await;
        let platform = self.platform(code).await?;
        if platform.linked {
            let description = format!("{} n'est plus relié, retour à iCal", platform.name);
            self.ports
                .repository
                .unlink(
                    platform.id,
                    self.today(),
                    &self.event(&platform, description, Some(author)),
                )
                .await?;
        }
        Ok(())
    }

    /// Stops a platform: no new stay, those booked are honoured.
    ///
    /// # Errors
    ///
    /// Unknown platform, infrastructure.
    pub async fn retire(&self, code: &str, author: UserId) -> Result<(), ChannelManagerError> {
        let platform = self.platform(code).await?;
        if platform.status == PlatformStatus::Active {
            let description = format!(
                "{} arrêté : toutes les dates y sont fermées, {} séjour(s) à venir honoré(s)",
                platform.name, platform.upcoming
            );
            self.change_status(&platform, PlatformStatus::Retiring, description, author)
                .await?;
        }
        Ok(())
    }

    /// Sells on a stopped platform again.
    ///
    /// # Errors
    ///
    /// Unknown platform, infrastructure.
    pub async fn activate(&self, code: &str, author: UserId) -> Result<(), ChannelManagerError> {
        let platform = self.platform(code).await?;
        if platform.status != PlatformStatus::Active {
            let description = format!("{} réactivé", platform.name);
            self.change_status(&platform, PlatformStatus::Active, description, author)
                .await?;
        }
        Ok(())
    }

    async fn change_status(
        &self,
        platform: &Platform,
        status: PlatformStatus,
        description: String,
        author: UserId,
    ) -> anyhow::Result<()> {
        self.ports
            .repository
            .set_status(
                platform.id,
                status,
                &self.event(platform, description, Some(author)),
            )
            .await?;
        self.round(false).await
    }

    /// Imports and sends now; with `everything`, every night is sent again.
    ///
    /// # Errors
    ///
    /// Infrastructure errors (an outage is shown on the screen, it is not an error).
    pub async fn sync_now(&self, everything: bool) -> anyhow::Result<()> {
        if everything {
            self.ports.repository.forget_sent().await?;
        }
        self.round(true).await
    }

    /// One round of the background task.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn sync_due(&self) -> anyhow::Result<()> {
        self.round(false).await
    }

    /// Reads the latest stays of every platform just before a direct booking (F007); returns
    /// the platforms that could not be read (the booking goes on with what is known).
    pub async fn refresh_before_booking(&self) -> Vec<String> {
        let imported = match self.import_for_booking().await {
            Ok(done) => done,
            Err(error) => {
                tracing::error!(%error, "cannot import the bookings before a booking");
                false
            }
        };
        self.ports.ical.refresh_before_booking(!imported).await
    }

    /// Whether the linked platforms are up to date.
    async fn import_for_booking(&self) -> anyhow::Result<bool> {
        let ManagerMode::Live(manager) = &self.mode else {
            return Ok(false);
        };
        let platforms = self.ports.repository.platforms(self.today()).await?;
        if !platforms.iter().any(|platform| platform.linked) {
            return Ok(true);
        }
        let import = async {
            let _one = self.exchange.lock().await;
            self.import(manager.as_ref(), &platforms).await
        };
        match tokio::time::timeout(BOOKING_TIMEOUT, import).await {
            Ok(Ok(())) => Ok(true),
            Ok(Err(ChannelManagerError::Internal(error))) => Err(error),
            Ok(Err(error)) => {
                tracing::warn!(%error, "bookings not imported before a booking");
                Ok(false)
            }
            Err(_) => {
                tracing::warn!("import too slow before a booking");
                Ok(false)
            }
        }
    }

    /// Stopped platforms whose last guest has left are inactive.
    async fn close_retired(&self, platforms: &[Platform]) -> anyhow::Result<()> {
        for platform in platforms {
            if platform.status == PlatformStatus::Retiring && platform.upcoming == 0 {
                let description = format!("{} inactif : plus aucun séjour à venir", platform.name);
                self.ports
                    .repository
                    .set_status(
                        platform.id,
                        PlatformStatus::Inactive,
                        &self.event(platform, description, None),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    async fn round(&self, now_please: bool) -> anyhow::Result<()> {
        let _one = self.exchange.lock().await;
        let repository = &self.ports.repository;
        let platforms = repository.platforms(self.today()).await?;
        self.close_retired(&platforms).await?;
        repository.set_mode(self.mode.code()).await?;
        match &self.mode {
            ManagerMode::None => repository.fall_back().await,
            ManagerMode::Trial { .. } => {
                repository.fall_back().await?;
                self.log_trial(&platforms).await
            }
            ManagerMode::Live(manager) => {
                if platforms.iter().any(|platform| platform.linked) {
                    self.exchange_with(manager.as_ref(), &platforms, now_please)
                        .await
                } else {
                    Ok(())
                }
            }
        }
    }

    async fn log_trial(&self, platforms: &[Platform]) -> anyhow::Result<()> {
        let cottage = self.ports.cottages.default_cottage().await?;
        let sent = BTreeMap::new();
        let wanted = self.wanted(&cottage, platforms, &sent).await?;
        let nights = count(&changes(&sent, &wanted));
        if self.logged.swap(nights, Ordering::Relaxed) != nights {
            tracing::info!(nights, "trial mode: these nights would be sent");
        }
        Ok(())
    }

    /// Import when due, then sending; records how it went.
    async fn exchange_with(
        &self,
        manager: &dyn ChannelManager,
        platforms: &[Platform],
        now_please: bool,
    ) -> anyhow::Result<()> {
        let repository = &self.ports.repository;
        let state = repository.state().await?;
        let settings = repository.settings().await?;
        let now = self.now();
        let failing = state.failing_since.is_some();
        if failing && !now_please && state.last_attempt_at.is_some_and(|at| at + RETRY > now) {
            return Ok(());
        }
        let interval = Duration::minutes(i64::from(settings.import_minutes));
        let import = now_please
            || failing
            || state.fallback
            || state.last_import_at.is_none_or(|at| at + interval <= now);
        let result = async {
            if import {
                self.import(manager, platforms).await?;
            }
            self.send(manager, platforms).await
        }
        .await;
        match result {
            Ok(()) if import => {
                let messages = if state.alert_sent_at.is_some() {
                    self.back_messages(manager.name()).await?
                } else {
                    Vec::new()
                };
                repository.record_success(now, &messages).await
            }
            Ok(()) => Ok(()),
            Err(ChannelManagerError::Internal(error)) => Err(error),
            Err(error) => {
                let error = error.to_string();
                tracing::warn!(%error, "channel manager exchange failed");
                repository.record_failure(&error, now).await?;
                let since = state.failing_since.unwrap_or(now);
                if state.alert_sent_at.is_none()
                    && now - since >= Duration::minutes(i64::from(settings.alert_after_minutes))
                {
                    let messages = self.outage_messages(manager.name(), &error, since).await?;
                    repository.mark_alert(now, &messages).await?;
                }
                Ok(())
            }
        }
    }

    /// Reads the bookings of the linked platforms and stores them.
    async fn import(
        &self,
        manager: &dyn ChannelManager,
        platforms: &[Platform],
    ) -> Result<(), ChannelManagerError> {
        let repository = &self.ports.repository;
        let today = self.today();
        let mut bookings = manager.bookings(today).await?;
        // A stay missing from the list is asked for by its number before its nights are freed.
        let missing: Vec<String> = repository
            .imported_ids(today)
            .await?
            .into_iter()
            .filter(|id| !bookings.iter().any(|booking| &booking.id == id))
            .collect();
        let mut import = Import {
            linked: platforms
                .iter()
                .filter(|platform| platform.linked)
                .map(|platform| platform.id)
                .collect(),
            ..Import::default()
        };
        if !missing.is_empty() {
            let found = manager.find(&missing).await?;
            import.gone = missing
                .into_iter()
                .filter(|id| !found.iter().any(|booking| &booking.id == id))
                .collect();
            bookings.extend(found);
        }
        for booking in bookings {
            let platform = platforms
                .iter()
                .find(|platform| platform.linked && platform.code == booking.channel);
            match platform {
                Some(platform) if booking.cancelled => {
                    import.cancelled.push((platform.id, booking));
                }
                Some(platform) => import.kept.push((platform.id, booking)),
                None if booking.cancelled => {}
                None => import.other_bookings += 1,
            }
        }
        let cottage = self.ports.cottages.default_cottage().await?;
        repository.store(cottage.id, &import, self.now()).await?;
        self.ports.ical.alert_conflicts(cottage.id).await?;
        tracing::info!(stays = import.kept.len(), "platform bookings imported");
        Ok(())
    }

    /// Sends the nights that changed.
    async fn send(
        &self,
        manager: &dyn ChannelManager,
        platforms: &[Platform],
    ) -> Result<(), ChannelManagerError> {
        let cottage = self.ports.cottages.default_cottage().await?;
        let sent = self.ports.repository.sent().await?;
        let spans = changes(&sent, &self.wanted(&cottage, platforms, &sent).await?);
        if spans.is_empty() {
            return Ok(());
        }
        manager.push(&spans).await?;
        self.ports
            .repository
            .save_sent(&spans, self.today(), self.now())
            .await?;
        tracing::info!(nights = count(&spans), "nights sent to the channel manager");
        Ok(())
    }

    async fn to_owners(
        &self,
        key: &str,
        subject: &str,
        text: &str,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        let owners = self.ports.messaging.settings().await?.owner_emails;
        Ok(owners
            .into_iter()
            .map(|to| OutgoingMessage {
                key: format!("{key}:{to}"),
                recipient: to,
                content: Content::Email {
                    subject: subject.to_owned(),
                    text: format!("{text} {}/admin/plateformes", self.site_url),
                    html: None,
                    attachments: Vec::new(),
                    reply_to: None,
                },
            })
            .collect())
    }

    async fn outage_messages(
        &self,
        service: &str,
        error: &str,
        since: OffsetDateTime,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        self.to_owners(
            &format!("channels:outage:{}", since.unix_timestamp()),
            &format!("{service} ne répond plus au site"),
            &format!(
                "Depuis le {}, les échanges avec {service} échouent : {error}. Les prix et les \
                 fermetures modifiés sont gardés et seront envoyés au retour ; en attendant, les \
                 réservations des plateformes sont lues avec leurs liens iCal, plus lentement. \
                 Détails :",
                date_text(paris_date(since), Lang::Fr)
            ),
        )
        .await
    }

    async fn back_messages(&self, service: &str) -> anyhow::Result<Vec<OutgoingMessage>> {
        self.to_owners(
            &format!("channels:back:{}", self.now().unix_timestamp()),
            &format!("{service} répond de nouveau au site"),
            &format!(
                "Les échanges avec {service} ont repris : les changements en attente sont envoyés \
                 et les réservations manquées sont importées. Détails :"
            ),
        )
        .await
    }
}

/// Open nights of an active platform that cannot be sold there, for want of a price.
fn unpriced_nights(platform: &Platform, wanted: &BTreeMap<Date, Night>) -> usize {
    if platform.status != PlatformStatus::Active {
        return 0;
    }
    wanted
        .values()
        .filter(|night| {
            !night.closed
                && night
                    .platforms
                    .get(&platform.code)
                    .is_some_and(|state| state.price.is_none())
        })
        .count()
}
