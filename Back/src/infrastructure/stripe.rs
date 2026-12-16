//! Stripe adapter of the [`PaymentGateway`] port (F027, ADR-0024): hosted Checkout pages,
//! refunds, webhook signatures. Card details never come here.

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;
use time::OffsetDateTime;

use crate::application::health::BoxFuture;
use crate::application::payment_gateway::{
    Checkout, CheckoutPage, GatewayError, PaymentGateway, WebhookRefused,
};
use crate::config::{Secret, StripeConfig};
use crate::domain::page::Lang;
use crate::domain::payment::CheckoutState;
use crate::infrastructure::http_client::https_client;

/// Version of the API the requests and answers below are written for.
const API_VERSION: &str = "2026-11-18.endive";
/// Longest wait for Stripe.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Oldest webhook accepted, in seconds (Stripe's own default).
const WEBHOOK_TOLERANCE: i64 = 300;
const NAME: &str = "Stripe";

/// Stripe, in sandbox or live mode depending on the key.
#[derive(Debug, Clone)]
pub struct StripeGateway {
    client: reqwest::Client,
    base_url: String,
    secret_key: Secret,
    webhook_secret: Option<Secret>,
}

#[derive(Deserialize)]
struct Session {
    id: String,
    url: Option<String>,
    status: Option<String>,
    payment_status: Option<String>,
    payment_intent: Option<String>,
}

#[derive(Deserialize)]
struct Refund {
    status: Option<String>,
}

#[derive(Deserialize, Default)]
struct ErrorBody {
    #[serde(default)]
    error: ErrorDetail,
}

#[derive(Deserialize, Default)]
struct ErrorDetail {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    data: EventData,
}

#[derive(Deserialize)]
struct EventData {
    object: EventObject,
}

#[derive(Deserialize)]
struct EventObject {
    #[serde(default)]
    id: String,
}

impl StripeGateway {
    /// # Errors
    ///
    /// The HTTP client cannot be built.
    pub fn new(config: &StripeConfig) -> anyhow::Result<Self> {
        Ok(Self {
            client: https_client(TIMEOUT)?,
            base_url: config.base_url.trim_end_matches('/').to_owned(),
            secret_key: config.secret_key.clone(),
            webhook_secret: config.webhook_secret.clone(),
        })
    }

    /// Calls Stripe; a POST carries an idempotency key.
    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        form: &[(&str, String)],
        key: Option<&str>,
    ) -> Result<T, GatewayError> {
        let mut request = self
            .client
            .request(method.clone(), format!("{}/v1/{path}", self.base_url))
            .bearer_auth(self.secret_key.expose())
            .header("Stripe-Version", API_VERSION);
        if method == Method::POST {
            request = request.form(form);
        }
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key);
        }
        let response = request.send().await.map_err(|error| {
            tracing::warn!(error = %error.without_url(), "Stripe cannot be reached");
            GatewayError::Unavailable
        })?;
        let status = response.status();
        if status.is_success() {
            return response.json().await.map_err(|error| {
                tracing::error!(error = %error.without_url(), "unexpected answer of Stripe");
                GatewayError::Unavailable
            });
        }
        // Its message is not kept: it may quote the request.
        let detail = response.json::<ErrorBody>().await.unwrap_or_default().error;
        let code = detail.code.unwrap_or(detail.kind);
        tracing::error!(%status, %code, path, "Stripe refused the request");
        Err(refusal(status, code))
    }
}

/// A refusal the owners can act on, or an outage (including a wrong key, only logged).
fn refusal(status: StatusCode, code: String) -> GatewayError {
    if status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
        || status == StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
    {
        GatewayError::Unavailable
    } else {
        GatewayError::Refused {
            provider: NAME,
            code,
        }
    }
}

fn state_of(session: Session) -> Result<CheckoutState, GatewayError> {
    let paid = session.payment_status.as_deref() == Some("paid");
    match (session.status.as_deref(), session.payment_intent) {
        (Some("complete"), Some(reference)) if paid => Ok(CheckoutState::Paid { reference }),
        (Some("complete"), _) => Ok(CheckoutState::Processing),
        (Some("expired"), _) => Ok(CheckoutState::Closed),
        (Some("open"), _) => Ok(CheckoutState::Open),
        (status, _) => {
            tracing::error!(
                session = session.id,
                ?status,
                "unknown state of a Stripe page"
            );
            Err(GatewayError::Unavailable)
        }
    }
}

