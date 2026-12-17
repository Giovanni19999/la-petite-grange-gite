//! F013 acceptance tests against a disposable `MariaDB` container (requires Docker) and a fake
//! Beds24: sending by difference, import, outage, platforms linked and stopped.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use std::fmt::Write as _;

use axum::http::StatusCode;
use common::fake_beds24::FakeBeds24;
use common::{EMAIL, TestApp, json_body};
use serde_json::{Value, json};
use time::{Date, Duration, OffsetDateTime};

const MANAGER: &str = "/api/admin/channel-manager";

fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

fn ics(stays: &[(&str, Date, Date)]) -> String {
    let mut text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Fake//EN\r\n".to_owned();
    for (uid, start, end) in stays {
        let date = |date: &Date| date.to_string().replace('-', "");
        write!(
            text,
            "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART;VALUE=DATE:{}\r\nDTEND;VALUE=DATE:{}\r\n\
             SUMMARY:Reserved\r\nEND:VEVENT\r\n",
            date(start),
            date(end)
        )
        .unwrap();
    }
    text.push_str("END:VCALENDAR\r\n");
    text
}

struct Setup {
    app: TestApp,
    cookie: String,
    beds24: FakeBeds24,
    address: String,
}

impl Setup {
    /// Beds24 configured, prices on every channel, nothing linked yet.
    async fn new(trial: bool) -> Self {
        let (beds24, address) = FakeBeds24::start().await;
        let app = TestApp::start_with_beds24(&address, trial).await;
        let cookie = app.owner_cookie().await;
        sqlx::query(
            "UPDATE messaging_settings SET smtp_host = 'smtp.example.test', \
             from_address = 'site@example.test', owner_emails = ? WHERE id = 1",
        )
        .bind(json!([EMAIL]).to_string())
        .execute(&app.pool)
        .await
        .unwrap();
        let setup = Self {
            app,
            cookie,
            beds24,
            address,
        };
        let prices = json!({
            "airbnb": { "listed": 12000, "net": 10000 },
            "booking": { "listed": 13050, "net": 10000 },
        });
        setup.ok("PUT", "/api/admin/prices/defaults", &prices).await;
        let mut rules = setup.read("/api/admin/house-rules").await;
        rules["terms_page"] = json!(2);
        setup.ok("PUT", "/api/admin/house-rules", &rules).await;
        setup
    }

    /// Both platforms linked, everything sent.
    async fn linked() -> Self {
        let setup = Self::new(false).await;
        for (code, number) in [("airbnb", 1), ("booking", 2)] {
            let answer = setup.link(code, number, false).await;
            assert_eq!(answer, json!({ "linked": true, "unknown": [] }));
        }
        setup.beds24.take_entries();
        setup
    }

