//! Assembles the production adapters (composition, ADR-0002).
//!
//! [`Infrastructure`] owns the shared resources (database pool) and their lifecycle;
//! the free functions build use cases from them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use sqlx::MySqlPool;

use crate::app_state::AppState;
use crate::application::admin_accounts::AdminAccounts;
use crate::application::appearance::AppearanceService;
use crate::application::auth::{AuthPorts, AuthService, LoginThrottle};
use crate::application::bookings::{
    BookingPorts, BookingService, BookingServices, BookingSettings,
};
use crate::application::calendar::{CalendarPorts, CalendarService};
use crate::application::channel_manager::{
    ChannelManagerPorts, ChannelManagerService, ManagerMode,
};
use crate::application::contact::{ContactService, ContactSettings};
use crate::application::guest_data::GuestDataService;
use crate::application::house_rules::HouseRulesService;
use crate::application::ical::IcalService;
use crate::application::invoices::InvoiceService;
use crate::application::media::{MediaPorts, MediaService, MediaSettings};
use crate::application::messaging::{DocumentStore, Mailer, MessagingService, SmsSender};
use crate::application::offers::OffersService;
use crate::application::pages::PageService;
use crate::application::payment_gateway::{NoPayment, PaymentGateway};
use crate::application::pricing::{PricingPorts, PricingService};
use crate::application::quote::QuoteService;
use crate::application::reviews::{ReviewPorts, ReviewService};
use crate::application::seo::{SeoService, SeoSources};
use crate::application::statistics::StatisticsService;
use crate::application::templates::TemplatesService;
use crate::application::tourist_tax::TouristTaxService;
use crate::config::{
    BookingConfig, ChannelManagerProvider, Config, ContactConfig, PaymentProvider, Secret,
    SmsProvider,
};
use crate::domain::auth::SessionPolicy;
use crate::infrastructure::appearance::MariaDbAppearance;
use crate::infrastructure::auth::{
    Argon2Hasher, MariaDbSessions, MariaDbUsers, OsRandom, SystemClock,
};
use crate::infrastructure::beds24::{self, Beds24};
use crate::infrastructure::bookings::MariaDbBookings;
use crate::infrastructure::calendar::{MariaDbBlockedPeriods, MariaDbCottages};
use crate::infrastructure::channel_manager::MariaDbChannelManager;
use crate::infrastructure::contact::MariaDbContact;
use crate::infrastructure::documents::FsDocuments;
use crate::infrastructure::guest_data::MariaDbGuestData;
use crate::infrastructure::house_rules::MariaDbHouseRules;
use crate::infrastructure::ical::{HttpFeeds, MariaDbIcal};
use crate::infrastructure::images::WebpImageProcessor;
use crate::infrastructure::invoice_pdf::PdfInvoicePrinter;
use crate::infrastructure::invoices::MariaDbInvoices;
use crate::infrastructure::mariadb::{MariaDbProbe, lazy_pool, migrate};
use crate::infrastructure::media::MariaDbMedia;
use crate::infrastructure::media_files::FsMediaFiles;
use crate::infrastructure::messaging::MariaDbMessages;
use crate::infrastructure::offers::MariaDbOffers;
use crate::infrastructure::pages::MariaDbPages;
use crate::infrastructure::pricing::MariaDbPricing;
use crate::infrastructure::reviews::MariaDbReviews;
use crate::infrastructure::seo::MariaDbSearchSettings;
use crate::infrastructure::sms::{BrevoSms, NoSms};
use crate::infrastructure::smtp::SmtpMailer;
use crate::infrastructure::statistics::MariaDbStatistics;
use crate::infrastructure::stripe::StripeGateway;
use crate::infrastructure::templates::MariaDbTemplates;
use crate::infrastructure::tourist_tax::MariaDbTouristTax;

/// Providers of the email and SMS sending (F025, ADR-0019).
#[derive(Clone)]
pub struct Senders {
    pub mailer: Arc<dyn Mailer>,
    pub sms: Arc<dyn SmsSender>,
}

impl std::fmt::Debug for Senders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Senders").finish_non_exhaustive()
    }
}