/// A random key: it only protects a request sent twice by the network layer.
fn random_key() -> String {
    let mut bytes = [0_u8; 16];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

impl PaymentGateway for StripeGateway {
    fn name(&self) -> &'static str {
        "stripe"
    }

    fn method(&self) -> &'static str {
        "Carte (Stripe)"
    }

    fn online(&self) -> bool {
        true
    }

    fn open<'a>(
        &'a self,
        checkout: &'a Checkout,
    ) -> BoxFuture<'a, Result<CheckoutPage, GatewayError>> {
        Box::pin(async move {
            let locale = match checkout.lang {
                Lang::Fr => "fr",
                Lang::En => "en",
            };
            let form = [
                ("mode", "payment".to_owned()),
                ("allowed_payment_method_types[0]", "card".to_owned()),
                ("line_items[0][quantity]", "1".to_owned()),
                ("line_items[0][price_data][currency]", "eur".to_owned()),
                (
                    "line_items[0][price_data][unit_amount]",
                    checkout.amount.to_string(),
                ),
                (
                    "line_items[0][price_data][product_data][name]",
                    checkout.description.clone(),
                ),
                ("customer_email", checkout.email.clone()),
                ("client_reference_id", checkout.reference.clone()),
                (
                    "payment_intent_data[description]",
                    checkout.description.clone(),
                ),
                (
                    "payment_intent_data[metadata][booking]",
                    checkout.reference.clone(),
                ),
                ("locale", locale.to_owned()),
                ("success_url", checkout.success_url.clone()),
                ("cancel_url", checkout.cancel_url.clone()),
                (
                    "expires_at",
                    checkout.expires_at.unix_timestamp().to_string(),
                ),
            ];
            let session: Session = self
                .call(
                    Method::POST,
                    "checkout/sessions",
                    &form,
                    Some(&random_key()),
                )
                .await?;
            let Some(url) = session.url else {
                tracing::error!(session = session.id, "Stripe gave no payment page");
                return Err(GatewayError::Unavailable);
            };
            Ok(CheckoutPage {
                session: session.id,
                url,
            })
        })
    }

    fn state<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<CheckoutState, GatewayError>> {
        Box::pin(async move {
            let path = format!("checkout/sessions/{session}");
            state_of(self.call(Method::GET, &path, &[], None).await?)
        })
    }

    fn close<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), GatewayError>> {
        Box::pin(async move {
            let path = format!("checkout/sessions/{session}/expire");
            self.call::<Session>(Method::POST, &path, &[], None).await?;
            Ok(())
        })
    }

    fn refund<'a>(
        &'a self,
        payment: &'a str,
        amount: u64,
        key: &'a str,
    ) -> BoxFuture<'a, Result<(), GatewayError>> {
        Box::pin(async move {
            let form = [
                ("payment_intent", payment.to_owned()),
                ("amount", amount.to_string()),
            ];
            let refund: Refund = self.call(Method::POST, "refunds", &form, Some(key)).await?;
            match refund.status.as_deref() {
                Some(status @ ("failed" | "canceled")) => Err(GatewayError::Refused {
                    provider: NAME,
                    code: format!("refund_{status}"),
                }),
                // `pending` follows its course at the bank.
                _ => Ok(()),
            }
        })
    }

    fn webhook_session(
        &self,
        signature: &str,
        body: &[u8],
        now: OffsetDateTime,
    ) -> Result<Option<String>, WebhookRefused> {
        let secret = self.webhook_secret.as_ref().ok_or(WebhookRefused)?;
        verify(secret.expose(), signature, body, now.unix_timestamp())?;
        let event: Event = serde_json::from_slice(body).map_err(|_| WebhookRefused)?;
        Ok(event
            .kind
            .starts_with("checkout.session.")
            .then_some(event.data.object.id))
    }
}

/// Checks a `Stripe-Signature` header: `t=<seconds>,v1=<hex>[,v1=…]`, where `v1` is the
/// HMAC-SHA256 of `<t>.<body>`; the other schemes are ignored.
fn verify(secret: &str, signature: &str, body: &[u8], now: i64) -> Result<(), WebhookRefused> {
    let mut sent_at = None;
    let mut candidates = Vec::new();
    for (name, value) in signature
        .split(',')
        .filter_map(|part| part.trim().split_once('='))
    {
        match name {
            "t" => sent_at = Some(value),
            "v1" => candidates.extend(hex::decode(value)),
            _ => {}
        }
    }
    let sent_at = sent_at.ok_or(WebhookRefused)?;
    let seconds: i64 = sent_at.parse().map_err(|_| WebhookRefused)?;
    if now.abs_diff(seconds) > WEBHOOK_TOLERANCE.unsigned_abs() {
        return Err(WebhookRefused);
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| WebhookRefused)?;
    mac.update(sent_at.as_bytes());
    mac.update(b".");
    mac.update(body);
    // Constant-time comparison.
    candidates
        .iter()
        .any(|candidate| mac.clone().verify_slice(candidate).is_ok())
        .then_some(())
        .ok_or(WebhookRefused)
}

#[cfg(test)]
#[path = "stripe_tests.rs"]
mod tests;
