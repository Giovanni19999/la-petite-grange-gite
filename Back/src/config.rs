//! Technical configuration, read from environment variables and validated at startup.
//!
//! Only technical settings live here (environment, addresses, connection strings).
//! Business values are owner-editable settings stored in the database
//! (see `docs/adr/0010-no-business-value-hardcoded.md`).

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use time::Duration;

use crate::application::auth::LoginThrottle;
use crate::application::media::MediaSettings;
use crate::domain::auth::SessionPolicy;
use crate::domain::media::{ImageSettings, UploadLimits};

/// Deployment environment of the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEnv {
    Dev,
    Test,
    Staging,
    Production,
}

impl AppEnv {
    const ALLOWED: &'static str = "dev, test, staging, production";
}

impl FromStr for AppEnv {
    type Err = ConfigError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "dev" => Ok(Self::Dev),
            "test" => Ok(Self::Test),
            "staging" => Ok(Self::Staging),
            "production" => Ok(Self::Production),
            other => Err(ConfigError::Invalid {
                variable: "APP_ENV",
                reason: format!("\"{other}\" is not one of: {}", Self::ALLOWED),
            }),
        }
    }
}

/// Log output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Human-readable, for development.
    Pretty,
    /// One JSON object per line, for production log collection.
    Json,
}

impl FromStr for LogFormat {
    type Err = ConfigError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "pretty" => Ok(Self::Pretty),
            "json" => Ok(Self::Json),
            other => Err(ConfigError::Invalid {
                variable: "LOG_FORMAT",
                reason: format!("\"{other}\" is not one of: pretty, json"),
            }),
        }
    }
}

/// A value that must never be printed (passwords, connection strings…).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a secret value.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the secret value. Call only where the value is actually used.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// SMS provider (F025, ADR-0019), chosen by `SMS_PROVIDER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmsProvider {
    /// SMS are not sent.
    None,
    /// Brevo transactional SMS.
    Brevo { api_key: Secret, base_url: String },
}

/// Technical settings of the sending of messages (F025, ADR-0019); the rest is in the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagingConfig {
    /// `SMTP_PASSWORD` or the content of `SMTP_PASSWORD_FILE`.
    pub smtp_password: Option<Secret>,
    pub sms: SmsProvider,
    /// Seconds between two rounds of the sending task.
    pub worker_interval_seconds: u32,
}

/// Online payment provider (ADR-0006), chosen by `PAYMENT_PROVIDER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentProvider {
    /// Bookings are paid offline (ADR-0020).
    None,
    /// Stripe Checkout (ADR-0024).
    Stripe(StripeConfig),
}

/// Stripe keys (ADR-0024), checked against `PAYMENT_MODE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripeConfig {
    /// `STRIPE_SECRET_KEY` or the content of `STRIPE_SECRET_KEY_FILE`.
    pub secret_key: Secret,
    /// `STRIPE_WEBHOOK_SECRET` or the content of `STRIPE_WEBHOOK_SECRET_FILE`; may only be
    /// missing in sandbox mode.
    pub webhook_secret: Option<Secret>,
    /// `https://api.stripe.com` except in tests.
    pub base_url: String,
}

/// Channel manager (ADR-0007, ADR-0026), chosen by `CHANNEL_MANAGER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelManagerProvider {
    /// iCal only (F014).
    None,
    /// Beds24 in trial mode: it is not called, no account is needed.
    Beds24Trial,
    Beds24(Beds24Config),
}

/// Beds24 account (ADR-0026).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beds24Config {
    /// `BEDS24_REFRESH_TOKEN` or the content of `BEDS24_REFRESH_TOKEN_FILE`.
    pub refresh_token: Secret,
    /// Number of the cottage ("room") at Beds24.
    pub room_id: u64,
    /// `https://beds24.com/api/v2` except in tests.
    pub base_url: String,
}

/// Technical settings of the direct bookings (F007).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingConfig {
    pub payment_provider: PaymentProvider,
    /// Public address of the site (`SITE_URL`), for the links sent by email.
    pub site_url: String,
    /// Most booking attempts per IP address in the window.
    pub max_attempts: u32,
    pub attempt_window: Duration,
}