impl Senders {
    /// SMTP with the password of the environment, and the SMS provider of the configuration.
    ///
    /// # Errors
    ///
    /// The Brevo HTTP client cannot be built.
    pub fn from_config(config: &Config) -> anyhow::Result<Self> {
        let sms: Arc<dyn SmsSender> = match &config.messaging.sms {
            SmsProvider::None => Arc::new(NoSms),
            SmsProvider::Brevo { api_key, base_url } => {
                Arc::new(BrevoSms::new(base_url, api_key.clone())?)
            }
        };
        Ok(Self {
            mailer: Arc::new(SmtpMailer::new(config.messaging.smtp_password.clone())),
            sms,
        })
    }
}

/// What to do when the migrations cannot be applied at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Migrations {
    /// Log the error and continue (the server starts, health reports the database down).
    BestEffort,
    /// Fail (one-shot commands need a ready database).
    Required,
}

/// Shared infrastructure resources and their lifecycle.
#[derive(Debug, Clone)]
pub struct Infrastructure {
    pool: MySqlPool,
    config: Config,
}

impl Infrastructure {
    /// Creates the database pool and applies the pending migrations.
    ///
    /// # Errors
    ///
    /// Returns an error when `DATABASE_URL` is invalid, or when the migrations fail and
    /// `migrations` is [`Migrations::Required`].
    pub async fn start(config: &Config, migrations: Migrations) -> anyhow::Result<Self> {
        let pool = lazy_pool(config).context("invalid DATABASE_URL")?;
        if let Err(error) = migrate(&pool).await {
            match migrations {
                Migrations::Required => {
                    return Err(error).context("cannot apply database migrations");
                }
                Migrations::BestEffort => {
                    tracing::error!(%error, "database migrations not applied");
                }
            }
        }
        Ok(Self {
            pool,
            config: config.clone(),
        })
    }

    /// State of the HTTP adapter.
    ///
    /// # Errors
    ///
    /// Returns an error if a service cannot be initialised.
    pub fn app_state(&self) -> anyhow::Result<AppState> {
        let mut state = app_state(
            &self.pool,
            &StateSettings::from_config(&self.config),
            Senders::from_config(&self.config)?,
        )?;
        state.trust_proxy_headers = self.config.trust_proxy_headers;
        if self.config.serve_media_files {
            state.serve_media_dir = Some(self.config.media_dir.join("public"));
        }
        Ok(state)
    }

    /// Starts the background task that sends the queued messages (F025, ADR-0019), alerts the
    /// owners of late deposits (F007) and reads the platforms' calendars (F014, ADR-0022).
    #[must_use]
    pub fn start_message_worker(&self, state: &AppState) -> tokio::task::JoinHandle<()> {
        spawn_message_worker(
            state.clone(),
            Duration::from_secs(u64::from(self.config.messaging.worker_interval_seconds)),
        )
    }

    /// Use case of the command-line adapter.
    ///
    /// # Errors
    ///
    /// Returns an error if the password hasher cannot be initialised.
    pub fn admin_accounts(&self) -> anyhow::Result<AdminAccounts> {
        admin_accounts(&self.pool)
    }

    /// Closes the database connections.
    pub async fn shutdown(self) {
        self.pool.close().await;
    }
}

/// Builds the authentication service backed by `MariaDB`.
///
/// # Errors
///
/// Returns an error if the password hasher cannot be initialised.
pub fn auth_service(
    pool: &MySqlPool,
    policy: SessionPolicy,
    throttle: LoginThrottle,
) -> anyhow::Result<AuthService> {
    let ports = AuthPorts {
        users: Arc::new(MariaDbUsers::new(pool.clone())),
        sessions: Arc::new(MariaDbSessions::new(pool.clone())),
        hasher: Arc::new(Argon2Hasher::new()?),
        clock: Arc::new(SystemClock),
        random: Arc::new(OsRandom),
    };
    Ok(AuthService::new(ports, policy, throttle))
}

/// Builds the admin account management use case backed by `MariaDB`.
///
/// # Errors
///
/// Returns an error if the password hasher cannot be initialised.
pub fn admin_accounts(pool: &MySqlPool) -> anyhow::Result<AdminAccounts> {
    Ok(AdminAccounts::new(
        Arc::new(MariaDbUsers::new(pool.clone())),
        Arc::new(Argon2Hasher::new()?),
    ))
}

/// Builds the media library service: `MariaDB` records, files under `media_dir`.
///
/// # Errors
///
/// Returns an error if the media directories cannot be created.
pub fn media_service(
    pool: &MySqlPool,
    media_dir: &Path,
    settings: MediaSettings,
) -> anyhow::Result<MediaService> {
    Ok(MediaService::new(
        MediaPorts {
            media: Arc::new(MariaDbMedia::new(pool.clone())),
            files: Arc::new(FsMediaFiles::new(media_dir)?),
            processor: Arc::new(WebpImageProcessor),
            pages: Arc::new(MariaDbPages::new(pool.clone())),
            clock: Arc::new(SystemClock),
        },
        settings,
    ))
}

