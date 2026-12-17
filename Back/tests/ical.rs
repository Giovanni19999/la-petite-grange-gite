//! F014 acceptance tests against a disposable `MariaDB` container (requires Docker) and a fake
//! server of platform feeds: import, removal, export, failures, conflicts, booking check.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use common::{EMAIL, TestApp, json_body};
use serde_json::{Value, json};
use time::{Date, Duration, OffsetDateTime};

const OWNER_PHONE: &str = "+33600000001";

/// What the fake platforms answer, per platform name.
#[derive(Clone, Default)]
struct Platforms {
    feeds: Arc<Mutex<std::collections::HashMap<String, (StatusCode, String)>>>,
}

impl Platforms {
    fn set(&self, platform: &str, status: StatusCode, body: String) {
        self.feeds
            .lock()
            .unwrap()
            .insert(platform.to_owned(), (status, body));
    }
}

async fn feed(State(platforms): State<Platforms>, Path(name): Path<String>) -> impl IntoResponse {
    platforms
        .feeds
        .lock()
        .unwrap()
        .get(&name)
        .cloned()
        .unwrap_or((StatusCode::NOT_FOUND, String::new()))
}

/// Starts the fake platforms; returns their base URL.
async fn fake_platforms(platforms: Platforms) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new()
        .route("/{name}", get(feed))
        .with_state(platforms);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