/// Rate limit of the contact form (F017).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactConfig {
    /// Most messages per IP address in the window.
    pub max_messages: u32,
    pub window: Duration,
}

/// Validated technical configuration of the API.
#[derive(Debug, Clone)]
pub struct Config {
    pub app_env: AppEnv,
    pub bind_addr: SocketAddr,
    pub database_url: Secret,
    pub database_max_connections: u32,
    pub log_format: LogFormat,
    /// Admin sessions lifetimes (ADR-0011).
    pub session_policy: SessionPolicy,
    /// Failed-login throttling (ADR-0011).
    pub login_throttle: LoginThrottle,
    /// Trust `X-Forwarded-For` from the reverse proxy (true only behind it).
    pub trust_proxy_headers: bool,
    /// Directory of the media files (F003, ADR-0017): `public/` and `originals/`.
    pub media_dir: PathBuf,
    /// Media library limits, sizes and public URL.
    pub media: MediaSettings,
    /// Serve the public media files from the API (development only; Caddy does it otherwise).
    pub serve_media_files: bool,
    /// Longest range, in days, the public availability endpoint answers (F005).
    pub availability_max_days: u32,
    /// Sending of emails and SMS.
    pub messaging: MessagingConfig,
    /// Direct bookings.
    pub bookings: BookingConfig,
    /// Contact form.
    pub contact: ContactConfig,
    /// Exchanges with the platforms.
    pub channel_manager: ChannelManagerProvider,
    /// Let search engines in (`SEARCH_INDEXING`, F028, ADR-0030): production only.
    pub search_indexing: bool,
}

/// Configuration error, always naming the faulty variable.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("missing environment variable {0}")]
    Missing(&'static str),
    #[error("invalid environment variable {variable}: {reason}")]
    Invalid {
        variable: &'static str,
        reason: String,
    },
}

/// Technical defaults used when an optional variable is not set.
mod defaults {
    pub const BIND_ADDR: &str = "127.0.0.1:8080";
    pub const DATABASE_MAX_CONNECTIONS: &str = "10";
    pub const LOG_FORMAT: &str = "pretty";
    pub const SESSION_MAX_AGE_DAYS: &str = "30";
    pub const SESSION_IDLE_DAYS: &str = "7";
    pub const LOGIN_MAX_FAILURES: &str = "5";
    pub const LOGIN_WINDOW_MINUTES: &str = "15";
    pub const MEDIA_DIR: &str = "./data/media";
    pub const MEDIA_PUBLIC_URL: &str = "/uploads";
    pub const MEDIA_MAX_FILE_MB: &str = "20";
    pub const MEDIA_MAX_FILES: &str = "20";
    pub const MEDIA_MAX_MEGAPIXELS: &str = "50";
    pub const MEDIA_WIDTHS: &str = "480,960,1440,1920";
    pub const MEDIA_WEBP_QUALITY: &str = "80";
    pub const AVAILABILITY_MAX_DAYS: &str = "400";
    pub const SMS_PROVIDER: &str = "none";
    pub const BREVO_API_URL: &str = "https://api.brevo.com";
    pub const MESSAGE_WORKER_SECONDS: &str = "10";
    pub const PAYMENT_PROVIDER: &str = "none";
    pub const PAYMENT_MODE: &str = "sandbox";
    pub const STRIPE_API_URL: &str = "https://api.stripe.com";
    pub const CHANNEL_MANAGER: &str = "none";
    pub const BEDS24_API_URL: &str = "https://beds24.com/api/v2";
    pub const SITE_URL: &str = "http://localhost:4200";
    pub const BOOKING_MAX_ATTEMPTS: &str = "5";
    pub const BOOKING_WINDOW_MINUTES: &str = "60";
    pub const CONTACT_MAX_MESSAGES: &str = "5";
    pub const CONTACT_WINDOW_MINUTES: &str = "60";
}

