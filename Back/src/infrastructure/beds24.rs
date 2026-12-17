//! Beds24 adapter of the [`ChannelManager`] port (F013, ADR-0026), API V2: daily calendar of
//! the room and bookings. The identity of the guests is neither sent nor kept.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Number, Value, json};
use time::Date;
use time::macros::format_description;
use tokio::sync::Mutex;

use crate::application::channel_manager::{ChannelManager, ManagerBooking, ManagerError};
use crate::application::health::BoxFuture;
use crate::config::{Beds24Config, Secret};
use crate::domain::channel_sync::{Night, NightSpan};
use crate::infrastructure::http_client::https_client;

pub const NAME: &str = "Beds24";
pub const PANEL_URL: &str = "https://beds24.com/control2.php";
/// Longest wait for Beds24.
const TIMEOUT: Duration = Duration::from_secs(20);
/// An access token is renewed this long before its end.
const MARGIN: Duration = Duration::from_secs(300);
/// Most pages of bookings read at once (about 100 bookings each).
const MAX_PAGES: u32 = 20;
/// Longest message of Beds24 kept for the owners.
const MAX_MESSAGE: usize = 200;
/// Prefix of the ids of its bookings on the site.
const PREFIX: &str = "beds24:";
/// Name of the site in the list of tokens of Beds24.
const DEVICE: &str = "site du gite";

/// An access token and when to renew it.
type Access = (Secret, Instant);

/// Beds24, for one room.
#[derive(Debug)]
pub struct Beds24 {
    client: reqwest::Client,
    base_url: String,
    room_id: u64,
    refresh_token: Secret,
    access: Mutex<Option<Access>>,
}

#[derive(Deserialize)]
struct Token {
    token: String,
    #[serde(rename = "expiresIn")]
    expires_in: u64,
}

#[derive(Deserialize)]
struct Setup {
    #[serde(rename = "refreshToken")]
    refresh_token: String,
}

#[derive(Deserialize, Default)]
struct Failure {
    #[serde(default)]
    error: String,
}

#[derive(Deserialize)]
struct Posted {
    success: bool,
    #[serde(default)]
    errors: Vec<Problem>,
}