    async fn send(&self, method: &str, uri: &str, body: &Value) -> (StatusCode, Value) {
        let response = self
            .app
            .send_json(method, uri, Some(&self.cookie), body)
            .await;
        let status = response.status();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        // Some answers have no body.
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn ok(&self, method: &str, uri: &str, body: &Value) -> Value {
        let (status, value) = self.send(method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {value}");
        value
    }

    async fn read(&self, uri: &str) -> Value {
        json_body(self.app.get(uri, Some(&self.cookie)).await).await
    }

    async fn screen(&self) -> Value {
        self.read(MANAGER).await
    }

    async fn link(&self, code: &str, number: u8, confirmed: bool) -> Value {
        self.ok(
            "PUT",
            &format!("{MANAGER}/platforms/{code}/link"),
            &json!({ "price_number": number, "confirmed": confirmed }),
        )
        .await
    }

    async fn set_ical(&self, code: &str) {
        let url = json!({ "import_url": format!("{}/feed", self.address) });
        self.ok("PUT", &format!("/api/admin/ical/feeds/{code}"), &url)
            .await;
    }

    async fn read_ical(&self) {
        self.ok("POST", "/api/admin/ical/sync", &json!({})).await;
    }

    /// The owners ask for an exchange.
    async fn sync(&self) {
        let body = json!({ "everything": false });
        self.ok("POST", &format!("{MANAGER}/sync"), &body).await;
    }

    /// A round of the background task, as if one minute had passed.
    async fn round(&self) {
        sqlx::query(
            "UPDATE channel_manager SET last_attempt_at = last_attempt_at - INTERVAL 1 MINUTE",
        )
        .execute(&self.app.pool)
        .await
        .unwrap();
        self.app.channels.sync_due().await.unwrap();
    }

    async fn book(&self, arrival: Date, departure: Date) -> (StatusCode, Value) {
        let body = json!({
            "arrival": arrival, "departure": departure, "adults": 2, "children": 0,
            "lang": "fr",
            "guest": {
                "first_name": "Léa", "last_name": "Martin", "email": "lea@example.test",
                "phone": "+33612345678", "street": "1 rue des Lilas", "postcode": "75001",
                "town": "Paris", "country": "France"
            },
            "arrival_time": 1080, "terms_accepted": true
        });
        self.send("POST", "/api/bookings", &body).await
    }

    /// Whether each night is open on the site.
    async fn open(&self, from: Date, to: Date) -> Vec<bool> {
        self.read(&format!("/api/calendar?from={from}&to={to}"))
            .await["nights"]
            .as_array()
            .unwrap()
            .iter()
            .map(|night| !night["price"].is_null())
            .collect()
    }

    /// Number of emails sent whose subject contains `text`.
    async fn emails(&self, text: &str) -> usize {
        self.app.messaging.process_due().await.unwrap();
        self.app
            .mailer
            .sent()
            .iter()
            .filter(|email| email.subject.contains(text))
            .count()
    }
}

fn count(stays: &Value) -> usize {
    stays.as_array().unwrap().len()
}

#[tokio::test]
async fn f013_s01_only_the_changed_nights_are_sent() {
    let setup = Setup::new(false).await;
    setup.link("airbnb", 1, false).await;
    setup.link("booking", 2, false).await;
    let first = setup.beds24.take_entries();
    assert_eq!(first.len(), 2, "one group of nights per platform linked");
    assert_eq!(first[1]["from"], json!(day(0)));
    assert_eq!(first[1]["override"], "none");
    assert_eq!(first[1]["price1"].as_f64(), Some(120.0));
    assert_eq!(first[1]["price2"].as_f64(), Some(130.5));

    let range = json!({
        "start": day(12), "end": day(13), "min_nights": 3,
        "prices": { "booking": { "listed": 20000, "net": 16000 } }
    });
    setup.ok("POST", "/api/admin/prices/ranges", &range).await;
    let works = json!({ "start": day(20), "end": day(22), "kind": "closure", "label": "Toit" });
    setup.ok("POST", "/api/admin/blocked-periods", &works).await;
    assert_eq!(setup.screen().await["to_send"], 3);
    setup.round().await;
    let sent = setup.beds24.take_entries();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0]["from"], json!(day(12)));
    assert_eq!(sent[0]["to"], json!(day(12)));
    assert_eq!(sent[0]["minStay"], 3);
    assert_eq!(sent[0]["price2"].as_f64(), Some(200.0));
    assert_eq!(sent[0]["price1"].as_f64(), Some(120.0));
    assert_eq!(sent[1]["from"], json!(day(20)));
    assert_eq!(sent[1]["to"], json!(day(21)));
    assert_eq!(sent[1]["override"], "blackout");

    // Nothing is sent twice, unless asked for.
    let pushes = setup.beds24.pushes();
    setup.round().await;
    assert_eq!(setup.beds24.pushes(), pushes);
    assert_eq!(setup.screen().await["to_send"], 0);
    let everything = json!({ "everything": true });
    setup
        .ok("POST", &format!("{MANAGER}/sync"), &everything)
        .await;
    assert_eq!(setup.beds24.pushes(), pushes + 1);