/// Builds the calendar service backed by `MariaDB`; the stays are the direct bookings (F007;
/// imported stays come with F014).
#[must_use]
pub fn calendar_service(pool: &MySqlPool, availability_max_days: u32) -> CalendarService {
    CalendarService::new(
        CalendarPorts {
            cottages: Arc::new(MariaDbCottages::new(pool.clone())),
            periods: Arc::new(MariaDbBlockedPeriods::new(pool.clone())),
            stays: Arc::new(MariaDbBookings::new(pool.clone())),
            clock: Arc::new(SystemClock),
        },
        availability_max_days,
    )
}

/// How often late deposits are looked for (F007).
const DEPOSIT_CHECK: Duration = Duration::from_secs(3600);
/// How often the iCal feeds whose interval has passed (F014), the payments by card (F027) and
/// the last-minute transfers (F009) are looked for.
const ICAL_CHECK: Duration = Duration::from_secs(60);

/// Payments by card waiting for an answer of the provider (F027) and last-minute transfers
/// (F009).
async fn settle_bookings(bookings: &BookingService) {
    let now = time::OffsetDateTime::now_utc();
    match bookings.settle_payments(now).await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "online payments settled"),
        Err(error) => tracing::error!(%error, "cannot settle the online payments"),
    }
    match bookings.follow_transfers(now).await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "last-minute transfers followed"),
        Err(error) => tracing::error!(%error, "cannot follow the last-minute transfers"),
    }
}

/// Background task: marks the messages interrupted by a stop `to_check`, then exchanges with
/// the channel manager and sends the due messages every `interval`, reads the iCal feeds that
/// are due and makes the hourly checks, until aborted.
#[must_use]
pub fn spawn_message_worker(state: AppState, interval: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let AppState {
            messaging,
            bookings,
            ical,
            channels,
            invoices,
            ..
        } = state.clone();
        match messaging.recover_interrupted().await {
            Ok(0) => {}
            Ok(count) => tracing::warn!(count, "interrupted messages marked to check"),
            Err(error) => tracing::error!(%error, "cannot recover the interrupted messages"),
        }
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_check: Option<tokio::time::Instant> = None;
        let mut last_ical: Option<tokio::time::Instant> = None;
        loop {
            ticker.tick().await;
            // At every round: a booking must close its nights on the platforms at once (F013).
            if let Err(error) = channels.sync_due().await {
                tracing::error!(%error, "channel manager round failed");
            }
            if last_ical.is_none_or(|at| at.elapsed() >= ICAL_CHECK) {
                last_ical = Some(tokio::time::Instant::now());
                if let Err(error) = ical.sync_due().await {
                    tracing::error!(%error, "iCal reading round failed");
                }
                settle_bookings(&bookings).await;
                match invoices.issue_due().await {
                    Ok(0) => {}
                    Ok(count) => tracing::info!(count, "invoices issued"),
                    Err(error) => tracing::error!(%error, "cannot issue the due invoices"),
                }
                match bookings.send_scheduled().await {
                    Ok(0) => {}
                    Ok(count) => tracing::info!(count, "scheduled messages queued"),
                    Err(error) => tracing::error!(%error, "cannot queue the scheduled messages"),
                }
            }
            if last_check.is_none_or(|at| at.elapsed() >= DEPOSIT_CHECK) {
                last_check = Some(tokio::time::Instant::now());
                hourly_checks(&state).await;
            }
            if let Err(error) = messaging.process_due().await {
                tracing::error!(%error, "message sending round failed");
            }
        }
    })
}

/// Every hour: late deposits and balances, waiting reviews, data no longer to be kept.
async fn hourly_checks(state: &AppState) {
    match state.bookings.alert_late_deposits().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "late deposits alerted"),
        Err(error) => tracing::error!(%error, "cannot look for late deposits"),
    }
    match state.bookings.remind_balances().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "balance reminders and alerts recorded"),
        Err(error) => tracing::error!(%error, "cannot look for balances to remind"),
    }
    match state.contact.forget_old().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "old contact messages deleted"),
        Err(error) => tracing::error!(%error, "cannot delete the old contact messages"),
    }
    match state.reviews.remind_waiting().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "reminders of waiting reviews queued"),
        Err(error) => tracing::error!(%error, "cannot look for the waiting reviews"),
    }
    match state.guest_data.forget_old().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "guests anonymised after the retention period"),
        Err(error) => tracing::error!(%error, "cannot anonymise the old guests"),
    }
}

