//! iCal synchronisation use cases (F014, ADR-0022): the platforms' feeds read on a schedule,
//! on demand and before each direct booking, the stays they bring, the double booking and
//! failure alerts, and the site's secret export per platform.

use std::fmt;
use std::sync::Arc;
use std::time::Duration as StdDuration;

use base64::Engine;
use time::{Date, Duration, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::calendar::{CottageId, CottageRepository};
use crate::application::health::BoxFuture;
use crate::application::messaging::MessagingService;
use crate::domain::booking::date_text;
use crate::domain::calendar::{DateRange, paris_date};
use crate::domain::channel_sync::PlatformStatus;
use crate::domain::ical::{
    ExportEvent, FeedError, FeedEvent, is_conflict, parse_feed, write_export,
};
use crate::domain::messaging::{Content, OutgoingMessage};
use crate::domain::page::Lang;

/// Time allowed to a feed read by the background task or on demand.
const READ_TIMEOUT: StdDuration = StdDuration::from_secs(10);
/// Time allowed to a feed read just before a direct booking.
const BOOKING_TIMEOUT: StdDuration = StdDuration::from_secs(5);
/// Longest import URL.
const MAX_URL: usize = 1000;

/// Reading intervals (screen "Calendriers iCal").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IcalSettings {
    pub poll_minutes: u16,
    pub alert_after_minutes: u16,
}

impl IcalSettings {
    /// The settings, or the problems found.
    ///
    /// # Errors
    ///
    /// Values out of their bounds, in French.
    pub fn validated(self) -> Result<Self, Vec<String>> {
        let mut errors = Vec::new();
        if !(5..=1440).contains(&self.poll_minutes) {
            errors.push("lecture : toutes les 5 à 1 440 minutes".to_owned());
        }
        if !(15..=10_080).contains(&self.alert_after_minutes) {
            errors.push("alerte : après 15 minutes à 7 jours (10 080 minutes)".to_owned());
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

/// The feed of a platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub channel_id: u64,
    /// Channel code of F006 (`airbnb`, `booking`…).
    pub code: String,
    pub name: String,
    pub status: PlatformStatus,
    /// Fed by the channel manager (F013), unless `fallback`: it does not answer.
    pub linked: bool,
    pub fallback: bool,
    pub import_url: Option<String>,
    /// `None` until the API creates it.
    pub export_token: Option<String>,
    pub last_attempt_at: Option<OffsetDateTime>,
    pub last_success_at: Option<OffsetDateTime>,
    pub last_error: Option<FeedError>,
    pub stays_read: u32,
    pub failing_since: Option<OffsetDateTime>,
    pub failure_alert_sent_at: Option<OffsetDateTime>,
}

impl Feed {
    /// Whether the channel manager feeds the platform for now: its iCal link is not read.
    #[must_use]
    pub fn managed(&self) -> bool {
        self.linked && !self.fallback
    }
}

/// A stay read from a platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedStay {
    pub id: u64,
    pub channel_id: u64,
    pub platform: String,
    pub start: Date,
    pub end: Date,
    /// Read from the channel manager (F013): a real booking, never an echo of the site's dates.
    pub certain: bool,
    pub first_seen_at: OffsetDateTime,
    pub conflict_alert_sent_at: Option<OffsetDateTime>,
}

impl ImportedStay {
    #[must_use]
    pub fn range(&self) -> DateRange {
        DateRange {
            start: self.start,
            end: Some(self.end),
        }
    }

