//! A local HTTP server playing Stripe (F027): the few calls of the adapter, on pages kept in
//! memory, and the actions of the guest on the payment page.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use serde_json::{Value, json};

pub const SECRET_KEY: &str = "sk_test_only";
pub const WEBHOOK_SECRET: &str = "whsec_test_only";

#[derive(Default)]
struct Pages {
    /// Parameters, status and payment of each page.
    opened: Vec<(HashMap<String, String>, &'static str, bool)>,
    /// Idempotency key, payment and amount of each refund.
    refunds: Vec<(String, String, u64)>,
    down: bool,
}

#[derive(Clone, Default)]
pub struct FakeStripe(Arc<Mutex<Pages>>);

type Answer = (StatusCode, Json<Value>);

fn page(pages: &Pages, number: usize) -> Value {
    let (_, status, paid) = &pages.opened[number];
    json!({
        "id": format!("cs_test_{number}"), "object": "checkout.session",
        "url": (*status == "open").then(|| format!("https://checkout.example.test/{number}")),
        "status": status,
        "payment_status": if *paid { "paid" } else { "unpaid" },
        "payment_intent": paid.then(|| format!("pi_test_{number}")),
    })
}

fn number(session: &str) -> usize {
    session.rsplit('_').next().unwrap().parse().unwrap()
}

impl FakeStripe {
    /// Starts the server; returns it with its address.
    pub async fn start() -> (Self, String) {
        let fake = Self::default();
        let router = Router::new()
            .route("/v1/checkout/sessions", post(create))
            .route("/v1/checkout/sessions/{id}", get(read))
            .route("/v1/checkout/sessions/{id}/expire", post(expire))
            .route("/v1/refunds", post(refund))
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (fake, address)
    }

    /// The guest pays the latest page.
    pub fn pay(&self) {
        let mut pages = self.0.lock().unwrap();
        let last = pages.opened.last_mut().unwrap();
        assert_eq!(last.1, "open", "a closed page cannot be paid");
        last.1 = "complete";
        last.2 = true;
    }

    /// A payment sent just before the page was closed, seen too late.
    pub fn pay_closed_page(&self) {
        let mut pages = self.0.lock().unwrap();
        let last = pages.opened.last_mut().unwrap();
        last.1 = "complete";
        last.2 = true;
    }

    pub fn set_down(&self, down: bool) {
        self.0.lock().unwrap().down = down;
    }

    /// Number of pages opened so far.
    pub fn opened(&self) -> usize {
        self.0.lock().unwrap().opened.len()
    }

    /// A parameter of the latest page.
    pub fn parameter(&self, name: &str) -> String {
        self.0.lock().unwrap().opened.last().unwrap().0[name].clone()
    }

    pub fn status(&self) -> &'static str {
        self.0.lock().unwrap().opened.last().unwrap().1
    }

    /// Amounts refunded, per payment.
    pub fn refunds(&self) -> Vec<(String, u64)> {
        self.0
            .lock()
            .unwrap()
            .refunds
            .iter()
            .map(|(_, payment, amount)| (payment.clone(), *amount))
            .collect()
    }

    /// The call is refused when Stripe is down or the key is wrong.
    fn check(&self, headers: &HeaderMap) -> Result<(), Answer> {
        if self.0.lock().unwrap().down {
            return Err((StatusCode::SERVICE_UNAVAILABLE, Json(json!({}))));
        }
        assert_eq!(headers["authorization"], format!("Bearer {SECRET_KEY}"));
        assert!(headers.contains_key("stripe-version"));
        Ok(())
    }
}

async fn create(
    State(fake): State<FakeStripe>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Answer, Answer> {
    fake.check(&headers)?;
    assert!(headers.contains_key("idempotency-key"));
    let mut pages = fake.0.lock().unwrap();
    pages.opened.push((form, "open", false));
    let number = pages.opened.len() - 1;
    Ok((StatusCode::OK, Json(page(&pages, number))))
}

async fn read(
    State(fake): State<FakeStripe>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Answer, Answer> {
    fake.check(&headers)?;
    Ok((
        StatusCode::OK,
        Json(page(&fake.0.lock().unwrap(), number(&id))),
    ))
}

async fn expire(
    State(fake): State<FakeStripe>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Answer, Answer> {
    fake.check(&headers)?;
    let mut pages = fake.0.lock().unwrap();
    let number = number(&id);
    if pages.opened[number].1 != "open" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "type": "invalid_request_error" } })),
        ));
    }
    pages.opened[number].1 = "expired";
    Ok((StatusCode::OK, Json(page(&pages, number))))
}

async fn refund(
    State(fake): State<FakeStripe>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Answer, Answer> {
    fake.check(&headers)?;
    let key = headers["idempotency-key"].to_str().unwrap().to_owned();
    let mut pages = fake.0.lock().unwrap();
    if !pages.refunds.iter().any(|(known, _, _)| *known == key) {
        pages.refunds.push((
            key,
            form["payment_intent"].clone(),
            form["amount"].parse().unwrap(),
        ));
    }
    Ok((StatusCode::OK, Json(json!({ "status": "succeeded" }))))
}