/// Builds the iCal synchronisation (F014) backed by `MariaDB` and HTTP.
///
/// # Errors
///
/// The HTTP client cannot be built.
pub fn ical_service(
    pool: &MySqlPool,
    messaging: Arc<MessagingService>,
    site_url: &str,
) -> anyhow::Result<Arc<IcalService>> {
    Ok(Arc::new(IcalService::new(
        Arc::new(MariaDbIcal::new(pool.clone())),
        Arc::new(HttpFeeds::new()?),
        Arc::new(MariaDbCottages::new(pool.clone())),
        messaging,
        Arc::new(SystemClock),
        site_url,
    )))
}

/// The configured payment provider (ADR-0006).
fn payment_gateway(provider: &PaymentProvider) -> anyhow::Result<Arc<dyn PaymentGateway>> {
    Ok(match provider {
        PaymentProvider::None => Arc::new(NoPayment),
        PaymentProvider::Stripe(config) => Arc::new(StripeGateway::new(config)?),
    })
}

/// Exchanges the invite code of the owners for the refresh token of the site (F013).
///
/// # Errors
///
/// Code refused or already used, Beds24 unreachable.
pub async fn beds24_token(code: Secret) -> anyhow::Result<Secret> {
    beds24::refresh_token(&crate::config::beds24_api_url(), &code).await
}

/// The configured channel manager (ADR-0026).
fn manager_mode(provider: &ChannelManagerProvider) -> anyhow::Result<ManagerMode> {
    Ok(match provider {
        ChannelManagerProvider::None => ManagerMode::None,
        ChannelManagerProvider::Beds24Trial => ManagerMode::Trial {
            name: beds24::NAME,
            panel_url: beds24::PANEL_URL,
        },
        ChannelManagerProvider::Beds24(config) => ManagerMode::Live(Arc::new(Beds24::new(config)?)),
    })
}

/// Builds the channel manager exchanges (F013) backed by `MariaDB`.
fn channel_manager_service(
    pool: &MySqlPool,
    pricing: Arc<PricingService>,
    messaging: Arc<MessagingService>,
    ical: Arc<IcalService>,
    settings: &StateSettings,
) -> anyhow::Result<Arc<ChannelManagerService>> {
    Ok(Arc::new(ChannelManagerService::new(
        ChannelManagerPorts {
            repository: Arc::new(MariaDbChannelManager::new(pool.clone())),
            cottages: Arc::new(MariaDbCottages::new(pool.clone())),
            pricing,
            messaging,
            ical,
            clock: Arc::new(SystemClock),
        },
        manager_mode(&settings.channel_manager)?,
        &settings.bookings.site_url,
    )))
}

/// Builds the contact form (F017) backed by `MariaDB`.
fn contact_service(
    pool: &MySqlPool,
    messaging: Arc<MessagingService>,
    templates: Arc<TemplatesService>,
    settings: &StateSettings,
) -> Arc<ContactService> {
    Arc::new(ContactService::new(
        Arc::new(MariaDbContact::new(pool.clone())),
        Arc::new(MariaDbCottages::new(pool.clone())),
        messaging,
        templates,
        Arc::new(SystemClock),
        ContactSettings {
            site_url: settings.bookings.site_url.clone(),
            max_messages: settings.contact.max_messages,
            window: settings.contact.window,
        },
    ))
}

/// Builds the reviews (F015) backed by `MariaDB`.
fn review_service(
    pool: &MySqlPool,
    messaging: Arc<MessagingService>,
    templates: Arc<TemplatesService>,
    site_url: String,
) -> Arc<ReviewService> {
    Arc::new(ReviewService::new(
        ReviewPorts {
            reviews: Arc::new(MariaDbReviews::new(pool.clone())),
            bookings: Arc::new(MariaDbBookings::new(pool.clone())),
            cottages: Arc::new(MariaDbCottages::new(pool.clone())),
            clock: Arc::new(SystemClock),
        },
        messaging,
        templates,
        site_url,
    ))
}