    // An access token ended before its time is renewed.
    setup.beds24.end_token();
    setup.sync().await;
    assert_eq!(setup.screen().await["state"]["error"], Value::Null);
}

#[tokio::test]
async fn f013_s02_trial_mode_sends_nothing() {
    let setup = Setup::new(true).await;
    setup.round().await;
    let screen = setup.screen().await;
    assert_eq!(screen["trial"], true);
    assert_eq!(screen["service"]["name"], "Beds24");
    assert!(screen["to_send"].as_u64().unwrap() > 300);
    assert_eq!(setup.beds24.pushes(), 0);
    let (status, _) = setup
        .send(
            "PUT",
            &format!("{MANAGER}/platforms/airbnb/link"),
            &json!({ "price_number": 1, "confirmed": true }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn f013_s03_bookings_are_imported_once() {
    let setup = Setup::linked().await;
    let beds24 = &setup.beds24;
    beds24.book(7, "booking", day(40), day(44), "confirmed");
    beds24.book(8, "airbnb", day(60), day(62), "new");
    beds24.book(9, "direct", day(70), day(72), "confirmed");
    setup.sync().await;
    setup.sync().await;
    let screen = setup.screen().await;
    assert_eq!(count(&screen["stays"]), 2);
    let stay = &screen["stays"][0];
    assert_eq!(stay["platform"], "Booking");
    assert_eq!(stay["amount"], 52_000);
    assert_eq!(stay["commission"], 9_360);
    assert_eq!(stay["adults"], 2);
    assert_eq!(stay["children"], 1);
    assert_eq!(stay["booked_on"], "2026-12-01");
    assert_eq!(screen["state"]["other_bookings"], 1);
    assert!(!screen.to_string().contains("ecret"));
    assert_eq!(
        setup.open(day(39), day(45)).await,
        [true, false, false, false, false, true]
    );
    // Beds24 already knows: nothing to close there.
    assert_eq!(beds24.take_entries(), Vec::<Value>::new());

    beds24.book(7, "booking", day(41), day(45), "confirmed");
    setup.sync().await;
    let screen = setup.screen().await;
    assert_eq!(count(&screen["stays"]), 2);
    assert_eq!(screen["stays"][0]["start"], json!(day(41)));
    assert!(screen["events"].to_string().contains("déplacé"));

    beds24.book(7, "booking", day(41), day(45), "cancelled");
    beds24.delete(8);
    setup.sync().await;
    let screen = setup.screen().await;
    let stays = screen["stays"].as_array().unwrap();
    assert_eq!(stays.len(), 2);
    assert!(stays.iter().all(|stay| stay["cancelled"] == true));
    assert!(screen["events"].to_string().contains("annulé"));
    assert!(setup.open(day(39), day(64)).await.iter().all(|open| *open));
}

#[tokio::test]
async fn f013_s04_s05_outage_alerted_once_then_caught_up() {
    let setup = Setup::linked().await;
    let beds24 = &setup.beds24;
    let outage = format!("{MANAGER}/outage");
    beds24.set_feed(ics(&[("b1@booking.com", day(50), day(52))]));
    setup.set_ical("booking").await;
    // Linked: its iCal link is not read.
    setup.read_ical().await;
    assert_eq!(setup.open(day(50), day(52)).await, [true, true]);

    beds24.set_down(true);
    setup.sync().await;
    let state = setup.screen().await["state"].clone();
    assert_eq!(state["error"], "le service ne répond pas");
    assert_eq!(state["fallback"], false);
    assert_eq!(setup.read(&outage).await["outage"], false);
    let prices = json!({ "booking": { "listed": 14000, "net": 11000 } });
    setup.ok("PUT", "/api/admin/prices/defaults", &prices).await;
    sqlx::query("UPDATE channel_manager SET failing_since = failing_since - INTERVAL 31 MINUTE")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup.round().await;
    setup.round().await;
    assert_eq!(setup.emails("ne répond plus").await, 1);
    assert_eq!(setup.read(&outage).await["outage"], true);
    assert_eq!(setup.screen().await["state"]["fallback"], true);
    setup.read_ical().await;
    assert_eq!(setup.open(day(50), day(52)).await, [false, false]);

    // F013-S05
    beds24.set_down(false);
    beds24.book(7, "booking", day(50), day(52), "confirmed");
    beds24.book(8, "airbnb", day(60), day(62), "confirmed");
    setup.round().await;
    let screen = setup.screen().await;
    assert_eq!(screen["state"]["error"], Value::Null);
    assert_eq!(screen["state"]["fallback"], false);
    assert_eq!(screen["to_send"], 0);
    assert_eq!(count(&screen["stays"]), 2);
    let entries = beds24.take_entries();
    assert_eq!(entries[0]["price2"].as_f64(), Some(140.0));
    assert_eq!(setup.emails("répond de nouveau").await, 1);
    assert_eq!(setup.read(&outage).await["outage"], false);
}

#[tokio::test]
async fn f013_s06_a_platform_is_stopped_after_its_last_stay() {
    let setup = Setup::linked().await;
    setup
        .beds24
        .book(7, "booking", day(40), day(44), "confirmed");
    setup.sync().await;
    let feeds = setup.read("/api/admin/ical").await;
    let export = feeds["feeds"][1]["export_url"].as_str().unwrap();
    let export = format!("/api/{}", export.split_once("/api/").unwrap().1);

    let nothing = json!({});
    let retire = format!("{MANAGER}/platforms/booking/retire");
    setup.ok("POST", &retire, &nothing).await;
    let entries = setup.beds24.take_entries();
    assert_ne!(entries, Vec::<Value>::new());
    for entry in &entries {
        assert_eq!(entry["channels"]["booking"]["maxBookings"], 0);
        assert_eq!(entry["channels"]["airbnb"]["maxBookings"], Value::Null);
        assert_eq!(entry["price1"].as_f64(), Some(120.0));
    }
    let booking = setup.screen().await["platforms"][1].clone();
    assert_eq!(booking["status"], "retiring");
    assert_eq!(booking["upcoming"], 1);
    assert_eq!(booking["last_departure"], json!(day(44)));
    assert_eq!(setup.open(day(40), day(44)).await, [false; 4]);
    let response = setup.app.get(&export, None).await;
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert_eq!(text.matches("BEGIN:VEVENT").count(), 1, "{text}");
    let today = day(0).to_string().replace('-', "");
    assert!(text.contains(&format!("DTSTART;VALUE=DATE:{today}")));

    // The last guest has left.
    sqlx::query("UPDATE imported_stays SET start_date = ?, end_date = ?")
        .bind(day(-4))
        .bind(day(-1))
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup
        .beds24
        .book(7, "booking", day(-4), day(-1), "confirmed");
    setup.round().await;
    let booking = setup.screen().await["platforms"][1].clone();
    assert_eq!(booking["status"], "inactive");
    let book = setup.read("/api/admin/prices").await;
    assert_eq!(book["channels"][2]["status"], "inactive");
    assert_eq!(book["defaults"]["booking"]["listed"], 13050);

    let activate = format!("{MANAGER}/platforms/booking/activate");
    setup.ok("POST", &activate, &nothing).await;
    let entries = setup.beds24.take_entries();
    assert_eq!(entries[0]["price2"].as_f64(), Some(130.5));
    let direct = format!("{MANAGER}/platforms/direct/retire");
    assert_eq!(
        setup.send("POST", &direct, &nothing).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn f013_s08_linking_lists_the_stays_beds24_does_not_have() {
    let setup = Setup::new(false).await;
    setup.beds24.set_feed(ics(&[
        ("a1@airbnb.com", day(50), day(52)),
        ("a2@airbnb.com", day(60), day(63)),
    ]));
    setup.set_ical("airbnb").await;
    setup.read_ical().await;
    setup
        .beds24
        .book(8, "airbnb", day(60), day(63), "confirmed");
    // What the owners noted about it is attached to this row: it has to stay.
    let id: u64 = sqlx::query_scalar("SELECT id FROM imported_stays WHERE uid LIKE 'a2%'")
        .fetch_one(&setup.app.pool)
        .await
        .unwrap();

    let answer = setup.link("airbnb", 1, false).await;
    assert_eq!(
        answer,
        json!({ "linked": false, "unknown": [{ "start": day(50), "end": day(52) }] })
    );
    assert_eq!(setup.screen().await["platforms"][0]["linked"], false);
    assert_eq!(setup.beds24.pushes(), 0);

    let answer = setup.link("airbnb", 1, true).await;
    assert_eq!(answer["linked"], true);
    let screen = setup.screen().await;
    assert_eq!(screen["platforms"][0]["linked"], true);
    assert_eq!(count(&screen["stays"]), 1);
    let kept: (u64, String) = sqlx::query_as("SELECT id, source FROM imported_stays")
        .fetch_one(&setup.app.pool)
        .await
        .unwrap();
    assert_eq!(kept, (id, "manager".to_owned()));
    // The price number of a platform is its own.
    let (status, _) = setup
        .send(
            "PUT",
            &format!("{MANAGER}/platforms/booking/link"),
            &json!({ "price_number": 1, "confirmed": false }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Back to iCal: its link is read again.
    let link = format!("{MANAGER}/platforms/airbnb/link");
    setup.ok("DELETE", &link, &json!({})).await;
    setup.read_ical().await;
    assert_eq!(setup.open(day(50), day(52)).await, [false, false]);
    assert_eq!(count(&setup.screen().await["stays"]), 2);
}

#[tokio::test]
async fn f013_s09_bookings_are_imported_just_before_a_direct_booking() {
    let setup = Setup::linked().await;
    setup
        .beds24
        .book(7, "booking", day(40), day(44), "confirmed");
    let (status, answer) = setup.book(day(42), day(45)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(answer.to_string().contains("dates indisponibles"));

    // Beds24 unreachable, and no iCal link to read instead: the owners are told.
    setup.beds24.set_down(true);
    let (status, _) = setup.book(day(50), day(53)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(setup.emails("Vérifiez").await > 0);
}

#[tokio::test]
async fn f013_s10_a_cancelled_direct_booking_opens_its_nights_everywhere() {
    let setup = Setup::linked().await;
    let (status, _) = setup.book(day(40), day(44)).await;
    assert_eq!(status, StatusCode::CREATED);
    setup.round().await;
    let entries = setup.beds24.take_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["override"], "blackout");
    assert_eq!(entries[0]["from"], json!(day(40)));
    assert_eq!(entries[0]["to"], json!(day(43)));

    // Same dates on a platform: a real double booking, not a copy of the site's own closure.
    let on_airbnb = |status| {
        setup.beds24.book(7, "airbnb", day(40), day(44), status);
    };
    on_airbnb("confirmed");
    setup.sync().await;
    assert_eq!(setup.emails("Conflit de réservation : Airbnb").await, 1);
    on_airbnb("cancelled");
    sqlx::query("UPDATE bookings SET status = 'annulee'")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup.sync().await;
    let entries = setup.beds24.take_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["override"], "none");
    assert_eq!(setup.open(day(40), day(44)).await, [true; 4]);
}

#[tokio::test]
async fn f013_screen_is_admin_only_and_checks_its_values() {
    let setup = Setup::new(false).await;
    for uri in [MANAGER.to_owned(), format!("{MANAGER}/outage")] {
        let response = setup.app.get(&uri, None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let settings = format!("{MANAGER}/settings");
    let wrong = json!({ "import_minutes": 1, "alert_after_minutes": 30 });
    assert_eq!(
        setup.send("PUT", &settings, &wrong).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let wanted = json!({ "import_minutes": 10, "alert_after_minutes": 60 });
    setup.ok("PUT", &settings, &wanted).await;
    assert_eq!(setup.screen().await["settings"], wanted);
}