impl Config {
    /// Reads the configuration from the process environment.
    ///
    /// # Errors
    ///
    /// Returns a [`ConfigError`] naming the first missing or invalid variable.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads the configuration through `lookup`, which returns the value of a variable.
    ///
    /// # Errors
    ///
    /// Returns a [`ConfigError`] naming the first missing or invalid variable.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let required = |name: &'static str| {
            lookup(name)
                .filter(|value| !value.trim().is_empty())
                .ok_or(ConfigError::Missing(name))
        };
        let optional =
            |name: &str, default: &str| lookup(name).unwrap_or_else(|| default.to_owned());

        let app_env: AppEnv = required("APP_ENV")?.parse()?;

        let bind_addr = optional("BIND_ADDR", defaults::BIND_ADDR)
            .parse::<SocketAddr>()
            .map_err(|error| ConfigError::Invalid {
                variable: "BIND_ADDR",
                reason: error.to_string(),
            })?;

        let database_url = required("DATABASE_URL")?;
        if !database_url.starts_with("mysql://") && !database_url.starts_with("mariadb://") {
            return Err(ConfigError::Invalid {
                variable: "DATABASE_URL",
                reason: "must start with mysql:// or mariadb://".to_owned(),
            });
        }

        let database_max_connections = optional(
            "DATABASE_MAX_CONNECTIONS",
            defaults::DATABASE_MAX_CONNECTIONS,
        )
        .parse::<u32>()
        .ok()
        .filter(|count| *count > 0)
        .ok_or_else(|| ConfigError::Invalid {
            variable: "DATABASE_MAX_CONNECTIONS",
            reason: "must be a positive integer".to_owned(),
        })?;

        let log_format: LogFormat = optional("LOG_FORMAT", defaults::LOG_FORMAT).parse()?;

        let positive = |name: &'static str, default: &str| {
            optional(name, default)
                .parse::<u32>()
                .ok()
                .filter(|value| *value > 0)
                .ok_or_else(|| ConfigError::Invalid {
                    variable: name,
                    reason: "must be a positive integer".to_owned(),
                })
        };
        let session_policy = SessionPolicy {
            max_age: Duration::days(i64::from(positive(
                "SESSION_MAX_AGE_DAYS",
                defaults::SESSION_MAX_AGE_DAYS,
            )?)),
            idle_timeout: Duration::days(i64::from(positive(
                "SESSION_IDLE_DAYS",
                defaults::SESSION_IDLE_DAYS,
            )?)),
        };
        let trust_proxy_headers = match optional("TRUST_PROXY_HEADERS", "false").as_str() {
            "true" => true,
            "false" => false,
            _ => {
                return Err(ConfigError::Invalid {
                    variable: "TRUST_PROXY_HEADERS",
                    reason: "must be true or false".to_owned(),
                });
            }
        };
        let login_throttle = LoginThrottle {
            max_failures: positive("LOGIN_MAX_FAILURES", defaults::LOGIN_MAX_FAILURES)? as usize,
            window: Duration::minutes(i64::from(positive(
                "LOGIN_WINDOW_MINUTES",
                defaults::LOGIN_WINDOW_MINUTES,
            )?)),
        };

        let (media_dir, media, serve_media_files) = media_config(&lookup)?;
        let availability_max_days =
            positive("AVAILABILITY_MAX_DAYS", defaults::AVAILABILITY_MAX_DAYS)?;

        Ok(Self {
            app_env,
            bind_addr,
            database_url: Secret(database_url),
            database_max_connections,
            log_format,
            session_policy,
            login_throttle,
            trust_proxy_headers,
            media_dir,
            media,
            serve_media_files,
            availability_max_days,
            messaging: messaging_config(&lookup)?,
            bookings: booking_config(&lookup)?,
            contact: contact_config(&lookup)?,
            channel_manager: channel_manager_config(&lookup)?,
            search_indexing: boolean(&lookup, "SEARCH_INDEXING", "false")?,
        })
    }
}

fn optional(lookup: &impl Fn(&str) -> Option<String>, name: &str, default: &str) -> String {
    lookup(name).unwrap_or_else(|| default.to_owned())
}

fn positive(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &'static str,
    default: &str,
) -> Result<u32, ConfigError> {
    optional(lookup, name, default)
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| ConfigError::Invalid {
            variable: name,
            reason: "must be a positive integer".to_owned(),
        })
}