#[derive(Deserialize)]
struct Problem {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct Page {
    data: Vec<Booking>,
    #[serde(default)]
    pages: Pages,
}

#[derive(Deserialize, Default)]
struct Pages {
    #[serde(default, rename = "nextPageExists")]
    next: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Booking {
    id: u64,
    status: String,
    #[serde(default)]
    channel: Option<String>,
    arrival: Date,
    departure: Date,
    #[serde(default)]
    num_adult: Option<u8>,
    #[serde(default)]
    num_child: Option<u8>,
    #[serde(default)]
    price: Option<Number>,
    #[serde(default)]
    commission: Option<Number>,
    /// `2026-12-17T10:00:00Z`
    #[serde(default, rename = "bookingTime")]
    made_at: Option<String>,
}

/// An amount in cents; zero and nothing both mean "not given".
fn cents(value: Option<&Number>) -> Option<u64> {
    let text = value?.to_string();
    let (whole, decimals) = text.split_once('.').unwrap_or((&text, ""));
    let digits: String = decimals
        .chars()
        .chain(std::iter::repeat('0'))
        .take(2)
        .collect();
    let amount = whole
        .parse::<u64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(digits.parse().ok()?)?;
    (amount > 0).then_some(amount)
}

/// Cents as an amount in euros, exactly.
fn euros(cents: u64) -> Value {
    format!("{}.{:02}", cents / 100, cents % 100)
        .parse::<Number>()
        .map_or(Value::Null, Value::Number)
}

impl Booking {
    /// `None`: a request without answer, dates blocked by hand.
    fn read(self) -> Option<ManagerBooking> {
        let cancelled = match self.status.as_str() {
            "confirmed" | "new" | "request" => false,
            "cancelled" => true,
            _ => return None,
        };
        if self.departure <= self.arrival {
            return None;
        }
        let adults = self.num_adult.filter(|adults| *adults > 0);
        Some(ManagerBooking {
            id: format!("{PREFIX}{}", self.id),
            channel: self.channel.unwrap_or_default(),
            start: self.arrival,
            end: self.departure,
            cancelled,
            children: adults.map(|_| self.num_child.unwrap_or_default()),
            adults,
            amount: cents(self.price.as_ref()),
            commission: cents(self.commission.as_ref()),
            booked_on: self.made_at.as_deref().and_then(|text| {
                Date::parse(text.get(..10)?, format_description!("[year]-[month]-[day]")).ok()
            }),
        })
    }
}

/// A group of nights as Beds24 expects it: `to` is the last night.
fn calendar_entry(span: &NightSpan) -> Value {
    let Night {
        closed,
        min_nights,
        platforms,
    } = &span.night;
    let mut entry = Map::new();
    entry.insert("from".to_owned(), json!(span.first));
    entry.insert("to".to_owned(), json!(span.last));
    entry.insert(
        "override".to_owned(),
        json!(if *closed { "blackout" } else { "none" }),
    );
    entry.insert("minStay".to_owned(), json!(min_nights));
    let mut channels = Map::new();
    for (code, platform) in platforms {
        entry.insert(
            format!("price{}", platform.price_number),
            platform.price.map_or(Value::Null, euros),
        );
        // Without price, the platform alone is closed.
        let limit = platform.price.map_or(json!(0), |_| Value::Null);
        channels.insert(code.clone(), json!({ "maxBookings": limit }));
    }
    entry.insert("channels".to_owned(), Value::Object(channels));
    Value::Object(entry)
}

/// What an answer other than a success means.
fn refusal(status: StatusCode, failure: &str) -> ManagerError {
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        ManagerError::Unauthorized
    } else if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        ManagerError::Unavailable
    } else {
        ManagerError::Refused(shortened(failure, status))
    }
}

fn shortened(message: &str, status: StatusCode) -> String {
    let message: String = message.trim().chars().take(MAX_MESSAGE).collect();
    if message.is_empty() {
        format!("erreur {}", status.as_u16())
    } else {
        message
    }
}

async fn answer<T: DeserializeOwned>(
    request: reqwest::RequestBuilder,
    path: &str,
) -> Result<T, ManagerError> {
    let response = request.send().await.map_err(|error| {
        tracing::warn!(error = %error.without_url(), "Beds24 cannot be reached");
        ManagerError::Unavailable
    })?;
    let status = response.status();
    if status.is_success() {
        return response.json().await.map_err(|error| {
            tracing::error!(error = %error.without_url(), path, "unexpected answer of Beds24");
            ManagerError::Unavailable
        });
    }
    let failure = response.json::<Failure>().await.unwrap_or_default().error;
    tracing::warn!(%status, path, "Beds24 refused the request");
    Err(refusal(status, &failure))
}

/// Exchanges the invite code made in Beds24 for the refresh token of the site.
///
/// # Errors
///
/// Code refused or already used, Beds24 unreachable.
pub async fn refresh_token(base_url: &str, code: &Secret) -> anyhow::Result<Secret> {
    let request = https_client(TIMEOUT)?
        .get(format!(
            "{}/authentication/setup",
            base_url.trim_end_matches('/')
        ))
        .header("code", code.expose())
        .header("deviceName", DEVICE);
    let setup: Setup = answer(request, "authentication/setup").await?;
    Ok(Secret::new(setup.refresh_token))
}

impl Beds24 {
    /// # Errors
    ///
    /// The HTTP client cannot be built.
    pub fn new(config: &Beds24Config) -> anyhow::Result<Self> {
        Ok(Self {
            client: https_client(TIMEOUT)?,
            base_url: config.base_url.trim_end_matches('/').to_owned(),
            room_id: config.room_id,
            refresh_token: config.refresh_token.clone(),
            access: Mutex::new(None),
        })
    }

