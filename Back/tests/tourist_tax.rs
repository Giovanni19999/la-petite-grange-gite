//! F011 acceptance tests against a disposable `MariaDB` container (requires Docker): dated
//! rates, tax received, platform stays, town-hall summary and its export, classification.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::http::{StatusCode, header};
use common::{TestApp, json_body};
use serde_json::{Value, json};
use time::{Date, Duration, Month, OffsetDateTime};

const BASE: &str = "/api/admin/tourist-tax";
/// Seed page "Le gîte", published: stands for the rental terms page.
const TERMS_PAGE: u64 = 2;

fn day(days: i64) -> Date {
    OffsetDateTime::now_utc().date() + Duration::days(days)
}

struct Setup {
    app: TestApp,
    cookie: String,
}

impl Setup {
    /// Booking open, 1.70 € + 10 % for every night.
    async fn new() -> Self {
        let app = TestApp::start().await;
        let cookie = app.owner_cookie().await;
        let setup = Self { app, cookie };
        let mut rules = setup.get("/api/admin/house-rules").await;
        rules["terms_page"] = json!(TERMS_PAGE);
        let status = setup.put("/api/admin/house-rules", &rules).await.0;
        assert_eq!(status, StatusCode::NO_CONTENT);
        setup.rate("2020-01-01", 170).await;
        setup
    }

    async fn get(&self, uri: &str) -> Value {
        json_body(self.app.get(uri, Some(&self.cookie)).await).await
    }

    async fn put(&self, uri: &str, body: &Value) -> (StatusCode, Value) {
        let response = self
            .app
            .send_json("PUT", uri, Some(&self.cookie), body)
            .await;
        let status = response.status();
        if status == StatusCode::NO_CONTENT {
            return (status, Value::Null);
        }
        (status, json_body(response).await)
    }