fn boolean(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &'static str,
    default: &str,
) -> Result<bool, ConfigError> {
    match optional(lookup, name, default).as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigError::Invalid {
            variable: name,
            reason: "must be true or false".to_owned(),
        }),
    }
}

/// A secret from `name`, or from the file named by `file_name` (Docker secrets).
fn secret(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &'static str,
    file_name: &'static str,
) -> Result<Option<Secret>, ConfigError> {
    if let Some(value) = lookup(name).filter(|value| !value.is_empty()) {
        return Ok(Some(Secret(value)));
    }
    let Some(path) = lookup(file_name).filter(|path| !path.trim().is_empty()) else {
        return Ok(None);
    };
    let value = std::fs::read_to_string(path.trim()).map_err(|error| ConfigError::Invalid {
        variable: file_name,
        reason: format!("cannot read the file: {error}"),
    })?;
    let value = value.trim();
    Ok((!value.is_empty()).then(|| Secret(value.to_owned())))
}

/// Sending of messages (F025, ADR-0019): SMTP password, SMS provider, task interval.
fn messaging_config(
    lookup: &impl Fn(&str) -> Option<String>,
) -> Result<MessagingConfig, ConfigError> {
    let sms = match optional(lookup, "SMS_PROVIDER", defaults::SMS_PROVIDER).as_str() {
        "none" => SmsProvider::None,
        "brevo" => SmsProvider::Brevo {
            api_key: secret(lookup, "BREVO_API_KEY", "BREVO_API_KEY_FILE")?
                .ok_or(ConfigError::Missing("BREVO_API_KEY"))?,
            base_url: optional(lookup, "BREVO_API_URL", defaults::BREVO_API_URL),
        },
        other => {
            return Err(ConfigError::Invalid {
                variable: "SMS_PROVIDER",
                reason: format!("\"{other}\" is not one of: none, brevo"),
            });
        }
    };
    Ok(MessagingConfig {
        smtp_password: secret(lookup, "SMTP_PASSWORD", "SMTP_PASSWORD_FILE")?,
        sms,
        worker_interval_seconds: positive(
            lookup,
            "MESSAGE_WORKER_SECONDS",
            defaults::MESSAGE_WORKER_SECONDS,
        )?,
    })
}

/// Stripe keys (F027, ADR-0024): a key of the other mode is refused, so that a test never
/// takes real money and the real site never takes test cards.
fn stripe_config(lookup: &impl Fn(&str) -> Option<String>) -> Result<StripeConfig, ConfigError> {
    let live = match optional(lookup, "PAYMENT_MODE", defaults::PAYMENT_MODE).as_str() {
        "sandbox" => false,
        "live" => true,
        other => {
            return Err(ConfigError::Invalid {
                variable: "PAYMENT_MODE",
                reason: format!("\"{other}\" is not one of: sandbox, live"),
            });
        }
    };
    let secret_key = secret(lookup, "STRIPE_SECRET_KEY", "STRIPE_SECRET_KEY_FILE")?
        .ok_or(ConfigError::Missing("STRIPE_SECRET_KEY"))?;
    let (prefixes, mode) = if live {
        (["sk_live_", "rk_live_"], "live")
    } else {
        (["sk_test_", "rk_test_"], "sandbox")
    };
    if !prefixes
        .iter()
        .any(|prefix| secret_key.expose().starts_with(prefix))
    {
        return Err(ConfigError::Invalid {
            variable: "STRIPE_SECRET_KEY",
            reason: format!(
                "not a {mode} key (PAYMENT_MODE={mode} needs {} or {})",
                prefixes[0], prefixes[1]
            ),
        });
    }
    let webhook_secret = secret(
        lookup,
        "STRIPE_WEBHOOK_SECRET",
        "STRIPE_WEBHOOK_SECRET_FILE",
    )?;
    if live && webhook_secret.is_none() {
        return Err(ConfigError::Missing("STRIPE_WEBHOOK_SECRET"));
    }
    Ok(StripeConfig {
        secret_key,
        webhook_secret,
        base_url: optional(lookup, "STRIPE_API_URL", defaults::STRIPE_API_URL),
    })
}