/// Builds the statistics (F018) backed by `MariaDB`.
fn statistics_service(
    pool: &MySqlPool,
    calendar: Arc<CalendarService>,
    pricing: Arc<PricingService>,
) -> Arc<StatisticsService> {
    Arc::new(StatisticsService::new(
        Arc::new(MariaDbStatistics::new(pool.clone())),
        calendar,
        pricing,
        Arc::new(SystemClock),
    ))
}

/// Builds the VAT and invoices (F012) backed by `MariaDB`.
fn invoice_service(
    pool: &MySqlPool,
    bookings: Arc<BookingService>,
    statistics: Arc<StatisticsService>,
) -> Arc<InvoiceService> {
    let invoices = Arc::new(MariaDbInvoices::new(pool.clone()));
    Arc::new(InvoiceService::new(
        invoices.clone(),
        invoices,
        Arc::new(PdfInvoicePrinter),
        bookings,
        statistics,
        Arc::new(SystemClock),
    ))
}

/// Builds the retention of the guests' data (F018) backed by `MariaDB`.
fn guest_data_service(pool: &MySqlPool) -> Arc<GuestDataService> {
    Arc::new(GuestDataService::new(
        Arc::new(MariaDbGuestData::new(pool.clone())),
        Arc::new(SystemClock),
    ))
}

/// Builds the offers and options (F026) backed by `MariaDB`.
fn offers_service(pool: &MySqlPool) -> Arc<OffersService> {
    Arc::new(OffersService::new(
        Arc::new(MariaDbCottages::new(pool.clone())),
        Arc::new(MariaDbOffers::new(pool.clone())),
        Arc::new(SystemClock),
    ))
}

/// Builds the appearance (F020) backed by `MariaDB`.
fn appearance_service(pool: &MySqlPool) -> Arc<AppearanceService> {
    Arc::new(AppearanceService::new(
        Arc::new(MariaDbAppearance::new(pool.clone())),
        Arc::new(SystemClock),
    ))
}

/// Builds the tourist tax (F011) backed by `MariaDB`.
fn tourist_tax_service(pool: &MySqlPool) -> Arc<TouristTaxService> {
    Arc::new(TouristTaxService::new(
        Arc::new(MariaDbTouristTax::new(pool.clone())),
        Arc::new(MariaDbCottages::new(pool.clone())),
        Arc::new(SystemClock),
    ))
}

/// Builds the house rules (F004) backed by `MariaDB`.
fn house_rules_service(pool: &MySqlPool) -> Arc<HouseRulesService> {
    Arc::new(HouseRulesService::new(
        Arc::new(MariaDbCottages::new(pool.clone())),
        Arc::new(MariaDbHouseRules::new(pool.clone())),
        Arc::new(SystemClock),
    ))
}

/// Technical settings the application state is built from.
#[derive(Debug, Clone)]
pub struct StateSettings {
    pub policy: SessionPolicy,
    pub throttle: LoginThrottle,
    pub media_dir: PathBuf,
    pub media: MediaSettings,
    pub availability_max_days: u32,
    pub bookings: BookingConfig,
    pub contact: ContactConfig,
    pub channel_manager: ChannelManagerProvider,
    /// Let search engines in (F028).
    pub search_indexing: bool,
}

impl StateSettings {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self {
            policy: config.session_policy,
            throttle: config.login_throttle,
            media_dir: config.media_dir.clone(),
            media: config.media.clone(),
            availability_max_days: config.availability_max_days,
            bookings: config.bookings.clone(),
            contact: config.contact,
            channel_manager: config.channel_manager.clone(),
            search_indexing: config.search_indexing,
        }
    }
}

/// Builds the prices (F006) backed by `MariaDB`.
fn pricing_service(pool: &MySqlPool, max_days: u32) -> Arc<PricingService> {
    Arc::new(PricingService::new(
        PricingPorts {
            cottages: Arc::new(MariaDbCottages::new(pool.clone())),
            prices: Arc::new(MariaDbPricing::new(pool.clone())),
            clock: Arc::new(SystemClock),
        },
        max_days,
    ))
}

/// Builds the message sending (F025) backed by `MariaDB`.
fn messaging_service(
    pool: &MySqlPool,
    senders: Senders,
    documents: Arc<dyn DocumentStore>,
) -> Arc<MessagingService> {
    Arc::new(MessagingService::new(
        Arc::new(MariaDbMessages::new(pool.clone())),
        senders.mailer,
        senders.sms,
        documents,
        Arc::new(SystemClock),
    ))
}