    /// The access token in force (24 hours), renewed when needed.
    async fn token(&self) -> Result<Secret, ManagerError> {
        let mut access = self.access.lock().await;
        if let Some((token, until)) = access.as_ref()
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let request = self
            .client
            .get(format!("{}/authentication/token", self.base_url))
            .header("refreshToken", self.refresh_token.expose());
        let token: Token = answer(request, "authentication/token")
            .await
            .map_err(|error| match error {
                // A wrong or expired refresh token is a bad request for Beds24.
                ManagerError::Refused(_) => ManagerError::Unauthorized,
                other => other,
            })?;
        let lasts = Duration::from_secs(token.expires_in).saturating_sub(MARGIN);
        let secret = Secret::new(token.token);
        *access = Some((secret.clone(), Instant::now() + lasts));
        Ok(secret)
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<T, ManagerError> {
        let mut renewed = false;
        loop {
            let mut request = self
                .client
                .request(method.clone(), format!("{}/{path}", self.base_url))
                .header("token", self.token().await?.expose());
            if let Some(body) = body {
                request = request.json(body);
            }
            match answer(request, path).await {
                // The access token may end before its time: once with a new one.
                Err(ManagerError::Unauthorized) if !renewed => {
                    renewed = true;
                    *self.access.lock().await = None;
                }
                result => return result,
            }
        }
    }

    /// Bookings of the room matching `filter`, page after page.
    async fn read(&self, filter: &str) -> Result<Vec<ManagerBooking>, ManagerError> {
        let mut bookings = Vec::new();
        for page in 1..=MAX_PAGES {
            let path = format!(
                "bookings?roomId={}&status=confirmed&status=new&status=request\
                 &status=cancelled{filter}&page={page}",
                self.room_id
            );
            let read: Page = self.call(Method::GET, &path, None).await?;
            bookings.extend(read.data.into_iter().filter_map(Booking::read));
            if !read.pages.next {
                return Ok(bookings);
            }
        }
        tracing::error!("too many bookings at Beds24");
        Err(ManagerError::Refused(
            "trop de réservations à lire".to_owned(),
        ))
    }
}

impl ChannelManager for Beds24 {
    fn code(&self) -> &'static str {
        "beds24"
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn panel_url(&self) -> &'static str {
        PANEL_URL
    }

    fn push<'a>(&'a self, spans: &'a [NightSpan]) -> BoxFuture<'a, Result<(), ManagerError>> {
        Box::pin(async move {
            let calendar: Vec<Value> = spans.iter().map(calendar_entry).collect();
            let body = json!([{ "roomId": self.room_id, "calendar": calendar }]);
            let answers: Vec<Posted> = self
                .call(Method::POST, "inventory/rooms/calendar", Some(&body))
                .await?;
            if !answers.is_empty() && answers.iter().all(|answer| answer.success) {
                return Ok(());
            }
            let message = answers
                .iter()
                .flat_map(|answer| &answer.errors)
                .map(|problem| problem.message.as_str())
                .next()
                .unwrap_or_default();
            Err(ManagerError::Refused(shortened(message, StatusCode::OK)))
        })
    }

    fn bookings(&self, from: Date) -> BoxFuture<'_, Result<Vec<ManagerBooking>, ManagerError>> {
        Box::pin(async move {
            let mut bookings = self.read(&format!("&departureFrom={from}")).await?;
            bookings.retain(|booking| booking.end > from);
            Ok(bookings)
        })
    }

    fn find<'a>(
        &'a self,
        ids: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<ManagerBooking>, ManagerError>> {
        Box::pin(async move {
            let mut filter = String::new();
            for id in ids.iter().filter_map(|id| id.strip_prefix(PREFIX)) {
                let _ = write!(filter, "&id={id}");
            }
            if filter.is_empty() {
                return Ok(Vec::new());
            }
            self.read(&filter).await
        })
    }
}

#[cfg(test)]
#[path = "beds24_tests.rs"]
mod tests;