/// Address of the API of Beds24 (`BEDS24_API_URL` in tests).
#[must_use]
pub fn beds24_api_url() -> String {
    optional(
        &|name: &str| std::env::var(name).ok(),
        "BEDS24_API_URL",
        defaults::BEDS24_API_URL,
    )
}

/// Channel manager (F013, ADR-0026): trial mode unless it is turned off.
fn channel_manager_config(
    lookup: &impl Fn(&str) -> Option<String>,
) -> Result<ChannelManagerProvider, ConfigError> {
    match optional(lookup, "CHANNEL_MANAGER", defaults::CHANNEL_MANAGER).as_str() {
        "none" => Ok(ChannelManagerProvider::None),
        "beds24" if boolean(lookup, "CHANNEL_MANAGER_DRY_RUN", "true")? => {
            Ok(ChannelManagerProvider::Beds24Trial)
        }
        "beds24" => Ok(ChannelManagerProvider::Beds24(Beds24Config {
            refresh_token: secret(lookup, "BEDS24_REFRESH_TOKEN", "BEDS24_REFRESH_TOKEN_FILE")?
                .ok_or(ConfigError::Missing("BEDS24_REFRESH_TOKEN"))?,
            room_id: lookup("BEDS24_ROOM_ID")
                .filter(|value| !value.trim().is_empty())
                .ok_or(ConfigError::Missing("BEDS24_ROOM_ID"))?
                .trim()
                .parse()
                .map_err(|_| ConfigError::Invalid {
                    variable: "BEDS24_ROOM_ID",
                    reason: "must be the number of the room at Beds24".to_owned(),
                })?,
            base_url: optional(lookup, "BEDS24_API_URL", defaults::BEDS24_API_URL),
        })),
        other => Err(ConfigError::Invalid {
            variable: "CHANNEL_MANAGER",
            reason: format!("\"{other}\" is not one of: none, beds24"),
        }),
    }
}

/// Direct bookings (F007, ADR-0020): payment provider, site address, rate limit.
fn booking_config(lookup: &impl Fn(&str) -> Option<String>) -> Result<BookingConfig, ConfigError> {
    let payment_provider =
        match optional(lookup, "PAYMENT_PROVIDER", defaults::PAYMENT_PROVIDER).as_str() {
            "none" => PaymentProvider::None,
            "stripe" => PaymentProvider::Stripe(stripe_config(lookup)?),
            other => {
                return Err(ConfigError::Invalid {
                    variable: "PAYMENT_PROVIDER",
                    reason: format!("\"{other}\" is not one of: none, stripe"),
                });
            }
        };
    let site_url = optional(lookup, "SITE_URL", defaults::SITE_URL)
        .trim()
        .trim_end_matches('/')
        .to_owned();
    if !(site_url.starts_with("http://") || site_url.starts_with("https://")) {
        return Err(ConfigError::Invalid {
            variable: "SITE_URL",
            reason: "must start with http:// or https://".to_owned(),
        });
    }
    Ok(BookingConfig {
        payment_provider,
        site_url,
        max_attempts: positive(
            lookup,
            "BOOKING_MAX_ATTEMPTS",
            defaults::BOOKING_MAX_ATTEMPTS,
        )?,
        attempt_window: Duration::minutes(i64::from(positive(
            lookup,
            "BOOKING_WINDOW_MINUTES",
            defaults::BOOKING_WINDOW_MINUTES,
        )?)),
    })
}

/// Contact form (F017): rate limit.
fn contact_config(lookup: &impl Fn(&str) -> Option<String>) -> Result<ContactConfig, ConfigError> {
    Ok(ContactConfig {
        max_messages: positive(
            lookup,
            "CONTACT_MAX_MESSAGES",
            defaults::CONTACT_MAX_MESSAGES,
        )?,
        window: Duration::minutes(i64::from(positive(
            lookup,
            "CONTACT_WINDOW_MINUTES",
            defaults::CONTACT_WINDOW_MINUTES,
        )?)),
    })
}

