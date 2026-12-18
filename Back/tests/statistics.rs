//! F018 acceptance tests against a disposable `MariaDB` container (requires Docker): figures
//! of every source, comparison, exports, history file, anonymisation of the old guests.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)] // test helpers: a failure is a test failure

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{EMAIL, PASSWORD, TestApp, json_body};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use time::macros::date;
use time::{Date, Duration, OffsetDateTime};

const BASE: &str = "/api/admin/statistics";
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
    async fn new() -> Self {
        let app = TestApp::start().await;
        let cookie = app.owner_cookie().await;
        app.set_tax_rate(&cookie, 170, 1000).await;
        let setup = Self { app, cookie };
        let mut rules = setup.get("/api/admin/house-rules").await;
        rules["terms_page"] = json!(TERMS_PAGE);
        let status = setup
            .send("PUT", "/api/admin/house-rules", &rules)
            .await
            .status();
        assert_eq!(status, StatusCode::NO_CONTENT);
        setup
    }

    async fn get(&self, uri: &str) -> Value {
        json_body(self.app.get(uri, Some(&self.cookie)).await).await
    }

    async fn send(&self, method: &str, uri: &str, body: &Value) -> axum::response::Response {
        self.app
            .send_json(method, uri, Some(&self.cookie), body)
            .await
    }

    async fn text(&self, uri: &str) -> String {
        let response = self.app.get(uri, Some(&self.cookie)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    async fn report(&self, from: Date, to: Date) -> Value {
        self.get(&format!("{BASE}?from={from}&to={to}")).await
    }

    /// Books on the site, then moves the booking in the past at the given price.
    async fn booked(&self, slot: i64, email: &str, from: Date, to: Date, total: u64) -> u64 {
        let response = self
            .app
            .send_json(
                "POST",
                "/api/bookings",
                None,
                &json!({
                    "arrival": day(30 + slot * 10), "departure": day(33 + slot * 10),
                    "adults": 2, "children": 1, "lang": "fr",
                    "guest": {
                        "first_name": "Léa", "last_name": "Martin", "email": email,
                        "phone": "+33612345678", "street": "1 rue des Lilas",
                        "postcode": "75001", "town": "Paris", "country": "France"
                    },
                    "arrival_time": 1080, "message": "Bonjour, ici Léa", "terms_accepted": true
                }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let token = json_body(response).await["token"].clone();
        let id = sqlx::query_scalar("SELECT id FROM bookings WHERE token = ?")
            .bind(token.as_str())
            .fetch_one(&self.app.pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE bookings SET arrival = ?, departure = ?, stay_total = ?, created_at = ? \
             WHERE id = ?",
        )
        .bind(from)
        .bind(to)
        .bind(total)
        .bind((from - Duration::days(30)).midnight())
        .bind(id)
        .execute(&self.app.pool)
        .await
        .unwrap();
        id
    }

    /// A stay read with iCal (no amount) or from the channel manager.
    async fn imported(&self, code: &str, from: Date, to: Date, amounts: Option<(u64, u64)>) {
        sqlx::query(
            "INSERT INTO imported_stays (cottage_id, channel_id, uid, start_date, end_date, \
             first_seen_at, source, amount, commission) \
             SELECT (SELECT MIN(id) FROM cottages), id, CONCAT(code, ?), ?, ?, NOW(3), ?, ?, ? \
             FROM channels WHERE code = ?",
        )
        .bind(from.to_string())
        .bind(from)
        .bind(to)
        .bind(if amounts.is_some() { "manager" } else { "ical" })
        .bind(amounts.map(|(amount, _)| amount))
        .bind(amounts.map(|(_, commission)| commission))
        .bind(code)
        .execute(&self.app.pool)
        .await
        .unwrap();
    }

    async fn import(&self, file: &str) -> (StatusCode, Value) {
        let request = Request::post(format!("{BASE}/history"))
            .header(header::COOKIE, &self.cookie)
            .header(header::CONTENT_TYPE, "text/csv")
            .body(Body::from(file.to_owned()))
            .unwrap();
        let response = self.app.send(request).await;
        (response.status(), json_body(response).await)
    }
}

const JULY: (Date, Date) = (date!(2025 - 07 - 01), date!(2025 - 07 - 31));

#[tokio::test]
async fn f018_s03_s04_s05_s08_figures_per_channel_and_comparison() {
    let setup = Setup::new().await;
    assert_eq!(
        setup.report(JULY.0, JULY.1).await["previous"],
        Value::Null,
        "nothing to compare with"
    );
    let (from, to) = (date!(2025 - 07 - 10), date!(2025 - 07 - 14));
    setup.booked(0, "lea@example.test", from, to, 52_000).await;
    let before = date!(2024 - 07 - 10);
    setup
        .booked(1, "lea@example.test", before, date!(2024 - 07 - 12), 20_000)
        .await;
    let (start, end) = (date!(2025 - 07 - 20), date!(2025 - 07 - 25));
    setup
        .imported("airbnb", start, end, Some((60_000, 9_300)))
        .await;
    // Read with iCal only, and the echo of the stay of Airbnb.
    setup
        .imported(
            "booking",
            date!(2025 - 07 - 02),
            date!(2025 - 07 - 05),
            None,
        )
        .await;
    setup.imported("booking", start, end, None).await;
    let prices = json!({ "booking": { "listed": 13_000, "net": 11_000 } });
    let status = setup
        .send("PUT", "/api/admin/prices/defaults", &prices)
        .await
        .status();
    assert!(status.is_success());

    let report = setup.report(JULY.0, JULY.1).await;
    let figures = &report["current"]["figures"];
    assert_eq!(figures["rented_nights"], 12);
    assert_eq!(figures["open_nights"], 31);
    // The stay alone: neither the tourist tax nor the deposit.
    assert_eq!(figures["gross"], 112_000);
    assert_eq!(figures["net"], 52_000 + 50_700);
    assert_eq!(figures["net_estimated"], false);
    assert_eq!(figures["unpriced_nights"], 3);
    assert_eq!(figures["planned_gross"], 39_000);
    assert_eq!(figures["average_lead_days"], 30);
    assert_eq!(figures["returning_guests"], 1);
    assert_eq!(
        report["current"]["countries"],
        json!([{ "name": "France", "stays": 1 }])
    );
    let channels = report["current"]["channels"].as_array().unwrap();
    let of = |code: &str| {
        &channels
            .iter()
            .find(|channel| channel["code"] == code)
            .unwrap()["figures"]
    };
    assert_eq!(
        (&of("direct")["net"], &of("airbnb")["net"]),
        (&json!(52_000), &json!(50_700))
    );
    assert_eq!(of("booking")["rented_nights"], 3);

    assert_eq!(report["previous"]["from"], "2024-07-01");
    assert_eq!(report["previous"]["figures"]["gross"], 20_000);
    assert_eq!(report["previous"]["figures"]["returning_guests"], 0);
    assert_eq!(report["ongoing"], false);

    let airbnb = setup
        .get(&format!(
            "{BASE}?from={}&to={}&channel=airbnb",
            JULY.0, JULY.1
        ))
        .await;
    assert_eq!(airbnb["current"]["figures"]["gross"], 60_000);
    assert_eq!(airbnb["current"]["figures"]["open_nights"], 31);
    let unknown = format!("{BASE}?from={}&to={}&channel=vrbo", JULY.0, JULY.1);
    assert_eq!(
        setup.app.get(&unknown, Some(&setup.cookie)).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn f018_s10_cancellation_with_money_kept() {
    let setup = Setup::new().await;
    for (slot, from) in [
        date!(2025 - 07 - 01),
        date!(2025 - 07 - 10),
        date!(2025 - 07 - 20),
    ]
    .into_iter()
    .enumerate()
    {
        let email = format!("guest{slot}@example.test");
        let slot = i64::try_from(slot).unwrap();
        setup
            .booked(slot, &email, from, from + Duration::days(2), 30_000)
            .await;
    }
    sqlx::query(
        "UPDATE bookings SET status = 'annulee', paid_total = 15000, refund_due = 5000, \
         cancelled_at = NOW(3), cancelled_by = 'guest' WHERE arrival = '2025-07-20'",
    )
    .execute(&setup.app.pool)
    .await
    .unwrap();
    let report = setup.report(JULY.0, JULY.1).await;
    let figures = &report["current"]["figures"];
    assert_eq!(
        (&figures["stays"], &figures["cancelled"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(figures["cancellation_bp"], 3_333);
    assert_eq!(figures["kept_after_cancellation"], 10_000);
    assert_eq!(figures["gross"], 60_000);
}

#[tokio::test]
async fn f018_s06_s09_s11_s12_history_file_and_exports() {
    let setup = Setup::new().await;
    let model = setup.text(&format!("{BASE}/history/model.csv")).await;
    assert!(model.starts_with("\u{feff}\"Plateforme\";\"Référence\";\"Arrivée\""));
    setup
        .imported("airbnb", date!(2025 - 07 - 03), date!(2025 - 07 - 06), None)
        .await;
    let file = format!(
        "{model}Airbnb;HM1;03/07/2025;06/07/2025;4;300,00;46,50;;\r\n\
         Booking;;10/07/2025;12/07/2025;2;250;;;\r\n\
         Booking;=1+1;20/07/2025;22/07/2025;2;;;;oui\r\n"
    );
    let first = setup.import(&file).await;
    assert_eq!(first, (StatusCode::OK, json!({ "added": 3, "updated": 0 })));
    let again = setup.import(&file).await;
    assert_eq!(again.1, json!({ "added": 0, "updated": 3 }));
    let report = setup.report(JULY.0, JULY.1).await;
    let figures = &report["current"]["figures"];
    assert_eq!(
        (&figures["stays"], &figures["rented_nights"]),
        (&json!(2), &json!(5))
    );
    assert_eq!(
        (&figures["gross"], &figures["unpriced_nights"]),
        (&json!(55_000), &json!(0))
    );
    assert_eq!(figures["cancelled"], 1);
    // Never a closed night.
    let free: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM blocked_periods")
        .fetch_one(&setup.app.pool)
        .await
        .unwrap();
    assert_eq!(free, 0);

    let (status, body) = setup
        .import("Plateforme;Arrivée;Départ\nAirbnb;01/08/2025;02/08/2025\nAirbnb;05/08/2025;04/08/2025\n")
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"]["details"],
        json!(["ligne 3 : le départ doit suivre l'arrivée, d'un an au maximum"])
    );

    let period = format!("from={}&to={}", JULY.0, JULY.1);
    let stays = setup.text(&format!("{BASE}/stays.csv?{period}")).await;
    let lines: Vec<&str> = stays.lines().collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[1],
        "03/07/2025;06/07/2025;\"Airbnb\";\"HM1\";\"réservé\";4;;3;300,00;300,00;253,50;\"non\";"
    );
    assert!(lines[3].contains("\"'=1+1\";\"annulé\""), "{}", lines[3]);
    let months = setup.text(&format!("{BASE}/months.csv?{period}")).await;
    let all = months.lines().last().unwrap();
    assert!(
        all.starts_with("07/2025;\"Tous\";31;5;16,13;550,00;"),
        "{all}"
    );

    let kept = setup.get(&format!("{BASE}/history")).await;
    assert_eq!(kept["history"][0]["channel"], "airbnb");
    assert_eq!(kept["history"][1]["stays"], 2);
    let uri = format!("{BASE}/history/booking");
    for expected in [StatusCode::NO_CONTENT, StatusCode::NOT_FOUND] {
        assert_eq!(
            setup.send("DELETE", &uri, &json!({})).await.status(),
            expected
        );
    }
}

#[tokio::test]
async fn f018_s07_old_guests_are_anonymised_and_the_figures_stay() {
    let setup = Setup::new().await;
    let today = day(0);
    let years_ago = |years: i64| today - Duration::days(years * 366);
    let mut ids = Vec::new();
    // A returning guest gone for six years, and one who came back since.
    for (slot, (email, from)) in [
        ("old@example.test", years_ago(8)),
        ("old@example.test", years_ago(6)),
        ("back@example.test", years_ago(7)),
        ("back@example.test", years_ago(2)),
    ]
    .into_iter()
    .enumerate()
    {
        let slot = i64::try_from(slot).unwrap();
        let to = from + Duration::days(3);
        ids.push(setup.booked(slot, email, from, to, 30_000).await);
    }
    let (from, to) = (years_ago(9), today);
    let before = setup.report(from, to).await;
    assert_eq!(before["current"]["figures"]["returning_guests"], 2);

    assert_eq!(setup.app.guest_data.forget_old().await.unwrap(), 1);
    assert_eq!(setup.app.guest_data.forget_old().await.unwrap(), 0);
    assert_eq!(setup.report(from, to).await, before);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM bookings WHERE email = 'old@example.test' \
         OR (id IN (?, ?) AND (last_name = 'Martin' OR message <> '' OR phone <> ''))) \
         + (SELECT COUNT(*) FROM outgoing_messages WHERE booking_id IN (?, ?) \
         AND (recipient <> '' OR body_text <> ''))",
    )
    .bind(ids[0])
    .bind(ids[1])
    .bind(ids[0])
    .bind(ids[1])
    .fetch_one(&setup.app.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let old = setup.get(&format!("/api/admin/bookings/{}", ids[0])).await;
    assert_eq!(old["guest"]["last_name"], "anonymisé");
    let back = setup.get(&format!("/api/admin/bookings/{}", ids[2])).await;
    assert_eq!(back["guest"]["last_name"], "Martin");

    let uri = format!("{BASE}/retention");
    let too_long = setup.send("PUT", &uri, &json!({ "years": 11 })).await;
    assert_eq!(too_long.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let status = setup
        .send("PUT", &uri, &json!({ "years": 1 }))
        .await
        .status();
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        setup.get(&format!("{BASE}/history")).await["retention_years"],
        1
    );
    assert_eq!(setup.app.guest_data.forget_old().await.unwrap(), 1);
}

#[tokio::test]
async fn f018_the_screen_is_for_the_owners_only() {
    let app = TestApp::start().await;
    for uri in [
        "?from=2025-07-01&to=2025-07-31",
        "/months.csv?from=2025-07-01&to=2025-07-31",
        "/stays.csv?from=2025-07-01&to=2025-07-31",
        "/history",
        "/history/model.csv",
    ] {
        let status = app.get(&format!("{BASE}{uri}"), None).await.status();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    let login = app.login(EMAIL, PASSWORD).await;
    let cookie = common::cookie_pair(&common::set_cookie(&login).unwrap());
    let reversed = format!("{BASE}?from=2025-07-31&to=2025-07-01");
    assert_eq!(
        app.get(&reversed, Some(&cookie)).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}