    /// Whether it is a double booking with one of `others`.
    fn conflicts(&self, others: &[DateRange]) -> bool {
        if self.certain {
            others.iter().any(|other| other.overlaps(&self.range()))
        } else {
            is_conflict(&self.range(), others)
        }
    }
}

/// Port: feeds, imported stays and settings in the database.
pub trait IcalRepository: Send + Sync {
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<IcalSettings>>;
    fn save_settings(&self, settings: IcalSettings) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Every channel but `direct`, with its feed if it exists.
    fn feeds(&self) -> BoxFuture<'_, anyhow::Result<Vec<Feed>>>;
    fn create_feed<'a>(
        &'a self,
        channel_id: u64,
        token: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Without address, the stays that have not ended are removed.
    fn set_import_url<'a>(
        &'a self,
        channel_id: u64,
        url: Option<&'a str>,
        today: Date,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    fn set_token<'a>(
        &'a self,
        channel_id: u64,
        token: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    fn feed_by_token<'a>(&'a self, token: &'a str) -> BoxFuture<'a, anyhow::Result<Option<Feed>>>;
    /// Stores the stays of a successful read: new UIDs added, known ones updated, missing ones
    /// removed unless they ended (F011); the feed marked read; in one transaction. The stays of
    /// the channel manager (F013) stay as they are, and are not added a second time.
    fn replace_stays<'a>(
        &'a self,
        cottage: CottageId,
        channel_id: u64,
        events: &'a [FeedEvent],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Records a failed read (the stays are kept); keeps the start of the failure.
    fn record_failure(
        &self,
        channel_id: u64,
        error: FeedError,
        now: OffsetDateTime,
    ) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Marks the failure alert sent and queues its messages; false if already sent.
    fn mark_failure_alert<'a>(
        &'a self,
        channel_id: u64,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Imported stays ending after `from`, by start date.
    fn stays(
        &self,
        cottage: CottageId,
        from: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<ImportedStay>>>;
    /// Ranges sharing a night with `stay`: direct bookings blocking the dates, blocked periods
    /// (open-ended ones end at `until`), stays of the other platforms. For a certain stay, the
    /// periods and stays with exactly its dates are copies of it and are left out.
    fn overlapping<'a>(
        &'a self,
        cottage: CottageId,
        stay: &'a ImportedStay,
        until: Date,
    ) -> BoxFuture<'a, anyhow::Result<Vec<DateRange>>>;
    /// Marks the conflict alert of a stay sent and queues its messages; false if already sent.
    fn mark_conflict_alert<'a>(
        &'a self,
        stay_id: u64,
        now: OffsetDateTime,
        messages: &'a [OutgoingMessage],
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Every unavailable range for the export of `channel_id`: direct bookings, blocked periods
    /// (open-ended ones end at `until`), stays of the other platforms; ending after `from`.
    fn export_events(
        &self,
        cottage: CottageId,
        channel_id: u64,
        from: Date,
        until: Date,
    ) -> BoxFuture<'_, anyhow::Result<Vec<ExportEvent>>>;
}

/// Port: downloads a feed.
pub trait FeedFetcher: Send + Sync {
    /// The bytes of the feed, at most [`crate::domain::ical::MAX_FEED_BYTES`], within `timeout`.
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        timeout: StdDuration,
    ) -> BoxFuture<'a, Result<Vec<u8>, FeedError>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum IcalError {
    #[error("réglages invalides")]
    Invalid(Vec<String>),
    #[error("plateforme introuvable")]
    NotFound,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// What the screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcalScreen {
    pub settings: IcalSettings,
    pub feeds: Vec<Feed>,
    /// Stays to come, with whether each is a double booking.
    pub stays: Vec<(ImportedStay, bool)>,
}

/// Result of reading one feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadResult {
    pub platform: String,
    pub outcome: Result<usize, FeedError>,
}

/// iCal synchronisation use cases.
#[derive(Clone)]
pub struct IcalService {
    repository: Arc<dyn IcalRepository>,
    fetcher: Arc<dyn FeedFetcher>,
    cottages: Arc<dyn CottageRepository>,
    messaging: Arc<MessagingService>,
    clock: Arc<dyn Clock>,
    site_url: String,
}

impl fmt::Debug for IcalService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IcalService").finish_non_exhaustive()
    }
}