/// Media library settings (F003, ADR-0017): directory, limits, sizes, public URL.
fn media_config(
    lookup: &impl Fn(&str) -> Option<String>,
) -> Result<(PathBuf, MediaSettings, bool), ConfigError> {
    let mut widths = Vec::new();
    for width in optional(lookup, "MEDIA_WIDTHS", defaults::MEDIA_WIDTHS).split(',') {
        let width = width
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|width| *width > 0)
            .ok_or_else(|| ConfigError::Invalid {
                variable: "MEDIA_WIDTHS",
                reason: "must be positive integers separated by commas".to_owned(),
            })?;
        widths.push(width);
    }
    widths.sort_unstable();
    widths.dedup();
    let quality = positive(lookup, "MEDIA_WEBP_QUALITY", defaults::MEDIA_WEBP_QUALITY)?;
    if quality > 100 {
        return Err(ConfigError::Invalid {
            variable: "MEDIA_WEBP_QUALITY",
            reason: "must be between 1 and 100".to_owned(),
        });
    }
    let media = MediaSettings {
        limits: UploadLimits {
            max_file_bytes: positive(lookup, "MEDIA_MAX_FILE_MB", defaults::MEDIA_MAX_FILE_MB)?
                as usize
                * 1024
                * 1024,
            max_files: positive(lookup, "MEDIA_MAX_FILES", defaults::MEDIA_MAX_FILES)? as usize,
            max_pixels: u64::from(positive(
                lookup,
                "MEDIA_MAX_MEGAPIXELS",
                defaults::MEDIA_MAX_MEGAPIXELS,
            )?) * 1_000_000,
        },
        images: ImageSettings {
            widths,
            #[allow(clippy::cast_precision_loss)]
            quality: quality as f32,
        },
        public_url: optional(lookup, "MEDIA_PUBLIC_URL", defaults::MEDIA_PUBLIC_URL),
    };
    let media_dir = PathBuf::from(optional(lookup, "MEDIA_DIR", defaults::MEDIA_DIR));
    let serve_media_files = boolean(lookup, "SERVE_MEDIA_FILES", "false")?;
    Ok((media_dir, media, serve_media_files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    const VALID: &[(&str, &str)] = &[
        ("APP_ENV", "dev"),
        ("DATABASE_URL", "mysql://user:pass@localhost:3306/gite"),
    ];

    #[test]
    fn valid_minimal_configuration_uses_technical_defaults() {
        let config = Config::from_lookup(lookup_from(VALID)).expect("valid configuration");

        assert_eq!(config.app_env, AppEnv::Dev);
        assert_eq!(config.bind_addr.to_string(), "127.0.0.1:8080");
        assert_eq!(config.database_max_connections, 10);
        assert_eq!(config.log_format, LogFormat::Pretty);
        assert_eq!(config.session_policy.max_age, Duration::days(30));
        assert_eq!(config.session_policy.idle_timeout, Duration::days(7));
        assert_eq!(config.login_throttle.max_failures, 5);
        assert_eq!(config.login_throttle.window, Duration::minutes(15));
        assert!(!config.trust_proxy_headers);
        assert_eq!(config.media.images.widths, vec![480, 960, 1440, 1920]);
        assert_eq!(config.media.limits.max_file_bytes, 20 * 1024 * 1024);
        assert_eq!(config.media.limits.max_pixels, 50_000_000);
        assert_eq!(config.media.public_url, "/uploads");
        assert!(!config.serve_media_files);
        assert_eq!(config.messaging.sms, SmsProvider::None);
        assert_eq!(config.messaging.smtp_password, None);
        assert_eq!(config.messaging.worker_interval_seconds, 10);
        assert_eq!(config.bookings.payment_provider, PaymentProvider::None);
        assert_eq!(config.bookings.site_url, "http://localhost:4200");
        assert_eq!(config.bookings.max_attempts, 5);
        assert_eq!(config.bookings.attempt_window, Duration::minutes(60));
        assert_eq!(config.contact.max_messages, 5);
        assert_eq!(config.contact.window, Duration::minutes(60));
        assert!(!config.search_indexing);
    }

    #[test]
    fn f028_s01_search_indexing_must_be_true_or_false() {
        let config = |value: &'static str| {
            let mut pairs = VALID.to_vec();
            pairs.push(("SEARCH_INDEXING", value));
            Config::from_lookup(lookup_from(&pairs))
        };
        assert!(config("true").expect("valid").search_indexing);
        assert!(!config("false").expect("valid").search_indexing);
        assert!(matches!(
            config("yes"),
            Err(ConfigError::Invalid {
                variable: "SEARCH_INDEXING",
                ..
            })
        ));
    }

    #[test]
    fn f027_s11_stripe_keys_must_match_the_mode() {
        let config = |extra: &[(&'static str, &'static str)]| {
            let mut pairs = VALID.to_vec();
            pairs.push(("PAYMENT_PROVIDER", "stripe"));
            pairs.extend(extra);
            Config::from_lookup(lookup_from(&pairs))
        };
        let sandbox = config(&[("STRIPE_SECRET_KEY", "sk_test_only")]).unwrap();
        let PaymentProvider::Stripe(stripe) = &sandbox.bookings.payment_provider else {
            unreachable!("stripe is configured");
        };
        assert_eq!(stripe.webhook_secret, None);
        assert_eq!(stripe.base_url, "https://api.stripe.com");
        assert!(!format!("{sandbox:?}").contains("sk_test_only"));

        assert_eq!(
            config(&[]).unwrap_err(),
            ConfigError::Missing("STRIPE_SECRET_KEY")
        );
        for wrong in [
            vec![("STRIPE_SECRET_KEY", "sk_live_only")],
            vec![("STRIPE_SECRET_KEY", "pk_test_only")],
            vec![
                ("PAYMENT_MODE", "live"),
                ("STRIPE_SECRET_KEY", "sk_test_only"),
            ],
        ] {
            let error = config(&wrong).unwrap_err();
            assert!(
                matches!(
                    error,
                    ConfigError::Invalid {
                        variable: "STRIPE_SECRET_KEY",
                        ..
                    }
                ),
                "{error}"
            );
            assert!(
                !error.to_string().contains("only"),
                "the key is never shown"
            );
        }
        let live = [
            ("PAYMENT_MODE", "live"),
            ("STRIPE_SECRET_KEY", "rk_live_only"),
        ];
        assert_eq!(
            config(&live).unwrap_err(),
            ConfigError::Missing("STRIPE_WEBHOOK_SECRET")
        );
        assert!(config(&[live[0], live[1], ("STRIPE_WEBHOOK_SECRET", "whsec_only")]).is_ok());
    }

    #[test]
    fn f013_s07_beds24_needs_its_secret_out_of_trial_mode() {
        let config = |extra: &[(&'static str, &'static str)]| {
            let mut pairs = VALID.to_vec();
            pairs.extend(extra);
            Config::from_lookup(lookup_from(&pairs)).map(|config| config.channel_manager)
        };
        let beds24 = ("CHANNEL_MANAGER", "beds24");
        let live = ("CHANNEL_MANAGER_DRY_RUN", "false");
        let token = ("BEDS24_REFRESH_TOKEN", "refresh-only");
        assert_eq!(config(&[]).unwrap(), ChannelManagerProvider::None);
        assert_eq!(
            config(&[beds24]).unwrap(),
            ChannelManagerProvider::Beds24Trial
        );
        assert_eq!(
            config(&[beds24, live]).unwrap_err(),
            ConfigError::Missing("BEDS24_REFRESH_TOKEN")
        );
        assert_eq!(
            config(&[beds24, live, token]).unwrap_err(),
            ConfigError::Missing("BEDS24_ROOM_ID")
        );
        let ready = config(&[beds24, live, token, ("BEDS24_ROOM_ID", "123456")]).unwrap();
        assert!(!format!("{ready:?}").contains("refresh-only"));
        assert!(matches!(
            ready,
            ChannelManagerProvider::Beds24(Beds24Config {
                room_id: 123_456,
                ..
            })
        ));
        assert!(matches!(
            config(&[("CHANNEL_MANAGER", "other")]).unwrap_err(),
            ConfigError::Invalid {
                variable: "CHANNEL_MANAGER",
                ..
            }
        ));
    }

    #[test]
    fn f007_unknown_payment_provider_stops_the_api() {
        let mut pairs = VALID.to_vec();
        pairs.push(("PAYMENT_PROVIDER", "bitcoin"));
        assert_eq!(
            Config::from_lookup(lookup_from(&pairs)).unwrap_err(),
            ConfigError::Invalid {
                variable: "PAYMENT_PROVIDER",
                reason: "\"bitcoin\" is not one of: none, stripe".to_owned(),
            }
        );
        let mut pairs = VALID.to_vec();
        pairs.push(("SITE_URL", "https://gite.example.test/"));
        let config = Config::from_lookup(lookup_from(&pairs)).unwrap();
        assert_eq!(config.bookings.site_url, "https://gite.example.test");
    }

    #[test]
    fn f025_brevo_needs_its_api_key() {
        let mut pairs = VALID.to_vec();
        pairs.push(("SMS_PROVIDER", "brevo"));
        assert_eq!(
            Config::from_lookup(lookup_from(&pairs)).unwrap_err(),
            ConfigError::Missing("BREVO_API_KEY")
        );
        pairs.push(("BREVO_API_KEY", "xkeysib-test"));
        pairs.push(("SMTP_PASSWORD", "secret"));
        let config = Config::from_lookup(lookup_from(&pairs)).unwrap();
        assert_eq!(
            config.messaging.sms,
            SmsProvider::Brevo {
                api_key: Secret::new("xkeysib-test"),
                base_url: "https://api.brevo.com".to_owned(),
            }
        );
        // F025-S04: secrets never printed.
        let printed = format!("{config:?}");
        assert!(!printed.contains("xkeysib-test") && !printed.contains("secret\""));
    }

    #[test]
    fn f025_unknown_sms_provider() {
        let mut pairs = VALID.to_vec();
        pairs.push(("SMS_PROVIDER", "twilio"));
        assert!(matches!(
            Config::from_lookup(lookup_from(&pairs)),
            Err(ConfigError::Invalid {
                variable: "SMS_PROVIDER",
                ..
            })
        ));
    }

    #[test]
    fn rejects_invalid_media_widths() {
        let mut pairs = VALID.to_vec();
        pairs.push(("MEDIA_WIDTHS", "480,abc"));
        assert!(matches!(
            Config::from_lookup(lookup_from(&pairs)),
            Err(ConfigError::Invalid {
                variable: "MEDIA_WIDTHS",
                ..
            })
        ));
    }

    #[test]
    fn f000_s03_missing_database_url() {
        let result = Config::from_lookup(lookup_from(&[("APP_ENV", "dev")]));

        assert_eq!(result.unwrap_err(), ConfigError::Missing("DATABASE_URL"));
    }

    #[test]
    fn f000_s04_invalid_app_env() {
        let result = Config::from_lookup(lookup_from(&[
            ("APP_ENV", "prod"),
            ("DATABASE_URL", "mysql://localhost/gite"),
        ]));

        let error = result.unwrap_err();
        assert!(matches!(
            error,
            ConfigError::Invalid {
                variable: "APP_ENV",
                ..
            }
        ));
        assert!(error.to_string().contains("dev, test, staging, production"));
    }

    #[test]
    fn rejects_database_url_with_wrong_scheme() {
        let result = Config::from_lookup(lookup_from(&[
            ("APP_ENV", "dev"),
            ("DATABASE_URL", "postgres://localhost/gite"),
        ]));

        assert!(matches!(
            result.unwrap_err(),
            ConfigError::Invalid {
                variable: "DATABASE_URL",
                ..
            }
        ));
    }

    #[test]
    fn rejects_zero_max_connections() {
        let mut pairs = VALID.to_vec();
        pairs.push(("DATABASE_MAX_CONNECTIONS", "0"));

        assert!(matches!(
            Config::from_lookup(lookup_from(&pairs)).unwrap_err(),
            ConfigError::Invalid {
                variable: "DATABASE_MAX_CONNECTIONS",
                ..
            }
        ));
    }

    #[test]
    fn debug_output_never_shows_the_database_url() {
        let config = Config::from_lookup(lookup_from(VALID)).expect("valid configuration");

        let printed = format!("{config:?}");

        assert!(!printed.contains("user:pass"));
        assert!(printed.contains("Secret(***)"));
    }
}