/// Builds the search engine use cases (F028) backed by `MariaDB`, reading the pages, the
/// media library and the classification of the tourist tax settings.
fn seo_service(
    pool: &MySqlPool,
    (pages, media, tourist_tax): (
        &Arc<PageService>,
        &Arc<MediaService>,
        &Arc<TouristTaxService>,
    ),
    settings: &StateSettings,
) -> Arc<SeoService> {
    Arc::new(SeoService::new(
        Arc::new(MariaDbSearchSettings::new(pool.clone())),
        SeoSources {
            pages: pages.clone(),
            media: media.clone(),
            tourist_tax: tourist_tax.clone(),
        },
        Arc::new(SystemClock),
        &settings.bookings.site_url,
        settings.search_indexing,
    ))
}

/// Builds the full application state.
///
/// # Errors
///
/// Returns an error if a service cannot be initialised.
pub fn app_state(
    pool: &MySqlPool,
    settings: &StateSettings,
    senders: Senders,
) -> anyhow::Result<AppState> {
    let availability_max_days = settings.availability_max_days;
    let media = Arc::new(media_service(
        pool,
        &settings.media_dir,
        settings.media.clone(),
    )?);
    let documents: Arc<dyn DocumentStore> = Arc::new(FsDocuments::new(&settings.media_dir)?);
    let calendar = Arc::new(calendar_service(pool, availability_max_days));
    let pricing = pricing_service(pool, availability_max_days);
    let house_rules = house_rules_service(pool);
    let offers = offers_service(pool);
    let tourist_tax = tourist_tax_service(pool);
    let quotes = Arc::new(QuoteService::new(
        calendar.clone(),
        pricing.clone(),
        house_rules.clone(),
        offers.clone(),
        tourist_tax.clone(),
        Arc::new(MariaDbInvoices::new(pool.clone())),
        Arc::new(SystemClock),
    ));
    let messaging = messaging_service(pool, senders, documents.clone());
    let templates = Arc::new(TemplatesService::new(
        Arc::new(MariaDbTemplates::new(pool.clone())),
        Arc::new(SystemClock),
    ));
    let ical = ical_service(pool, messaging.clone(), &settings.bookings.site_url)?;
    let channels = channel_manager_service(
        pool,
        pricing.clone(),
        messaging.clone(),
        ical.clone(),
        settings,
    )?;
    let bookings_db = Arc::new(MariaDbBookings::new(pool.clone()));
    let payments = payment_gateway(&settings.bookings.payment_provider)?;
    let bookings = Arc::new(BookingService::new(
        BookingPorts {
            bookings: bookings_db.clone(),
            payment_info: bookings_db.clone(),
            terms: bookings_db.clone(),
            attempts: bookings_db.clone(),
            online: bookings_db,
            documents,
            payments,
            cottages: Arc::new(MariaDbCottages::new(pool.clone())),
            clock: Arc::new(SystemClock),
        },
        BookingServices {
            quotes: quotes.clone(),
            rules: house_rules.clone(),
            messaging: messaging.clone(),
            templates: templates.clone(),
            channels: channels.clone(),
        },
        BookingSettings {
            site_url: settings.bookings.site_url.clone(),
            max_attempts: settings.bookings.max_attempts,
            attempt_window: settings.bookings.attempt_window,
        },
    ));
    let contact = contact_service(pool, messaging.clone(), templates.clone(), settings);
    let site_url = settings.bookings.site_url.clone();
    let reviews = review_service(pool, messaging.clone(), templates.clone(), site_url);
    let statistics = statistics_service(pool, calendar.clone(), pricing.clone());
    let pages = Arc::new(PageService::new(
        Arc::new(MariaDbPages::new(pool.clone())),
        Arc::new(SystemClock),
        media.clone(),
    ));
    let seo = seo_service(pool, (&pages, &media, &tourist_tax), settings);
    Ok(AppState {
        invoices: invoice_service(pool, bookings.clone(), statistics.clone()),
        statistics,
        guest_data: guest_data_service(pool),
        appearance: appearance_service(pool),
        tourist_tax,
        database: Arc::new(MariaDbProbe::new(pool.clone())),
        auth: Arc::new(auth_service(pool, settings.policy, settings.throttle)?),
        pages,
        seo,
        media,
        calendar,
        pricing,
        house_rules,
        offers,
        quotes,
        messaging,
        templates,
        bookings,
        ical,
        channels,
        contact,
        reviews,
        serve_media_dir: None,
        trust_proxy_headers: false,
    })
}