/// Random export token: 32 bytes, URL-safe base64.
fn new_token() -> String {
    let mut bytes = [0_u8; 32];
    rand::fill(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn email(key: String, to: &str, subject: String, text: String) -> OutgoingMessage {
    OutgoingMessage {
        key,
        recipient: to.to_owned(),
        content: Content::Email {
            subject,
            text,
            html: None,
            attachments: Vec::new(),
            reply_to: None,
        },
    }
}

impl IcalService {
    #[must_use]
    pub fn new(
        repository: Arc<dyn IcalRepository>,
        fetcher: Arc<dyn FeedFetcher>,
        cottages: Arc<dyn CottageRepository>,
        messaging: Arc<MessagingService>,
        clock: Arc<dyn Clock>,
        site_url: &str,
    ) -> Self {
        Self {
            repository,
            fetcher,
            cottages,
            messaging,
            clock,
            site_url: site_url.trim_end_matches('/').to_owned(),
        }
    }

    /// Address of the export of a feed.
    #[must_use]
    pub fn export_url(&self, token: &str) -> String {
        format!("{}/api/ical/{token}.ics", self.site_url)
    }

    fn screen_link(&self) -> String {
        format!("{}/admin/calendriers", self.site_url)
    }

    /// Feeds, each with an export token.
    async fn feeds(&self) -> anyhow::Result<Vec<Feed>> {
        let mut feeds = self.repository.feeds().await?;
        for feed in &mut feeds {
            if feed.export_token.is_none() {
                let token = new_token();
                self.repository.create_feed(feed.channel_id, &token).await?;
                feed.export_token = Some(token);
            }
        }
        Ok(feeds)
    }

    async fn feed(&self, code: &str) -> Result<Feed, IcalError> {
        self.feeds()
            .await?
            .into_iter()
            .find(|feed| feed.code == code)
            .ok_or(IcalError::NotFound)
    }

    /// Everything the screen shows.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn screen(&self) -> anyhow::Result<IcalScreen> {
        let cottage = self.cottages.default_cottage().await?;
        let today = paris_date(self.clock.now());
        let until = cottage.horizon.first_closed_night(today);
        let feeds = self.feeds().await?;
        let mut stays = Vec::new();
        for stay in self.repository.stays(cottage.id, today).await? {
            let others = self
                .repository
                .overlapping(cottage.id, &stay, until)
                .await?;
            let conflict = stay.conflicts(&others);
            stays.push((stay, conflict));
        }
        Ok(IcalScreen {
            settings: self.repository.settings().await?,
            feeds,
            stays,
        })
    }

    /// Replaces the reading intervals.
    ///
    /// # Errors
    ///
    /// Values out of bounds, infrastructure.
    pub async fn update_settings(&self, settings: IcalSettings) -> Result<(), IcalError> {
        let settings = settings.validated().map_err(IcalError::Invalid)?;
        self.repository.save_settings(settings).await?;
        Ok(())
    }

    /// Sets (or removes, when empty) the import URL of a platform.
    ///
    /// # Errors
    ///
    /// Unknown platform, invalid URL, infrastructure.
    pub async fn set_import_url(&self, code: &str, url: &str) -> Result<(), IcalError> {
        let feed = self.feed(code).await?;
        let url = url.trim();
        // Some platforms give webcal:// links: the same address over HTTPS.
        let url = url
            .strip_prefix("webcal://")
            .map_or_else(|| url.to_owned(), |rest| format!("https://{rest}"));
        if !url.is_empty()
            && (!(url.starts_with("https://") || url.starts_with("http://"))
                || url.chars().count() > MAX_URL
                || url.chars().any(char::is_whitespace))
        {
            return Err(IcalError::Invalid(vec![
                "lien iCal : une adresse commençant par https://".to_owned(),
            ]));
        }
        self.repository
            .set_import_url(
                feed.channel_id,
                (!url.is_empty()).then_some(url.as_str()),
                paris_date(self.clock.now()),
            )
            .await?;
        Ok(())
    }

    /// Gives a platform a new export token: the old URL stops working.
    ///
    /// # Errors
    ///
    /// Unknown platform, infrastructure.
    pub async fn regenerate_token(&self, code: &str) -> Result<(), IcalError> {
        let feed = self.feed(code).await?;
        self.repository
            .set_token(feed.channel_id, &new_token())
            .await?;
        Ok(())
    }

    /// The export of the platform owning `token`; `None` for an unknown token.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn export(&self, token: &str) -> anyhow::Result<Option<String>> {
        let Some(feed) = self.repository.feed_by_token(token).await? else {
            return Ok(None);
        };
        let cottage = self.cottages.default_cottage().await?;
        let now = self.clock.now();
        let today = paris_date(now);
        let horizon = cottage.horizon.first_closed_night(today);
        // Nothing is sold any more on a stopped platform (F013).
        let closed_from = if feed.status == PlatformStatus::Active {
            horizon
        } else {
            today
        };
        let mut events = if closed_from > today {
            self.repository
                .export_events(cottage.id, feed.channel_id, today, horizon)
                .await?
        } else {
            Vec::new()
        };
        // Beyond the booking horizon nothing can be booked: one closed year after it.
        events.push(ExportEvent {
            uid: "horizon@la-petite-grange".to_owned(),
            start: closed_from,
            end: horizon + Duration::days(366),
        });
        Ok(Some(write_export(&events, now, &cottage.name)))
    }

    /// Reads every feed with an import URL now, on the owners' request.
    ///
    /// # Errors
    ///
    /// Infrastructure errors (a failed read is a result, not an error).
    pub async fn sync_now(&self) -> anyhow::Result<Vec<ReadResult>> {
        self.read_feeds(READ_TIMEOUT, |feed| !feed.managed()).await
    }

    /// One round of the background task: reads the feeds whose interval has passed.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn sync_due(&self) -> anyhow::Result<usize> {
        let settings = self.repository.settings().await?;
        let now = self.clock.now();
        let interval = Duration::minutes(i64::from(settings.poll_minutes));
        let results = self
            .read_feeds(READ_TIMEOUT, |feed| {
                !feed.managed() && feed.last_attempt_at.is_none_or(|at| at + interval <= now)
            })
            .await?;
        Ok(results.len())
    }

    /// Reads every feed just before a direct booking (F007); returns the platforms that could
    /// not be read (the booking goes on with their last read). `with_linked`: the platforms
    /// linked to the channel manager too, because it does not answer (F013).
    pub async fn refresh_before_booking(&self, with_linked: bool) -> Vec<String> {
        match self.read_for_booking(with_linked).await {
            Ok(unread) => unread,
            Err(error) => {
                tracing::error!(%error, "cannot read the iCal feeds before a booking");
                Vec::new()
            }
        }
    }

    async fn read_for_booking(&self, with_linked: bool) -> anyhow::Result<Vec<String>> {
        // A linked platform without link cannot be read any other way.
        let mut unread: Vec<String> = if with_linked {
            self.feeds()
                .await?
                .into_iter()
                .filter(|feed| feed.linked && feed.import_url.is_none())
                .map(|feed| feed.name)
                .collect()
        } else {
            Vec::new()
        };
        unread.extend(
            self.read_feeds(BOOKING_TIMEOUT, |feed| with_linked || !feed.linked)
                .await?
                .into_iter()
                .filter(|result| result.outcome.is_err())
                .map(|result| result.platform),
        );
        Ok(unread)
    }

    async fn read_feeds(
        &self,
        timeout: StdDuration,
        due: impl Fn(&Feed) -> bool,
    ) -> anyhow::Result<Vec<ReadResult>> {
        let cottage = self.cottages.default_cottage().await?;
        let mut results = Vec::new();
        for feed in self.feeds().await? {
            let Some(url) = feed.import_url.clone() else {
                continue;
            };
            if feed.status == PlatformStatus::Inactive || !due(&feed) {
                continue;
            }
            let outcome = self.read(cottage.id, &feed, &url, timeout).await?;
            results.push(ReadResult {
                platform: feed.name.clone(),
                outcome,
            });
        }
        if !results.is_empty() {
            self.alert_conflicts(cottage.id).await?;
        }
        Ok(results)
    }

    /// Reads one feed and records the result.
    async fn read(
        &self,
        cottage: CottageId,
        feed: &Feed,
        url: &str,
        timeout: StdDuration,
    ) -> anyhow::Result<Result<usize, FeedError>> {
        let now = self.clock.now();
        let today = paris_date(now);
        let read = self
            .fetcher
            .fetch(url, timeout)
            .await
            .and_then(|bytes| parse_feed(&bytes));
        match read {
            Ok(events) => {
                let events: Vec<FeedEvent> = events
                    .into_iter()
                    .filter(|event| event.end > today)
                    .collect();
                self.repository
                    .replace_stays(cottage, feed.channel_id, &events, now)
                    .await?;
                tracing::info!(platform = %feed.code, stays = events.len(), "iCal feed read");
                Ok(Ok(events.len()))
            }
            Err(error) => {
                tracing::warn!(platform = %feed.code, error = error.as_str(), "iCal feed not read");
                self.repository
                    .record_failure(feed.channel_id, error, now)
                    .await?;
                self.alert_failure(feed, error, now).await?;
                Ok(Err(error))
            }
        }
    }

    /// Alerts the owners once when a feed fails for longer than the setting.
    async fn alert_failure(
        &self,
        feed: &Feed,
        error: FeedError,
        now: OffsetDateTime,
    ) -> anyhow::Result<()> {
        let settings = self.repository.settings().await?;
        let since = feed.failing_since.unwrap_or(now);
        if feed.failure_alert_sent_at.is_some()
            || now - since < Duration::minutes(i64::from(settings.alert_after_minutes))
        {
            return Ok(());
        }
        let owners = self.messaging.settings().await?.owner_emails;
        let last = feed.last_success_at.map_or_else(
            || "jamais".to_owned(),
            |at| format!("le {}", date_text(paris_date(at), Lang::Fr)),
        );
        let messages: Vec<OutgoingMessage> = owners
            .iter()
            .map(|to| {
                email(
                    format!("ical:failure:{}:{}:{to}", feed.code, since.unix_timestamp()),
                    to,
                    format!("Calendrier {} illisible", feed.name),
                    format!(
                        "Le calendrier iCal de {} ne peut plus être lu ({error}). Dernière lecture \
                         réussie : {last}. Les séjours déjà lus sont gardés, mais les nouvelles \
                         réservations {} n'arrivent plus sur le site. Vérifiez le lien : {}",
                        feed.name,
                        feed.name,
                        self.screen_link()
                    ),
                )
            })
            .collect();
        self.repository
            .mark_failure_alert(feed.channel_id, now, &messages)
            .await?;
        Ok(())
    }

    /// Alerts the owners once for every stay that is a double booking.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn alert_conflicts(&self, cottage_id: CottageId) -> anyhow::Result<()> {
        let cottage = self.cottages.default_cottage().await?;
        let now = self.clock.now();
        let today = paris_date(now);
        let until = cottage.horizon.first_closed_night(today);
        let mut settings = None;
        for stay in self.repository.stays(cottage_id, today).await? {
            if stay.conflict_alert_sent_at.is_some() {
                continue;
            }
            let others = self
                .repository
                .overlapping(cottage_id, &stay, until)
                .await?;
            if !stay.conflicts(&others) {
                continue;
            }
            if settings.is_none() {
                settings = Some(self.messaging.settings().await?);
            }
            let Some(owners) = settings.as_ref() else {
                continue;
            };
            let dates = format!(
                "du {} au {}",
                date_text(stay.start, Lang::Fr),
                date_text(stay.end, Lang::Fr)
            );
            let text = format!(
                "Le calendrier {} contient un séjour {dates} qui chevauche une réservation ou une \
                 fermeture du site. Vérifiez et annulez l'une des deux : {}",
                stay.platform,
                self.screen_link()
            );
            let mut messages: Vec<OutgoingMessage> = owners
                .owner_emails
                .iter()
                .map(|to| {
                    email(
                        format!("ical:conflict:{}:email:{to}", stay.id),
                        to,
                        format!("Conflit de réservation : {} {dates}", stay.platform),
                        text.clone(),
                    )
                })
                .collect();
            messages.extend(owners.owner_phones.iter().map(|to| OutgoingMessage {
                key: format!("ical:conflict:{}:sms:{to}", stay.id),
                recipient: to.clone(),
                content: Content::Sms {
                    text: format!(
                        "Conflit de réservation : séjour {} {dates} sur des dates déjà prises.",
                        stay.platform
                    ),
                },
            }));
            if self
                .repository
                .mark_conflict_alert(stay.id, now, &messages)
                .await?
            {
                tracing::warn!(stay = stay.id, "double booking alerted");
            }
        }
        Ok(())
    }
}
