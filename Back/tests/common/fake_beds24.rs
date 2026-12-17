//! A local HTTP server playing Beds24 (F013): tokens, calendar of the room and bookings kept in
//! memory, and the iCal link of a platform.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use time::Date;

pub const REFRESH_TOKEN: &str = "refresh_test_only";
pub const ROOM_ID: u64 = 4242;

#[derive(Default)]
struct Account {
    /// Entries of the calendar, in the order received.
    entries: Vec<Value>,
    /// Number of calls that changed the calendar.
    pushes: usize,
    bookings: BTreeMap<u64, Value>,
    /// Access tokens given; only the last one is valid.
    tokens: usize,
    down: bool,
    feed: String,
}

#[derive(Clone, Default)]
pub struct FakeBeds24(Arc<Mutex<Account>>);

type Answer = (StatusCode, Json<Value>);

impl FakeBeds24 {
    /// Starts the server; returns it with its address.
    pub async fn start() -> (Self, String) {
        let fake = Self::default();
        let router = Router::new()
            .route("/authentication/token", get(token))
            .route("/inventory/rooms/calendar", post(push))
            .route("/bookings", get(bookings))
            .route("/feed", get(feed))
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (fake, address)
    }

    pub fn set_down(&self, down: bool) {
        self.0.lock().unwrap().down = down;
    }

    /// The access token given before is refused from now on.
    pub fn end_token(&self) {
        self.0.lock().unwrap().tokens += 1;
    }

    /// What the iCal link answers.
    pub fn set_feed(&self, ics: String) {
        self.0.lock().unwrap().feed = ics;
    }

    /// Adds or replaces a booking.
    pub fn book(&self, id: u64, channel: &str, arrival: Date, departure: Date, status: &str) {
        self.0.lock().unwrap().bookings.insert(
            id,
            json!({
                "id": id, "roomId": ROOM_ID, "channel": channel, "status": status,
                "arrival": arrival, "departure": departure, "numAdult": 2, "numChild": 1,
                "price": 520, "commission": 93.6, "bookingTime": "2026-12-01T09:30:00Z",
                "firstName": "Secret", "email": "secret@example.test"
            }),
        );
    }

    /// The booking is no longer known at all.
    pub fn delete(&self, id: u64) {
        self.0.lock().unwrap().bookings.remove(&id);
    }

    /// Calls that changed the calendar so far.
    pub fn pushes(&self) -> usize {
        self.0.lock().unwrap().pushes
    }

    /// Entries received since the last call.
    pub fn take_entries(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap().entries)
    }

    fn check(&self, headers: &HeaderMap) -> Result<(), Answer> {
        let account = self.0.lock().unwrap();
        if account.down {
            return Err((StatusCode::SERVICE_UNAVAILABLE, Json(json!({}))));
        }
        if headers["token"] != format!("access_{}", account.tokens) {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({ "success": false, "error": "Token not valid" })),
            ));
        }
        Ok(())
    }
}

async fn token(State(fake): State<FakeBeds24>, headers: HeaderMap) -> Answer {
    let mut account = fake.0.lock().unwrap();
    if account.down {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})));
    }
    assert_eq!(headers["refreshToken"], REFRESH_TOKEN);
    account.tokens += 1;
    let token = format!("access_{}", account.tokens);
    (
        StatusCode::OK,
        Json(json!({ "token": token, "expiresIn": 86400 })),
    )
}

async fn push(
    State(fake): State<FakeBeds24>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Answer, Answer> {
    fake.check(&headers)?;
    assert_eq!(body[0]["roomId"], ROOM_ID);
    let mut account = fake.0.lock().unwrap();
    account.pushes += 1;
    let entries = body[0]["calendar"].as_array().unwrap().clone();
    account.entries.extend(entries);
    Ok((StatusCode::CREATED, Json(json!([{ "success": true }]))))
}

async fn bookings(
    State(fake): State<FakeBeds24>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Answer, Answer> {
    fake.check(&headers)?;
    let query = query.unwrap();
    let values = |name: &str| -> Vec<String> {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value.to_owned())
            .collect()
    };
    assert_eq!(values("roomId"), [ROOM_ID.to_string()]);
    let (ids, statuses, from) = (values("id"), values("status"), values("departureFrom"));
    let found: Vec<Value> = fake
        .0
        .lock()
        .unwrap()
        .bookings
        .values()
        .filter(|booking| {
            statuses
                .iter()
                .any(|status| booking["status"] == status.as_str())
                && (ids.is_empty() || ids.contains(&booking["id"].to_string()))
                && from
                    .iter()
                    .all(|from| booking["departure"].as_str().unwrap() >= from.as_str())
        })
        .cloned()
        .collect();
    // One booking a page, to read every page.
    let page: usize = values("page")[0].parse().unwrap();
    Ok((
        StatusCode::OK,
        Json(json!({
            "success": true,
            "data": found.iter().skip(page - 1).take(1).collect::<Vec<_>>(),
            "pages": { "nextPageExists": found.len() > page },
        })),
    ))
}

async fn feed(State(fake): State<FakeBeds24>) -> String {
    fake.0.lock().unwrap().feed.clone()
}