    async fn rate(&self, from: &str, per_adult_night: u64) {
        let (status, _) = self
            .put(
                &format!("{BASE}/rates/{from}"),
                &json!({ "per_adult_night": per_adult_night, "additional_bp": 1000 }),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    /// Books for 2 adults and 1 child; returns the id and the tracking token.
    async fn book(&self, arrival: Date, departure: Date) -> (u64, String) {
        let response = self
            .app
            .send_json(
                "POST",
                "/api/bookings",
                None,
                &json!({
                    "arrival": arrival, "departure": departure, "adults": 2, "children": 1,
                    "lang": "fr",
                    "guest": {
                        "first_name": "Léa", "last_name": "Martin", "email": "lea@example.test",
                        "phone": "+33612345678", "street": "1 rue des Lilas",
                        "postcode": "75001", "town": "Paris", "country": "France"
                    },
                    "arrival_time": 1080, "message": "", "terms_accepted": true
                }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let token = json_body(response).await["token"]
            .as_str()
            .unwrap()
            .to_owned();
        let id = sqlx::query_scalar("SELECT id FROM bookings WHERE token = ?")
            .bind(&token)
            .fetch_one(&self.app.pool)
            .await
            .unwrap();
        (id, token)
    }

    /// Moves a booking (the API only books stays to come).
    async fn move_booking(&self, id: u64, arrival: Date, departure: Date) {
        sqlx::query("UPDATE bookings SET arrival = ?, departure = ? WHERE id = ?")
            .bind(arrival)
            .bind(departure)
            .bind(id)
            .execute(&self.app.pool)
            .await
            .unwrap();
    }

    /// A stay read from the platform `code`.
    async fn imported(&self, code: &str, start: Date, end: Date) -> u64 {
        sqlx::query(
            "INSERT INTO imported_stays \
             (cottage_id, channel_id, uid, start_date, end_date, first_seen_at) \
             SELECT (SELECT MIN(id) FROM cottages), id, CONCAT(code, ?), ?, ?, NOW(3) \
             FROM channels WHERE code = ?",
        )
        .bind(start.to_string())
        .bind(start)
        .bind(end)
        .bind(code)
        .execute(&self.app.pool)
        .await
        .unwrap()
        .last_insert_id()
    }

    async fn summary(&self, from: Date, to: Date) -> Value {
        self.get(&format!("{BASE}/summary?from={from}&to={to}"))
            .await
    }
}

fn guests(adults: u8) -> Value {
    json!({ "guests": { "adults": adults, "children": 1 } })
}

#[tokio::test]
async fn f011_s02_s07_tax_received_on_arrival_apart_from_the_payments() {
    let setup = Setup::new().await;
    let (id, token) = setup.book(day(60), day(63)).await;
    let uri = format!("{BASE}/stays/direct/{id}");
    let stay = setup.get(&uri).await;
    assert_eq!(stay["due"], 1122);
    assert_eq!(stay["per_adult"], 561);
    assert_eq!(stay["state"], "expected");
    assert_eq!(
        stay["guests"],
        json!({ "adults": 2, "exempt_adults": 0, "exemption_reason": "", "children": 1 })
    );
    let before = setup.get(&format!("/api/admin/bookings/{id}")).await;

    let mut record = guests(2);
    record["receipt"] = json!({ "amount": 1122, "method": "especes", "on": day(0) });
    assert_eq!(setup.put(&uri, &record).await.0, StatusCode::NO_CONTENT);
    assert_eq!(setup.get(&uri).await["state"], "received");
    let after = setup.get(&format!("/api/admin/bookings/{id}")).await;
    assert_eq!(after["status"], before["status"]);
    assert_eq!(after["payments"], json!([]));
    assert_eq!(after["amounts"], before["amounts"]);
    let tracked = json_body(setup.app.get(&format!("/api/bookings/{token}"), None).await).await;
    assert_eq!(tracked["tourist_tax_received"], true);
    assert_eq!(tracked["tourist_tax_methods"], json!(["especes", "cheque"]));

    // A third adult came: 5.61 € are missing; exempted, nothing more.
    record["guests"]["adults"] = json!(3);
    setup.put(&uri, &record).await;
    let stay = setup.get(&uri).await;
    assert_eq!(
        (&stay["due"], &stay["missing"]),
        (&json!(1683), &json!(561))
    );
    record["guests"]["exempt_adults"] = json!(1);
    let (status, body) = setup.put(&uri, &record).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"]["details"],
        json!(["indiquez le motif de l'exonération"])
    );
    record["guests"]["exemption_reason"] = json!("travailleur saisonnier");
    assert_eq!(setup.put(&uri, &record).await.0, StatusCode::NO_CONTENT);
    let stay = setup.get(&uri).await;
    assert_eq!(
        (&stay["due"], &stay["state"]),
        (&json!(1122), &json!("received"))
    );
}

#[tokio::test]
async fn f011_s04_a_new_rate_applies_to_the_nights_already_booked() {
    let setup = Setup::new().await;
    let (id, token) = setup.book(day(60), day(63)).await;
    let before = setup.get(&format!("/api/admin/bookings/{id}")).await["amounts"].clone();
    assert_eq!(before["tourist_tax"], 1122);

    // New rate from the last night on.
    setup.rate(&day(62).to_string(), 190).await;
    let after = setup.get(&format!("/api/admin/bookings/{id}")).await["amounts"].clone();
    assert_eq!(after["tourist_tax"], 2 * (187 * 2 + 209));
    for amount in ["stay_total", "deposit", "balance", "paid"] {
        assert_eq!(after[amount], before[amount]);
    }
    let tracked = json_body(setup.app.get(&format!("/api/bookings/{token}"), None).await).await;
    assert_eq!(tracked["amounts"]["tourist_tax"], 1166);
    let screen = setup.get(BASE).await;
    assert_eq!(screen["rates"][1]["per_night"], 209);

    // Deleted: the previous rate again.
    let uri = format!("{BASE}/rates/{}", day(62));
    for expected in [StatusCode::NO_CONTENT, StatusCode::NOT_FOUND] {
        let response = setup
            .app
            .send_json("DELETE", &uri, Some(&setup.cookie), &Value::Null)
            .await;
        assert_eq!(response.status(), expected);
    }
    let again = setup.get(&format!("/api/admin/bookings/{id}")).await;
    assert_eq!(again["amounts"]["tourist_tax"], 1122);
}

#[tokio::test]
async fn f011_s03_s05_s08_summary_with_the_platforms_and_its_export() {
    let setup = Setup::new().await;
    let (received, _) = setup.book(day(60), day(63)).await;
    setup.move_booking(received, day(-20), day(-17)).await;
    let (missing, _) = setup.book(day(70), day(73)).await;
    setup.move_booking(missing, day(-10), day(-7)).await;
    let airbnb = setup.imported("airbnb", day(-30), day(-28)).await;
    let booking = setup.imported("booking", day(-5), day(-3)).await;
    // Echoes of the site's own export and of the other platform: not stays.
    setup.imported("airbnb", day(-10), day(-7)).await;
    setup.imported("booking", day(-30), day(-28)).await;
    setup.imported("airbnb", day(-200), day(-190)).await;

    let record = json!({
        "guests": { "adults": 2, "children": 1 },
        "receipt": { "amount": 1122, "method": "cheque", "on": day(-20) }
    });
    let uri = format!("{BASE}/stays/direct/{received}");
    assert_eq!(setup.put(&uri, &record).await.0, StatusCode::NO_CONTENT);

    let summary = setup.summary(day(-40), day(0)).await;
    let found: Vec<&str> = summary["stays"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stay| stay["state"].as_str().unwrap())
        .collect();
    assert_eq!(
        found,
        ["to_complete", "received", "not_received", "to_complete"]
    );

    // Airbnb collects the tax: its guests are typed, nothing can be received.
    let uri = format!("{BASE}/stays/platform/{airbnb}");
    let (status, body) = setup.put(&uri, &record).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.to_string().contains("la plateforme collecte la taxe"));
    assert_eq!(setup.put(&uri, &guests(2)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(setup.get(&uri).await["state"], "collected");
    // Booking does not: the tax was to be asked on arrival… but nobody stayed.
    let uri = format!("{BASE}/stays/platform/{booking}");
    setup.put(&uri, &guests(1)).await;
    assert_eq!(setup.get(&uri).await["state"], "not_received");
    let blocked = json!({ "guests": { "adults": 0 }, "no_stay": true });
    assert_eq!(setup.put(&uri, &blocked).await.0, StatusCode::NO_CONTENT);

    let summary = setup.summary(day(-40), day(0)).await;
    assert_eq!(
        summary["totals"],
        json!({
            "stays": 3, "nights": 8, "taxed_nights": 16, "received": 1122, "collected": 748,
            "not_received": 1122, "expected": 0, "to_complete": 0
        })
    );

    let response = setup
        .app
        .get(
            &format!("{BASE}/summary.csv?from={}&to={}", day(-40), day(0)),
            Some(&setup.cookie),
        )
        .await;
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/csv; charset=utf-8"
    );
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    let csv = String::from_utf8(bytes.to_vec()).unwrap();
    assert_eq!(csv.lines().count(), 5);
    assert!(csv.contains("\"collectée par Airbnb\""));
    assert!(csv.contains("11,22;\"reçue\";11,22;"));
    assert!(!csv.contains("Martin") && !csv.contains("example.test"));

    // A cancelled booking leaves the summary.
    setup
        .app
        .send_json(
            "POST",
            &format!("/api/admin/bookings/{missing}/cancel"),
            Some(&setup.cookie),
            &json!({ "reason": "essai", "by": "owners" }),
        )
        .await;
    let summary = setup.summary(day(-40), day(0)).await;
    assert_eq!(summary["totals"]["not_received"], 0);
}

#[tokio::test]
async fn f011_s06_settings_classification_and_access() {
    let setup = Setup::new().await;
    let screen = setup.get(BASE).await;
    assert_eq!(
        screen["settings"],
        json!({
            "exempt_under": 18, "methods": ["especes", "cheque"], "classification_stars": null,
            "classified_on": null, "registration_number": "", "renewal_alert_days": 60
        })
    );
    assert_eq!(screen["renewal_due"], false);
    let collects: Vec<(&str, bool)> = screen["platforms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|platform| {
            (
                platform["code"].as_str().unwrap(),
                platform["collects"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(collects.contains(&("airbnb", true)) && collects.contains(&("booking", false)));

    // Decided 4 years and 11 months ago.
    let month_after = day(31);
    let decided = Date::from_calendar_date(
        month_after.year() - 5,
        month_after.month(),
        month_after.day().min(28),
    )
    .unwrap();
    let mut settings = screen["settings"].clone();
    settings["classification_stars"] = json!(3);
    settings["classified_on"] = json!(decided);
    settings["exempt_under"] = json!(16);
    let body = json!({ "settings": settings, "collecting": ["airbnb", "booking"] });
    let (status, _) = setup.put(&format!("{BASE}/settings"), &body).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let screen = setup.get(BASE).await;
    assert_eq!(screen["renewal_due"], true);
    assert_ne!(screen["classification_ends"], Value::Null);
    assert!(
        screen["platforms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|platform| platform["code"] == "booking" && platform["collects"] == true)
    );
    let calendar = setup
        .get(&format!("/api/calendar?from={}&to={}", day(40), day(41)))
        .await;
    assert_eq!(calendar["children_under"], 16);

    let unknown = json!({ "settings": settings, "collecting": ["nulle-part"] });
    let (status, _) = setup.put(&format!("{BASE}/settings"), &unknown).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let late = Date::from_calendar_date(2050, Month::January, 1).unwrap();
    let uri = format!("{BASE}/summary?from={late}&to={}", day(0));
    let response = setup.app.get(&uri, Some(&setup.cookie)).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    for uri in [
        "",
        "/summary?from=2027-01-01&to=2027-02-01",
        "/stays/direct/1",
    ] {
        let response = setup.app.get(&format!("{BASE}{uri}"), None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let response = setup
        .app
        .get(&format!("{BASE}/stays/direct/999"), Some(&setup.cookie))
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