fn ics_date(date: Date) -> String {
    format!(
        "{:04}{:02}{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// A platform feed with the given `(uid, start, end)` events.
fn calendar(events: &[(&str, Date, Date)]) -> String {
    let mut text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Fake//EN\r\n".to_owned();
    for (uid, start, end) in events {
        write!(
            text,
            "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART;VALUE=DATE:{}\r\nDTEND;VALUE=DATE:{}\r\n\
             SUMMARY:Reserved\r\nEND:VEVENT\r\n",
            ics_date(*start),
            ics_date(*end)
        )
        .unwrap();
    }
    text.push_str("END:VCALENDAR\r\n");
    text
}

struct Setup {
    app: TestApp,
    cookie: String,
    platforms: Platforms,
}

/// The app with the owners' contacts, rental terms chosen, and both platforms' import URLs
/// pointing to the fake server.
async fn setup() -> Setup {
    let app = TestApp::start().await;
    let cookie = app.owner_cookie().await;
    let platforms = Platforms::default();
    platforms.set("airbnb", StatusCode::OK, calendar(&[]));
    platforms.set("booking", StatusCode::OK, calendar(&[]));
    let base = fake_platforms(platforms.clone()).await;
    for code in ["airbnb", "booking"] {
        let response = app
            .send_json(
                "PUT",
                &format!("/api/admin/ical/feeds/{code}"),
                Some(&cookie),
                &json!({ "import_url": format!("{base}/{code}") }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
    let mut rules = json_body(app.get("/api/admin/house-rules", Some(&cookie)).await).await;
    rules["terms_page"] = json!(2);
    app.send_json("PUT", "/api/admin/house-rules", Some(&cookie), &rules)
        .await;
    sqlx::query(
        "UPDATE messaging_settings SET smtp_host = 'smtp.example.test', \
         from_address = 'site@example.test', sms_enabled = TRUE, owner_emails = ?, \
         owner_phones = ? WHERE id = 1",
    )
    .bind(json!([EMAIL]).to_string())
    .bind(json!([OWNER_PHONE]).to_string())
    .execute(&app.pool)
    .await
    .unwrap();
    Setup {
        app,
        cookie,
        platforms,
    }
}

async fn sync(setup: &Setup) -> Value {
    let response = setup
        .app
        .send_json(
            "POST",
            "/api/admin/ical/sync",
            Some(&setup.cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

async fn screen(setup: &Setup) -> Value {
    json_body(setup.app.get("/api/admin/ical", Some(&setup.cookie)).await).await
}

async fn prices(app: &TestApp, from: Date, to: Date) -> Vec<Value> {
    json_body(
        app.get(&format!("/api/calendar?from={from}&to={to}"), None)
            .await,
    )
    .await["nights"]
        .as_array()
        .unwrap()
        .iter()
        .map(|night| night["price"].clone())
        .collect()
}

async fn export(app: &TestApp, url: &str) -> (StatusCode, String) {
    let path = url
        .split_once("/api/")
        .map(|(_, path)| format!("/api/{path}"))
        .unwrap();
    let response = app.get(&path, None).await;
    let status = response.status();
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn booking(arrival: Date, departure: Date) -> Value {
    json!({
        "arrival": arrival, "departure": departure, "adults": 2, "children": 0, "lang": "fr",
        "guest": {
            "first_name": "Léa", "last_name": "Martin", "email": "lea@example.test",
            "phone": "+33612345678", "street": "1 rue des Lilas", "postcode": "75001",
            "town": "Paris", "country": "France"
        },
        "arrival_time": 1080, "terms_accepted": true
    })
}

#[tokio::test]
async fn f014_s01_s02_s03_platform_stays_are_imported_once_and_freed() {
    let setup = setup().await;
    setup.platforms.set(
        "airbnb",
        StatusCode::OK,
        calendar(&[
            ("a1@airbnb.com", day(40), day(44)),
            ("old@airbnb.com", day(-10), day(-5)),
        ]),
    );
    let results = sync(&setup).await;
    assert_eq!(
        results[0],
        json!({ "platform": "Airbnb", "stays": 1, "error": null })
    );
    // F014-S03: read twice, kept once.
    sync(&setup).await;
    let view = screen(&setup).await;
    assert_eq!(view["stays"].as_array().unwrap().len(), 1);
    assert_eq!(view["stays"][0]["platform"], "Airbnb");
    assert_eq!(view["stays"][0]["start"], json!(day(40)));
    assert_eq!(view["stays"][0]["conflict"], false);
    assert_eq!(view["feeds"][0]["stays_read"], 1);

    let nights = prices(&setup.app, day(39), day(45)).await;
    assert_eq!(nights[0], 10000);
    assert!(nights[1..5].iter().all(Value::is_null));
    assert_eq!(nights[5], 10000);

    // F014-S02: cancelled on the platform.
    setup.platforms.set("airbnb", StatusCode::OK, calendar(&[]));
    sync(&setup).await;
    assert!(
        prices(&setup.app, day(40), day(44))
            .await
            .iter()
            .all(|price| price == 10000)
    );
    assert_eq!(screen(&setup).await["stays"], json!([]));
}

#[tokio::test]
async fn f011_s09_ended_stays_are_kept_when_the_feed_drops_them() {
    let setup = setup().await;
    let (arrival, departure) = (day(30), day(33));
    setup.platforms.set(
        "airbnb",
        StatusCode::OK,
        calendar(&[
            ("past@airbnb.com", day(5), day(8)),
            ("future@airbnb.com", arrival, departure),
        ]),
    );
    sync(&setup).await;
    // The first one ended yesterday.
    sqlx::query("UPDATE imported_stays SET start_date = ?, end_date = ? WHERE uid LIKE 'past%'")
        .bind(day(-4))
        .bind(day(-1))
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup.platforms.set("airbnb", StatusCode::OK, calendar(&[]));
    sync(&setup).await;
    let summary = json_body(
        setup
            .app
            .get(
                &format!(
                    "/api/admin/tourist-tax/summary?from={}&to={departure}",
                    day(-10)
                ),
                Some(&setup.cookie),
            )
            .await,
    )
    .await;
    let stays = summary["stays"].as_array().unwrap();
    assert_eq!(stays.len(), 1);
    assert_eq!(stays[0]["arrival"], day(-4).to_string());
    let nights = prices(&setup.app, arrival, departure).await;
    assert!(nights.iter().all(|price| !price.is_null()));
}

#[tokio::test]
async fn f014_s04_s05_export_hides_every_detail_and_is_secret() {
    let setup = setup().await;
    let cookie = setup.cookie.clone();
    let response = setup
        .app
        .send_json(
            "POST",
            "/api/admin/blocked-periods",
            Some(&cookie),
            &json!({ "start": day(20), "end": day(25), "kind": "family", "label": "Grandparents", "people": 4 }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = setup
        .app
        .send_json("POST", "/api/bookings", None, &booking(day(30), day(33)))
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    setup.platforms.set(
        "booking",
        StatusCode::OK,
        calendar(&[("b1@booking.com", day(50), day(52))]),
    );
    setup.platforms.set(
        "airbnb",
        StatusCode::OK,
        calendar(&[("a1@airbnb.com", day(60), day(62))]),
    );
    sync(&setup).await;

    let view = screen(&setup).await;
    let airbnb_url = view["feeds"][0]["export_url"].as_str().unwrap().to_owned();
    assert!(airbnb_url.starts_with("https://gite.example.test/api/ical/"));
    let (status, ics) = export(&setup.app, &airbnb_url).await;
    assert_eq!(status, StatusCode::OK);
    assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
    for (start, end) in [(day(20), day(25)), (day(30), day(33)), (day(50), day(52))] {
        assert!(
            ics.contains(&format!(
                "DTSTART;VALUE=DATE:{}\r\nDTEND;VALUE=DATE:{}\r\n",
                ics_date(start),
                ics_date(end)
            )),
            "{ics}"
        );
    }
    // Airbnb's own stay is not sent back to Airbnb, but is sent to Booking.
    assert!(!ics.contains(&ics_date(day(60))));
    let booking_url = view["feeds"][1]["export_url"].as_str().unwrap().to_owned();
    assert!(
        export(&setup.app, &booking_url)
            .await
            .1
            .contains(&ics_date(day(60)))
    );
    for secret in ["Grandparents", "Léa", "Martin", "LPG-", "family", "Booking"] {
        assert!(!ics.contains(secret), "{secret} leaked");
    }
    assert!(ics.matches("SUMMARY:Not available").count() >= 4);

    // F014-S05: secret and regenerable.
    let (status, _) = export(&setup.app, "https://x/api/ical/wrong-token.ics").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let response = setup
        .app
        .send_json(
            "POST",
            "/api/admin/ical/feeds/airbnb/token",
            Some(&cookie),
            &json!({}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        export(&setup.app, &airbnb_url).await.0,
        StatusCode::NOT_FOUND
    );
    let new_url = screen_url(&setup).await;
    assert_ne!(new_url, airbnb_url);
    assert_eq!(export(&setup.app, &new_url).await.0, StatusCode::OK);
}

async fn screen_url(setup: &Setup) -> String {
    screen(setup).await["feeds"][0]["export_url"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn f014_s06_failing_source_keeps_stays_and_alerts_once() {
    let setup = setup().await;
    setup.platforms.set(
        "booking",
        StatusCode::OK,
        calendar(&[("b1@booking.com", day(40), day(43))]),
    );
    sync(&setup).await;
    setup.platforms.set(
        "booking",
        StatusCode::OK,
        "<html>Please log in</html>".to_owned(),
    );
    let results = sync(&setup).await;
    assert_eq!(
        results[1]["error"],
        "ce lien ne donne pas un calendrier iCal"
    );
    let view = screen(&setup).await;
    assert_eq!(
        view["feeds"][1]["error"],
        "ce lien ne donne pas un calendrier iCal"
    );
    assert!(view["feeds"][1]["last_success_at"].is_string());
    // The stays read before are kept.
    assert_eq!(view["stays"].as_array().unwrap().len(), 1);

    // Failing for more than 2 hours: one alert.
    sqlx::query("UPDATE ical_feeds SET failing_since = failing_since - INTERVAL 3 HOUR")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup
        .platforms
        .set("booking", StatusCode::INTERNAL_SERVER_ERROR, String::new());
    sync(&setup).await;
    sync(&setup).await;
    setup.app.messaging.process_due().await.unwrap();
    let alerts: Vec<_> = setup
        .app
        .mailer
        .sent()
        .into_iter()
        .filter(|email| email.subject == "Calendrier Booking illisible")
        .collect();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].to, EMAIL);
}

#[tokio::test]
async fn f014_s07_double_booking_alerted_once_and_echo_ignored() {
    let setup = setup().await;
    let response = setup
        .app
        .send_json("POST", "/api/bookings", None, &booking(day(40), day(44)))
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    setup.app.messaging.process_due().await.unwrap();

    // Echo: Booking sends back exactly the site's own dates.
    setup.platforms.set(
        "booking",
        StatusCode::OK,
        calendar(&[("echo@booking.com", day(40), day(44))]),
    );
    sync(&setup).await;
    assert_eq!(screen(&setup).await["stays"][0]["conflict"], false);

    // A real double booking.
    setup.platforms.set(
        "booking",
        StatusCode::OK,
        calendar(&[
            ("echo@booking.com", day(40), day(44)),
            ("b2@booking.com", day(42), day(45)),
        ]),
    );
    sync(&setup).await;
    sync(&setup).await;
    let stays = screen(&setup).await["stays"].clone();
    assert_eq!(stays[1]["conflict"], true);
    setup.app.messaging.process_due().await.unwrap();
    let conflicts: Vec<_> = setup
        .app
        .mailer
        .sent()
        .into_iter()
        .filter(|email| {
            email
                .subject
                .starts_with("Conflit de réservation : Booking")
        })
        .collect();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(
        setup
            .app
            .sms
            .sent()
            .iter()
            .filter(|sms| sms.to == OWNER_PHONE && sms.text.starts_with("Conflit"))
            .count(),
        1
    );
}

#[tokio::test]
async fn f014_s08_feeds_are_read_again_before_a_direct_booking() {
    let setup = setup().await;
    sync(&setup).await;
    // Airbnb got a booking since the last read.
    setup.platforms.set(
        "airbnb",
        StatusCode::OK,
        calendar(&[("a1@airbnb.com", day(40), day(44))]),
    );
    let response = setup
        .app
        .send_json("POST", "/api/bookings", None, &booking(day(42), day(45)))
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        json_body(response)
            .await
            .to_string()
            .contains("dates indisponibles")
    );

    // Booking cannot be read: the booking goes on, the owners are told.
    setup
        .platforms
        .set("booking", StatusCode::SERVICE_UNAVAILABLE, String::new());
    let response = setup
        .app
        .send_json("POST", "/api/bookings", None, &booking(day(50), day(53)))
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    setup.app.messaging.process_due().await.unwrap();
    let told = setup
        .app
        .mailer
        .sent()
        .into_iter()
        .find(|email| email.subject.starts_with("Vérifiez Booking"))
        .unwrap();
    assert_eq!(told.to, EMAIL);
    assert!(told.text.contains("LPG-"));
}

#[tokio::test]
async fn f014_screen_is_admin_only_and_checks_its_values() {
    let setup = setup().await;
    for uri in ["/api/admin/ical"] {
        assert_eq!(
            setup.app.get(uri, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let response = setup
        .app
        .send_json(
            "PUT",
            "/api/admin/ical/feeds/airbnb",
            Some(&setup.cookie),
            &json!({ "import_url": "ftp://example.test/cal.ics" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let response = setup
        .app
        .send_json(
            "PUT",
            "/api/admin/ical/feeds/airbnb",
            Some(&setup.cookie),
            &json!({ "import_url": "webcal://www.airbnb.test/calendar/ical/1.ics?s=secret" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        screen(&setup).await["feeds"][0]["import_url"],
        "https://www.airbnb.test/calendar/ical/1.ics?s=secret"
    );
    let response = setup
        .app
        .send_json(
            "PUT",
            "/api/admin/ical/settings",
            Some(&setup.cookie),
            &json!({ "poll_minutes": 1, "alert_after_minutes": 120 }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let response = setup
        .app
        .send_json(
            "PUT",
            "/api/admin/ical/feeds/direct",
            Some(&setup.cookie),
            &json!({ "import_url": "" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
